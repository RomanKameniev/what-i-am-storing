use serde_json::Value;
use std::fs::{self, File, FileTimes};
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

fn scan(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_what-i-am-storing"))
        .arg("scan")
        .arg(root)
        .args(args)
        .output()
        .unwrap()
}

fn scan_json(root: &Path, args: &[&str]) -> Value {
    let mut flags = vec!["--output", "json"];
    flags.extend_from_slice(args);
    let output = scan(root, &flags);
    assert!(
        output.status.success(),
        "scan failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("scan did not return JSON: {error}"))
}

fn write_file(path: &Path, bytes: usize, access_days: u64, modified_days: u64) {
    let mut file = File::create(path).unwrap();
    file.write_all(&vec![1; bytes]).unwrap();
    let now = SystemTime::now();
    file.set_times(
        FileTimes::new()
            .set_accessed(now - Duration::from_secs(access_days * 86_400))
            .set_modified(now - Duration::from_secs(modified_days * 86_400)),
    )
    .unwrap();
}

#[test]
fn ranks_by_space_and_age_and_explains_timestamp_evidence() {
    let root = tempfile::tempdir().unwrap();
    write_file(&root.path().join("old-small"), 8_192, 150, 150);
    write_file(&root.path().join("old-large"), 65_536, 150, 150);
    write_file(&root.path().join("recent-access"), 131_072, 1, 150);

    let report = scan_json(root.path(), &[]);
    let files = report["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(files[0]["name"], "old-large");
    assert_eq!(files[0]["priority_group"], "potentially_stale");
    assert_eq!(files[1]["name"], "old-small");
    assert_eq!(files[2]["name"], "recent-access");
    assert_eq!(files[2]["priority_group"], "recent_activity");
    assert!(
        files[2]["accessed_at_unix_seconds"].as_u64().unwrap()
            > files[2]["modified_at_unix_seconds"].as_u64().unwrap()
    );
    assert_eq!(files[2]["activity_age_days"], 1);
    assert_eq!(report["scan_status"], "complete");

    let report = scan_json(root.path(), &["--sort", "size", "--limit", "1"]);
    assert_eq!(report["files"].as_array().unwrap().len(), 1);
    assert_eq!(report["files"][0]["name"], "recent-access");
}

#[test]
fn keeps_unknown_activity_distinct_from_modification_time() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("missing-access");
    write_file(&path, 8_192, 150, 150);
    File::open(path)
        .unwrap()
        .set_times(FileTimes::new().set_accessed(SystemTime::UNIX_EPOCH))
        .unwrap();

    let report = scan_json(root.path(), &[]);
    let file = &report["files"][0];
    assert!(file["activity_age_days"].is_null());
    assert_eq!(file["priority_group"], "unknown_activity");

    let report = scan_json(root.path(), &["--min-age-days", "1"]);
    assert!(report["files"].as_array().unwrap().is_empty());
}

#[test]
fn attributes_hard_links_once_and_does_not_follow_links_or_excluded_folders() {
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    for folder in ["a", "b", "excluded"] {
        fs::create_dir(root.path().join(folder)).unwrap();
    }
    let original = root.path().join("a/original");
    write_file(&original, 65_536, 150, 150);
    fs::hard_link(&original, root.path().join("b/alias")).unwrap();
    write_file(&root.path().join("excluded/hidden"), 131_072, 150, 150);
    write_file(&other.path().join("outside"), 131_072, 150, 150);
    symlink(other.path(), root.path().join("outside")).unwrap();
    symlink(root.path(), root.path().join("a/loop")).unwrap();

    let report = scan_json(root.path(), &["--exclude", "excluded"]);
    assert_eq!(report["files"].as_array().unwrap().len(), 1);
    let file = &report["files"][0];
    assert_eq!(file["name"], "original");
    assert_eq!(file["link_count"], 2);
    assert!(file["estimated_reclaimable_bytes"].is_null());
    assert_eq!(report["totals"]["allocated_bytes"], file["allocated_bytes"]);
    assert_eq!(report["folders"][0]["name"], "a");
    assert_eq!(
        report["folders"][0]["allocated_bytes"],
        file["allocated_bytes"]
    );
    assert_eq!(report["skipped"]["hard_link_aliases"], 1);
    assert_eq!(report["skipped"]["symlinks"], 2);
    assert_eq!(report["skipped"]["excluded"], 1);
}

#[test]
fn escapes_control_characters_in_text_but_preserves_the_path_in_json() {
    let root = tempfile::tempdir().unwrap();
    let name = "unusual-\x1b-file";
    write_file(&root.path().join(name), 65_536, 150, 150);

    let report = scan_json(root.path(), &[]);
    assert_eq!(report["files"][0]["name"], name);
    let output = scan(root.path(), &[]);
    assert!(output.status.success());
    assert!(!output.stdout.contains(&0x1b));
    assert!(String::from_utf8_lossy(&output.stdout).contains("unusual-\\u{1b}-file"));
}

#[test]
fn rejects_symlink_roots_and_exclusions_outside_the_root() {
    let root = tempfile::tempdir().unwrap();
    let link = root.path().join("link");
    symlink(root.path(), &link).unwrap();

    for (path, args, expected) in [
        (link.as_path(), &[][..], "not a directory"),
        (
            root.path(),
            &["--exclude", "../outside"][..],
            "root-relative",
        ),
    ] {
        let output = scan(path, args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(expected));
    }
}

#[test]
fn keeps_other_results_and_reports_permission_failures_as_partial() {
    let root = tempfile::tempdir().unwrap();
    let blocked = root.path().join("blocked");
    fs::create_dir(&blocked).unwrap();
    write_file(&blocked.join("hidden"), 65_536, 150, 150);
    write_file(&root.path().join("visible"), 8_192, 150, 150);
    let permissions = fs::metadata(&blocked).unwrap().permissions();
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000)).unwrap();
    let output = scan(root.path(), &["--output", "json"]);
    fs::set_permissions(&blocked, permissions).unwrap();

    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["scan_status"], "partial");
    assert_eq!(report["files"].as_array().unwrap().len(), 1);
    assert_eq!(report["files"][0]["name"], "visible");
    assert_eq!(report["errors"][0]["name"], "blocked");
    assert_eq!(report["errors"][0]["operation"], "open directory");
}

