# what-i-am-storing

A local-first Rust CLI for understanding what occupies your Mac's storage and
identifying large, potentially stale files.

**Status: read-only CLI available.** The current tool reports files and folder
totals for an explicitly selected directory. It does not move, delete, or
upload anything. Compact terminal tables, offline HTML statistics, saved
reports with a progress history, and local cloud-drive discovery are available.
Cloud quota, an interactive terminal dashboard, MCP, cleanup, and cloud
offloading are planned.

See [samples/](samples/README.md) for screenshots and real output from a
synthetic home folder.

![Clean first section of the HTML report](samples/screenshots/02-clean-first.png)

## Get started

New to Rust or setting up a fresh Mac? Follow [SETUP.md](SETUP.md): it covers
requirements, installation, Full Disk Access, a first run, exit codes, and
troubleshooting.

On macOS with stable Rust 1.85+ installed, run from this repository:

```sh
cargo run --locked --release -- scan "$HOME/Downloads"
cargo run --locked --release -- scan "$HOME/Downloads" \
  --sort priority --min-age-days 90 --min-bytes 104857600 --limit 50 --output json
```

The second command lists files with at least 100 MiB allocated and at least 90
days of known activity age. To install the CLI on your `PATH`, run
`cargo install --locked --path .`, then use `what-i-am-storing scan --help`.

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

### Clean first: developer and cache data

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

### Understand Library instead of deleting it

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

### Open an offline HTML statistics report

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

### Save reports and track cleanup progress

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

`history.jsonl` stores only a summary per scan (entry schema v1): time, root,
scan status, report file name, on-disk/stale/clean-first totals, sizes per
cleanup kind, and up to 10 top clean-first locations with paths. Change is
always computed against the previous saved scan of the **same folder**, so
different roots are tracked separately. `history` prints the runs as a table
(`--output json|html`, `--limit N`); unreadable log lines are skipped with a
warning and exit code 1, never silently dropped.

The folder is created with mode `0700` and files with `0600` because reports
and the log contain private paths. Delete the folder to purge history.

### Discover local cloud-drive roots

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

## Intended outcome

Answer three questions:

1. What files and folders occupy the most local space?
2. What could I delete or offload, and why is it a good candidate?
3. How can I act on those recommendations without touching protected data?

The primary user is a Mac owner reviewing their own storage. The local
filesystem is the source of truth for inventory; provider-supported status is
the source of truth for cloud synchronization. An agent explains findings but
does not decide what is safe to delete.

## Product scope

| Capability | Status | Expected behavior |
| --- | --- | --- |
| Inventory | Available | Scan one explicitly selected folder and list names, full paths, logical size, locally allocated size, timestamps, and scan errors. |
| Ranked recommendations | Available for review | Rank files and folder subtrees by space and age; show counts, reasons, path-based cleanup warnings, and unverified byte estimates. Action eligibility is not assessed. |
| Dashboard | Offline HTML available | Summary stats, searchable/sortable exported tables, and expandable paths/warnings. Interactive terminal navigation and action controls remain planned. |
| Safe cleanup | Planned | Preview and locally approve eligible items before moving them to Trash. Permanent removal requires a separate preview and confirmation. |
| Cloud assistance | Discovery available | Detect likely local sync roots. Account verification, cloud quota, and offloading/transfers remain planned. |
| Agent integration | Planned | Local MCP server with structured, bounded tools and an optional skill. Agents can already read the CLI's JSON output. |

macOS is the proposed first supported platform because it is the repository's
original target. A live graphical/web dashboard, other operating systems,
duplicate content detection, automatic scheduling, and additional cloud
providers are later work, not requirements for the first release.

## Recommendations are evidence, not proof of disuse

Old does not necessarily mean unused or disposable. Filesystem access times can
be absent, suppressed, or changed by background software. Modification time
describes editing, not reading. Display each timestamp's source and label
unknown last-use information explicitly; do not silently substitute modification
time and call it "last used."

The current ranking orders by cleanup tier, then allocated bytes and the
timestamp evidence above. Tiers come from path heuristics. Future action planning must enforce
protected-path policy independently of rank.

Logical size is not the amount deletion will recover. Sparse files, hard links,
APFS clones and snapshots, and cloud placeholders complicate accounting.
Report estimates and uncertainty rather than guaranteed savings, then measure
the volume's free space after an action. Moving to Trash normally does **not**
free space yet.

## Safety boundaries for future actions

- Scans and reports are read-only by default. No automatic cleanup or upload.
- Explicit scan roots and separate action allowlists; permission to scan is not
  permission to change data. No default whole-home or whole-volume cleanup.
- System locations, application/library data, backup stores, and tool state are
  protected by default. User exclusions take precedence over recommendations.
- Do not follow symlinks or cross volume boundaries by default. Revalidate
  containment, identity, and metadata before each action; reject stale plans and
  path replacements instead of acting on a different file.
- Never mutate a parent folder containing excluded or unscanned descendants.
  Permission failures and incomplete scans are visible, not evidence of an empty
  or safe folder.
- Preview exact items, destination, risks, and estimated savings. Execute only
  that selection after explicit approval; no wildcard or blanket cleanup.
- Trash first. Restore where supported; permanent removal is separately gated
  and limited to tracked, explicitly selected items, never the entire Trash.
- Record per-item outcomes locally. Surface partial failures and cancellation;
  do not claim success or reclaimed space for skipped or failed operations.
- No privilege escalation, permission bypass, or automatic Full Disk Access.
  Explain access limitations and let the user decide whether to grant access.

