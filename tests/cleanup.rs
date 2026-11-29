use std::fs;
use std::process::Command;

#[test]
fn cleanup_never_runs_without_an_interactive_approval() {
    let root = tempfile::tempdir().unwrap();
    let candidate = root.path().join("Library/Caches/example");
    fs::create_dir_all(&candidate).unwrap();
    fs::write(candidate.join("cache.db"), b"cache data").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_what-i-am-storing"))
        .arg("cleanup")
        .arg(root.path())
        .args(["--item", "Library/Caches/example"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("interactive terminal"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(candidate.join("cache.db").exists());
}
