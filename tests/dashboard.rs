use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Dashboard {
    child: Child,
    address: String,
    token: String,
}

impl Dashboard {
    fn start(root: &Path, reports: &Path, home: &Path, cleanup: bool) -> Self {
        Self::start_with(root, reports, home, cleanup, &[])
    }

    fn start_with(root: &Path, reports: &Path, home: &Path, cleanup: bool, args: &[&str]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_what-i-am-storing"));
        command
            .args(["serve", "--port", "0"])
            .args(if args.contains(&"--limit") {
                &[][..]
            } else {
                &["--limit", "100"][..]
            })
            .arg(root)
            .arg("--reports-dir")
            .arg(reports)
            .env("HOME", home)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if cleanup {
            command.arg("--enable-cleanup");
        }
        command.args(args);
        let mut child = command.spawn().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(stdout).read_line(&mut line);
            send.send((result, line)).unwrap();
        });
        let result = receive.recv_timeout(Duration::from_secs(10));
        let line = match result {
            Ok((Ok(_), line)) if line.starts_with("Dashboard: http://") => line,
            _ => {
                let _ = child.kill();
                let output = child.wait_with_output().unwrap();
                panic!(
                    "dashboard did not start: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
        };
        let url = line.trim().strip_prefix("Dashboard: http://").unwrap();
        let (address, token) = url.split_once("/#").unwrap();
        Self {
            child,
            address: address.into(),
            token: token.into(),
        }
    }

    fn request(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        self.request_with(method, path, body, &self.address, Some(&self.token), None)
    }

    /// Starts a background scan, waits for it to finish and returns the new state.
    fn scan(&self) -> Value {
        let (status, started) = self.request("POST", "/api/scan", &json!({}));
        assert_eq!(status, 202, "{started}");
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            let (status, progress) = self.request("GET", "/api/progress", &json!({}));
            assert_eq!(status, 200, "{progress}");
            if progress["running"] == false {
                assert!(progress["error"].is_null(), "{progress}");
                break;
            }
            assert!(std::time::Instant::now() < deadline, "scan did not finish");
            std::thread::sleep(Duration::from_millis(50));
        }
        let (status, state) = self.request("GET", "/api/state", &json!({}));
        assert_eq!(status, 200, "{state}");
        state
    }

    fn request_with(
        &self,
        method: &str,
        path: &str,
        body: &Value,
        host: &str,
        token: Option<&str>,
        origin: Option<&str>,
    ) -> (u16, Value) {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let body = body.to_string();
        let mut headers = format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        if let Some(token) = token {
            headers.push_str(&format!("X-Session-Token: {token}\r\n"));
        }
        if method == "POST" {
            headers.push_str(&format!(
                "Origin: {}\r\n",
                origin.map_or_else(|| format!("http://{}", self.address), str::to_owned)
            ));
        }
        stream
            .write_all(format!("{headers}\r\n{body}").as_bytes())
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        assert!(head.to_lowercase().contains("cache-control: no-store"));
        let value = serde_json::from_str(body).unwrap_or_else(|_| json!({"html": body}));
        (status, value)
    }
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        if self.child.try_wait().unwrap().is_none() {
            self.child.kill().unwrap();
        }
        self.child.wait().unwrap();
    }
}

#[test]
fn dashboard_progress_lists_every_top_level_item_found() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("many");
    let home = parent.path().join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir(&home).unwrap();
    for index in 0..105 {
        std::fs::write(root.join(format!("item-{index:03}")), vec![1; 4_096]).unwrap();
    }
    let dashboard = Dashboard::start(&root, &parent.path().join("reports"), &home, false);
    dashboard.scan();
    let (_, progress) = dashboard.request("GET", "/api/progress", &json!({}));
    assert_eq!(progress["top_level_done"], 105, "{progress}");
    assert_eq!(progress["found"].as_array().unwrap().len(), 105);
}

