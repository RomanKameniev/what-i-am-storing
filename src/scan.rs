use crate::ranking::{
    CleanupAdvice, CleanupTier, SCORE_EXPLANATION, cleanup_advice, cleanup_candidate,
    priority_score,
};
use clap::{Args, ValueEnum};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_MIN_BYTES: u64 = 1;
const DEFAULT_STALE_DAYS: u64 = 90;
pub const DEFAULT_LIMIT: usize = 20;

#[derive(Args, Clone)]
pub struct ScanOptions {
    /// Skip a literal path relative to the scan root. Repeatable.
    #[arg(long, value_name = "RELATIVE_PATH")]
    exclude: Vec<PathBuf>,
    /// Only list files with at least this many allocated bytes.
    #[arg(long, default_value_t = DEFAULT_MIN_BYTES)]
    min_bytes: u64,
    /// Only list files with at least this many known activity-age days.
    #[arg(long)]
    min_age_days: Option<u64>,
    /// Files at or above this activity age are potentially stale.
    #[arg(long, default_value_t = DEFAULT_STALE_DAYS)]
    stale_days: u64,
    /// File order; folders follow priority order or allocated size.
    #[arg(long, value_enum, default_value_t = Sort::Priority)]
    sort: Sort,
    /// Only display folders up to this depth relative to the root (1 = direct children).
    #[arg(long)]
    folder_depth: Option<usize>,
    /// Maximum number of rows in each file and folder list.
    #[arg(long, default_value_t = DEFAULT_LIMIT)]
    limit: usize,
    /// Keeps every cleanup candidate regardless of `limit` (used by the dashboard).
    #[arg(skip)]
    all_candidates: bool,
}

impl ScanOptions {
    pub fn with_all_candidates(mut self) -> Self {
        self.all_candidates = true;
        self
    }

    pub fn with_limit(limit: usize) -> Self {
        Self {
            exclude: Vec::new(),
            min_bytes: DEFAULT_MIN_BYTES,
            min_age_days: None,
            stale_days: DEFAULT_STALE_DAYS,
            sort: Sort::Priority,
            folder_depth: None,
            limit,
            all_candidates: false,
        }
    }
}

#[derive(Clone, Copy, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    Priority,
    Size,
    Age,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanStatus {
    Complete,
    Partial,
    Cancelled,
}

impl ScanStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Complete => "Complete",
            Self::Partial => "Partial",
            Self::Cancelled => "Cancelled",
        }
    }
}

#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    pub root: ReportPath,
    #[serde(skip)]
    pub scope_exclusions: Vec<ReportPath>,
    pub scan_status: ScanStatus,
    pub file_sort: Sort,
    pub stale_days: u64,
    pub totals: Totals,
    pub scanned_folders: usize,
    pub matching_folders: usize,
    pub matching_files: usize,
    pub score_explanation: &'static str,
    pub cleanup_candidate_bytes: u128,
    pub cleanup_candidate_files: usize,
    pub matching_candidates: usize,
    pub cleanup_groups: Vec<CandidateGroup>,
    pub cleanup_candidates: Vec<CandidateRow>,
    pub files: Vec<FileRow>,
    pub folders: Vec<FolderRow>,
    pub skipped: Skipped,
    pub errors: Vec<ScanIssue>,
    pub estimate_caveat: &'static str,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReportPath {
    pub path: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_bytes_hex: Option<String>,
}

impl From<&Path> for ReportPath {
    fn from(path: &Path) -> Self {
        Self {
            path: path.to_string_lossy().into_owned(),
            name: path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            path_bytes_hex: path.to_str().is_none().then(|| {
                path.as_os_str()
                    .as_encoded_bytes()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect()
            }),
        }
    }
}

pub fn escaped(value: &str) -> String {
    value.escape_debug().to_string()
}

#[derive(Clone, Copy, Default, Serialize)]
pub struct Totals {
    pub allocated_bytes: u128,
    pub logical_bytes: u128,
    pub distinct_files: usize,
    pub descendant_folders: usize,
    pub stale_files: usize,
    pub stale_allocated_bytes: u128,
    pub unknown_activity_files: usize,
    pub newest_activity_age_days: Option<u64>,
    pub priority_score: u128,
    pub has_unscanned_descendants: bool,
}

