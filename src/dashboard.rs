use crate::cleanup::{self, PlanInfo};
use crate::ranking::CleanupTier;
use crate::scan::{Progress, Report, ReportPath, ScanOptions, ScanStatus};
use crate::{format, history, web};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

const MAX_BODY: usize = 16_384;
const MAX_SELECTION: usize = 200;
/// The preview's batch ID is checked separately, so the typed approval only has to be deliberate.
const TRASH_CONFIRMATION: &str = "TRASH";
const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);

type ScanResult = io::Result<(Report, history::History)>;

pub(crate) struct Options {
    pub root: PathBuf,
    pub scan: ScanOptions,
    pub reports_dir: PathBuf,
    pub port: u16,
    pub enable_cleanup: bool,
}

struct Dashboard {
    options: Options,
    root_identity: (u64, u64),
    report: Option<Report>,
    baseline: Option<history::History>,
    scan_id: String,
    batch: Option<Batch>,
    outcomes: Vec<Value>,
    cancelled: Arc<AtomicBool>,
    scan: ScanState,
}

/// The single background re-scan and its latest progress snapshot.
#[derive(Default)]
struct ScanState {
    worker: Option<JoinHandle<ScanResult>>,
    progress: Arc<Mutex<Progress>>,
    started: Option<Instant>,
    finished_after: Option<Duration>,
    error: Option<String>,
}

struct Batch {
    id: String,
    items: Vec<PlanInfo>,
}

struct ApiError {
    status: u16,
    message: String,
}

impl ApiError {
    fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    fn cleanup(error: io::Error) -> Self {
        let status = match error.kind() {
            io::ErrorKind::InvalidInput => 400,
            io::ErrorKind::PermissionDenied => 403,
            _ => 409,
        };
        Self::new(status, error.to_string())
    }
}

