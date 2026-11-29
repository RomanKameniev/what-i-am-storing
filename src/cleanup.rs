mod state;

pub(crate) use state::random_id;

use crate::ranking::{CleanupTier, cleanup_advice, cleanup_candidate};
use crate::scan;
use serde::{Deserialize, Serialize};
use std::fs::{self, Metadata};
use std::io::{self, BufRead, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const PLAN_TTL_SECONDS: u64 = 15 * 60;

#[derive(Clone, Debug, Eq, PartialEq)]
struct EntryIdentity {
    relative_path: PathBuf,
    device: u64,
    inode: u64,
    mode: u32,
    links: u64,
    size: u64,
    allocated_blocks: u64,
    modified_seconds: i64,
    modified_nanoseconds: i64,
}

impl EntryIdentity {
    fn new(relative_path: PathBuf, metadata: &Metadata) -> Self {
        Self {
            relative_path,
            device: metadata.dev(),
            inode: metadata.ino(),
            mode: metadata.mode(),
            links: metadata.nlink(),
            size: metadata.len(),
            allocated_blocks: metadata.blocks(),
            modified_seconds: metadata.mtime(),
            modified_nanoseconds: metadata.mtime_nsec(),
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
struct Preview {
    root: PathBuf,
    relative_item: PathBuf,
    target: PathBuf,
    root_device: u64,
    root_inode: u64,
    entries: Vec<EntryIdentity>,
    file_count: usize,
    logical_bytes: u128,
    allocated_bytes: u128,
}

#[derive(Default)]
struct Summary {
    file_count: usize,
    logical_bytes: u128,
    allocated_bytes: u128,
}

pub fn run(
    command: CleanupCommand,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> io::Result<()> {
    match command {
        CleanupCommand::AllowRoot { root } => allow_root(&root, input, output),
        CleanupCommand::RevokeRoot { root } => revoke_root(&root, input, output),
        CleanupCommand::ListRoots => list_roots(output),
        CleanupCommand::Plan { root, item } => create_plan(&root, &item, output),
        CleanupCommand::Apply { id } => apply_plan(&id, input, output, trash_item),
    }
}

pub enum CleanupCommand {
    AllowRoot { root: PathBuf },
    RevokeRoot { root: PathBuf },
    ListRoots,
    Plan { root: PathBuf, item: PathBuf },
    Apply { id: String },
}

fn allow_root(root: &Path, input: &mut impl BufRead, output: &mut impl Write) -> io::Result<()> {
    let store = state::StateStore::from_home()?;
    allow_root_with_store(root, input, output, &store)
}

fn allow_root_with_store(
    root: &Path,
    input: &mut impl BufRead,
    output: &mut impl Write,
    store: &state::StateStore,
) -> io::Result<()> {
    let (root, metadata) = resolve_action_root(root)?;
    writeln!(output, "Cleanup action root: {}", display_path(&root))?;
    writeln!(
        output,
        "Only recognized regenerable candidates under this exact folder may be planned."
    )?;
    if !request_confirmation(input, output, "ALLOW")? {
        writeln!(
            output,
            "No approval received. The allowlist was not changed."
        )?;
        return Ok(());
    }

    persist_allowed_root(&root, &metadata, output, store)
}

fn persist_allowed_root(
    root: &Path,
    metadata: &Metadata,
    output: &mut impl Write,
    store: &state::StateStore,
) -> io::Result<()> {
    let _lock = store.lock_policy()?;
    let mut policy = store.load_policy()?;
    let root_identity = state::AllowedRoot {
        path_hex: hex_encode(root.as_os_str().as_bytes()),
        device: metadata.dev(),
        inode: metadata.ino(),
    };
    if let Some(existing) = policy
        .allowed_roots
        .iter()
        .find(|entry| entry.path_hex == root_identity.path_hex)
    {
        if existing == &root_identity {
            writeln!(output, "This action root is already allowlisted.")?;
            return Ok(());
        }
        return Err(io::Error::other(
            "this path now identifies a different folder; revoke its old allowlist entry first",
        ));
    }
    policy.revision = policy
        .revision
        .checked_add(1)
        .ok_or_else(|| io::Error::other("cleanup policy revision overflow"))?;
    policy.allowed_roots.push(root_identity);
    policy
        .allowed_roots
        .sort_by(|a, b| a.path_hex.cmp(&b.path_hex));
    store.save_policy(&policy)?;
    writeln!(output, "Cleanup action root added to the allowlist.")?;
    Ok(())
}

fn revoke_root(root: &Path, input: &mut impl BufRead, output: &mut impl Write) -> io::Result<()> {
    let store = state::StateStore::from_home()?;
    revoke_root_with_store(root, input, output, &store)
}

fn revoke_root_with_store(
    root: &Path,
    input: &mut impl BufRead,
    output: &mut impl Write,
    store: &state::StateStore,
) -> io::Result<()> {
    let root = root_path_for_revocation(root)?;
    writeln!(
        output,
        "Remove this cleanup action root: {}",
        display_path(&root)
    )?;
    if !request_confirmation(input, output, "REVOKE")? {
        writeln!(
            output,
            "No approval received. The allowlist was not changed."
        )?;
        return Ok(());
    }

    let _lock = store.lock_policy()?;
    let mut policy = store.load_policy()?;
    let path_hex = hex_encode(root.as_os_str().as_bytes());
    let old_len = policy.allowed_roots.len();
    policy
        .allowed_roots
        .retain(|entry| entry.path_hex != path_hex);
    if old_len == policy.allowed_roots.len() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "cleanup action root is not allowlisted",
        ));
    }
    policy.revision = policy
        .revision
        .checked_add(1)
        .ok_or_else(|| io::Error::other("cleanup policy revision overflow"))?;
    store.save_policy(&policy)?;
    writeln!(
        output,
        "Cleanup action root revoked. Existing plans are now invalid."
    )?;
    Ok(())
}

fn root_path_for_revocation(root: &Path) -> io::Result<PathBuf> {
    match scan::resolve_root(root) {
        Ok((root, _)) => Ok(root),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
            ) =>
        {
            let supplied: PathBuf = root.components().collect();
            if supplied
                .components()
                .any(|component| matches!(component, Component::ParentDir))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "use the canonical path to revoke a removed action root",
                ));
            }
            let mut current = if supplied.is_absolute() {
                supplied
            } else {
                std::env::current_dir()?.join(supplied)
            };
            let mut suffix = Vec::new();
            loop {
                match fs::symlink_metadata(&current) {
                    Ok(metadata) if suffix.is_empty() && metadata.is_dir() => {
                        return current.canonicalize();
                    }
                    Ok(_) if suffix.is_empty() => {
                        let Some(name) = current.file_name() else {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidInput,
                                "cannot resolve action root for revocation",
                            ));
                        };
                        suffix.push(name.to_os_string());
                        if !current.pop() {
                            return Err(io::Error::other(
                                "could not resolve parent of action root",
                            ));
                        }
                    }
                    Ok(_) => {
                        if !fs::metadata(&current)?.is_dir() {
                            return Err(io::Error::new(
                                io::ErrorKind::NotADirectory,
                                "parent of action root is not a directory",
                            ));
                        }
                        let mut resolved = current.canonicalize()?;
                        for component in suffix.iter().rev() {
                            resolved.push(component);
                        }
                        return Ok(resolved);
                    }
                    Err(parent_error) if parent_error.kind() == io::ErrorKind::NotFound => {
                        let Some(name) = current.file_name() else {
                            return Err(parent_error);
                        };
                        suffix.push(name.to_os_string());
                        if !current.pop() {
                            return Err(io::Error::other(
                                "could not resolve parent of removed action root",
                            ));
                        }
                    }
                    Err(parent_error) => return Err(parent_error),
                }
            }
        }
        Err(error) => Err(error),
    }
}