#[test]
fn ranks_by_cleanup_tier_then_space_and_age_without_hiding_sensitive_data() {
    let root = tempfile::tempdir().unwrap();
    let cache = root.path().join("Library/Caches/example");
    let backups = root
        .path()
        .join("Library/Application Support/example/backup");
    fs::create_dir_all(&cache).unwrap();
    fs::create_dir_all(&backups).unwrap();
    write_file(&backups.join("large-backup.zip"), 131_072, 180, 180);
    write_file(&cache.join("small-cache"), 8_192, 180, 180);
    write_file(&root.path().join("older.zip"), 32_768, 360, 360);

    let report = scan_json(root.path(), &[]);
    let files = report["files"].as_array().unwrap();
    assert_eq!(files[0]["cleanup"]["category"], "cache");
    assert_eq!(files[1]["name"], "older.zip");
    assert_eq!(files[2]["name"], "large-backup.zip");
    assert_eq!(files[2]["cleanup"]["tier"], "careful");
    assert!(
        files[2]["cleanup"]["guidance"]
            .as_str()
            .unwrap()
            .contains("restore")
    );
    for file in files {
        assert_eq!(
            file["priority_score"].as_u64().unwrap(),
            file["allocated_bytes"].as_u64().unwrap()
                * (1 + file["activity_age_days"].as_u64().unwrap().min(365))
        );
    }
}

