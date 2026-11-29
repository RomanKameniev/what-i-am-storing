# Usage reference

Detailed behavior of every command. For installation see
[SETUP.md](../SETUP.md); for screenshots of each output see
[samples/](../samples/README.md); for the design and safety rules see
[DESIGN.md](DESIGN.md).

Examples use `what-i-am-storing` (installed with `cargo install --locked --path .`);
from the repository you can use `./target/release/what-i-am-storing` instead.

## Scan options

```sh
what-i-am-storing scan "$HOME/Downloads"
what-i-am-storing scan "$HOME/Downloads" \
  --sort priority --min-age-days 90 --min-bytes 104857600 --limit 50 --output json
```

The second command lists files with at least 100 MiB allocated and at least 90
days of known activity age.

- `--sort priority` (default) orders files and folders by **cleanup tier
  first**, then by **allocated bytes multiplied by (1 + activity age in days,
  capped at 365)**. Unknown age scores zero. Ties use size, age, then path.
  Tiers: **1 clean first** (regenerable developer/cache data such as
  `node_modules`, Docker, build output, package and app caches), **2 use dev
  tools** (simulators, emulators, SDKs, nvm Node versions), **3 review**
  (user and app data), **4 keep/careful** (backups, Git metadata, synced,
  credential and system paths). This space-and-age index is not a percentage
  or an estimate of safe-to-delete bytes. `--sort size` and `--sort age`
  provide alternative file ordering.
- Folder priority is the sum of distinct file scores in its subtree.
  With `--sort size` or `--sort age`, folders are ordered by allocated size.
  Each folder shows file/subfolder counts, potentially stale bytes and file
  counts, unknown-age counts, and skipped/unscanned-descendant warnings.
  `--stale-days` (default 90) controls the stale counters, not the score.
- `--folder-depth 1` displays only immediate child folders, avoiding repeated
  nested rows. This limits the displayed breakdown, not traversal or totals.
- Activity age is the time since the newer of the filesystem's access and
  modification timestamps. If either is missing, zero, or in the future, the
  age is unknown. This is not a last-used date.
- Use repeatable `--exclude 'folder/subfolder'` for paths to skip. Match their
  exact spelling relative to the scan root, including case. The scanner skips
  symlinks, entries on other volumes, and non-regular files. It does not open
  file contents. Provider-managed folders have not been validated; start with
  a local folder rather than a cloud-drive root.
- File filters and `--limit` do not affect scan totals. Use `--min-bytes 0`
  to list files with zero allocated bytes. Each hard-linked file is counted
  once and attributed to the first path visited in sorted traversal. Folder
  totals sum regular files in their subtrees and overlap with their ancestors;
  do not add folder rows together.
- `--output json` includes schema version, paths and names, file timestamps,
  ranking reasons, byte counts, skipped-entry counts, and per-path errors.
  Scan results are not saved automatically. JSON can contain sensitive paths.
- Default text output uses compact tables, grouped counts, short names, and
  review categories instead of repeating full paths and warnings on every row.
  Long cells are shortened with `...`; add `--details` for full paths, individual
  warnings, unknown-age counts, and raw priority indices. A `*` marks folders
  with skipped/unscanned descendants. Table numbers reflect the selected
  ordering, not permission to delete. The Review column shows the tier number
  and category, for example `1 Cache` or `4 Backup`.

## Clean first: developer and cache data

Every scan starts with a **Clean first** section, before the folder and file
tables. It finds the outermost regenerable or tool-managed folder of each kind
and never lists nested matches twice, so its location sizes can be added:

| Kind | Detected as | How to clean (shown in the report) |
| --- | --- | --- |
| Node.js packages | any `node_modules` | delete; `npm`/`pnpm install` restores |
| Docker Desktop / container VM | `Library/Containers/com.docker.docker`, `.colima`, `.orbstack` | `docker system df`, then `docker builder prune` / `docker image prune -a`; never delete the VM disk file |
| npm, pnpm, Yarn, pip, Homebrew caches | `.npm`, `.pnpm-store`, `Library/pnpm/store`, `Library/Caches/{Yarn,pip,Homebrew}` | the tool's own clean command |
| App and tool caches | each child of `Library/Caches` and `.cache` | quit the app, then delete |
| Build output | Rust `target` next to `Cargo.toml`, Gradle `build` next to `build.gradle`, `Pods` next to `Podfile`, `.next`/`.nuxt`/`.turbo`/`.parcel-cache`/`.angular`, `__pycache__`, `.venv`/`venv` with `pyvenv.cfg` | `cargo clean`, `./gradlew clean`, `pod install`, or delete |
| Developer caches | Xcode `DerivedData`, `* DeviceSupport`, CoreSimulator `Caches`, `.gradle/caches`, `.m2/repository`, `.cargo/registry` | delete with the tool stopped |
| Tier 2: tool-managed | CoreSimulator `Devices`, `Library/Android/sdk`, `.android/avd`, `.nvm/versions/node/*` | `xcrun simctl delete unavailable`, Android Studio managers, `nvm uninstall` |