#[test]
fn dashboard_rescans_a_fixed_root_and_saves_linked_offline_reports() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("project");
    let home = parent.path().join("home");
    let reports = parent.path().join("reports");
    std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    std::fs::create_dir(&home).unwrap();
    std::fs::write(root.join("node_modules/pkg/index.js"), vec![1; 65_536]).unwrap();
    let dashboard = Dashboard::start(&root, &reports, &home, false);
    let (status, initial) = dashboard.request("GET", "/api/state", &json!({}));
    assert_eq!(status, 200);
    assert_eq!(initial["cleanup_enabled"], false);
    assert_eq!(initial["scanning"], false);
    let first = dashboard.scan();
    let (_, progress) = dashboard.request("GET", "/api/progress", &json!({}));
    assert_eq!(progress["finished"], true, "{progress}");
    assert_eq!(progress["top_level_total"], 1);
    assert_eq!(progress["top_level_done"], 1);
    assert_eq!(progress["files"], 1);
    assert_eq!(progress["found"][0]["status"], "done");
    assert_eq!(progress["found"][0]["files"], 1);
    assert!(
        progress["found"][0]["path"]["path"]
            .as_str()
            .unwrap()
            .ends_with("node_modules")
    );
    assert!(first["report_html"].as_str().unwrap().contains("64.0 KiB"));
    assert_eq!(first["candidates"].as_array().unwrap().len(), 1);
    assert!(
        !first["candidates"][0]["path"]["path"]
            .as_str()
            .unwrap()
            .is_empty()
    );

    std::fs::remove_file(root.join("node_modules/pkg/index.js")).unwrap();
    let second = dashboard.scan();
    assert_ne!(first["scan_id"], second["scan_id"]);
    assert!(
        second["report_html"]
            .as_str()
            .unwrap()
            .contains("-64.0 KiB")
    );
    let log = std::fs::read_to_string(reports.join("history.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 2);
    for line in log.lines() {
        let entry: Value = serde_json::from_str(line).unwrap();
        let html =
            std::fs::read_to_string(reports.join(entry["report_file"].as_str().unwrap())).unwrap();
        assert!(!html.contains("dashboard.js"));
    }
    let (status, _) = dashboard.request("POST", "/api/scan", &json!({"root": "/"}));
    assert_eq!(status, 400);
    let (status, _) = dashboard.request(
        "POST",
        "/api/plan",
        &json!({"scan_id": second["scan_id"], "candidate_ids": [0]}),
    );
    assert_eq!(status, 403);
}

#[test]
fn dashboard_requires_session_authentication_and_same_origin_requests() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("project");
    let home = parent.path().join("home");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&home).unwrap();
    let dashboard = Dashboard::start(&root, &parent.path().join("reports"), &home, true);
    for (host, token, origin) in [
        (dashboard.address.as_str(), None, None),
        ("evil.example", Some(dashboard.token.as_str()), None),
        (
            dashboard.address.as_str(),
            Some(dashboard.token.as_str()),
            Some("https://evil.example"),
        ),
    ] {
        let (status, body) =
            dashboard.request_with("POST", "/api/scan", &json!({}), host, token, origin);
        assert_eq!(status, 403, "{body}");
        assert!(body["error"].is_string());
    }
    let (status, body) = dashboard.request("POST", "/api/command", &json!({"command": "rm"}));
    assert_eq!(status, 404, "{body}");
    let (status, _) = dashboard.request(
        "POST",
        "/api/scan",
        &json!({"unexpected": "a".repeat(17_000)}),
    );
    assert_eq!(status, 413);
    let (status, _) = dashboard.request("GET", "/../../Cargo.toml", &json!({}));
    assert_eq!(status, 404);
    let (status, _) = dashboard.request(
        "POST",
        "/api/allow-root",
        &json!({"path": home, "confirmation": "ALLOW"}),
    );
    assert_eq!(status, 400);
}