#[test]
fn folder_breakdown_has_counts_stale_space_and_unfiltered_subtree_scores() {
    let root = tempfile::tempdir().unwrap();
    let caches = root.path().join("Library/Caches/example");
    let support = root.path().join("Library/Application Support/example");
    fs::create_dir_all(&caches).unwrap();
    fs::create_dir_all(&support).unwrap();
    write_file(&caches.join("old"), 8_192, 180, 180);
    write_file(&caches.join("recent"), 8_192, 1, 1);
    write_file(&support.join("old"), 8_192, 180, 180);

    let report = scan_json(
        root.path(),
        &["--folder-depth", "1", "--min-bytes", "999999"],
    );
    assert!(report["files"].as_array().unwrap().is_empty());
    assert_eq!(report["folders"].as_array().unwrap().len(), 1);
    let library = &report["folders"][0];
    assert_eq!(library["name"], "Library");
    assert_eq!(library["distinct_files"], 3);
    assert_eq!(library["descendant_folders"], 4);
    assert_eq!(library["stale_files"], 2);
    assert_eq!(library["stale_allocated_bytes"], 16_384);
    assert_eq!(library["priority_score"], 8_192 * (181 + 181 + 2));
    assert_eq!(
        report["totals"]["priority_score"],
        library["priority_score"]
    );
    assert_eq!(library["has_unscanned_descendants"], false);

    let output = scan(root.path(), &["--folder-depth", "1", "--details"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("3 files"));
    assert!(text.contains("4 subfolders"));
    assert!(text.contains("2 stale files"));
}

#[test]
fn ranks_folders_by_the_sum_of_file_scores_and_marks_incomplete_subtrees() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("old")).unwrap();
    fs::create_dir(root.path().join("recent")).unwrap();
    write_file(&root.path().join("old/a"), 8_192, 180, 180);
    write_file(&root.path().join("recent/a"), 65_536, 1, 1);
    write_file(&root.path().join("old/skip"), 65_536, 180, 180);

    let report = scan_json(root.path(), &["--exclude", "old/skip"]);
    assert_eq!(report["folders"][0]["name"], "old");
    assert_eq!(report["folders"][0]["has_unscanned_descendants"], true);
    assert_eq!(report["folders"][1]["has_unscanned_descendants"], false);
    let size_report = scan_json(root.path(), &["--exclude", "old/skip", "--sort", "size"]);
    assert_eq!(size_report["folders"][0]["name"], "recent");
}

#[test]
fn a_large_recent_file_can_outrank_a_small_stale_file() {
    let root = tempfile::tempdir().unwrap();
    write_file(&root.path().join("large-recent"), 1_048_576, 10, 10);
    write_file(&root.path().join("small-stale"), 8_192, 180, 180);

    let report = scan_json(root.path(), &[]);
    assert_eq!(report["files"][0]["name"], "large-recent");
    assert_eq!(report["files"][0]["priority_group"], "recent_activity");
    assert_eq!(report["files"][1]["name"], "small-stale");
}

#[test]
fn text_report_uses_compact_tables_and_details_are_opt_in() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Library/Caches/example");
    fs::create_dir_all(&folder).unwrap();
    write_file(&folder.join("old-cache"), 8_192, 180, 180);

    let output = scan(root.path(), &["--folder-depth", "1"]);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("| Folder"));
    assert!(text.contains("On disk"));
    assert!(text.contains("| Stale files"));
    assert!(text.contains("| Review"));
    assert!(!text.contains("[score "));
    assert!(!text.contains("Warning:"));

    let output = scan(root.path(), &["--folder-depth", "1", "--details"]);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Warning:"));
    assert!(text.contains(folder.join("old-cache").to_str().unwrap()));
}

#[test]
fn html_report_embeds_real_stats_and_escapes_filenames() {
    let root = tempfile::tempdir().unwrap();
    let name = "<img src=x onerror=alert(1)>";
    write_file(&root.path().join(name), 8_192, 180, 180);
    let output = scan(root.path(), &["--output", "html"]);
    assert!(output.status.success(), "{:?}", output);
    let html = String::from_utf8(output.stdout).unwrap();
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("8.0 KiB"));
    assert!(html.contains("Potentially stale"));
    assert!(html.contains("data-priority=\"1482752\""));
    assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
    assert!(!html.contains(name));
    assert!(html.contains("Content-Security-Policy"));
    assert!(html.contains("<details>"));
}

#[test]
fn html_partial_report_keeps_errors_visible_and_returns_partial_exit_code() {
    let root = tempfile::tempdir().unwrap();
    let blocked = root.path().join("blocked");
    fs::create_dir(&blocked).unwrap();
    let permissions = fs::metadata(&blocked).unwrap().permissions();
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000)).unwrap();
    let output = scan(root.path(), &["--output", "html"]);
    fs::set_permissions(&blocked, permissions).unwrap();
    assert_eq!(output.status.code(), Some(1));
    let html = String::from_utf8(output.stdout).unwrap();
    assert!(html.contains("Partial"));
    assert!(html.contains("open directory"));
    assert!(html.contains("blocked"));
}