The section shows a per-kind summary (places, on-disk size, files, stale size,
most recent activity) and the largest locations, tier 1 first, then sorted by
size: regenerable data is ranked by how much space it frees, while "Last
active" shows whether a project is still in use. Empty folders are omitted, and
matches inside backup, credential or system paths are never suggested. JSON
exposes `cleanup_groups`, `cleanup_candidates`, `cleanup_candidate_bytes` (tier
1 total) and per-row `cleanup.tier`. Detection is path-based; the tool still
deletes nothing.
- `Ctrl-C` requests cancellation with partial results. Exit status is `0`
  for a complete scan of the selected scope, `1` for a partial scan with
  errors, `130` for cancellation, and `2` for a usage or fatal error.

## Understand Library instead of deleting it

```sh
./target/release/what-i-am-storing scan "$HOME/Library" \
  --folder-depth 1 --sort priority --limit 20
./target/release/what-i-am-storing scan "$HOME/Library/Caches" \
  --folder-depth 2 --sort priority --limit 20
```

Inspect a large child by scanning that exact folder again. A folder's stale
byte count is an inventory subtotal, **not** an amount approved for cleanup.
Counts cover observed distinct regular files; skipped or inaccessible
descendants can make a subtree incomplete.

Warnings use path-based heuristics, not inspection of file contents. Their
tier orders the ranking, but never authorizes deletion. Caches may be regenerable, but should be cleaned through
their owning apps. Docker/app state can contain valuable volumes or databases;
simulator/SDK data should be removed through developer tools. Backups require
retention and restore-point review. Synced paths need provider-controlled
local-copy release, not ordinary deletion. Even a high rank is not permission
to delete a folder or its children.

Scan JSON uses **schema version 3** (tiers, newest activity age, cleanup
candidates and groups).
Cloud discovery has its own version 1 schema. No automatic actions are available.

## Scan from an agent with MCP

```sh
what-i-am-storing mcp serve --stdio --root /absolute/path/to/folder
```