impl Totals {
    fn add(&mut self, other: Self) {
        self.allocated_bytes += other.allocated_bytes;
        self.logical_bytes += other.logical_bytes;
        self.distinct_files += other.distinct_files;
        self.descendant_folders += other.descendant_folders;
        self.stale_files += other.stale_files;
        self.stale_allocated_bytes += other.stale_allocated_bytes;
        self.unknown_activity_files += other.unknown_activity_files;
        self.newest_activity_age_days = match (
            self.newest_activity_age_days,
            other.newest_activity_age_days,
        ) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.priority_score += other.priority_score;
        self.has_unscanned_descendants |= other.has_unscanned_descendants;
    }
}

#[derive(Default, Serialize)]
pub struct Skipped {
    pub excluded: usize,
    pub symlinks: usize,
    pub other_volumes: usize,
    pub special_entries: usize,
    pub hard_link_aliases: usize,
}

#[derive(Serialize)]
pub struct ScanIssue {
    #[serde(flatten)]
    pub path: ReportPath,
    pub operation: &'static str,
    pub message: String,
}

#[derive(Clone, Copy, Ord, PartialOrd, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum PriorityGroup {
    PotentiallyStale,
    RecentActivity,
    UnknownActivity,
}

impl PriorityGroup {
    fn reason(self) -> &'static str {
        match self {
            Self::PotentiallyStale => "both access and modification are old",
            Self::RecentActivity => "recent access or modification",
            Self::UnknownActivity => "no reliable pair of access and modification timestamps",
        }
    }
}

#[derive(Serialize)]
pub struct FileRow {
    #[serde(flatten)]
    pub path: ReportPath,
    pub allocated_bytes: u64,
    logical_bytes: u64,
    accessed_at_unix_seconds: Option<u64>,
    modified_at_unix_seconds: Option<u64>,
    pub activity_age_days: Option<u64>,
    priority_group: PriorityGroup,
    pub reason: &'static str,
    pub link_count: u64,
    estimated_reclaimable_bytes: Option<u64>,
    pub priority_score: u128,
    pub cleanup: CleanupAdvice,
}

#[derive(Serialize)]
pub struct FolderRow {
    #[serde(flatten)]
    pub path: ReportPath,
    #[serde(flatten)]
    pub totals: Totals,
    pub cleanup: CleanupAdvice,
}

/// An outermost regenerable or tool-managed folder; candidate rows never overlap.
#[derive(Serialize)]
pub struct CandidateRow {
    #[serde(flatten)]
    pub path: ReportPath,
    pub kind: &'static str,
    #[serde(flatten)]
    pub totals: Totals,
    pub cleanup: CleanupAdvice,
}

#[derive(Serialize)]
pub struct CandidateGroup {
    pub kind: &'static str,
    pub tier: CleanupTier,
    pub locations: usize,
    pub allocated_bytes: u128,
    pub distinct_files: usize,
    pub stale_allocated_bytes: u128,
    pub newest_activity_age_days: Option<u64>,
    pub guidance: &'static str,
}

struct Folder {
    path: PathBuf,
    parent: Option<usize>,
    totals: Totals,
    /// Advice inherited from the outermost enclosing cleanup candidate, if any.
    candidate: Option<CleanupAdvice>,
}

struct Inventory {
    files: Vec<(PathBuf, usize, FileRow)>,
    folders: Vec<Folder>,
    seen_links: HashSet<(u64, u64)>,
    skipped: Skipped,
    errors: Vec<ScanIssue>,
}

pub fn resolve_root(root: &Path) -> io::Result<(PathBuf, Metadata)> {
    let supplied: PathBuf = root.components().collect();
    let root_error = |error| path_error("cannot scan", root, error);
    let metadata = fs::symlink_metadata(&supplied).map_err(root_error)?;
    if !metadata.is_dir() {
        return Err(root_error(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a directory (symlink roots are not followed)",
        )));
    }
    Ok((supplied.canonicalize().map_err(root_error)?, metadata))
}

/// Live scan progress. Top-level entries are walked in order, so entries before
/// `top_level_done` are complete and later ones have not started.
#[derive(Clone, Default)]
pub struct Progress {
    pub examined: usize,
    pub files: usize,
    pub allocated_bytes: u64,
    pub top_level_total: usize,
    pub top_level_done: usize,
    pub current_top_level: Option<usize>,
    pub found: Vec<TopLevelProgress>,
    pub finished: bool,
}