impl From<io::Error> for ApiError {
    fn from(error: io::Error) -> Self {
        Self::new(500, error.to_string())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowRoot {
    path: PathBuf,
    confirmation: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    scan_id: String,
    candidate_ids: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    batch_id: String,
    confirmation: String,
}

pub(crate) fn serve(
    mut options: Options,
    cancelled: Arc<AtomicBool>,
    output: &mut impl Write,
) -> io::Result<()> {
    let (root, metadata) = crate::scan::resolve_root(&options.root)?;
    options.root = root;
    let server = Server::http(SocketAddr::from((Ipv4Addr::LOCALHOST, options.port)))
        .map_err(|error| io::Error::other(error.to_string()))?;
    let address = server
        .server_addr()
        .to_ip()
        .ok_or_else(|| io::Error::other("dashboard has no local TCP address"))?;
    let host = address.to_string();
    let origin = format!("http://{host}");
    let token = cleanup::random_id()?;
    writeln!(output, "Dashboard: {origin}/#{token}")?;
    output.flush()?;
    eprintln!(
        "Local dashboard only. Stop with Ctrl-C. Cleanup {}.",
        if options.enable_cleanup {
            "enabled with preview and approval (experimental native Trash handoff)"
        } else {
            "disabled; restart with --enable-cleanup to permit approved Trash plans"
        }
    );
    let mut dashboard = Dashboard {
        options,
        root_identity: (metadata.dev(), metadata.ino()),
        report: None,
        baseline: None,
        scan_id: String::new(),
        batch: None,
        outcomes: Vec::new(),
        cancelled: Arc::clone(&cancelled),
        scan: ScanState::default(),
    };
    while !cancelled.load(Ordering::Relaxed) {
        dashboard.finish_scan();
        let Some(mut request) = server.recv_timeout(Duration::from_millis(200))? else {
            continue;
        };
        dashboard.finish_scan();
        let inline_report = valid_report_name(request.url());
        let result = handle(&mut request, &mut dashboard, &host, &origin, &token);
        let response = match result {
            Ok((status, content_type, content)) => {
                response(status, content_type, content, inline_report)
            }
            Err(error) => {
                eprintln!(
                    "Dashboard request rejected ({}): {}",
                    error.status, error.message
                );
                response(
                    error.status,
                    "application/json",
                    json!({"error": error.message}).to_string(),
                    false,
                )
            }
        };
        let mut response = response;
        if header(&request, "X-Session-Token") == Some(token.as_str()) {
            response.add_header(http_header(
                "Set-Cookie",
                &format!("dashboard_session={token}; HttpOnly; SameSite=Strict; Path=/"),
            ));
        }
        if let Err(error) = request.respond(response) {
            eprintln!("Dashboard response could not be delivered: {error}");
        }
    }
    // The worker observes the same cancellation flag and does not save a partial report.
    if let Some(worker) = dashboard.scan.worker.take() {
        let _ = worker.join();
    }
    Ok(())
}

fn http_header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("static header names and validated values")
}

fn response(
    status: u16,
    content_type: &str,
    content: String,
    inline_report: bool,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let mut response = Response::from_string(content).with_status_code(StatusCode(status));
    for (name, value) in [
        ("Content-Type", content_type),
        ("Cache-Control", "no-store"),
        ("Referrer-Policy", "no-referrer"),
        ("X-Content-Type-Options", "nosniff"),
        (
            "Content-Security-Policy",
            if inline_report {
                "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
            } else {
                "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
            },
        ),
    ] {
        response.add_header(http_header(name, value));
    }
    response
}

fn header<'a>(request: &'a Request, name: &'static str) -> Option<&'a str> {
    let mut headers = request
        .headers()
        .iter()
        .filter(|header| header.field.equiv(name));
    let value = headers.next()?.value.as_str();
    headers.next().is_none().then_some(value)
}

fn authenticated(request: &Request, token: &str) -> bool {
    if header(request, "X-Session-Token") == Some(token) {
        return true;
    }
    header(request, "Cookie").is_some_and(|cookies| {
        cookies
            .split(';')
            .any(|cookie| cookie.trim().strip_prefix("dashboard_session=") == Some(token))
    })
}

fn body<T: for<'de> Deserialize<'de>>(request: &mut Request) -> Result<T, ApiError> {
    if header(request, "Content-Type") != Some("application/json") {
        return Err(ApiError::new(415, "commands require application/json"));
    }
    if request.body_length().is_none_or(|length| length > MAX_BODY) {
        return Err(ApiError::new(413, "command body must be at most 16 KiB"));
    }
    let mut bytes = Vec::new();
    request
        .as_reader()
        .take((MAX_BODY + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BODY {
        return Err(ApiError::new(413, "command body exceeds 16 KiB"));
    }
    serde_json::from_slice(&bytes).map_err(|error| ApiError::new(400, error.to_string()))
}

fn handle(
    request: &mut Request,
    dashboard: &mut Dashboard,
    host: &str,
    origin: &str,
    token: &str,
) -> Result<(u16, &'static str, String), ApiError> {
    if header(request, "Host") != Some(host)
        || header(request, "Origin").is_some_and(|value| value != origin)
        || header(request, "Sec-Fetch-Site") == Some("cross-site")
    {
        return Err(ApiError::new(
            403,
            "only the dashboard's exact localhost origin is allowed",
        ));
    }
    let method = request.method().clone();
    let path = request.url().to_owned();
    if method == Method::Get {
        let asset = match path.as_str() {
            "/" => Some((
                "text/html; charset=utf-8",
                include_str!("web/dashboard.html"),
            )),
            "/dashboard.js" => Some(("text/javascript", include_str!("web/dashboard.js"))),
            "/dashboard.css" => Some(("text/css", include_str!("web/dashboard.css"))),
            "/report.css" => Some((
                "text/css",
                web::template()
                    .0
                    .split_once("<style>")
                    .expect("template style")
                    .1
                    .split_once("</style>")
                    .expect("template style end")
                    .0,
            )),
            "/report.js" => Some((
                "text/javascript",
                web::template()
                    .1
                    .split_once("<script>")
                    .expect("template script")
                    .1
                    .split_once("</script>")
                    .expect("template script end")
                    .0,
            )),
            _ => None,
        };
        if let Some((kind, content)) = asset {
            return Ok((200, kind, content.into()));
        }
    }
    if !authenticated(request, token) {
        return Err(ApiError::new(
            403,
            "session token missing or outdated: copy the complete Dashboard URL (including everything after #) printed by the running CLI",
        ));
    }
    if method == Method::Post
        && (header(request, "Origin") != Some(origin)
            || header(request, "X-Session-Token") != Some(token))
    {
        return Err(ApiError::new(
            403,
            "commands require this session token and same-origin approval",
        ));
    }
    if method == Method::Get && path == "/api/state" {
        return Ok((200, "application/json", dashboard.state()?.to_string()));
    }
    if method == Method::Get && path == "/api/progress" {
        return Ok((200, "application/json", dashboard.progress().to_string()));
    }
    if method == Method::Get && valid_report_name(&path) {
        let page = fs::read_to_string(dashboard.options.reports_dir.join(&path[1..]))?;
        return Ok((200, "text/html; charset=utf-8", page));
    }
    if method != Method::Post {
        return Err(ApiError::new(404, "unknown dashboard route"));
    }
    let result = match path.as_str() {
        "/api/scan" => {
            let _: Empty = body(request)?;
            dashboard.start_scan()?;
            return Ok((
                202,
                "application/json",
                json!({"scanning": true}).to_string(),
            ));
        }
        "/api/allow-root" => dashboard.allow_root(body(request)?)?,
        "/api/plan" => dashboard.plan(body(request)?)?,
        "/api/apply" => dashboard.apply(body(request)?, cleanup::dashboard_apply)?,
        "/api/cancel" => dashboard.cancel(body(request)?)?,
        _ => return Err(ApiError::new(404, "unknown dashboard command")),
    };
    Ok((200, "application/json", result.to_string()))
}

fn valid_report_name(path: &str) -> bool {
    path.strip_prefix('/')
        .and_then(|name| name.strip_suffix(".html"))
        .is_some_and(|stem| {
            !stem.is_empty()
                && stem
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
}

impl Dashboard {
    fn roots(&self) -> io::Result<Vec<PathBuf>> {
        if !self.options.enable_cleanup {
            return Ok(Vec::new());
        }
        Ok(cleanup::dashboard_roots()?
            .into_iter()
            .filter(|root| root.starts_with(&self.options.root))
            .collect())
    }

    fn require_cleanup(&self) -> Result<(), ApiError> {
        if !self.options.enable_cleanup {
            return Err(ApiError::new(
                403,
                "cleanup is disabled; restart with --enable-cleanup",
            ));
        }
        Ok(())
    }

    fn state(&self) -> Result<Value, ApiError> {
        let roots = self.roots()?;
        let mut content = Vec::new();
        let mut candidates = Vec::new();
        if let Some(report) = &self.report {
            web::write_html(&mut content, report, self.baseline.as_ref())?;
            for (id, row) in report.cleanup_candidates.iter().enumerate() {
                let path = cleanup::report_path(&row.path)?;
                let root = action_root(&roots, &path);
                let reason = candidate_reason(report, id, &path, root.map(PathBuf::as_path));
                let suggestion = if reason != Some(NEEDS_ROOT) {
                    None
                } else if let Some(parent) = path.parent().filter(|parent| {
                    parent.starts_with(&self.options.root)
                        && cleanup::dashboard_root_allowed(parent)
                }) {
                    Some((parent, "parent"))
                } else if cleanup::dashboard_root_allowed(&path) {
                    Some((path.as_path(), "exact"))
                } else {
                    None
                };
                candidates.push(json!({
                    "id": id,
                    "path": row.path,
                    "kind": row.kind,
                    "guidance": row.cleanup.guidance,
                    "allocated_size": format::size(row.totals.allocated_bytes),
                    "allocated_bytes": row.totals.allocated_bytes,
                    "action_root": root.map(|root| ReportPath::from(root.as_path())),
                    "suggested_root": suggestion.map(|(root, _)| ReportPath::from(root)),
                    "suggestion": suggestion.map(|(_, kind)| kind),
                    "disabled_reason": reason,
                }));
            }
        }
        let full =
            String::from_utf8(content).map_err(|error| ApiError::new(500, error.to_string()))?;
        let report_html = if self.report.is_none() {
            ""
        } else {
            full.split_once("<main>")
                .and_then(|(_, rest)| rest.split_once("</main>"))
                .map(|(main, _)| main)
                .ok_or_else(|| ApiError::new(500, "generated report has no main content"))?
        };
        Ok(json!({
            "root": ReportPath::from(self.options.root.as_path()),
            "cleanup_enabled": self.options.enable_cleanup,
            "scan_id": self.scan_id,
            "scan_status": self.report.as_ref().map(|report| report.scan_status),
            "scanning": self.scan.worker.is_some(),
            "scan_error": self.scan.error,
            "report_html": report_html,
            "outcomes": self.outcomes,
            "candidates": candidates,
            "allowed_roots": roots.iter().map(|root| ReportPath::from(root.as_path())).collect::<Vec<_>>(),
        }))
    }

    fn start_scan(&mut self) -> Result<(), ApiError> {
        if self.scan.worker.is_some() {
            return Err(ApiError::new(409, "a scan is already running"));
        }
        self.batch = None;
        self.report = None;
        self.scan_id.clear();
        let (_, metadata) = crate::scan::resolve_root(&self.options.root)?;
        if (metadata.dev(), metadata.ino()) != self.root_identity {
            return Err(ApiError::new(
                409,
                "scan root changed; restart the dashboard",
            ));
        }
        let progress = Arc::new(Mutex::new(Progress::default()));
        let shared = Arc::clone(&progress);
        let cancelled = Arc::clone(&self.cancelled);
        let root = self.options.root.clone();
        let options = self.options.scan.clone();
        let reports_dir = self.options.reports_dir.clone();
        let worker = std::thread::Builder::new()
            .name("dashboard-scan".into())
            .spawn(move || {
                let mut published = Instant::now();
                let scan = crate::scan::scan(
                    &root,
                    &options,
                    || cancelled.load(Ordering::Relaxed),
                    |current| {
                        // Cloning on every entry would dominate large scans.
                        if current.finished || published.elapsed() >= PROGRESS_INTERVAL {
                            *shared.lock().unwrap_or_else(PoisonError::into_inner) =
                                current.clone();
                            published = Instant::now();
                        }
                    },
                )?;
                if cancelled.load(Ordering::Relaxed) {
                    return Err(io::Error::other(
                        "dashboard stopped before the scan finished",
                    ));
                }
                let earlier = history::load(&reports_dir)?;
                history::save(&reports_dir, &scan, |file| {
                    web::write_html(file, &scan, Some(&earlier))
                })?;
                crate::refresh_index(&reports_dir)?;
                Ok((scan, earlier))
            })?;
        self.scan = ScanState {
            worker: Some(worker),
            progress,
            started: Some(Instant::now()),
            finished_after: None,
            error: None,
        };
        Ok(())
    }

    /// Adopts a finished background scan; called before every request is handled.
    fn finish_scan(&mut self) {
        if !self
            .scan
            .worker
            .as_ref()
            .is_some_and(JoinHandle::is_finished)
        {
            return;
        }
        let worker = self.scan.worker.take().expect("checked worker");
        self.scan.finished_after = self.scan.started.map(|started| started.elapsed());
        let result = worker
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("scan worker panicked")));
        match result.and_then(|scan| cleanup::random_id().map(|id| (scan, id))) {
            Ok(((scan, earlier), id)) => {
                self.scan_id = id;
                self.baseline = Some(earlier);
                self.report = Some(scan);
            }
            Err(error) => {
                eprintln!("Dashboard scan did not complete: {error}");
                self.scan.error = Some(error.to_string());
            }
        }
    }

    fn progress(&self) -> Value {
        let progress = self
            .scan
            .progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut found: Vec<_> = progress
            .found
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                progress.finished
                    || *index < progress.top_level_done
                    || progress.current_top_level == Some(*index)
            })
            .collect();
        found.sort_by_key(|(_, item)| std::cmp::Reverse(item.allocated_bytes));
        let elapsed = self
            .scan
            .finished_after
            .or_else(|| self.scan.started.map(|started| started.elapsed()))
            .unwrap_or_default();
        json!({
            "running": self.scan.worker.is_some(),
            "started": self.scan.started.is_some(),
            "finished": progress.finished,
            "error": self.scan.error,
            "elapsed_seconds": elapsed.as_secs(),
            "examined": progress.examined,
            "files": progress.files,
            "allocated_size": format::size(progress.allocated_bytes.into()),
            "top_level_total": progress.top_level_total,
            "top_level_done": progress.top_level_done,
            "found": found.iter().map(|(index, item)| json!({
                "path": ReportPath::from(item.path.as_path()),
                "files": item.files,
                "allocated_size": format::size(item.allocated_bytes.into()),
                "status": if progress.finished || *index < progress.top_level_done { "done" } else { "scanning" },
            })).collect::<Vec<_>>(),
        })
    }

    fn allow_root(&mut self, approval: AllowRoot) -> Result<Value, ApiError> {
        self.require_cleanup()?;
        let (root, _) = crate::scan::resolve_root(&approval.path).map_err(ApiError::cleanup)?;
        if !approval.path.is_absolute() || !root.starts_with(&self.options.root) {
            return Err(ApiError::new(
                400,
                "cleanup roots must be absolute and inside this scan root",
            ));
        }
        cleanup::dashboard_allow_root(&root, &approval.confirmation).map_err(ApiError::cleanup)?;
        self.batch = None;
        self.state()
    }

    fn plan(&mut self, selection: Selection) -> Result<Value, ApiError> {
        self.require_cleanup()?;
        if self.report.is_none() || selection.scan_id != self.scan_id {
            return Err(ApiError::new(
                409,
                "selection is from an old scan; re-scan and select again",
            ));
        }
        if selection.candidate_ids.is_empty() || selection.candidate_ids.len() > MAX_SELECTION {
            return Err(ApiError::new(
                400,
                format!("select between 1 and {MAX_SELECTION} exact cleanup folders"),
            ));
        }
        self.batch = None;
        let roots = self.roots()?;
        let report = self.report.as_ref().expect("checked report");
        let mut selected: Vec<(PathBuf, PathBuf)> = Vec::new();
        for id in selection.candidate_ids {
            let row = report
                .cleanup_candidates
                .get(id)
                .ok_or_else(|| ApiError::new(400, "unknown candidate in this scan"))?;
            let path = cleanup::report_path(&row.path)?;
            let root = action_root(&roots, &path);
            if let Some(reason) = candidate_reason(report, id, &path, root.map(PathBuf::as_path)) {
                return Err(ApiError::new(400, reason));
            }
            if selected
                .iter()
                .any(|(_, other)| path.starts_with(other) || other.starts_with(&path))
            {
                return Err(ApiError::new(
                    400,
                    "duplicate or overlapping cleanup selections",
                ));
            }
            selected.push((root.expect("eligible root").clone(), path));
        }
        let mut items = Vec::new();
        let mut skipped = Vec::new();
        for (root, path) in selected {
            let planned = if root == path {
                cleanup::dashboard_plan_exact(&path)
            } else {
                let relative = path.strip_prefix(&root).expect("candidate below root");
                cleanup::dashboard_plan(&root, relative)
            };
            match planned {
                Ok(item) => items.push(item),
                Err(error) => skipped.push(json!({
                    "path": ReportPath::from(path.as_path()),
                    "message": error.to_string(),
                })),
            }
        }
        if items.is_empty() {
            let message = skipped[0]["message"].as_str().unwrap_or_default();
            return Err(ApiError::new(
                400,
                format!("no selected folder passed the safety checks: {message}"),
            ));
        }
        let batch = Batch {
            id: cleanup::random_id()?,
            items,
        };
        let response = json!({
            "batch_id": batch.id,
            "skipped": skipped,
            "confirmation": TRASH_CONFIRMATION,
            "items": batch.items.iter().map(|item| json!({
                "id": item.id,
                "path": item.path,
                "file_count": item.file_count,
                "allocated_size": format::size(item.allocated_bytes),
                "allocated_bytes": item.allocated_bytes,
                "logical_size": format::size(item.logical_bytes),
                "expires_at": history::format_utc(item.expires_at),
            })).collect::<Vec<_>>(),
        });
        self.batch = Some(batch);
        Ok(response)
    }

    fn require_batch(&self, id: &str) -> Result<&Batch, ApiError> {
        self.batch
            .as_ref()
            .filter(|batch| batch.id == id)
            .ok_or_else(|| {
                ApiError::new(
                    409,
                    "preview expired, cancelled or replaced; create a new preview",
                )
            })
    }

    fn cancel(&mut self, approval: Approval) -> Result<Value, ApiError> {
        self.require_cleanup()?;
        self.require_batch(&approval.batch_id)?;
        let batch = self.batch.take().expect("checked batch");
        for item in batch.items {
            cleanup::dashboard_cancel(&item.id).map_err(ApiError::cleanup)?;
        }
        Ok(json!({"cancelled": true}))
    }

    fn apply(
        &mut self,
        approval: Approval,
        mut move_plan: impl FnMut(&str) -> io::Result<()>,
    ) -> Result<Value, ApiError> {
        self.require_cleanup()?;
        self.require_batch(&approval.batch_id)?;
        if approval.confirmation != TRASH_CONFIRMATION {
            return Err(ApiError::new(
                400,
                "type the exact confirmation shown in this preview",
            ));
        }
        let batch = self.batch.take().expect("checked batch");
        let outcomes = batch.items.into_iter().map(|item| {
            if self.cancelled.load(Ordering::Relaxed) {
                return json!({"path": item.path, "status": "cancelled", "message": "Service stopped before this item's cleanup began."});
            }
            match move_plan(&item.id) {
                Ok(()) => json!({"path": item.path, "status": "succeeded", "message": "Moved to Trash; this does not guarantee freed space."}),
                Err(error) => {
                    eprintln!("Dashboard cleanup did not complete: {error}");
                    json!({"path": item.path, "status": "failed", "message": error.to_string()})
                }
            }
        }).collect::<Vec<_>>();
        // The old inventory cannot authorize another action after any apply attempt.
        self.report = None;
        self.scan_id.clear();
        self.outcomes = outcomes;
        Ok(json!({"outcomes": self.outcomes, "rescan_required": true}))
    }
}

fn action_root<'a>(roots: &'a [PathBuf], path: &Path) -> Option<&'a PathBuf> {
    roots
        .iter()
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count())
}