#[test]
fn dashboard_suggests_an_approvable_parent_root_for_locked_candidates() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("project");
    let home = parent.path().join("home");
    std::fs::create_dir_all(root.join("app/node_modules/pkg")).unwrap();
    std::fs::create_dir(&home).unwrap();
    std::fs::write(root.join("app/node_modules/pkg/index.js"), b"one").unwrap();
    let dashboard = Dashboard::start(&root, &parent.path().join("reports"), &home, true);
    let locked = &dashboard.scan()["candidates"][0];
    assert!(locked["disabled_reason"].is_string(), "{locked}");
    let suggested = locked["suggested_root"]["path"].as_str().unwrap();
    assert!(suggested.ends_with("app"), "{locked}");
    let (status, state) = dashboard.request(
        "POST",
        "/api/allow-root",
        &json!({"path": suggested, "confirmation": "ALLOW"}),
    );
    assert_eq!(status, 200, "{state}");
    let unlocked = &state["candidates"][0];
    assert!(unlocked["disabled_reason"].is_null(), "{unlocked}");
    assert!(unlocked["suggested_root"].is_null(), "{unlocked}");
}

#[test]
fn dashboard_plans_only_exact_non_overlapping_candidates_from_the_current_scan() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("project");
    let home = parent.path().join("home");
    std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    std::fs::create_dir_all(root.join("web/node_modules/pkg")).unwrap();
    std::fs::create_dir(&home).unwrap();
    std::fs::write(root.join("node_modules/pkg/index.js"), b"one").unwrap();
    std::fs::write(root.join("web/node_modules/pkg/index.js"), b"two").unwrap();
    std::fs::write(root.join("notes.txt"), b"keep").unwrap();
    let dashboard = Dashboard::start(&root, &parent.path().join("reports"), &home, true);
    let (status, rejected) = dashboard.request(
        "POST",
        "/api/allow-root",
        &json!({"path": root, "confirmation": "yes"}),
    );
    assert_eq!(status, 400, "{rejected}");
    let (status, allowed) = dashboard.request(
        "POST",
        "/api/allow-root",
        &json!({"path": root, "confirmation": "ALLOW"}),
    );
    assert_eq!(status, 200, "{allowed}");
    let scan = dashboard.scan();
    assert_eq!(scan["candidates"].as_array().unwrap().len(), 2);
    let (status, invalid) = dashboard.request(
        "POST",
        "/api/plan",
        &json!({"scan_id": scan["scan_id"], "candidate_ids": [999]}),
    );
    assert_eq!(status, 400, "{invalid}");
    let (status, duplicate) = dashboard.request(
        "POST",
        "/api/plan",
        &json!({"scan_id": scan["scan_id"], "candidate_ids": [0, 0]}),
    );
    assert_eq!(status, 400, "{duplicate}");
    let (status, plan) = dashboard.request(
        "POST",
        "/api/plan",
        &json!({"scan_id": scan["scan_id"], "candidate_ids": [0, 1]}),
    );
    assert_eq!(status, 200, "{plan}");
    assert_eq!(plan["items"].as_array().unwrap().len(), 2);
    assert!(plan["items"].as_array().unwrap().iter().all(|item| {
        item["path"]["path"]
            .as_str()
            .unwrap()
            .ends_with("node_modules")
            && item["file_count"].as_u64().unwrap() == 1
    }));
    let (status, rejected) = dashboard.request(
        "POST",
        "/api/apply",
        &json!({"batch_id": plan["batch_id"], "confirmation": "yes"}),
    );
    assert_eq!(status, 400, "{rejected}");
    assert!(root.join("notes.txt").exists());
    assert!(root.join("node_modules/pkg/index.js").exists());
    assert!(root.join("web/node_modules/pkg/index.js").exists());
    dashboard.scan();
    let (status, stale) = dashboard.request(
        "POST",
        "/api/plan",
        &json!({"scan_id": scan["scan_id"], "candidate_ids": [0]}),
    );
    assert_eq!(status, 409, "{stale}");
    let (status, stale) = dashboard.request(
        "POST",
        "/api/apply",
        &json!({"batch_id": plan["batch_id"], "confirmation": "TRASH"}),
    );
    assert_eq!(status, 409, "{stale}");
}