fn list_roots(output: &mut impl Write) -> io::Result<()> {
    let store = state::StateStore::from_home()?;
    list_roots_with_store(output, &store)
}

fn list_roots_with_store(output: &mut impl Write, store: &state::StateStore) -> io::Result<()> {
    let policy = store.load_policy()?;
    if policy.allowed_roots.is_empty() {
        writeln!(output, "No cleanup action roots are allowlisted.")?;
        return Ok(());
    }
    writeln!(output, "Allowlisted cleanup action roots:")?;
    for root in policy.allowed_roots {
        let path = path_from_hex(&root.path_hex)?;
        writeln!(
            output,
            "- {} (device {}, inode {})",
            display_path(&path),
            root.device,
            root.inode
        )?;
    }
    Ok(())
}

fn create_plan(root: &Path, relative_item: &Path, output: &mut impl Write) -> io::Result<()> {
    let store = state::StateStore::from_home()?;
    create_plan_with_store(root, relative_item, output, &store)
}

fn create_plan_with_store(
    root: &Path,
    relative_item: &Path,
    output: &mut impl Write,
    store: &state::StateStore,
) -> io::Result<()> {
    let plan = build_plan_with_store(root, relative_item, store)?;
    writeln!(output, "Cleanup plan created: {}", plan.id)?;
    writeln!(
        output,
        "Expires: {}",
        crate::history::format_utc(plan.expires_at)
    )?;
    writeln!(output, "Item: {}", display_path(&report_path(&plan.path)?))?;
    writeln!(
        output,
        "Contents: {} files; {} logical bytes; {} allocated bytes (estimate)",
        plan.file_count, plan.logical_bytes, plan.allocated_bytes
    )?;
    writeln!(
        output,
        "No files were changed. Apply this exact plan in an interactive terminal."
    )?;
    Ok(())
}

pub(crate) struct PlanInfo {
    pub id: String,
    pub path: scan::ReportPath,
    pub file_count: usize,
    pub logical_bytes: u128,
    pub allocated_bytes: u128,
    pub expires_at: u64,
}

fn build_plan_with_store(
    root: &Path,
    relative_item: &Path,
    store: &state::StateStore,
) -> io::Result<PlanInfo> {
    build_checked_plan(root, store, |resolved| snapshot(resolved, relative_item))
}

/// Plans moving an allowlisted folder itself, e.g. a package store directly in the home folder.
fn build_exact_plan_with_store(item: &Path, store: &state::StateStore) -> io::Result<PlanInfo> {
    build_checked_plan(item, store, |resolved| {
        let (Some(parent), Some(name)) = (resolved.parent(), resolved.file_name()) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "an exact cleanup folder needs a parent",
            ));
        };
        snapshot(parent, Path::new(name))
    })
}

fn build_checked_plan(
    root: &Path,
    store: &state::StateStore,
    take_snapshot: impl Fn(&Path) -> io::Result<Preview>,
) -> io::Result<PlanInfo> {
    let (resolved_root, root_metadata) = resolve_action_root(root)?;
    let initial_policy = store.load_policy()?;
    verify_allowed_root(&initial_policy, &resolved_root, &root_metadata)?;
    let preview = take_snapshot(&resolved_root)?;
    let now = unix_seconds()?;
    prune_expired_plans(store, now)?;

    let _lock = store.lock_policy()?;
    let policy = store.load_policy()?;
    verify_allowed_root(&policy, &resolved_root, &root_metadata)?;
    if initial_policy.revision != policy.revision {
        return Err(io::Error::other(
            "cleanup policy changed while planning; create a fresh preview",
        ));
    }
    let expires_at = now
        .checked_add(PLAN_TTL_SECONDS)
        .ok_or_else(|| io::Error::other("cleanup plan expiry overflow"))?;
    let plan = StoredPlan::from_preview(
        state::random_id()?,
        policy.revision,
        now,
        expires_at,
        &preview,
    );
    let bytes = serde_json::to_vec_pretty(&plan)?;
    store.create_plan(&plan.id, &bytes)?;
    Ok(PlanInfo {
        id: plan.id,
        path: preview.target.as_path().into(),
        file_count: preview.file_count,
        logical_bytes: preview.logical_bytes,
        allocated_bytes: preview.allocated_bytes,
        expires_at,
    })
}

