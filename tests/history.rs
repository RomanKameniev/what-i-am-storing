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
    run(&[
        "scan".as_ref(),
        root.as_os_str(),
        "--save".as_ref(),
        "--reports-dir".as_ref(),
        reports.as_os_str(),
    ])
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