This command is launched by an MCP client, not used as an interactive
terminal command. See the [client configuration examples](../SETUP.md#connect-a-local-mcp-client).
It exposes only `scan_storage`. It uses the same scanner and default ranking
as `scan --output json` and accepts no path arguments. A single optional
integer argument, `limit` (0–100, default 20), caps rows in each ranked list
and in the error list. It does not limit traversal or change totals.

The tool returns `structuredContent` with `report` (scan schema v3) and
`error_count` (the total number of scan errors, including omitted rows).
The result includes the same JSON as text for clients that do not use
structured results. Check `report.scan_status` before interpreting totals:
permission failures produce `partial`, while an invalid root or inability to
start the scan produces an explicit error. Each server runs one scan at a
time. A client can cancel an in-flight call; no reports are saved.

## Open an offline HTML statistics report

```sh
umask 077
./target/release/what-i-am-storing scan "$HOME/Library" \
  --folder-depth 1 --sort priority --limit 100 --output html > "$TMPDIR/library-report.html"
open "$TMPDIR/library-report.html"
```

The HTML file is self-contained: no server, external scripts/styles, analytics,
or network access. It provides summary cards, folder/file tables, local search
and sorting, and keyboard-accessible expandable full paths and review notes.
On narrow screens, tables scroll inside their own regions. Without JavaScript,
the statistics, rows, and expandable details still work.

Search/sorting cover **only the included rows** from `--limit`, filters, and
folder depth; summary totals cover the entire scanned scope. "Scan #" preserves
the original export order even after browser sorting. Raw scores are in details,
not prominent table cells. Nested folder totals overlap; stale bytes are not
guaranteed recoverable space.

Export outside the scanned folder so shell redirection does not add the report
itself to the inventory. Reports include potentially sensitive local paths;
restrict permissions and share them deliberately. A partial/cancelled scan
still exports its observed data and visible errors while returning a nonzero
exit code. Invalid input returns an error rather than a report.

Cloud discovery supports the same HTML format:

```sh
./target/release/what-i-am-storing cloud scan --output html > "$TMPDIR/cloud-report.html"
open "$TMPDIR/cloud-report.html"
```

Cloud reports still show quota as unknown; the UI does not add authentication,
account verification, upload, or deletion capabilities.

## Save reports and track cleanup progress

```sh
./target/release/what-i-am-storing scan "$HOME" --folder-depth 2 --save
# ...clean something, then scan the same folder again
./target/release/what-i-am-storing scan "$HOME" --folder-depth 2 --save
./target/release/what-i-am-storing history
open reports/index.html
```

`--save` keeps the normal stdout output and also writes into `--reports-dir`
(default `./reports`, gitignored):

```text
reports/
  2026-11-29-14-18-48-proj.html   # one full HTML report per saved scan
  history.jsonl                   # one JSON line per saved scan (the analysis log)
  index.html                      # progress dashboard linking every report
```

Each saved HTML report links to the history dashboard and the previous saved
scan of the **same folder**. When both scans are complete, it shows before
and after totals and the change for on-disk and clean-first bytes. Use the
same exclusion rules before and after cleanup. The report flags changed or
unrecorded rules; scanned differences are not proof of space freed on the
volume, and moving files to Trash may not free space.

`history.jsonl` stores only a summary per scan (entry schema v1): time, root,
scan status, report file name, on-disk/stale/clean-first totals, sizes per
cleanup kind, and up to 10 top clean-first locations with paths. New entries
also record scan exclusions. `history` prints the runs as a table
(`--output json|html`, `--limit N`); unreadable log lines are skipped with a
warning and exit code 1, never silently dropped.

The folder is created with mode `0700` and files with `0600` because reports
and the log contain private paths. Delete the folder to purge history.

## Run commands from the local dashboard

```sh
./target/release/what-i-am-storing serve "$HOME" \
  --folder-depth 2 --limit 100 --enable-cleanup
```

Open the exact `http://127.0.0.1:PORT/#SESSION_TOKEN` URL printed by the CLI.
The port is chosen automatically (`--port N` selects one). Keep the service
running; stop it with Ctrl-C. The URL grants access to this local session:
do not share it. The dashboard removes the token from the browser address
and retains it only for the browser session.

1. Click **Re-scan and save report**. The root and scan flags are fixed at
   startup; the browser cannot supply a different scan root or shell command.
   Re-scans use the same exclusions and `--reports-dir` (default `reports`),
   saving offline reports and updating the history dashboard.
   While the scan runs, a progress bar shows how many of the scan root's
   top-level items are finished, with running entry, file and on-disk totals.
   Every finished item and the one being scanned are listed largest first in
   a scrollable list. The full report replaces the progress panel when the scan has been
   saved. Reloading the page resumes the progress view; only one scan runs at
   a time. Progress counts items, not bytes, so one large folder can hold
   the bar still for a while.
2. Expand **Approve a bounded cleanup root**, enter an absolute parent path
   inside the scan root, and type `ALLOW`. This uses the same persistent
   allowlist as the CLI. Whole-home, whole-volume and protected roots are refused.
   Existing approved roots are listed; revoke them with `cleanup revoke-root`.
   Candidate checkboxes stay disabled until an approved root contains them.
   Each locked folder has an **Approve parent folder…** button that fills in
   its parent folder and opens this form; you still review it and type `ALLOW`.
   When the parent cannot be approved (for example `~/.npm` or `~/.gradle`
   directly under home), the button reads **Approve this folder…** and
   approves only that exact folder.
3. Select up to 200 exact recognized cache/build folders. The dashboard
   lists every cleanup candidate (not just `--limit`), sorted largest first
   by default; sort by kind or path, filter by kind (for example only
   `Node.js packages`), then use **Select all eligible shown** or **Clear
   selection**. The selected total is shown. Unsupported folders and
   excluded/unscanned subtrees are disabled; a complete scan is required.
   Tool-managed stores inside protected app data, such as the pnpm store in
   `~/Library/pnpm`, are never moved to Trash; the row shows the tool's own
   cleanup command (`pnpm store prune`). With `--enable-cleanup`, this
   selectable list replaces the report's read-only cleanup tables, so each
   location appears once, with its guidance. The Folders table in the report can
   show both `node_modules` and its packages as "Clean first"; that is
   informational, and the cleanup list never contains nested duplicates.
4. Click **Preview selected folders**. Each immutable plan shows its exact
   path, counts, estimated bytes, destination and 15-minute expiry. Folders
   that fail safety checks (hard links, symlinks, changed contents) are listed
   under **Skipped by safety checks** and are not part of the plan; the rest
   remain previewable. Large selections can take a while to snapshot. Quit
   owning apps first. No files are moved during preview.
5. Type `TRASH` and choose **Move
   previewed folders to Trash**. Approval covers only that session's current
   batch. The core rechecks each plan, filesystem identity, policy and subtree
   before acting. Outcomes are shown per folder, including partial failures.
6. Re-scan to refresh the inventory and saved progress. Moving to Trash does
   not confirm freed volume space. The dashboard never empties Trash.

Changing selections, cancelling, re-scanning or approving a root invalidates
the current UI preview. An apply attempt consumes the UI batch even if some
items fail; retry requires a new scan and preview. Explicit cancellation and
reported Trash outcomes use the private CLI action journal. Outcomes remain
available across page reloads while this service session is running.

Without `--enable-cleanup`, only read-only re-scans are enabled. Cleanup
controls are **experimental** because the native path-based Trash handoff
still has the replacement race described below; they are not the final
race-resistant cleanup release. Never clean folders another process is changing.
The service binds only IPv4 loopback, authenticates private data and commands,
requires same-origin approval for writes, rejects arbitrary command execution,
and limits command bodies to 16 KiB. There are no remote assets or uploads.
Offline saved HTML stays read-only and cannot connect itself to this service.

## Preview and move a cleanup candidate to Trash

Cleanup is a separate interactive operation; scanning, saved reports, and MCP
remain read-only. First allow a bounded action root. Do not allow your home
folder, a volume root, or a broad parent:

```sh
what-i-am-storing cleanup allow-root "$HOME/Library/Caches"
what-i-am-storing cleanup list-roots
```

Allowing a root requires typing `ALLOW`. Then create a persisted preview plan
for one recognized regenerable folder beneath it:

```sh
what-i-am-storing cleanup plan "$HOME/Library/Caches" --item "example"
```

The plan reports the exact folder, observed file count, logical bytes, and
allocated-byte estimate. It is bound to the action policy and observed subtree
metadata, is stored privately, and expires after 15 minutes. Apply it by
copying its ID from the plan output:

```sh
what-i-am-storing cleanup apply PLAN_ID
```

The apply command prints the preview again and asks you to type `TRASH PLAN_ID`
exactly. Any other input cancels without moving files. Before and after
approval, the command rechecks the plan, allowlist revision, root identity, and
observed subtree; stale plans and plans already used are rejected. Changing
the allowlist invalidates outstanding plans. Revoke a root with
`what-i-am-storing cleanup revoke-root "$HOME/Library/Caches"`; revocation
requires typing `REVOKE`.

All policy, plan, and apply commands require an interactive terminal; listing
roots does not. Only recognized tier-1 cache/build-artifact folders are
eligible. System, backup, credential, synced, container, developer-managed,
and app-state locations are not eligible. Symlinks, cross-volume entries,
hard-linked files, special files, nested Git metadata, and unreadable/incomplete
trees are refused. Use the owning tool for candidates such as Docker data or
developer-managed simulators; those do not become eligible because they rank
highly.

The selected folder is moved to the operating system Trash, which may not free
space until Trash is emptied. The tool never empties Trash or permanently
removes files. Restore through Finder where supported; in-app restore is not
available. Each approved apply is recorded in the private
`~/Library/Application Support/what-i-am-storing/cleanup/actions.jsonl` journal.
It stores one `started` record before the Trash handoff and a `succeeded` or
`failed` record afterward. A cancelled confirmation is recorded as
`cancelled`. Paths are stored as lossless hexadecimal bytes. A `started` record
without a later outcome means the process stopped during the handoff; review the
item in Finder before taking further action. The journal tracks outcomes, not
the Trash destination, so it is not an in-app restore mechanism. An incomplete
final journal line blocks later cleanup attempts rather than being silently
discarded; preserve and inspect the journal before repairing it.

The offline HTML report still cannot execute cleanup actions. The OS Trash API
accepts paths, so the final recheck cannot eliminate a concurrent replacement
race between recheck and handoff. Treat the preview as a point-in-time review
and do not run cleanup on folders being changed by another process.

## Discover local cloud-drive roots

```sh
./target/release/what-i-am-storing cloud scan
./target/release/what-i-am-storing cloud scan --home "$HOME" --output json
```

Discovery checks conventional iCloud Drive, Google Drive, Dropbox, OneDrive,
Box, and pCloud folders, plus immediate directories in `Library/CloudStorage`.
Results describe **local-directory hints**, not verified accounts; unknown
provider names are kept as unknown. It does not recursively inventory sync
folders, read account credentials, contact providers, or upload anything.
Symlinks are not followed, including intermediate discovery components;
inaccessible locations produce explicit partial-scan errors.

Cloud `capacity_bytes`, `used_bytes`, and `available_bytes` are `null`, with
`quota_status: "unknown"` and `transfer_ready: false`. Local disk free space
cannot stand in for cloud quota. Authenticated quota APIs are intentionally
deferred; use the provider's own account/storage UI for now. Custom sync roots
or accounts without conventional local folders may not be detected.
