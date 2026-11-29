use crate::ranking::{CleanupTier, cleanup_advice, cleanup_candidate};
use crate::scan;
use std::fs::{self, Metadata};
use std::io::{self, BufRead, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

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
    root: &Path,
    relative_item: &Path,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> io::Result<()> {
    execute(root, relative_item, input, output, trash_item)
}

fn execute(
    root: &Path,
    relative_item: &Path,
    input: &mut impl BufRead,
    output: &mut impl Write,
    move_to_trash: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let preview = snapshot(root, relative_item)?;
    writeln!(output, "Cleanup preview (no changes have been made)")?;
    writeln!(output, "Item: {}", display_path(&preview.target))?;
    writeln!(
        output,
        "Contents: {} files; {} logical bytes; {} allocated bytes (estimate)",
        preview.file_count, preview.logical_bytes, preview.allocated_bytes
    )?;
    writeln!(
        output,
        "This moves the exact selected folder to your operating-system Trash. It does not empty Trash or guarantee reclaimed space."
    )?;
    write!(output, "Type TRASH to approve this exact preview: ")?;
    output.flush()?;

    let mut approval = String::new();
    if input.read_line(&mut approval)? == 0 || approval.trim() != "TRASH" {
        writeln!(output, "No approval received. Nothing was moved.")?;
        return Ok(());
    }

    let current = snapshot(root, relative_item)?;
    if current != preview {
        return Err(io::Error::other(
            "the selected item changed after preview; no action was taken",
        ));
    }
    move_to_trash(&preview.target)?;
    writeln!(
        output,
        "Moved to Trash. Space may remain occupied until you empty Trash."
    )?;
    Ok(())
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
    fn preview_requires_the_explicit_trash_token() {
        let root = tempfile::tempdir().unwrap();
        let candidate = root.path().join("Library/Caches/example");
        fs::create_dir_all(&candidate).unwrap();
        fs::write(candidate.join("cache.db"), b"cache data").unwrap();

        let mut output = Vec::new();
        let mut moved = false;
        execute(
            root.path(),
            Path::new("Library/Caches/example"),
            &mut Cursor::new(b"no\n"),
            &mut output,
            |_| {
                moved = true;
                Ok(())
            },
        )
        .unwrap();

        assert!(!moved);
        assert!(candidate.join("cache.db").exists());
        assert!(
            String::from_utf8(output)
                .unwrap()
                .contains("Nothing was moved")
        );
    }

    #[test]
    fn approval_moves_only_the_exact_previewed_candidate() {
        let root = tempfile::tempdir().unwrap();
        let candidate = root.path().join("Library/Caches/example");
        fs::create_dir_all(&candidate).unwrap();
        fs::write(candidate.join("cache.db"), b"cache data").unwrap();

        let mut output = Vec::new();
        let mut moved = None;
        execute(
            root.path(),
            Path::new("Library/Caches/example"),
            &mut Cursor::new(b"TRASH\n"),
            &mut output,
            |path| {
                moved = Some(path.to_path_buf());
                Ok(())
            },
        )
        .unwrap();

        assert_eq!(
            moved.as_deref(),
            Some(candidate.canonicalize().unwrap().as_path())
        );
        assert!(
            String::from_utf8(output)
                .unwrap()
                .contains("Moved to Trash")
        );
    }

    #[test]
    fn changed_contents_invalidate_approval() {
        let root = tempfile::tempdir().unwrap();
        let candidate = root.path().join("Library/Caches/example");
        fs::create_dir_all(&candidate).unwrap();
        let file = candidate.join("cache.db");
        fs::write(&file, b"cache data").unwrap();

        let mut output = Vec::new();
        let mut input = ChangeOnRead {
            input: Cursor::new(b"TRASH\n"),
            file,
            changed: false,
        };
        let mut moved = false;
        let error = execute(
            root.path(),
            Path::new("Library/Caches/example"),
            &mut input,
            &mut output,
            |_| {
                moved = true;
                Ok(())
            },
        )
        .unwrap_err();

        assert!(error.to_string().contains("changed after preview"));
        assert!(!moved);
    }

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

    struct ChangeOnRead {
        input: Cursor<&'static [u8]>,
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