#[test]
fn dashboard_approves_a_package_cache_directly_under_home_as_an_exact_root() {
    let parent = tempfile::tempdir().unwrap();
    let home = parent.path().join("home");
    std::fs::create_dir_all(home.join(".npm/_cacache")).unwrap();
    std::fs::write(home.join(".npm/_cacache/blob"), b"cached").unwrap();
    let dashboard = Dashboard::start(&home, &parent.path().join("reports"), &home, true);
    let scan = dashboard.scan();
    let npm = scan["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|candidate| {
            candidate["path"]["path"]
                .as_str()
                .unwrap()
                .ends_with(".npm")
        })
        .unwrap_or_else(|| panic!("{scan}"))
        .clone();
    assert_eq!(npm["suggestion"], "exact", "{npm}");
    let (status, state) = dashboard.request(
        "POST",
        "/api/allow-root",
        &json!({"path": npm["suggested_root"]["path"], "confirmation": "ALLOW"}),
    );
    assert_eq!(status, 200, "{state}");
    let (status, plan) = dashboard.request(
        "POST",
        "/api/plan",
        &json!({"scan_id": scan["scan_id"], "candidate_ids": [npm["id"]]}),
    );
    assert_eq!(status, 200, "{plan}");
    assert_eq!(plan["confirmation"], "TRASH");
    assert_eq!(plan["items"][0]["file_count"], 1, "{plan}");
    assert!(home.join(".npm/_cacache/blob").exists());
}

#[test]
fn dashboard_lists_every_candidate_and_skips_unsafe_folders_without_failing_the_preview() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("project");
    let home = parent.path().join("home");
    std::fs::create_dir_all(root.join("a/node_modules/pkg")).unwrap();
    std::fs::create_dir_all(root.join("b/node_modules/pkg")).unwrap();
    std::fs::create_dir(&home).unwrap();
    std::fs::write(root.join("a/node_modules/pkg/index.js"), b"one").unwrap();
    std::fs::write(root.join("shared.js"), b"linked").unwrap();
    std::fs::hard_link(
        root.join("shared.js"),
        root.join("b/node_modules/pkg/index.js"),
    )
    .unwrap();
    let dashboard = Dashboard::start_with(
        &root,
        &parent.path().join("reports"),
        &home,
        true,
        &["--limit", "1"],
    );
    let (status, state) = dashboard.request(
        "POST",
        "/api/allow-root",
        &json!({"path": root, "confirmation": "ALLOW"}),
    );
    assert_eq!(status, 200, "{state}");
    let scan = dashboard.scan();
    assert_eq!(scan["candidates"].as_array().unwrap().len(), 2, "{scan}");
    let (status, plan) = dashboard.request(
        "POST",
        "/api/plan",
        &json!({"scan_id": scan["scan_id"], "candidate_ids": [0, 1]}),
    );
    assert_eq!(status, 200, "{plan}");
    assert_eq!(plan["items"].as_array().unwrap().len(), 1, "{plan}");
    let skipped = plan["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{plan}");
    assert!(
        skipped[0]["path"]["path"]
            .as_str()
            .unwrap()
            .contains("b/node_modules")
    );
}

