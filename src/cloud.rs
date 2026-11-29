use crate::scan::{ReportPath, ScanIssue, ScanStatus};
use serde::Serialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Serialize)]
pub struct CloudReport {
    schema_version: u32,
    pub home: ReportPath,
    pub scan_status: ScanStatus,
    pub providers: Vec<ProviderRoot>,
    pub skipped_symlinks: usize,
    pub errors: Vec<ScanIssue>,
    pub limitation: &'static str,
}

#[derive(Serialize)]
pub struct ProviderRoot {
    pub provider: &'static str,
    #[serde(flatten)]
    pub root: ReportPath,
    detection: &'static str,
    quota_status: &'static str,
    capacity_bytes: Option<u64>,
    used_bytes: Option<u64>,
    available_bytes: Option<u64>,
    transfer_ready: bool,
}

impl CloudReport {
    fn directory(&mut self, home: &Path, relative: &Path) -> Option<PathBuf> {
        let mut path = home.to_path_buf();
        for part in relative.iter() {
            path.push(part);
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_symlink() => {
                    self.skipped_symlinks += 1;
                    return None;
                }
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => return None,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
                Err(error) => {
                    self.issue(&path, "read discovery metadata", error);
                    return None;
                }
            }
        }
        Some(path)
    }

    fn issue(&mut self, path: &Path, operation: &'static str, error: io::Error) {
        self.errors.push(ScanIssue {
            path: path.into(),
            operation,
            message: error.to_string(),
        });
    }

    fn add(&mut self, provider: &'static str, path: &Path) {
        self.providers.push(ProviderRoot {
            provider,
            root: path.into(),
            detection: "local_directory_hint",
            quota_status: "unknown",
            capacity_bytes: None,
            used_bytes: None,
            available_bytes: None,
            transfer_ready: false,
        });
    }
}

pub fn discover(home: &Path, cancelled: &AtomicBool) -> io::Result<CloudReport> {
    if !fs::symlink_metadata(home)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cloud discovery home must be a directory, not a symlink",
        ));
    }
    let home = home.canonicalize()?;
    let mut report = CloudReport {
        schema_version: 1,
        home: home.as_path().into(),
        scan_status: ScanStatus::Complete,
        providers: Vec::new(),
        skipped_symlinks: 0,
        errors: Vec::new(),
        limitation: "Local directory hints do not prove an active account or sync status. Cloud capacity/used/available bytes are unknown: authenticated quota APIs are not implemented. Local disk free space is not cloud quota. No transfers are performed. Custom sync roots and providers without local folders may not be detected.",
    };
    for (provider, relative) in [
        ("icloud", "Library/Mobile Documents/com~apple~CloudDocs"),
        ("google_drive", "Google Drive"),
        ("dropbox", "Dropbox"),
        ("onedrive", "OneDrive"),
        ("box", "Box"),
        ("pcloud", "pCloud Drive"),
    ] {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        if let Some(path) = report.directory(&home, Path::new(relative)) {
            report.add(provider, &path);
        }
    }
    if !cancelled.load(Ordering::Relaxed)
        && let Some(storage) = report.directory(&home, Path::new("Library/CloudStorage"))
    {
        match fs::read_dir(&storage) {
            Ok(entries) => {
                for entry in entries {
                    if cancelled.load(Ordering::Relaxed) {
                        break;
                    }
                    match entry {
                        Ok(entry) => {
                            let relative =
                                Path::new("Library/CloudStorage").join(entry.file_name());
                            if let Some(path) = report.directory(&home, &relative) {
                                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                                let provider = [
                                    ("googledrive", "google_drive"),
                                    ("onedrive", "onedrive"),
                                    ("dropbox", "dropbox"),
                                    ("box", "box"),
                                    ("pcloud", "pcloud"),
                                    ("icloud", "icloud"),
                                ]
                                .into_iter()
                                .find_map(|(prefix, provider)| {
                                    (name == prefix || name.starts_with(&format!("{prefix}-")))
                                        .then_some(provider)
                                })
                                .unwrap_or("unknown");
                                report.add(provider, &path);
                            }
                        }
                        Err(error) => report.issue(&storage, "list cloud storage entries", error),
                    }
                }
            }
            Err(error) => report.issue(&storage, "open cloud storage directory", error),
        }
    }
    report
        .providers
        .sort_unstable_by(|a, b| (a.provider, &a.root.path).cmp(&(b.provider, &b.root.path)));
    report.scan_status = if cancelled.load(Ordering::Relaxed) {
        ScanStatus::Cancelled
    } else if report.errors.is_empty() {
        ScanStatus::Complete
    } else {
        ScanStatus::Partial
    };
    Ok(report)
}