fn apply_plan(
    id: &str,
    input: &mut impl BufRead,
    output: &mut impl Write,
    move_to_trash: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let store = state::StateStore::from_home()?;
    apply_plan_with_store(id, input, output, move_to_trash, &store)
}

fn apply_plan_with_store(
    id: &str,
    input: &mut impl BufRead,
    output: &mut impl Write,
    move_to_trash: impl FnOnce(&Path) -> io::Result<()>,
    store: &state::StateStore,
) -> io::Result<()> {
    apply_checked_with_store(
        id,
        output,
        |output, expected| request_confirmation(input, output, expected),
        move_to_trash,
        store,
    )
}

fn apply_checked_with_store<W: Write>(
    id: &str,
    output: &mut W,
    confirm: impl FnOnce(&mut W, &str) -> io::Result<bool>,
    move_to_trash: impl FnOnce(&Path) -> io::Result<()>,
    store: &state::StateStore,
) -> io::Result<()> {
    if !state::valid_id(id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cleanup plan ID must be 32 lowercase hexadecimal characters",
        ));
    }
    let now = unix_seconds()?;
    prune_expired_plans(store, now)?;
    let bytes = store.read_plan(id)?;
    let plan: StoredPlan = serde_json::from_slice(&bytes)?;
    plan.validate(id, now)?;
    if store.is_plan_used(id)? {
        return Err(io::Error::other("this cleanup plan has already been used"));
    }
    let preview = plan.preview()?;
    if snapshot(&preview.root, &preview.relative_item)? != preview {
        return Err(io::Error::other(
            "the selected item changed since this plan was created; create a fresh preview",
        ));
    }
    let policy = store.load_policy()?;
    verify_plan_policy(&plan, &policy, &preview)?;
    write_preview(output, &plan, &preview)?;
    let expected = format!("TRASH {id}");
    if !confirm(output, &expected)? {
        append_action_event(store, id, &preview, "cancelled", None).map_err(|error| {
            io::Error::other(format!(
                "cleanup was cancelled but the cancellation could not be recorded in the action journal: {error}"
            ))
        })?;
        writeln!(output, "No approval received. Nothing was moved.")?;
        return Ok(());
    }

    let _lock = store.lock_policy()?;
    let current_bytes = store.read_plan(id)?;
    if current_bytes != bytes {
        return Err(io::Error::other(
            "cleanup plan changed after preview; no action was taken",
        ));
    }
    let current_plan: StoredPlan = serde_json::from_slice(&current_bytes)?;
    let policy = store.load_policy()?;
    let now = unix_seconds()?;
    current_plan.validate(id, now)?;
    verify_plan_policy(&current_plan, &policy, &preview)?;
    let current_preview = snapshot(&preview.root, &preview.relative_item)?;
    if current_preview != preview {
        return Err(io::Error::other(
            "the selected item changed after preview; no action was taken",
        ));
    }
    store.claim_plan(id)?;
    append_action_event(store, id, &preview, "started", None).map_err(|error| {
        io::Error::other(format!(
            "cleanup plan was consumed but the action journal could not record the start; no item was moved: {error}"
        ))
    })?;
    if let Err(trash_error) = move_to_trash(&preview.target) {
        return match append_action_event(
            store,
            id,
            &preview,
            "failed",
            Some(trash_error.to_string()),
        ) {
            Ok(()) => Err(io::Error::other(format!(
                "cleanup plan was consumed but Trash failed; the failure was recorded in the action journal: {trash_error}"
            ))),
            Err(journal_error) => Err(io::Error::other(format!(
                "cleanup plan was consumed and Trash failed: {trash_error}; additionally, the failure could not be recorded in the action journal: {journal_error}"
            ))),
        };
    }
    append_action_event(store, id, &preview, "succeeded", None).map_err(|error| {
        io::Error::other(format!(
            "the item was moved to Trash but completion could not be recorded in the action journal: {error}"
        ))
    })?;
    writeln!(
        output,
        "Moved to Trash. Space may remain occupied until you empty Trash."
    )?;
    Ok(())
}

pub(crate) fn dashboard_allow_root(root: &Path, confirmation: &str) -> io::Result<()> {
    if confirmation != "ALLOW" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "type ALLOW to approve this exact cleanup root",
        ));
    }
    let (root, metadata) = resolve_action_root(root)?;
    persist_allowed_root(
        &root,
        &metadata,
        &mut Vec::new(),
        &state::StateStore::from_home()?,
    )
}

pub(crate) fn dashboard_roots() -> io::Result<Vec<PathBuf>> {
    state::StateStore::from_home()?
        .load_policy()?
        .allowed_roots
        .iter()
        .map(|root| path_from_hex(&root.path_hex))
        .collect()
}

pub(crate) fn report_path(path: &scan::ReportPath) -> io::Result<PathBuf> {
    path.path_bytes_hex
        .as_ref()
        .map_or_else(|| Ok(PathBuf::from(&path.path)), |hex| path_from_hex(hex))
}

pub(crate) fn dashboard_plan(root: &Path, item: &Path) -> io::Result<PlanInfo> {
    build_plan_with_store(root, item, &state::StateStore::from_home()?)
}

pub(crate) fn dashboard_plan_exact(item: &Path) -> io::Result<PlanInfo> {
    build_exact_plan_with_store(item, &state::StateStore::from_home()?)
}

/// Whether `path` could be approved as a cleanup action root.
pub(crate) fn dashboard_root_allowed(path: &Path) -> bool {
    resolve_action_root(path).is_ok()
}

/// Recognized candidates inside protected locations must be cleaned with their own tool.
pub(crate) fn dashboard_tool_managed(path: &Path) -> bool {
    is_protected_category(cleanup_advice(path).category)
}

pub(crate) fn dashboard_apply(id: &str) -> io::Result<()> {
    apply_checked_with_store(
        id,
        &mut Vec::new(),
        |_, _| Ok(true),
        trash_item,
        &state::StateStore::from_home()?,
    )
}