#[test]
fn developer_and_cache_data_rank_first_and_are_grouped_as_cleanup_candidates() {
    let root = tempfile::tempdir().unwrap();
    let path = |relative: &str| root.path().join(relative);
    for folder in [
        "web/node_modules/left-pad/node_modules/inner",
        "Library/Caches/com.example.app",
        "Library/Containers/com.docker.docker/Data/vms/0/data",
        "rust/target/debug",
        "notes/target",
        "Library/Caches/empty-app",
        ".nvm/versions/node/v16.0.0/lib/node_modules/npm",
    ] {
        fs::create_dir_all(path(folder)).unwrap();
    }
    fs::write(path("rust/Cargo.toml"), "[package]").unwrap();
    write_file(&path("big-photo-archive.zip"), 1_048_576, 300, 300);
    write_file(&path("web/node_modules/left-pad/index.js"), 8_192, 200, 200);
    write_file(
        &path("web/node_modules/left-pad/node_modules/inner/index.js"),
        8_192,
        20,
        20,
    );
    write_file(&path("Library/Caches/com.example.app/blob"), 16_384, 5, 5);
    write_file(
        &path("Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw"),
        65_536,
        2,
        2,
    );
    write_file(&path("rust/target/debug/app"), 32_768, 100, 100);
    write_file(&path("notes/target/plan.md"), 8_192, 100, 100);
    write_file(
        &path(".nvm/versions/node/v16.0.0/lib/node_modules/npm/cli.js"),
        8_192,
        300,
        300,
    );

    let report = scan_json(root.path(), &[]);
    assert_eq!(report["schema_version"], 3);
    let files = report["files"].as_array().unwrap();
    assert_eq!(files[0]["cleanup"]["tier"], "clean_first");
    assert_eq!(files.last().unwrap()["cleanup"]["tier"], "review");
    let rust_build = files.iter().find(|f| f["name"] == "app").unwrap();
    assert_eq!(rust_build["cleanup"]["tier"], "clean_first");

    let candidates = report["cleanup_candidates"].as_array().unwrap();
    let names: Vec<_> = candidates
        .iter()
        .map(|c| {
            c["path"]
                .as_str()
                .unwrap()
                .strip_prefix(report["root"]["path"].as_str().unwrap())
                .unwrap()
        })
        .collect();
    assert_eq!(candidates.len(), 5, "{names:?}");
    assert_eq!(
        names[0], "/Library/Containers/com.docker.docker",
        "largest clean-first location leads"
    );
    assert_eq!(
        names[4], "/.nvm/versions/node/v16.0.0",
        "tool-managed tier follows"
    );
    for expected in [
        "/web/node_modules",
        "/Library/Caches/com.example.app",
        "/Library/Containers/com.docker.docker",
        "/rust/target",
    ] {
        assert!(
            names.contains(&expected),
            "{expected} missing from {names:?}"
        );
    }
    let node = candidates
        .iter()
        .find(|c| c["kind"] == "Node.js packages")
        .unwrap();
    assert_eq!(node["distinct_files"], 2);
    assert_eq!(node["newest_activity_age_days"], 20);
    assert!(
        node["cleanup"]["guidance"]
            .as_str()
            .unwrap()
            .contains("npm install")
    );
    let docker = candidates
        .iter()
        .find(|c| c["kind"] == "Docker Desktop")
        .unwrap();
    assert!(
        docker["cleanup"]["guidance"]
            .as_str()
            .unwrap()
            .contains("docker system df")
    );

    let groups = report["cleanup_groups"].as_array().unwrap();
    assert_eq!(groups.len(), 5);
    assert!(
        candidates[4]["cleanup"]["guidance"]
            .as_str()
            .unwrap()
            .contains("nvm uninstall")
    );
    let reclaimable: u64 = candidates
        .iter()
        .filter(|c| c["cleanup"]["tier"] == "clean_first")
        .map(|c| c["allocated_bytes"].as_u64().unwrap())
        .sum();
    assert_eq!(report["cleanup_candidate_bytes"], reclaimable);

    let text = String::from_utf8(scan(root.path(), &[]).stdout).unwrap();
    let clean_first = text.find("Clean first").unwrap();
    assert!(clean_first < text.find("Folders by").unwrap());
    assert!(text.contains("Node.js packages"));
    assert!(text.contains("web/node_modules"));

    let html = String::from_utf8(scan(root.path(), &["--output", "html"]).stdout).unwrap();
    assert!(html.contains("id=\"candidates\""));
    assert!(html.find("id=\"candidates\"").unwrap() < html.find("id=\"folders\"").unwrap());
    assert!(html.contains("Docker Desktop"));
}
