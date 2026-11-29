use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

fn run(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_what-i-am-storing"))
        .args(args)
        .output()
        .unwrap()
}

fn save_scan(root: &Path, reports: &Path) -> Output {
    save_scan_with(root, reports, &[])
}

fn save_scan_with(root: &Path, reports: &Path, args: &[&std::ffi::OsStr]) -> Output {
    let mut command = vec![
        "scan".as_ref(),
        root.as_os_str(),
        "--save".as_ref(),
        "--reports-dir".as_ref(),
        reports.as_os_str(),
    ];
    command.extend_from_slice(args);
    run(&command)
}

fn history(reports: &Path, output: &str) -> Output {
    run(&[
        "history".as_ref(),
        "--reports-dir".as_ref(),
        reports.as_os_str(),
        "--output".as_ref(),
        output.as_ref(),
    ])
}

#[test]
fn saved_scans_keep_html_reports_next_to_a_history_log_and_show_progress() {
    let root = tempfile::tempdir().unwrap();
    let reports_parent = tempfile::tempdir().unwrap();
    let reports = reports_parent.path().join("reports");
    let modules = root.path().join("web/node_modules/pkg");
    fs::create_dir_all(&modules).unwrap();
    fs::write(modules.join("index.js"), vec![1; 65_536]).unwrap();
    fs::write(root.path().join("notes.txt"), vec![1; 8_192]).unwrap();

    let first = save_scan(root.path(), &reports);
    assert!(first.status.success(), "{first:?}");
    assert!(String::from_utf8_lossy(&first.stdout).contains("Clean first"));
    assert!(String::from_utf8_lossy(&first.stderr).contains("Saved report"));
    fs::remove_dir_all(root.path().join("web/node_modules")).unwrap();
    let second = save_scan(root.path(), &reports);
    assert!(second.status.success(), "{second:?}");

    let mut pages: Vec<_> = fs::read_dir(&reports)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    pages.sort();
    assert_eq!(pages.len(), 4, "{pages:?}");
    assert!(pages.contains(&"history.jsonl".into()));
    assert!(pages.contains(&"index.html".into()));
    let saved: Vec<_> = pages
        .iter()
        .filter(|p| p.ends_with(".html") && *p != "index.html")
        .collect();
    assert_eq!(saved.len(), 2);
    assert_ne!(saved[0], saved[1]);
    for page in &saved {
        let mode = fs::metadata(reports.join(page))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "{page} must be private");
    }

    let log = fs::read_to_string(reports.join("history.jsonl")).unwrap();
    let entries: Vec<Value> = log
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(entries.len(), 2);
    assert!(entries[0]["clean_first_bytes"].as_u64().unwrap() >= 65_536);
    assert_eq!(entries[1]["clean_first_bytes"], 0);
    assert_eq!(entries[0]["groups"][0]["kind"], "Node.js packages");
    assert!(
        entries[0]["top_locations"][0]["path"]
            .as_str()
            .unwrap()
            .ends_with("web/node_modules")
    );
    assert!(
        saved
            .iter()
            .any(|p| **p == entries[1]["report_file"].as_str().unwrap())
    );

    let first_page = entries[0]["report_file"].as_str().unwrap();
    let first_report = fs::read_to_string(reports.join(first_page)).unwrap();
    assert!(first_report.contains("No previous saved scan of this folder"));
    let latest_report =
        fs::read_to_string(reports.join(entries[1]["report_file"].as_str().unwrap())).unwrap();
    assert!(latest_report.contains("Change since previous saved scan"));
    assert!(latest_report.contains(&format!("href=\"{first_page}\"")));
    assert!(latest_report.contains("href=\"index.html\""));
    assert_eq!(latest_report.matches("-64.0 KiB").count(), 2);
    assert!(latest_report.contains("not confirmed space freed on the volume"));
    assert!(!latest_report.contains("different exclusion rules"));

    let index = fs::read_to_string(reports.join("index.html")).unwrap();
    for page in &saved {
        assert!(index.contains(&format!("href=\"{page}\"")));
    }
    assert!(index.contains("Node.js packages"));
    assert!(index.contains("-64.0 KiB"));

    let text = history(&reports, "text");
    assert!(text.status.success(), "{text:?}");
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("-64.0 KiB"));
    assert!(text.contains("first scan"));

    let json: Value = serde_json::from_slice(&history(&reports, "json").stdout).unwrap();
    assert_eq!(json["entries"].as_array().unwrap().len(), 2);
}

#[test]
fn saved_report_selects_the_same_root_and_flags_different_exclusion_rules() {
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let reports = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("first")).unwrap();
    fs::create_dir(root.path().join("second")).unwrap();
    let first = save_scan_with(
        root.path(),
        reports.path(),
        &["--exclude".as_ref(), "first".as_ref()],
    );
    assert!(first.status.success(), "{first:?}");
    assert!(save_scan(other.path(), reports.path()).status.success());

    fs::write(root.path().join("new.txt"), vec![1; 65_536]).unwrap();
    let latest = save_scan_with(
        root.path(),
        reports.path(),
        &["--exclude".as_ref(), "second".as_ref()],
    );
    assert!(latest.status.success(), "{latest:?}");
    let log: Value = serde_json::from_slice(&history(reports.path(), "json").stdout).unwrap();
    let entries = log["entries"].as_array().unwrap();
    let first_page = entries[0]["report_file"].as_str().unwrap();
    let other_page = entries[1]["report_file"].as_str().unwrap();
    let html = fs::read_to_string(
        reports
            .path()
            .join(entries[2]["report_file"].as_str().unwrap()),
    )
    .unwrap();
    assert!(html.contains(&format!("href=\"{first_page}\"")));
    assert!(!html.contains(&format!("href=\"{other_page}\"")));
    assert!(html.contains("+64.0 KiB"));
    assert!(html.contains("different exclusion rules"));
}

#[test]
fn saved_report_does_not_show_a_delta_against_an_incomplete_scan() {
    let root = tempfile::tempdir().unwrap();
    let reports = tempfile::tempdir().unwrap();
    assert!(save_scan(root.path(), reports.path()).status.success());
    let log_path = reports.path().join("history.jsonl");
    let mut entry: Value = serde_json::from_str(&fs::read_to_string(&log_path).unwrap()).unwrap();
    entry["scan_status"] = "partial".into();
    fs::write(&log_path, format!("{entry}\n")).unwrap();
    fs::write(root.path().join("new.txt"), vec![1; 65_536]).unwrap();
    assert!(save_scan(root.path(), reports.path()).status.success());

    let log: Value = serde_json::from_slice(&history(reports.path(), "json").stdout).unwrap();
    let html = fs::read_to_string(
        reports
            .path()
            .join(log["entries"][1]["report_file"].as_str().unwrap()),
    )
    .unwrap();
    assert!(html.contains("Both scans must be complete"));
    assert!(!html.contains("+64.0 KiB"));
}

#[test]
fn unreadable_history_lines_are_reported_without_losing_valid_runs() {
    let root = tempfile::tempdir().unwrap();
    let reports = tempfile::tempdir().unwrap();
    assert!(save_scan(root.path(), reports.path()).status.success());
    let log = reports.path().join("history.jsonl");
    let mut content = fs::read_to_string(&log).unwrap();
    content.push_str("not json\n");
    fs::write(&log, content).unwrap();

    let output = history(reports.path(), "text");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("line 2"));
    assert!(String::from_utf8_lossy(&output.stdout).contains("first scan"));
}
