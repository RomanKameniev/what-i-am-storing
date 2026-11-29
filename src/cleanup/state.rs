use serde::{Deserialize, Serialize};
use std::env;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const POLICY_FILE: &str = "policy.json";
const LOCK_FILE: &str = "policy.lock";
pub(super) const ACTION_JOURNAL_FILE: &str = "actions.jsonl";

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Policy {
    pub schema_version: u32,
    pub revision: u64,
    pub allowed_roots: Vec<AllowedRoot>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct AllowedRoot {
    pub path_hex: String,
    pub device: u64,
    pub inode: u64,
}

pub(super) struct StateStore {
    directory: PathBuf,
    owner: u32,
}

impl StateStore {
    pub fn from_home() -> io::Result<Self> {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("HOME is unavailable"))?
            .canonicalize()?;
        let owner = fs::metadata(&home)?.uid();
        let mut directory = home;
        for component in [
            "Library",
            "Application Support",
            "what-i-am-storing",
            "cleanup",
        ] {
            directory.push(component);
            ensure_directory(
                &directory,
                owner,
                component == "what-i-am-storing" || component == "cleanup",
            )?;
        }
        Ok(Self { directory, owner })
    }

    #[cfg(test)]
    pub fn at(directory: &Path) -> io::Result<Self> {
        let parent = directory
            .parent()
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "state path needs a parent")
            })?
            .canonicalize()?;
        let owner = fs::metadata(&parent)?.uid();
        let directory = parent.join(directory.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "state path needs a name")
        })?);
        ensure_directory(&directory, owner, true)?;
        Ok(Self { directory, owner })
    }

    pub fn lock_policy(&self) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(self.directory.join(LOCK_FILE))?;
        self.check_private_file(&file)?;
        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if result == -1 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::WouldBlock {
                return Err(io::Error::other(
                    "another cleanup command is updating policy; retry shortly",
                ));
            }
            return Err(error);
        }
        Ok(file)
    }

    pub fn load_policy(&self) -> io::Result<Policy> {
        let path = self.directory.join(POLICY_FILE);
        let mut file = match self.open_private_file(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Policy {
                    schema_version: 1,
                    ..Policy::default()
                });
            }
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let policy: Policy = serde_json::from_slice(&bytes)?;
        if policy.schema_version != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported cleanup policy schema version",
            ));
        }
        Ok(policy)
    }

    pub fn save_policy(&self, policy: &Policy) -> io::Result<()> {
        let mut bytes = serde_json::to_vec_pretty(policy)?;
        bytes.push(b'\n');
        let temporary = self.directory.join(format!("policy-{}.tmp", random_id()?));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&temporary)?;
        if let Err(error) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
            return Err(remove_after_failure(&temporary, error));
        }
        if let Err(error) = fs::rename(&temporary, self.directory.join(POLICY_FILE)) {
            return Err(remove_after_failure(&temporary, error));
        }
        File::open(&self.directory)?.sync_all()
    }

    pub fn plan_ids(&self) -> io::Result<Vec<String>> {
        let mut ids = Vec::new();
        for entry in fs::read_dir(&self.directory)? {
            let name = entry?.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(id) = name
                .strip_prefix("plan-")
                .and_then(|name| name.strip_suffix(".json"))
            else {
                continue;
            };
            if valid_id(id) {
                ids.push(id.to_owned());
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    pub fn read_plan(&self, id: &str) -> io::Result<Vec<u8>> {
        validate_id(id)?;
        let mut file = self.open_private_file(&self.directory.join(plan_file(id)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    pub fn create_plan(&self, id: &str, bytes: &[u8]) -> io::Result<()> {
        validate_id(id)?;
        let path = self.directory.join(plan_file(id));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&path)?;
        let result = file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .and_then(|()| file.set_permissions(fs::Permissions::from_mode(0o400)));
        match result {
            Ok(()) => Ok(()),
            Err(error) => Err(remove_after_failure(&path, error)),
        }
    }

    pub fn claim_plan(&self, id: &str) -> io::Result<()> {
        validate_id(id)?;
        let path = self.directory.join(format!("used-{id}"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)
            .map_err(|error| {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    io::Error::other("this cleanup plan has already been used")
                } else {
                    error
                }
            })?;
        writeln!(file, "plan={id}")?;
        file.sync_all()
    }

    pub fn is_plan_used(&self, id: &str) -> io::Result<bool> {
        validate_id(id)?;
        match self.open_private_file(&self.directory.join(format!("used-{id}"))) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub fn append_action_journal(&self, record: &[u8]) -> io::Result<()> {
        if record.contains(&b'\n') || record.contains(&b'\r') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cleanup journal records must occupy one line",
            ));
        }
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(self.directory.join(ACTION_JOURNAL_FILE))?;
        self.check_private_file(&file)?;
        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if result == -1 {
            return Err(io::Error::last_os_error());
        }
        let length = file.metadata()?.len();
        if length > 0 {
            file.seek(SeekFrom::End(-1))?;
            let mut last_byte = [0];
            file.read_exact(&mut last_byte)?;
            if last_byte[0] != b'\n' {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "cleanup action journal has an incomplete final record",
                ));
            }
        }
        file.seek(SeekFrom::End(0))?;
        file.write_all(record)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        File::open(&self.directory)?.sync_all()
    }

    pub fn remove_plan(&self, id: &str) -> io::Result<()> {
        validate_id(id)?;
        remove_if_exists(&self.directory.join(plan_file(id)))?;
        remove_if_exists(&self.directory.join(format!("used-{id}")))
    }

    fn open_private_file(&self, path: &Path) -> io::Result<File> {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cleanup state entry must be a regular, non-symlink file",
            ));
        }
        if metadata.uid() != self.owner || metadata.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "cleanup state file must be owned by this user and private",
            ));
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)?;
        self.check_private_file(&file)?;
        Ok(file)
    }

    fn check_private_file(&self, file: &File) -> io::Result<()> {
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.uid() != self.owner || metadata.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "cleanup state file must be owned by this user and private",
            ));
        }
        Ok(())
    }
}

