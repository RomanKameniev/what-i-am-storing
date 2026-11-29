use std::process::Command;

#[test]
fn cleanup_allowlist_cannot_be_changed_without_interactive_approval() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let policy = home
        .path()
        .join("Library/Application Support/what-i-am-storing/cleanup/policy.json");
    let output = Command::new(env!("CARGO_BIN_EXE_what-i-am-storing"))
        .arg("cleanup")
        .arg("allow-root")
        .arg(root.path())
        .env("HOME", home.path())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("interactive terminal"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!policy.exists());
}