#[derive(Clone)]
pub struct TopLevelProgress {
    pub path: PathBuf,
    pub files: usize,
    pub allocated_bytes: u64,
}

pub fn scan(
    root: &Path,
    options: &ScanOptions,
    cancelled: impl Fn() -> bool,
    mut report_progress: impl FnMut(&Progress),
) -> io::Result<Report> {
    let (root, root_metadata) = resolve_root(root)?;
    let root_device = root_metadata.dev();
    let exclusions = options
        .exclude
        .iter()
        .map(|path| validate_exclusion(path).map(|p| root.join(p)))
        .collect::<io::Result<HashSet<_>>>()?;
    let now = SystemTime::now();
    let mut inventory = Inventory {
        files: Vec::new(),
        folders: Vec::new(),
        seen_links: HashSet::new(),
        skipped: Skipped::default(),
        errors: Vec::new(),
    };
    let mut pending = vec![(root.clone(), None, None)];
    let mut progress = Progress::default();

    while let Some((path, parent, top)) = pending.pop() {
        if cancelled() {
            break;
        }
        progress.examined += 1;
        if let Some(top) = top {
            progress.top_level_done = top;
            progress.current_top_level = Some(top);
        }
        report_progress(&progress);
        if exclusions.contains(&path) {
            inventory.skipped.excluded += 1;
            inventory.mark_unscanned(parent);
            continue;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => {
                inventory.issue(&path, "read metadata", error);
                inventory.mark_unscanned(parent);
                continue;
            }
        };
        if parent.is_none()
            && (!metadata.is_dir()
                || metadata.dev() != root_device
                || metadata.ino() != root_metadata.ino())
        {
            return Err(path_error(
                "cannot scan",
                &path,
                io::Error::other("scan root changed"),
            ));
        }
        if metadata.is_symlink() {
            inventory.skipped.symlinks += 1;
            inventory.mark_unscanned(parent);
        } else if metadata.dev() != root_device {
            inventory.skipped.other_volumes += 1;
            inventory.mark_unscanned(parent);
        } else if metadata.is_dir() {
            let folder = inventory.folders.len();
            inventory.folders.push(Folder {
                path: path.clone(),
                parent,
                totals: Totals::default(),
                candidate: None,
            });
            let children = inventory.children(&path, &cancelled, folder);
            if parent.is_none() {
                progress.top_level_total = children.len();
                progress.found = children
                    .iter()
                    .map(|child| TopLevelProgress {
                        path: child.clone(),
                        files: 0,
                        allocated_bytes: 0,
                    })
                    .collect();
            }
            pending.extend(
                children
                    .into_iter()
                    .enumerate()
                    .rev()
                    .map(|(index, child)| (child, Some(folder), top.or(Some(index)))),
            );
        } else if let Some(parent) = parent.filter(|_| metadata.is_file()) {
            if let Some(bytes) = inventory.file(path, parent, &metadata, now, options) {
                progress.files += 1;
                progress.allocated_bytes += bytes;
                if let Some(item) = top.and_then(|top| progress.found.get_mut(top)) {
                    item.files += 1;
                    item.allocated_bytes += bytes;
                }
            }
        } else {
            inventory.skipped.special_entries += 1;
            inventory.mark_unscanned(parent);
        }
    }

    if !cancelled() {
        progress.finished = true;
        progress.top_level_done = progress.top_level_total;
        progress.current_top_level = None;
    }
    report_progress(&progress);
    let mut exclusions: Vec<_> = exclusions.into_iter().collect();
    exclusions.sort_unstable();
    Ok(inventory.report(&root, options, &exclusions, cancelled))
}

fn validate_exclusion(path: &Path) -> io::Result<PathBuf> {
    let components = path
        .components()
        .filter(|component| *component != Component::CurDir);
    let mut remaining = components.clone();
    if matches!(remaining.next(), Some(Component::Normal(_)))
        && remaining.all(|component| matches!(component, Component::Normal(_)))
    {
        return Ok(components.collect());
    }
    Err(path_error(
        "invalid exclusion",
        path,
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a root-relative path without '..'",
        ),
    ))
}

fn path_error(operation: &str, path: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("{operation} {}: {error}", escaped(&path.to_string_lossy())),
    )
}

fn timestamp(time: io::Result<SystemTime>) -> Option<u64> {
    time.ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|since_epoch| since_epoch.as_secs())
}