pub fn random_id() -> io::Result<String> {
    let mut bytes = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn validate_id(id: &str) -> io::Result<()> {
    if valid_id(id) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "cleanup plan ID must be 32 lowercase hexadecimal characters",
    ))
}

fn plan_file(id: &str) -> String {
    format!("plan-{id}.json")
}

fn ensure_directory(path: &Path, owner: u32, private: bool) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "cleanup state path {} is not a real directory",
                        path.display()
                    ),
                ));
            }
            if metadata.uid() != owner || private && metadata.mode() & 0o077 != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "cleanup state directory must be owned by this user and private",
                ));
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            DirBuilder::new().mode(0o700).create(path)?;
            ensure_directory(path, owner, private)
        }
        Err(error) => Err(error),
    }
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn remove_after_failure(path: &Path, error: io::Error) -> io::Error {
    match fs::remove_file(path) {
        Ok(()) => error,
        Err(cleanup_error) if cleanup_error.kind() == io::ErrorKind::NotFound => error,
        Err(cleanup_error) => io::Error::other(format!(
            "{error}; additionally failed to remove incomplete state file {}: {cleanup_error}",
            path.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn creates_private_state_directory_and_immutable_plan_files() {
        let parent = tempfile::tempdir().unwrap();
        let state = StateStore::at(&parent.path().join("cleanup")).unwrap();
        let directory_mode = fs::metadata(&state.directory).unwrap().permissions().mode() & 0o777;
        assert_eq!(directory_mode, 0o700);

        let id = random_id().unwrap();
        state.create_plan(&id, b"immutable").unwrap();
        let plan_mode = fs::metadata(state.directory.join(plan_file(&id)))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(plan_mode, 0o400);
        assert_eq!(state.read_plan(&id).unwrap(), b"immutable");
        assert!(state.create_plan(&id, b"replace").is_err());
    }

    #[test]
    fn policy_updates_are_serialized_and_consumption_is_single_use() {
        let parent = tempfile::tempdir().unwrap();
        let state = StateStore::at(&parent.path().join("cleanup")).unwrap();
        let _lock = state.lock_policy().unwrap();

        let policy = Policy {
            schema_version: 1,
            revision: 1,
            allowed_roots: Vec::new(),
        };
        state.save_policy(&policy).unwrap();
        assert_eq!(state.load_policy().unwrap(), policy);

        let id = random_id().unwrap();
        assert!(!state.is_plan_used(&id).unwrap());
        state.claim_plan(&id).unwrap();
        assert!(state.is_plan_used(&id).unwrap());
        assert!(state.claim_plan(&id).is_err());
    }

    #[test]
    fn rejects_symlink_state_directories() {
        let parent = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let state = parent.path().join("cleanup");
        std::os::unix::fs::symlink(target.path(), &state).unwrap();
        assert!(StateStore::at(&state).is_err());
    }

    #[test]
    fn action_journal_is_private_and_refuses_incomplete_lines() {
        let parent = tempfile::tempdir().unwrap();
        let state = StateStore::at(&parent.path().join("cleanup")).unwrap();
        state
            .append_action_journal(br#"{"event":"started"}"#)
            .unwrap();

        let path = state.directory.join(ACTION_JOURNAL_FILE);
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(fs::read(&path).unwrap(), b"{\"event\":\"started\"}\n");

        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"{")
            .unwrap();
        assert_eq!(
            state
                .append_action_journal(br#"{"event":"succeeded"}"#)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }
}