pub(crate) fn dashboard_cancel(id: &str) -> io::Result<()> {
    let store = state::StateStore::from_home()?;
    let plan: StoredPlan = serde_json::from_slice(&store.read_plan(id)?)?;
    plan.validate(id, unix_seconds()?)?;
    append_action_event(&store, id, &plan.preview()?, "cancelled", None)
}

fn append_action_event(
    store: &state::StateStore,
    plan_id: &str,
    preview: &Preview,
    event: &'static str,
    error: Option<String>,
) -> io::Result<()> {
    let target_identity = preview
        .entries
        .iter()
        .find(|entry| entry.relative_path == preview.relative_item)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "cleanup plan does not contain the selected item's identity",
            )
        })?;
    let record = ActionJournalRecord {
        schema_version: 1,
        plan_id,
        event,
        timestamp: unix_seconds()?,
        original_path_hex: hex_encode(preview.target.as_os_str().as_bytes()),
        root_device: preview.root_device,
        root_inode: preview.root_inode,
        target_device: target_identity.device,
        target_inode: target_identity.inode,
        file_count: preview.file_count,
        logical_bytes: preview.logical_bytes,
        allocated_bytes: preview.allocated_bytes,
        error,
    };
    let bytes = serde_json::to_vec(&record)?;
    store.append_action_journal(&bytes)
}

#[derive(Serialize)]
struct ActionJournalRecord<'a> {
    schema_version: u32,
    plan_id: &'a str,
    event: &'static str,
    timestamp: u64,
    original_path_hex: String,
    root_device: u64,
    root_inode: u64,
    target_device: u64,
    target_inode: u64,
    file_count: usize,
    logical_bytes: u128,
    allocated_bytes: u128,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn write_preview(output: &mut impl Write, plan: &StoredPlan, preview: &Preview) -> io::Result<()> {
    writeln!(output, "Cleanup plan preview (no changes have been made)")?;
    writeln!(output, "Plan: {}", plan.id)?;
    writeln!(output, "Item: {}", display_path(&preview.target))?;
    writeln!(
        output,
        "Contents: {} files; {} logical bytes; {} allocated bytes (estimate)",
        preview.file_count, preview.logical_bytes, preview.allocated_bytes
    )?;
    writeln!(
        output,
        "Destination: operating-system Trash. This does not empty Trash or guarantee reclaimed space."
    )?;
    writeln!(
        output,
        "Plan expires: {}",
        crate::history::format_utc(plan.expires_at)
    )
}

fn request_confirmation(
    input: &mut impl BufRead,
    output: &mut impl Write,
    expected: &str,
) -> io::Result<bool> {
    write!(output, "Type {expected} exactly to approve: ")?;
    output.flush()?;
    let mut approval = String::new();
    if input.read_line(&mut approval)? == 0 {
        return Ok(false);
    }
    let approval = approval.strip_suffix('\n').unwrap_or(&approval);
    let approval = approval.strip_suffix('\r').unwrap_or(approval);
    Ok(approval == expected)
}

fn trash_item(path: &Path) -> io::Result<()> {
    trash::delete(path).map_err(|error| {
        io::Error::other(format!(
            "could not move {} to Trash: {error}",
            display_path(path)
        ))
    })
}

fn snapshot(root: &Path, relative_item: &Path) -> io::Result<Preview> {
    let relative_item = validate_relative_item(relative_item)?;
    let (root, root_metadata) = scan::resolve_root(root)?;
    let root_device = root_metadata.dev();
    let target = root.join(&relative_item);
    validate_ancestors(&root, &relative_item, root_device)?;
    validate_candidate(&root, &target)?;

    let mut entries = Vec::new();
    let mut summary = Summary::default();
    collect_entries(&root, &target, root_device, &mut entries, &mut summary)?;
    entries.sort_unstable_by(|a, b| a.relative_path.cmp(&b.relative_path));

    Ok(Preview {
        root,
        relative_item,
        target,
        root_device,
        root_inode: root_metadata.ino(),
        entries,
        file_count: summary.file_count,
        logical_bytes: summary.logical_bytes,
        allocated_bytes: summary.allocated_bytes,
    })
}

fn resolve_action_root(root: &Path) -> io::Result<(PathBuf, Metadata)> {
    let (root, metadata) = scan::resolve_root(root)?;
    let path_advice = cleanup_advice(&root);
    if is_protected_category(path_advice.category) {
        return Err(path_error(
            "refusing action root",
            &root,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "protected locations cannot be allowlisted",
            ),
        ));
    }

    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("HOME is unavailable"))?
        .canonicalize()?;
    if root == Path::new("/") || root == home || home.starts_with(&root) {
        return Err(path_error(
            "refusing broad action root",
            &root,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "volume roots and home-directory ancestors cannot be allowlisted",
            ),
        ));
    }
    let parent = root
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "action root has no parent"))?;
    if fs::metadata(parent)?.dev() != metadata.dev() {
        return Err(path_error(
            "refusing volume root",
            &root,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "a whole-volume root cannot be allowlisted",
            ),
        ));
    }
    Ok((root, metadata))
}

fn verify_allowed_root(policy: &state::Policy, root: &Path, metadata: &Metadata) -> io::Result<()> {
    let path_hex = hex_encode(root.as_os_str().as_bytes());
    if policy.allowed_roots.iter().any(|entry| {
        entry.path_hex == path_hex
            && entry.device == metadata.dev()
            && entry.inode == metadata.ino()
    }) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "action root is not allowlisted with this filesystem identity",
    ))
}

fn verify_plan_policy(
    plan: &StoredPlan,
    policy: &state::Policy,
    preview: &Preview,
) -> io::Result<()> {
    if plan.policy_revision != policy.revision {
        return Err(io::Error::other(
            "cleanup policy changed after this plan was created",
        ));
    }
    let root_path = hex_encode(preview.root.as_os_str().as_bytes());
    let target_path = hex_encode(preview.target.as_os_str().as_bytes());
    let target = preview
        .entries
        .iter()
        .find(|entry| entry.relative_path == preview.relative_item);
    if policy.allowed_roots.iter().any(|root| {
        (root.path_hex == root_path
            && root.device == preview.root_device
            && root.inode == preview.root_inode)
            || target.is_some_and(|target| {
                root.path_hex == target_path
                    && root.device == target.device
                    && root.inode == target.inode
            })
    }) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "the plan's action root is no longer allowlisted",
    ))
}