fn activity_age(now: SystemTime, accessed: Option<u64>, modified: Option<u64>) -> Option<u64> {
    let (accessed, modified) = (accessed?, modified?);
    if accessed == 0 || modified == 0 {
        return None;
    }
    timestamp(Ok(now))?
        .checked_sub(accessed.max(modified))
        .map(|seconds| seconds / 86_400)
}

impl Inventory {
    fn mark_unscanned(&mut self, parent: Option<usize>) {
        if let Some(parent) = parent {
            self.folders[parent].totals.has_unscanned_descendants = true;
        }
    }

    fn children(
        &mut self,
        path: &Path,
        cancelled: impl Fn() -> bool,
        folder: usize,
    ) -> Vec<PathBuf> {
        let mut children = Vec::new();
        match fs::read_dir(path) {
            Ok(entries) => {
                for entry in entries {
                    if cancelled() {
                        self.mark_unscanned(Some(folder));
                        break;
                    }
                    match entry {
                        Ok(entry) => children.push(entry.path()),
                        Err(error) => {
                            self.issue(path, "list directory entries", error);
                            self.mark_unscanned(Some(folder));
                        }
                    }
                }
            }
            Err(error) => {
                self.issue(path, "open directory", error);
                self.mark_unscanned(Some(folder));
            }
        }
        children.sort_unstable();
        children
    }

    fn issue(&mut self, path: &Path, operation: &'static str, error: io::Error) {
        self.errors.push(ScanIssue {
            path: path.into(),
            operation,
            message: error.to_string(),
        });
    }

    fn file(
        &mut self,
        path: PathBuf,
        parent: usize,
        metadata: &Metadata,
        now: SystemTime,
        options: &ScanOptions,
    ) -> Option<u64> {
        let link_count = metadata.nlink();
        if link_count > 1 && !self.seen_links.insert((metadata.dev(), metadata.ino())) {
            self.skipped.hard_link_aliases += 1;
            return None;
        }
        // POSIX stat reports allocation in 512-byte blocks, regardless of filesystem block size.
        let allocated_bytes = metadata.blocks() * 512;
        let logical_bytes = metadata.len();
        let accessed_at_unix_seconds = timestamp(metadata.accessed());
        let modified_at_unix_seconds = timestamp(metadata.modified());
        let activity_age_days =
            activity_age(now, accessed_at_unix_seconds, modified_at_unix_seconds);
        let priority_score = priority_score(allocated_bytes, activity_age_days);
        let stale = activity_age_days.is_some_and(|days| days >= options.stale_days);
        self.folders[parent].totals.add(Totals {
            allocated_bytes: allocated_bytes.into(),
            logical_bytes: logical_bytes.into(),
            distinct_files: 1,
            stale_files: usize::from(stale),
            stale_allocated_bytes: if stale { allocated_bytes.into() } else { 0 },
            unknown_activity_files: usize::from(activity_age_days.is_none()),
            newest_activity_age_days: activity_age_days,
            priority_score,
            ..Totals::default()
        });
        if allocated_bytes < options.min_bytes {
            return Some(allocated_bytes);
        }
        if let Some(min_age) = options.min_age_days
            && activity_age_days.is_none_or(|days| days < min_age)
        {
            return Some(allocated_bytes);
        }
        let priority_group = match activity_age_days {
            Some(days) if days >= options.stale_days => PriorityGroup::PotentiallyStale,
            Some(_) => PriorityGroup::RecentActivity,
            None => PriorityGroup::UnknownActivity,
        };
        let row = FileRow {
            path: path.as_path().into(),
            allocated_bytes,
            logical_bytes,
            accessed_at_unix_seconds,
            modified_at_unix_seconds,
            activity_age_days,
            priority_group,
            reason: priority_group.reason(),
            link_count,
            estimated_reclaimable_bytes: (link_count == 1).then_some(allocated_bytes),
            priority_score,
            cleanup: cleanup_advice(&path),
        };
        self.files.push((path, parent, row));
        Some(allocated_bytes)
    }