#[test]
fn dashboard_refuses_changed_previews_and_consumes_the_batch_without_moving_data() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("project");
    let home = parent.path().join("home");
    std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    std::fs::create_dir(&home).unwrap();
    let file = root.join("node_modules/pkg/index.js");
    std::fs::write(&file, b"one").unwrap();
    let dashboard = Dashboard::start(&root, &parent.path().join("reports"), &home, true);
    assert_eq!(
        dashboard
            .request(
                "POST",
                "/api/allow-root",
                &json!({"path": root, "confirmation": "ALLOW"})
            )
            .0,
        200
    );
    let scan = dashboard.scan();
    let (_, plan) = dashboard.request(
        "POST",
        "/api/plan",
        &json!({"scan_id": scan["scan_id"], "candidate_ids": [0]}),
    );
    std::fs::write(&file, b"changed contents").unwrap();
    let approval = json!({"batch_id": plan["batch_id"], "confirmation": plan["confirmation"]});
    let (status, result) = dashboard.request("POST", "/api/apply", &approval);
    assert_eq!(status, 200, "{result}");
    assert_eq!(result["outcomes"][0]["status"], "failed");
    assert!(
        result["outcomes"][0]["message"]
            .as_str()
            .unwrap()
            .contains("changed")
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"changed contents");
    assert_eq!(dashboard.request("POST", "/api/apply", &approval).0, 409);
    let (_, state) = dashboard.request("GET", "/api/state", &json!({}));
    assert_eq!(state["scan_id"], "");
    assert_eq!(state["outcomes"], result["outcomes"]);
}

#[test]
fn dashboard_exclusions_block_parent_cleanup_and_cancelled_previews_cannot_be_applied() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("project");
    let home = parent.path().join("home");
    std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    std::fs::create_dir_all(root.join("web/node_modules/pkg")).unwrap();
    std::fs::create_dir(&home).unwrap();
    std::fs::write(root.join("node_modules/pkg/index.js"), b"keep").unwrap();
    std::fs::write(root.join("node_modules/visible.txt"), b"also keep").unwrap();
    std::fs::write(root.join("web/node_modules/pkg/index.js"), b"cache").unwrap();
    let dashboard = Dashboard::start_with(
        &root,
        &parent.path().join("reports"),
        &home,
        true,
        &["--exclude", "node_modules/pkg"],
    );
    dashboard.request(
        "POST",
        "/api/allow-root",
        &json!({"path": root, "confirmation": "ALLOW"}),
    );
    let scan = dashboard.scan();
    let candidates = scan["candidates"].as_array().unwrap();
    let blocked = candidates
        .iter()
        .find(|row| row["disabled_reason"].is_string())
        .unwrap();
    assert!(
        blocked["disabled_reason"]
            .as_str()
            .unwrap()
            .contains("unscanned")
    );
    let (status, _) = dashboard.request(
        "POST",
        "/api/plan",
        &json!({"scan_id": scan["scan_id"], "candidate_ids": [blocked["id"]]}),
    );
    assert_eq!(status, 400);
    let eligible = candidates
        .iter()
        .find(|row| row["disabled_reason"].is_null())
        .unwrap();
    let (status, plan) = dashboard.request(
        "POST",
        "/api/plan",
        &json!({"scan_id": scan["scan_id"], "candidate_ids": [eligible["id"]]}),
    );
    assert_eq!(status, 200, "{plan}");
    let (status, result) = dashboard.request(
        "POST",
        "/api/cancel",
        &json!({"batch_id": plan["batch_id"], "confirmation": ""}),
    );
    assert_eq!(status, 200, "{result}");
    let (status, _) = dashboard.request(
        "POST",
        "/api/apply",
        &json!({"batch_id": plan["batch_id"], "confirmation": plan["confirmation"]}),
    );
    assert_eq!(status, 409);
    assert!(root.join("node_modules/pkg/index.js").exists());
    assert!(root.join("web/node_modules/pkg/index.js").exists());
    let journal = std::fs::read_to_string(
        home.join("Library/Application Support/what-i-am-storing/cleanup/actions.jsonl"),
    )
    .unwrap();
    let record: Value = serde_json::from_str(journal.trim()).unwrap();
    assert_eq!(record["event"], "cancelled");
}