fn prune_expired_plans(store: &state::StateStore, now: u64) -> io::Result<()> {
    let _lock = store.lock_policy()?;
    for id in store.plan_ids()? {
        let bytes = store.read_plan(&id)?;
        let plan: StoredPlan = serde_json::from_slice(&bytes)?;
        if plan.expires_at <= now {
            store.remove_plan(&id)?;
        } else {
            plan.validate(&id, now)?;
        }
    }
    Ok(())
}

fn unix_seconds() -> io::Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(|error| io::Error::other(format!("system clock is before Unix epoch: {error}")))
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
struct StoredPlan {
    schema_version: u32,
    id: String,
    created_at: u64,
    expires_at: u64,
    policy_revision: u64,
    root_path_hex: String,
    root_device: u64,
    root_inode: u64,
    relative_item_hex: String,
    entries: Vec<StoredEntry>,
    file_count: usize,
    logical_bytes: u128,
    allocated_bytes: u128,
}

impl StoredPlan {
    fn from_preview(
        id: String,
        policy_revision: u64,
        created_at: u64,
        expires_at: u64,
        preview: &Preview,
    ) -> Self {
        Self {
            schema_version: 1,
            id,
            created_at,
            expires_at,
            policy_revision,
            root_path_hex: hex_encode(preview.root.as_os_str().as_bytes()),
            root_device: preview.root_device,
            root_inode: preview.root_inode,
            relative_item_hex: hex_encode(preview.relative_item.as_os_str().as_bytes()),
            entries: preview.entries.iter().map(StoredEntry::from).collect(),
            file_count: preview.file_count,
            logical_bytes: preview.logical_bytes,
            allocated_bytes: preview.allocated_bytes,
        }
    }

    fn validate(&self, id: &str, now: u64) -> io::Result<()> {
        if self.schema_version != 1
            || self.id != id
            || self.created_at > now
            || self.expires_at <= self.created_at
            || self.expires_at - self.created_at != PLAN_TTL_SECONDS
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cleanup plan is malformed or has an unsupported version",
            ));
        }
        if self.expires_at <= now {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cleanup plan expired; create a fresh preview",
            ));
        }
        Ok(())
    }

    fn preview(&self) -> io::Result<Preview> {
        let root = path_from_hex(&self.root_path_hex)?;
        if !root.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cleanup plan root must be absolute",
            ));
        }
        let relative_item = path_from_hex(&self.relative_item_hex)?;
        let relative_item = validate_relative_item(&relative_item)?;
        let entries = self
            .entries
            .iter()
            .map(StoredEntry::to_identity)
            .collect::<io::Result<Vec<_>>>()?;
        Ok(Preview {
            target: root.join(&relative_item),
            root,
            relative_item,
            root_device: self.root_device,
            root_inode: self.root_inode,
            entries,
            file_count: self.file_count,
            logical_bytes: self.logical_bytes,
            allocated_bytes: self.allocated_bytes,
        })
    }
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
struct StoredEntry {
    relative_path_hex: String,
    device: u64,
    inode: u64,
    mode: u32,
    links: u64,
    size: u64,
    allocated_blocks: u64,
    modified_seconds: i64,
    modified_nanoseconds: i64,
}

impl From<&EntryIdentity> for StoredEntry {
    fn from(entry: &EntryIdentity) -> Self {
        Self {
            relative_path_hex: hex_encode(entry.relative_path.as_os_str().as_bytes()),
            device: entry.device,
            inode: entry.inode,
            mode: entry.mode,
            links: entry.links,
            size: entry.size,
            allocated_blocks: entry.allocated_blocks,
            modified_seconds: entry.modified_seconds,
            modified_nanoseconds: entry.modified_nanoseconds,
        }
    }
}

impl StoredEntry {
    fn to_identity(&self) -> io::Result<EntryIdentity> {
        Ok(EntryIdentity {
            relative_path: path_from_hex(&self.relative_path_hex)?,
            device: self.device,
            inode: self.inode,
            mode: self.mode,
            links: self.links,
            size: self.size,
            allocated_blocks: self.allocated_blocks,
            modified_seconds: self.modified_seconds,
            modified_nanoseconds: self.modified_nanoseconds,
        })
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn path_from_hex(value: &str) -> io::Result<PathBuf> {
    let (pairs, remainder) = value.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "cleanup plan contains malformed path data",
        ));
    }
    let bytes = pairs
        .iter()
        .map(|pair| {
            let high = (pair[0] as char).to_digit(16);
            let low = (pair[1] as char).to_digit(16);
            match (high, low) {
                (Some(high), Some(low)) => Ok(((high << 4) | low) as u8),
                _ => Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "cleanup plan contains malformed path data",
                )),
            }
        })
        .collect::<io::Result<Vec<_>>>()?;
    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

fn validate_relative_item(item: &Path) -> io::Result<PathBuf> {
    if item.as_os_str().is_empty()
        || !item
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cleanup item must be a non-empty root-relative path without '.' or '..'",
        ));
    }
    Ok(item.to_path_buf())
}

fn validate_ancestors(root: &Path, item: &Path, root_device: u64) -> io::Result<()> {
    let components: Vec<_> = item.components().collect();
    let mut current = root.to_path_buf();
    for (index, component) in components.iter().enumerate() {
        current.push(component.as_os_str());
        let metadata = fs::symlink_metadata(&current)
            .map_err(|error| path_error("cannot inspect", &current, error))?;
        if metadata.file_type().is_symlink() {
            return Err(path_error(
                "refusing symlink",
                &current,
                io::Error::new(io::ErrorKind::InvalidInput, "symlinks are not eligible"),
            ));
        }
        if metadata.dev() != root_device {
            return Err(path_error(
                "refusing other volume",
                &current,
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "volume differs from action root",
                ),
            ));
        }
        if index + 1 < components.len() && !metadata.is_dir() {
            return Err(path_error(
                "cannot inspect",
                &current,
                io::Error::new(io::ErrorKind::InvalidInput, "parent is not a directory"),
            ));
        }
    }
    Ok(())
}