    fn report(
        mut self,
        root: &Path,
        options: &ScanOptions,
        exclusions: &[PathBuf],
        cancelled: impl Fn() -> bool,
    ) -> Report {
        if cancelled() {
            for folder in &mut self.folders {
                folder.totals.has_unscanned_descendants = true;
            }
        }
        for index in (1..self.folders.len()).rev() {
            let Folder { parent, totals, .. } = self.folders[index];
            if let Some(parent) = parent {
                self.folders[parent].totals.add(totals);
                self.folders[parent].totals.descendant_folders += 1;
            }
        }
        let mut candidates = Vec::new();
        for index in 1..self.folders.len() {
            let inherited = self.folders[index]
                .parent
                .and_then(|parent| self.folders[parent].candidate);
            if inherited.is_some() {
                self.folders[index].candidate = inherited;
                continue;
            }
            let folder = &mut self.folders[index];
            if let Some(found) = cleanup_candidate(&folder.path) {
                folder.candidate = Some(found.advice);
                if folder.totals.allocated_bytes == 0 {
                    continue;
                }
                candidates.push(CandidateRow {
                    path: folder.path.as_path().into(),
                    kind: found.kind,
                    totals: folder.totals,
                    cleanup: found.advice,
                });
            }
        }
        for (_, parent, row) in &mut self.files {
            if let Some(advice) = self.folders[*parent].candidate {
                row.cleanup = advice;
            }
        }
        let mut groups = BTreeMap::new();
        for candidate in &candidates {
            let group = groups
                .entry(candidate.kind)
                .or_insert_with(|| CandidateGroup {
                    kind: candidate.kind,
                    tier: candidate.cleanup.tier,
                    locations: 0,
                    allocated_bytes: 0,
                    distinct_files: 0,
                    stale_allocated_bytes: 0,
                    newest_activity_age_days: None,
                    guidance: candidate.cleanup.guidance,
                });
            let mut merged = Totals {
                newest_activity_age_days: group.newest_activity_age_days,
                ..Totals::default()
            };
            merged.add(candidate.totals);
            group.locations += 1;
            group.allocated_bytes += candidate.totals.allocated_bytes;
            group.distinct_files += candidate.totals.distinct_files;
            group.stale_allocated_bytes += candidate.totals.stale_allocated_bytes;
            group.newest_activity_age_days = merged.newest_activity_age_days;
        }
        let mut cleanup_groups: Vec<_> = groups.into_values().collect();
        cleanup_groups.sort_by_key(|group| (group.tier, Reverse(group.allocated_bytes)));
        candidates.sort_unstable_by(|a, b| {
            (
                a.cleanup.tier,
                Reverse(a.totals.allocated_bytes),
                Reverse(a.totals.priority_score),
                &a.path.path,
            )
                .cmp(&(
                    b.cleanup.tier,
                    Reverse(b.totals.allocated_bytes),
                    Reverse(b.totals.priority_score),
                    &b.path.path,
                ))
        });
        let clean_first = candidates
            .iter()
            .filter(|candidate| candidate.cleanup.tier == CleanupTier::CleanFirst);
        let cleanup_candidate_bytes = clean_first.clone().map(|c| c.totals.allocated_bytes).sum();
        let cleanup_candidate_files = clean_first.map(|c| c.totals.distinct_files).sum();
        let scanned_folders = self.folders.len();
        let totals = self
            .folders
            .first()
            .map_or_else(Totals::default, |folder| folder.totals);
        let tier = |folder: &Folder| {
            folder
                .candidate
                .unwrap_or_else(|| cleanup_advice(&folder.path))
                .tier
        };
        if !self.folders.is_empty() {
            let mut keyed: Vec<_> = self
                .folders
                .split_off(1)
                .into_iter()
                .map(|folder| (tier(&folder), folder))
                .collect();
            keyed.sort_unstable_by(|(a_tier, a), (b_tier, b)| {
                let priority = if matches!(options.sort, Sort::Priority) {
                    a_tier
                        .cmp(b_tier)
                        .then_with(|| b.totals.priority_score.cmp(&a.totals.priority_score))
                } else {
                    std::cmp::Ordering::Equal
                };
                priority.then_with(|| {
                    (Reverse(a.totals.allocated_bytes), &a.path)
                        .cmp(&(Reverse(b.totals.allocated_bytes), &b.path))
                })
            });
            self.folders
                .extend(keyed.into_iter().map(|(_, folder)| folder));
        }
        self.files
            .sort_unstable_by(|(a_path, _, a), (b_path, _, b)| {
                let size = || b.allocated_bytes.cmp(&a.allocated_bytes);
                let age = || b.activity_age_days.cmp(&a.activity_age_days);
                match options.sort {
                    Sort::Priority => a
                        .cleanup
                        .tier
                        .cmp(&b.cleanup.tier)
                        .then_with(|| b.priority_score.cmp(&a.priority_score))
                        .then_with(size)
                        .then_with(age),
                    Sort::Size => size().then_with(age),
                    Sort::Age => age().then_with(size),
                }
                .then_with(|| a_path.cmp(b_path))
            });

        let displayed_folders = self
            .folders
            .into_iter()
            .skip(1)
            .filter(|folder| {
                options.folder_depth.is_none_or(|depth| {
                    folder
                        .path
                        .strip_prefix(root)
                        .expect("scanned folder is below root")
                        .components()
                        .count()
                        <= depth
                })
            })
            .collect::<Vec<_>>();
        Report {
            schema_version: 3,
            root: root.into(),
            scope_exclusions: exclusions
                .iter()
                .map(|path| path.as_path().into())
                .collect(),
            scan_status: if cancelled() {
                ScanStatus::Cancelled
            } else if self.errors.is_empty() {
                ScanStatus::Complete
            } else {
                ScanStatus::Partial
            },
            file_sort: options.sort,
            stale_days: options.stale_days,
            totals,
            scanned_folders,
            matching_files: self.files.len(),
            matching_folders: displayed_folders.len(),
            score_explanation: SCORE_EXPLANATION,
            cleanup_candidate_bytes,
            cleanup_candidate_files,
            matching_candidates: candidates.len(),
            cleanup_groups,
            cleanup_candidates: candidates
                .into_iter()
                .take(if options.all_candidates {
                    usize::MAX
                } else {
                    options.limit
                })
                .collect(),
            files: self
                .files
                .into_iter()
                .take(options.limit)
                .map(|(_, _, row)| row)
                .collect(),
            folders: displayed_folders
                .into_iter()
                .take(options.limit)
                .map(|folder| FolderRow {
                    path: folder.path.as_path().into(),
                    totals: folder.totals,
                    cleanup: folder
                        .candidate
                        .unwrap_or_else(|| cleanup_advice(&folder.path)),
                })
                .collect(),
            skipped: self.skipped,
            errors: self.errors,
            estimate_caveat: "Activity timestamps are hints, not proof of disuse. Allocated bytes are an unverified estimate, not guaranteed savings (APFS clones, snapshots, and cloud-managed files may retain storage).",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn retains_raw_path_bytes_when_display_path_is_lossy() {
        let path = Path::new(OsStr::from_bytes(b"/example/\xff"));
        let report_path = serde_json::to_value(ReportPath::from(path)).unwrap();
        assert_eq!(report_path["path_bytes_hex"], "2f6578616d706c652fff");
    }

    #[test]
    fn progress_lists_top_level_items_as_they_are_found_and_finished() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path();
        fs::create_dir_all(root.join("a/nested")).unwrap();
        fs::create_dir(root.join("b")).unwrap();
        fs::write(root.join("a/nested/one.bin"), vec![1; 8192]).unwrap();
        fs::write(root.join("a/two.bin"), vec![1; 4096]).unwrap();
        fs::write(root.join("b/three.bin"), vec![1; 4096]).unwrap();
        fs::write(root.join("top.txt"), b"x").unwrap();
        let mut snapshots = Vec::new();
        scan(
            root,
            &ScanOptions::with_limit(5),
            || false,
            |progress| {
                snapshots.push(progress.clone());
            },
        )
        .unwrap();

        let first_b = snapshots
            .iter()
            .find(|progress| progress.current_top_level == Some(1))
            .unwrap();
        assert_eq!(first_b.top_level_total, 3);
        assert_eq!(first_b.top_level_done, 1);
        assert_eq!(first_b.found[0].files, 2);
        assert!(first_b.found[0].allocated_bytes >= 12_288);
        assert_eq!(first_b.found[1].files, 0);

        let last = snapshots.last().unwrap();
        assert!(last.finished);
        assert_eq!(last.top_level_done, 3);
        assert_eq!(last.files, 4);
        let names: Vec<_> = last
            .found
            .iter()
            .map(|item| item.path.file_name().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["a", "b", "top.txt"]);
        assert_eq!(last.found[1].files, 1);
        assert_eq!(
            last.allocated_bytes,
            last.found
                .iter()
                .map(|item| item.allocated_bytes)
                .sum::<u64>()
        );
    }
}
