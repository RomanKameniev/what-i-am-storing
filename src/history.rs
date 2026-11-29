use crate::ranking::CleanupTier;
use crate::scan::{Report, ReportPath};
use serde::{Deserialize, Serialize};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LOG_FILE: &str = "history.jsonl";
pub const INDEX_FILE: &str = "index.html";
const TOP_LOCATIONS: usize = 10;

#[derive(Serialize, Deserialize)]
pub struct Entry {
    pub schema_version: u32,
    pub recorded_at_unix_seconds: u64,
    pub recorded_at: String,
    pub root: String,
    pub scan_status: String,
    pub report_file: String,
    pub allocated_bytes: u128,
    pub distinct_files: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope_exclusions: Option<Vec<ReportPath>>,
    pub stale_allocated_bytes: u128,
    pub clean_first_bytes: u128,
    pub clean_first_files: usize,
    pub groups: Vec<GroupSize>,
    pub top_locations: Vec<Location>,
}

#[derive(Serialize, Deserialize)]
pub struct GroupSize {
    pub kind: String,
    pub tier: u8,
    pub locations: usize,
    pub allocated_bytes: u128,
}

#[derive(Serialize, Deserialize)]
pub struct Location {
    pub path: String,
    pub kind: String,
    pub allocated_bytes: u128,
}

#[derive(Serialize)]
pub struct History {
    pub entries: Vec<Entry>,
    /// 1-based line numbers that could not be parsed; valid runs are still returned.
    pub unreadable_lines: Vec<usize>,
}

impl History {
    /// The most recent earlier entry for the same scan root.
    pub fn previous(&self, index: usize) -> Option<&Entry> {
        latest_for(&self.entries[..index], &self.entries[index].root)
    }

    pub fn latest_for(&self, root: &str) -> Option<&Entry> {
        latest_for(&self.entries, root)
    }
}

fn latest_for<'a>(entries: &'a [Entry], root: &str) -> Option<&'a Entry> {
    entries.iter().rev().find(|entry| entry.root == root)
}

/// UTC timestamp without a date-time dependency (Howard Hinnant's civil-from-days).
pub fn format_utc(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let time = seconds % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        time / 3_600,
        time % 3_600 / 60,
        time % 60
    )
}

fn private_file(path: &Path) -> io::Result<fs::File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

fn slug(root: &str) -> String {
    let name = Path::new(root)
        .file_name()
        .map_or_else(|| "root".into(), |name| name.to_string_lossy().into_owned());
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    if slug.is_empty() { "root".into() } else { slug }
}

/// Saves one HTML report into the reports folder and appends its summary to the history log.
pub fn save(
    dir: &Path,
    report: &Report,
    render: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<(PathBuf, Entry)> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let recorded_at = format_utc(now);
    let stem = format!(
        "{}-{}",
        recorded_at.trim_end_matches('Z').replace([':', 'T'], "-"),
        slug(&report.root.path)
    );
    let (path, mut file) = (1..)
        .map(|n| {
            let name = if n == 1 {
                format!("{stem}.html")
            } else {
                format!("{stem}-{n}.html")
            };
            dir.join(name)
        })
        .find_map(|path| match private_file(&path) {
            Ok(file) => Some(Ok((path, file))),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => None,
            Err(error) => Some(Err(error)),
        })
        .expect("unbounded name search")?;
    render(&mut file)?;
    file.sync_all()?;

    let entry = Entry {
        schema_version: 1,
        recorded_at_unix_seconds: now,
        recorded_at,
        root: report.root.path.clone(),
        scan_status: report.scan_status.label().to_lowercase(),
        report_file: path
            .file_name()
            .expect("report has a file name")
            .to_string_lossy()
            .into_owned(),
        allocated_bytes: report.totals.allocated_bytes,
        distinct_files: report.totals.distinct_files,
        scope_exclusions: Some(report.scope_exclusions.clone()),
        stale_allocated_bytes: report.totals.stale_allocated_bytes,
        clean_first_bytes: report.cleanup_candidate_bytes,
        clean_first_files: report.cleanup_candidate_files,
        groups: report
            .cleanup_groups
            .iter()
            .map(|group| GroupSize {
                kind: group.kind.into(),
                tier: group.tier.number(),
                locations: group.locations,
                allocated_bytes: group.allocated_bytes,
            })
            .collect(),
        top_locations: report
            .cleanup_candidates
            .iter()
            .filter(|row| row.cleanup.tier == CleanupTier::CleanFirst)
            .take(TOP_LOCATIONS)
            .map(|row| Location {
                path: row.path.path.clone(),
                kind: row.kind.into(),
                allocated_bytes: row.totals.allocated_bytes,
            })
            .collect(),
    };
    let mut line = serde_json::to_vec(&entry)?;
    line.push(b'\n');
    let mut log = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(dir.join(LOG_FILE))?;
    log.write_all(&line)?;
    log.sync_all()?;
    Ok((path, entry))
}

pub fn load(dir: &Path) -> io::Result<History> {
    let file = match fs::File::open(dir.join(LOG_FILE)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(History {
                entries: Vec::new(),
                unreadable_lines: Vec::new(),
            });
        }
        Err(error) => return Err(error),
    };
    let mut history = History {
        entries: Vec::new(),
        unreadable_lines: Vec::new(),
    };
    for (index, line) in BufReader::new(file).lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str(&line) {
            Ok(entry) => history.entries.push(entry),
            Err(_) => history.unreadable_lines.push(index + 1),
        }
    }
    Ok(history)
}

/// Rewrites the index atomically so a browser never sees a half-written page.
pub fn write_index(
    dir: &Path,
    render: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let temporary = dir.join(format!(".{INDEX_FILE}.tmp"));
    let _ = fs::remove_file(&temporary);
    let mut file = private_file(&temporary)?;
    render(&mut file)?;
    file.sync_all()?;
    let index = dir.join(INDEX_FILE);
    fs::rename(&temporary, &index)?;
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::format_utc;

    #[test]
    fn formats_utc_timestamps_across_leap_years() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(format_utc(1_798_550_403), "2026-12-29T13:20:03Z");
    }
}