fn validate_candidate(root: &Path, target: &Path) -> io::Result<()> {
    let path_advice = cleanup_advice(target);
    let candidate = cleanup_candidate(target).filter(|candidate| {
        candidate.advice.tier == CleanupTier::CleanFirst
            && matches!(candidate.advice.category, "cache" | "dev_artifact")
    });
    if candidate.is_none() || is_protected_category(path_advice.category) {
        return Err(path_error(
            "refusing cleanup",
            target,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "item is not a supported regenerable cleanup candidate",
            ),
        ));
    }

    let mut ancestor = target.parent();
    while let Some(path) = ancestor {
        if path == root {
            break;
        }
        if cleanup_candidate(path).is_some() {
            return Err(path_error(
                "refusing nested candidate",
                target,
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "select the outermost cleanup candidate instead",
                ),
            ));
        }
        ancestor = path.parent();
    }
    Ok(())
}

fn collect_entries(
    root: &Path,
    path: &Path,
    root_device: u64,
    entries: &mut Vec<EntryIdentity>,
    summary: &mut Summary,
) -> io::Result<()> {
    let metadata =
        fs::symlink_metadata(path).map_err(|error| path_error("cannot inspect", path, error))?;
    if metadata.file_type().is_symlink() {
        return Err(path_error(
            "refusing symlink",
            path,
            io::Error::new(io::ErrorKind::InvalidInput, "symlinks are not eligible"),
        ));
    }
    if metadata.dev() != root_device {
        return Err(path_error(
            "refusing other volume",
            path,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "volume differs from action root",
            ),
        ));
    }
    if !metadata.is_file() && !metadata.is_dir() {
        return Err(path_error(
            "refusing special entry",
            path,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "only files and folders are eligible",
            ),
        ));
    }
    if metadata.is_file() && metadata.nlink() != 1 {
        return Err(path_error(
            "refusing hard link",
            path,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "files with multiple links are not eligible",
            ),
        ));
    }
    let advice = cleanup_advice(path);
    if is_protected_category(advice.category) || path.file_name().is_some_and(|name| name == ".git")
    {
        return Err(path_error(
            "refusing protected entry",
            path,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "protected or non-regenerable data is not eligible",
            ),
        ));
    }

    let relative_path = path
        .strip_prefix(root)
        .expect("validated cleanup item is below its root")
        .to_path_buf();
    let identity = EntryIdentity::new(relative_path, &metadata);
    entries.push(identity.clone());
    if metadata.is_file() {
        summary.file_count += 1;
        summary.logical_bytes += u128::from(metadata.len());
        summary.allocated_bytes += u128::from(metadata.blocks()) * 512;
        return Ok(());
    }

    let mut children = fs::read_dir(path)
        .map_err(|error| path_error("cannot list", path, error))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| path_error("cannot list", path, error))?;
    children.sort_unstable();
    for child in children {
        collect_entries(root, &child, root_device, entries, summary)?;
    }

    let after =
        fs::symlink_metadata(path).map_err(|error| path_error("cannot recheck", path, error))?;
    if EntryIdentity::new(
        path.strip_prefix(root)
            .expect("validated cleanup item is below its root")
            .to_path_buf(),
        &after,
    ) != identity
    {
        return Err(path_error(
            "refusing changed item",
            path,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "directory changed while its preview was being collected",
            ),
        ));
    }
    Ok(())
}

fn is_protected_category(category: &str) -> bool {
    matches!(
        category,
        "system_data"
            | "backup"
            | "credentials"
            | "cloud_synced"
            | "container_data"
            | "developer_data"
            | "repository_metadata"
            | "application_data"
    )
}

fn path_error(operation: &str, path: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("{operation} {}: {error}", display_path(path)),
    )
}