fn candidate_reason(
    report: &Report,
    id: usize,
    path: &Path,
    root: Option<&Path>,
) -> Option<&'static str> {
    let row = &report.cleanup_candidates[id];
    if !matches!(report.scan_status, ScanStatus::Complete) {
        return Some("Cleanup requires a complete scan; resolve scan errors first.");
    }
    if row.cleanup.tier != CleanupTier::CleanFirst
        || !matches!(row.cleanup.category, "cache" | "dev_artifact")
    {
        return Some("This is not a supported cache/build cleanup folder.");
    }
    if cleanup::dashboard_tool_managed(path) {
        return Some(
            "Managed by its own tool inside protected app data; use its cleanup command instead of Trash.",
        );
    }
    if row.totals.has_unscanned_descendants {
        return Some("This folder has excluded or unscanned descendants.");
    }
    if root.is_none() {
        return Some(NEEDS_ROOT);
    }
    None
}

const NEEDS_ROOT: &str =
    "Approve a cleanup root containing this folder (or the folder itself) first.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_outcomes_preserve_partial_failures_and_cannot_be_replayed() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().canonicalize().unwrap();
        let metadata = fs::metadata(&root).unwrap();
        let id = "test-batch";
        let items = ["first", "second"]
            .into_iter()
            .map(|name| PlanInfo {
                id: name.into(),
                path: root.join(name).as_path().into(),
                file_count: 1,
                logical_bytes: 1,
                allocated_bytes: 4096,
                expires_at: u64::MAX,
            })
            .collect();
        let mut dashboard = Dashboard {
            options: Options {
                root,
                scan: ScanOptions::with_limit(20),
                reports_dir: parent.path().join("reports"),
                port: 0,
                enable_cleanup: true,
            },
            root_identity: (metadata.dev(), metadata.ino()),
            report: None,
            baseline: None,
            scan_id: "old-scan".into(),
            batch: Some(Batch {
                id: id.into(),
                items,
            }),
            outcomes: Vec::new(),
            cancelled: Arc::new(AtomicBool::new(false)),
            scan: ScanState::default(),
        };
        let approval = || Approval {
            batch_id: id.into(),
            confirmation: TRASH_CONFIRMATION.into(),
        };
        let mut calls = Vec::new();
        let result = dashboard
            .apply(approval(), |plan| {
                calls.push(plan.to_owned());
                if plan == "second" {
                    return Err(io::Error::other("Trash failed for this item"));
                }
                Ok(())
            })
            .unwrap_or_else(|error| panic!("{}", error.message));
        assert_eq!(calls, ["first", "second"]);
        assert_eq!(result["outcomes"][0]["status"], "succeeded");
        assert_eq!(result["outcomes"][1]["status"], "failed");
        assert_eq!(
            result["outcomes"][1]["message"],
            "Trash failed for this item"
        );
        assert_eq!(dashboard.scan_id, "");
        assert!(dashboard.batch.is_none());
        let replay = dashboard.apply(approval(), |_| panic!("batch replay reached execution"));
        assert_eq!(replay.err().unwrap().status, 409);

        dashboard.batch = Some(Batch {
            id: id.into(),
            items: vec![PlanInfo {
                id: "unstarted".into(),
                path: parent.path().join("unstarted").as_path().into(),
                file_count: 1,
                logical_bytes: 1,
                allocated_bytes: 4096,
                expires_at: u64::MAX,
            }],
        });
        dashboard.cancelled.store(true, Ordering::Relaxed);
        let result = dashboard
            .apply(approval(), |_| {
                panic!("stopped service began another cleanup")
            })
            .unwrap_or_else(|error| panic!("{}", error.message));
        assert_eq!(result["outcomes"][0]["status"], "cancelled");
    }
}
