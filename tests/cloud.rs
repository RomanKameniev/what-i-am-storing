use serde_json::Value;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

fn discover(home: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_what-i-am-storing"))
        .args(["cloud", "scan", "--home"])
        .arg(home)
        .args(["--output", "json"])
        .output()
        .unwrap()
}

#[test]
fn discovers_legacy_and_file_provider_roots_without_inventing_cloud_quota() {
    let home = tempfile::tempdir().unwrap();
    for root in [
        "Google Drive",
        "Dropbox",
        "Library/Mobile Documents/com~apple~CloudDocs",
        "Library/CloudStorage/OneDrive-Personal",
        "Library/CloudStorage/GoogleDrive-example",
        "Library/CloudStorage/UnknownProvider-account",
    ] {
        fs::create_dir_all(home.path().join(root)).unwrap();
    }
    let output = discover(home.path());
    assert!(output.status.success(), "{:?}", output);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let roots = report["providers"].as_array().unwrap();
    assert_eq!(roots.len(), 6);
    for root in roots {
        assert_eq!(root["detection"], "local_directory_hint");
        assert_eq!(root["quota_status"], "unknown");
        assert!(root["capacity_bytes"].is_null());
        assert!(root["used_bytes"].is_null());
        assert!(root["available_bytes"].is_null());
        assert!(!root["transfer_ready"].as_bool().unwrap());
    }
    assert!(roots.iter().any(|root| root["provider"] == "icloud"));
    assert!(roots.iter().any(|root| root["provider"] == "onedrive"));
    assert!(roots.iter().any(|root| root["provider"] == "unknown"));
}

#[test]
fn absent_roots_are_normal_but_inaccessible_locations_are_partial_errors() {
    let home = tempfile::tempdir().unwrap();
    let output = discover(home.path());
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(report["providers"].as_array().unwrap().is_empty());
    assert_eq!(report["scan_status"], "complete");

    let cloud_storage = home.path().join("Library/CloudStorage");
    fs::create_dir_all(&cloud_storage).unwrap();
    let permissions = fs::metadata(&cloud_storage).unwrap().permissions();
    fs::set_permissions(&cloud_storage, fs::Permissions::from_mode(0o000)).unwrap();
    let output = discover(home.path());
    fs::set_permissions(&cloud_storage, permissions).unwrap();
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["scan_status"], "partial");
    assert!(!report["errors"].as_array().unwrap().is_empty());
}

#[test]
fn does_not_follow_cloud_storage_symlinks() {
    let home = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join("Library")).unwrap();
    fs::create_dir(outside.path().join("GoogleDrive-secret")).unwrap();
    symlink(outside.path(), home.path().join("Library/CloudStorage")).unwrap();
    let output = discover(home.path());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success());
    assert!(report["providers"].as_array().unwrap().is_empty());
    assert_eq!(report["skipped_symlinks"], 1);
}

#[test]
fn html_cloud_report_keeps_unknown_quota_and_directory_hints_explicit() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join("Google Drive")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_what-i-am-storing"))
        .args(["cloud", "scan", "--home"])
        .arg(home.path())
        .args(["--output", "html"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    let html = String::from_utf8(output.stdout).unwrap();
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("Google Drive"));
    assert!(html.contains("Unknown"));
    assert!(html.contains("Not transfer-ready"));
    assert!(html.contains("authenticated quota"));
}
