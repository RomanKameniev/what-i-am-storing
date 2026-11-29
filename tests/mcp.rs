use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};

struct Client {
    server: Child,
    output: BufReader<ChildStdout>,
}

impl Client {
    fn connect(root: &Path, version: &str) -> Self {
        let mut server = server(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(server.stdout.take().unwrap());
        let mut client = Self { server, output };
        let hello = client.request(
            1,
            "initialize",
            json!({
                "protocolVersion": version,
                "capabilities": {},
                "clientInfo": {"name": "integration-test", "version": "1"}
            }),
        );
        assert_eq!(hello["result"]["protocolVersion"], version);
        assert_eq!(hello["result"]["serverInfo"]["name"], "what-i-am-storing");
        client.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        client
    }

    fn send(&mut self, message: Value) {
        writeln!(self.server.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        assert_ne!(
            self.output.read_line(&mut line).unwrap(),
            0,
            "server exited before answering {method}"
        );
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["id"], id);
        response
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn server(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_what-i-am-storing"));
    command
        .args(["mcp", "serve", "--stdio", "--root"])
        .arg(root);
    command
}

#[test]
fn discovers_one_read_only_tool_and_returns_a_scoped_scan() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(root.path().join("first"), vec![1; 8192]).unwrap();
    fs::write(root.path().join("second"), vec![1; 16384]).unwrap();
    fs::write(outside.path().join("private"), vec![1; 32768]).unwrap();
    symlink(outside.path(), root.path().join("outside")).unwrap();

    let mut client = Client::connect(root.path(), "2025-11-25");
    let tools = client.request(2, "tools/list", json!({}));
    let tools = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "scan_storage");
    assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);

    let response = client.request(
        3,
        "tools/call",
        json!({"name": "scan_storage", "arguments": {"limit": 1}}),
    );
    let result = &response["result"];
    let structured = &result["structuredContent"];
    assert_eq!(structured["error_count"], 0);
    let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(&text, structured);

    let cli = Command::new(env!("CARGO_BIN_EXE_what-i-am-storing"))
        .arg("scan")
        .arg(root.path())
        .args(["--output", "json", "--limit", "1"])
        .output()
        .unwrap();
    assert!(cli.status.success());
    let report: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(report["files"].as_array().unwrap().len(), 1);
    assert_eq!(report["totals"]["distinct_files"], 2);
    assert_eq!(report["skipped"]["symlinks"], 1);
    assert_eq!(structured["report"], report);

    for (id, arguments) in [
        (4, json!({"root": outside.path()})),
        (5, json!({"limit": 101})),
    ] {
        let rejected = client.request(
            id,
            "tools/call",
            json!({"name": "scan_storage", "arguments": arguments}),
        );
        assert!(
            rejected["result"]["isError"] == true || rejected["error"].is_object(),
            "invalid arguments were accepted: {rejected}"
        );
    }

    drop(client.server.stdin.take());
    assert!(client.server.wait().unwrap().success());
}

#[test]
fn refuses_relative_and_symlink_scan_roots() {
    let root = tempfile::tempdir().unwrap();
    let link = root.path().join("link");
    symlink(root.path(), &link).unwrap();
    for (path, message) in [
        (Path::new("."), "absolute path"),
        (&link, "not a directory"),
    ] {
        let output = server(path).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn preserves_partial_status_and_error_count_when_error_rows_are_omitted() {
    let root = tempfile::tempdir().unwrap();
    let blocked = root.path().join("blocked");
    fs::create_dir(&blocked).unwrap();
    let permissions = fs::metadata(&blocked).unwrap().permissions();
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000)).unwrap();

    let mut client = Client::connect(root.path(), "2024-11-05");
    let response = client.request(
        2,
        "tools/call",
        json!({"name": "scan_storage", "arguments": {"limit": 0}}),
    );
    fs::set_permissions(&blocked, permissions).unwrap();
    let structured = &response["result"]["structuredContent"];
    assert_eq!(structured["report"]["scan_status"], "partial");
    assert_eq!(structured["error_count"], 1);
    assert_eq!(structured["report"]["errors"], json!([]));
}