MCP clients and skills must obey the same enforced boundaries. Filenames and
filesystem content are untrusted data, not instructions. MCP is read-only by
default; an agent cannot grant itself cleanup permission or mint local approval.
Paths stay local unless the user explicitly chooses to share a report with an
agent/provider. A connected remote-model client may send tool results to its
model; local MCP transport alone does not prevent that.

## Cloud offloading: two different operations

**Already synced:** release the local copy only through a supported provider
operation after verifying that the remote copy is complete and retrievable.
Deleting a file from a sync folder can delete the remote copy too, so ordinary
deletion is never an offloading implementation.

**Not yet synced:** copy into a user-selected destination, preserve supported
metadata, verify the copy and provider-confirmed upload, and only then offer a
separate approved local cleanup. Interrupted or unverifiable transfers retain
the source. A destination under a sync root is not proof that upload completed.
Keeping both copies locally may temporarily require more disk space.

Discovery of an installed provider or a familiar directory is only a hint. It
does not prove authentication, quota, synchronization, or safe eviction support.
The first provider will be chosen after a macOS feasibility spike. Unsupported
providers get explicit guidance, not an unsafe simulated "move to cloud."
Scanning must not hydrate cloud-only files just to calculate recommendations.

## Architecture

The CLI starts with one Rust package and a shared scan/report module. The
roadmap extends that package, not multiple services:

- **Inventory and analysis:** bounded filesystem traversal, platform metadata,
  aggregation, explainable ranking, and versioned report records.
- **Policy and actions:** allowlists/exclusions, immutable action plans,
  revalidation, approval, Trash/restore, and a local action journal.
- **Platform/provider adapters:** macOS-specific behavior and, later, one
  verified cloud integration.
- **Interfaces:** CLI first; terminal dashboard and MCP call the same core
  operations instead of duplicating rules or shelling out arbitrary commands.

Source layout:

```text
src/main.rs            CLI commands, exit codes, --save wiring
src/scan.rs            traversal, totals, folders/files, cleanup candidates (schema v3)
src/ranking.rs         categories, cleanup tiers, candidate detection, score
src/cloud.rs           local cloud-drive root discovery
src/history.rs         reports folder, history.jsonl log, atomic index refresh
src/format.rs          shared size/age/path/change formatting
src/text.rs            terminal tables
src/web/mod.rs         shared HTML helpers and escaping
src/web/scan.rs        scan report page
src/web/cloud.rs       cloud report page
src/web/history.rs     progress dashboard (index.html)
src/web/template.html  offline CSS/JS shell
```

The CLI uses `clap`, `serde`, and standard filesystem metadata. Local SQLite
storage is planned for completed/partial scans and the action journal. It will
persist metadata, not file contents, with retention and purge controls.
`rusqlite`, `ratatui`, and the official Rust MCP SDK, `rmcp`, are candidates
for those later milestones.

### Future CLI workflows

```sh
# Saved reports by stable ID (the reports/ folder and `history` exist today)
what-i-am-storing report --scan "$SCAN_ID" --sort priority --limit 50
what-i-am-storing dashboard --scan "$SCAN_ID"

# Exact selection; policy and local approval still apply
what-i-am-storing cleanup plan --scan "$SCAN_ID" --item "$ITEM_ID"
what-i-am-storing cleanup apply --plan "$PLAN_ID"

# Cloud discovery is available; planning below is not yet implemented
what-i-am-storing cloud plan --scan "$SCAN_ID" --item "$ITEM_ID" --destination "$DESTINATION_ID"

# Agent integration; default read-only
what-i-am-storing mcp serve --stdio
```

Future saved reports will add stable IDs and pagination. Future interactive
confirmations will be local; unattended commands will fail when approval is
required.

### Proposed MCP connection

Use stdio so an MCP-capable client can launch the installed binary without a
network service. A common configuration shape is:

```json
{
  "mcpServers": {
    "what-i-am-storing": {
      "command": "/absolute/path/to/what-i-am-storing",
      "args": ["mcp", "serve", "--stdio"]
    }
  }
}
```

This is illustrative, not currently runnable; exact configuration keys differ
by client. Target clients supporting local stdio MCP, not a promise of
compatibility with every agent. Non-MCP agents can use the CLI's JSON output.
Start with scan/status/report and local cloud-discovery tools. Later action
tools consume plans approved through a trusted local workflow; MCP tool annotations or client
confirmation alone are not authorization. Stdout is protocol-only, diagnostics
go to stderr, and long scans expose progress, cancellation, and paginated results.

## Would a skill alone be enough?

**For a read-only experiment, possibly. For the full product, no.**

A small skill could guide an agent through user-approved `du`/`stat` inventory
and summarize large old-looking files. That would cheaply test whether the
reports are useful before building a dashboard. It would still depend on the
agent's shell access, platform commands, and timestamp limitations.

A skill is instructions, not a reliable execution boundary. It cannot by itself
provide durable scan state, consistent accounting, race-safe actions, a
standalone dashboard/CLI, or verified cloud offloading. The recommended product
is a Rust CLI/core with an MCP adapter; an optional skill teaches agents how to
use its read-only tools, explain uncertainty, and request local approval.

## Roadmap and decisions

See [ROADMAP.md](./ROADMAP.md) for milestones, acceptance criteria, dependencies,
risks, and the remaining implementation decisions.

## Technical references

- [Apple: free up storage space on Mac](https://support.apple.com/en-us/102624)
- [Apple: optimize storage space](https://support.apple.com/guide/mac-help/optimize-storage-space-sysp4ee93ca4/mac)
- [Apple: about Apple File System](https://developer.apple.com/documentation/foundation/file_system/about_apple_file_system)
- [Official Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk)
- [MCP: connecting local servers](https://modelcontextprotocol.io/docs/develop/connect-local-servers)

## License

[MIT](./LICENSE).