fn display_path(path: &Path) -> String {
    if let Some(path) = path.to_str() {
        return scan::escaped(path);
    }
    let bytes = path
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("<non-UTF-8 path bytes: {bytes}>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::hard_link;
    use std::io::Cursor;
    use std::os::unix::fs::symlink;

    #[test]
    fn refuses_user_data_and_parent_traversal() {
        let root = tempfile::tempdir().unwrap();
        let user_data = root.path().join("Documents");
        fs::create_dir(&user_data).unwrap();

        assert!(snapshot(root.path(), Path::new("Documents")).is_err());
        assert!(snapshot(root.path(), Path::new("../outside")).is_err());
        assert!(user_data.is_dir());
    }

    #[test]
    fn refuses_candidates_inside_synced_folders_and_nested_git_data() {
        let root = tempfile::tempdir().unwrap();
        let synced = root
            .path()
            .join("Library/CloudStorage/Dropbox/project/node_modules");
        fs::create_dir_all(&synced).unwrap();
        fs::write(synced.join("package.json"), b"{}").unwrap();
        assert!(
            snapshot(
                root.path(),
                Path::new("Library/CloudStorage/Dropbox/project/node_modules")
            )
            .is_err()
        );

        let cache = root.path().join("Library/Caches/example");
        fs::create_dir_all(cache.join(".git")).unwrap();
        assert!(snapshot(root.path(), Path::new("Library/Caches/example")).is_err());
    }

    #[test]
    fn refuses_symlinks_and_hard_linked_files_in_a_candidate() {
        let root = tempfile::tempdir().unwrap();
        let candidate = root.path().join("Library/Caches/example");
        fs::create_dir_all(&candidate).unwrap();
        let outside = root.path().join("outside");
        fs::write(&outside, b"outside").unwrap();
        symlink(&outside, candidate.join("linked")).unwrap();
        assert!(snapshot(root.path(), Path::new("Library/Caches/example")).is_err());

        fs::remove_file(candidate.join("linked")).unwrap();
        fs::write(candidate.join("shared"), b"shared").unwrap();
        hard_link(candidate.join("shared"), candidate.join("alias")).unwrap();
        assert!(snapshot(root.path(), Path::new("Library/Caches/example")).is_err());
        assert!(outside.exists());
    }

    #[test]
    fn allows_build_output_only_when_its_project_marker_exists() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        let target = project.join("target");
        fs::create_dir_all(target.join("debug")).unwrap();
        fs::write(project.join("Cargo.toml"), "[package]").unwrap();
        fs::write(target.join("debug/app"), b"build output").unwrap();

        assert!(snapshot(root.path(), Path::new("project/target")).is_ok());
        assert!(snapshot(root.path(), Path::new("project/target/debug")).is_err());
    }

    #[test]
    fn declining_to_allow_a_root_does_not_change_policy() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("action-root");
        fs::create_dir(&root).unwrap();
        let store = state::StateStore::at(&parent.path().join("cleanup-state")).unwrap();
        let mut output = Vec::new();

        allow_root_with_store(&root, &mut Cursor::new(b"NO\n"), &mut output, &store).unwrap();

        assert!(store.load_policy().unwrap().allowed_roots.is_empty());
        assert_eq!(store.load_policy().unwrap().revision, 0);
        assert!(
            String::from_utf8(output)
                .unwrap()
                .contains("allowlist was not changed")
        );
    }

    #[test]
    fn changed_contents_invalidate_the_persisted_plan() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("action-root");
        let candidate = root.join("Library/Caches/example");
        fs::create_dir_all(&candidate).unwrap();
        let file = candidate.join("cache.db");
        fs::write(&file, b"cache data").unwrap();
        let store = state::StateStore::at(&parent.path().join("cleanup-state")).unwrap();
        allow_root_with_store(&root, &mut Cursor::new(b"ALLOW\n"), &mut Vec::new(), &store)
            .unwrap();
        let mut plan_output = Vec::new();
        create_plan_with_store(
            &root,
            Path::new("Library/Caches/example"),
            &mut plan_output,
            &store,
        )
        .unwrap();
        let plan_output = String::from_utf8(plan_output).unwrap();
        let id = plan_output
            .lines()
            .next()
            .unwrap()
            .split(": ")
            .nth(1)
            .unwrap();
        let mut input = ChangeOnRead {
            input: Cursor::new(format!("TRASH {id}\n").into_bytes()),
            file,
            changed: false,
        };
        let mut moved = false;
        let error = apply_plan_with_store(
            id,
            &mut input,
            &mut Vec::new(),
            |_| {
                moved = true;
                Ok(())
            },
            &store,
        )
        .unwrap_err();

        assert!(error.to_string().contains("changed after preview"));
        assert!(!moved);
    }

    #[test]
    fn allowlist_plan_and_apply_are_expiring_and_single_use() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("action-root");
        let candidate = root.join("Library/Caches/example");
        fs::create_dir_all(&candidate).unwrap();
        fs::write(candidate.join("cache.db"), b"cache data").unwrap();
        let store = state::StateStore::at(&parent.path().join("cleanup-state")).unwrap();

        assert!(
            create_plan_with_store(
                &root,
                Path::new("Library/Caches/example"),
                &mut Vec::new(),
                &store
            )
            .is_err()
        );

        let mut output = Vec::new();
        allow_root_with_store(&root, &mut Cursor::new(b"ALLOW\n"), &mut output, &store).unwrap();
        assert_eq!(store.load_policy().unwrap().revision, 1);

        output.clear();
        create_plan_with_store(
            &root,
            Path::new("Library/Caches/example"),
            &mut output,
            &store,
        )
        .unwrap();
        let output = String::from_utf8(output).unwrap();
        let id = output
            .lines()
            .next()
            .unwrap()
            .strip_prefix("Cleanup plan created: ")
            .unwrap();
        let bytes = store.read_plan(id).unwrap();
        let plan: StoredPlan = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(plan.expires_at - plan.created_at, PLAN_TTL_SECONDS);
        assert!(plan.validate(id, plan.expires_at).is_err());

        let incorrect_approval = format!("TRASH {id} \n");
        let mut moved = false;
        let mut output = Vec::new();
        apply_plan_with_store(
            id,
            &mut Cursor::new(incorrect_approval.as_bytes()),
            &mut output,
            |_| {
                moved = true;
                Ok(())
            },
            &store,
        )
        .unwrap();
        assert!(!moved);
        assert!(!store.is_plan_used(id).unwrap());
        assert!(
            String::from_utf8(output)
                .unwrap()
                .contains("Nothing was moved")
        );
        let journal_path = parent.path().join("cleanup-state/actions.jsonl");
        let records = fs::read_to_string(journal_path).unwrap();
        let event: serde_json::Value =
            serde_json::from_str(records.lines().next().unwrap()).unwrap();
        assert_eq!(event["event"], "cancelled");

        let approval = format!("TRASH {id}\n");
        let mut moved = None;
        apply_plan_with_store(
            id,
            &mut Cursor::new(approval.as_bytes()),
            &mut Vec::new(),
            |path| {
                moved = Some(path.to_path_buf());
                Ok(())
            },
            &store,
        )
        .unwrap();
        assert_eq!(
            moved.as_deref(),
            Some(candidate.canonicalize().unwrap().as_path())
        );
        assert!(store.is_plan_used(id).unwrap());

        let approval = format!("TRASH {id}\n");
        assert!(
            apply_plan_with_store(
                id,
                &mut Cursor::new(approval.as_bytes()),
                &mut Vec::new(),
                |_| panic!("a used plan must not reach Trash"),
                &store
            )
            .unwrap_err()
            .to_string()
            .contains("already been used")
        );
    }

    #[test]
    fn cleanup_apply_journals_start_before_trash_and_success_afterward() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("action-root");
        let candidate = root.join("Library/Caches/example");
        fs::create_dir_all(&candidate).unwrap();
        fs::write(candidate.join("cache.db"), b"cache data").unwrap();
        let store = state::StateStore::at(&parent.path().join("cleanup-state")).unwrap();
        allow_root_with_store(&root, &mut Cursor::new(b"ALLOW\n"), &mut Vec::new(), &store)
            .unwrap();
        let mut output = Vec::new();
        create_plan_with_store(
            &root,
            Path::new("Library/Caches/example"),
            &mut output,
            &store,
        )
        .unwrap();
        let id = String::from_utf8(output)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .strip_prefix("Cleanup plan created: ")
            .unwrap()
            .to_owned();
        let journal_path = parent.path().join("cleanup-state/actions.jsonl");
        let approval = format!("TRASH {id}\n");

        apply_plan_with_store(
            &id,
            &mut Cursor::new(approval.as_bytes()),
            &mut Vec::new(),
            |_| {
                let first = fs::read_to_string(&journal_path).unwrap();
                let started: serde_json::Value =
                    serde_json::from_str(first.lines().next().unwrap()).unwrap();
                assert_eq!(started["event"], "started");
                assert_eq!(started["plan_id"], id);
                Ok(())
            },
            &store,
        )
        .unwrap();

        let records = fs::read_to_string(journal_path).unwrap();
        let events: Vec<serde_json::Value> = records
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["event"], "started");
        assert_eq!(events[1]["event"], "succeeded");
        assert_eq!(
            events[0]["original_path_hex"],
            events[1]["original_path_hex"]
        );
        assert_eq!(events[0]["target_inode"], events[1]["target_inode"]);
    }

    #[test]
    fn cleanup_apply_journals_trash_failure() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("action-root");
        let candidate = root.join("Library/Caches/example");
        fs::create_dir_all(&candidate).unwrap();
        fs::write(candidate.join("cache.db"), b"cache data").unwrap();
        let store = state::StateStore::at(&parent.path().join("cleanup-state")).unwrap();
        allow_root_with_store(&root, &mut Cursor::new(b"ALLOW\n"), &mut Vec::new(), &store)
            .unwrap();
        let mut output = Vec::new();
        create_plan_with_store(
            &root,
            Path::new("Library/Caches/example"),
            &mut output,
            &store,
        )
        .unwrap();
        let id = String::from_utf8(output)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .strip_prefix("Cleanup plan created: ")
            .unwrap()
            .to_owned();
        let approval = format!("TRASH {id}\n");
        let error = apply_plan_with_store(
            &id,
            &mut Cursor::new(approval.as_bytes()),
            &mut Vec::new(),
            |_| Err(io::Error::other("simulated Trash failure")),
            &store,
        )
        .unwrap_err();

        assert!(error.to_string().contains("Trash failed"));
        let journal_path = parent.path().join("cleanup-state/actions.jsonl");
        let records = fs::read_to_string(journal_path).unwrap();
        let events: Vec<serde_json::Value> = records
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["event"], "started");
        assert_eq!(events[1]["event"], "failed");
        assert!(
            events[1]["error"]
                .as_str()
                .unwrap()
                .contains("simulated Trash failure")
        );
    }

    #[test]
    fn revoking_action_root_invalidates_existing_plans() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("action-root");
        let candidate = root.join("Library/Caches/example");
        fs::create_dir_all(&candidate).unwrap();
        fs::write(candidate.join("cache.db"), b"cache data").unwrap();
        let store = state::StateStore::at(&parent.path().join("cleanup-state")).unwrap();
        allow_root_with_store(&root, &mut Cursor::new(b"ALLOW\n"), &mut Vec::new(), &store)
            .unwrap();
        let mut output = Vec::new();
        create_plan_with_store(
            &root,
            Path::new("Library/Caches/example"),
            &mut output,
            &store,
        )
        .unwrap();
        let output = String::from_utf8(output).unwrap();
        let id = output.lines().next().unwrap().split(": ").nth(1).unwrap();
        revoke_root_with_store(
            &root,
            &mut Cursor::new(b"REVOKE\n"),
            &mut Vec::new(),
            &store,
        )
        .unwrap();

        let approval = format!("TRASH {id}\n");
        let mut moved = false;
        let error = apply_plan_with_store(
            id,
            &mut Cursor::new(approval.as_bytes()),
            &mut Vec::new(),
            |_| {
                moved = true;
                Ok(())
            },
            &store,
        )
        .unwrap_err();
        assert!(error.to_string().contains("policy changed"));
        assert!(!moved);
    }

    #[test]
    fn revokes_an_action_root_after_its_directory_is_removed() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("action-root");
        fs::create_dir(&root).unwrap();
        let store = state::StateStore::at(&parent.path().join("cleanup-state")).unwrap();
        allow_root_with_store(&root, &mut Cursor::new(b"ALLOW\n"), &mut Vec::new(), &store)
            .unwrap();
        fs::remove_dir(&root).unwrap();

        revoke_root_with_store(
            &root,
            &mut Cursor::new(b"REVOKE\n"),
            &mut Vec::new(),
            &store,
        )
        .unwrap();

        let policy = store.load_policy().unwrap();
        assert!(policy.allowed_roots.is_empty());
        assert_eq!(policy.revision, 2);
    }

    #[test]
    fn revokes_an_action_root_replaced_by_a_symlink() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("action-root");
        let target = parent.path().join("replacement");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&target).unwrap();
        let store = state::StateStore::at(&parent.path().join("cleanup-state")).unwrap();
        allow_root_with_store(&root, &mut Cursor::new(b"ALLOW\n"), &mut Vec::new(), &store)
            .unwrap();
        fs::remove_dir(&root).unwrap();
        symlink(&target, &root).unwrap();

        revoke_root_with_store(
            &root,
            &mut Cursor::new(b"REVOKE\n"),
            &mut Vec::new(),
            &store,
        )
        .unwrap();

        assert!(store.load_policy().unwrap().allowed_roots.is_empty());
    }

    struct ChangeOnRead {
        input: Cursor<Vec<u8>>,
        file: PathBuf,
        changed: bool,
    }

    impl io::Read for ChangeOnRead {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.input.read(buffer)
        }
    }

    impl BufRead for ChangeOnRead {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            if !self.changed {
                let mut file = fs::OpenOptions::new().append(true).open(&self.file)?;
                file.write_all(b" changed")?;
                self.changed = true;
            }
            self.input.fill_buf()
        }

        fn consume(&mut self, amount: usize) {
            self.input.consume(amount);
        }
    }
}
