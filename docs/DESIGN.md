# Design and safety

Why the tool works the way it does, what it will and will not do, and how the
planned cleanup, cloud and agent features are meant to stay safe. For
day-to-day use see [USAGE.md](USAGE.md).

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
| Dashboard | Offline HTML and experimental localhost UI available | Summary stats, searchable/sortable exported tables, and expandable paths/warnings. Localhost adds re-scan/save, exact-folder selection and opt-in preview/approval controls. Terminal navigation remains planned. |
| Safe cleanup | CLI policy, plan/apply, journal and experimental localhost adapter available | Persistently allow bounded action roots, create private 15-minute plans, approve exact regenerable folders, and journal cancellation and reported Trash outcomes. Restore and race-resistant native execution remain planned. |
| Cloud assistance | Discovery available | Detect likely local sync roots. Account verification, cloud quota, and offloading/transfers remain planned. |
| Agent integration | Read-only scan available | Local stdio MCP server with a structured, row-limited report. Non-MCP agents can read the CLI's JSON output. |

macOS is the proposed first supported platform because it is the repository's
original target. The localhost web adapter is experimental; other operating systems,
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

- Scans and saved reports are read-only by default. Cleanup requires local
  approval through the interactive CLI or an explicitly enabled localhost
  dashboard; no automatic cleanup or upload.
- Cleanup requires an explicit persistent action-root allowlist and exact
  root-relative candidate. Plans are private, immutable, expire after 15
  minutes, and bind approval to a policy revision and observed subtree.
  Changing the allowlist invalidates outstanding plans. Only recognized
  cache/build-artifact folders are accepted.
- It refuses known protected categories, cloud paths, symlinks, cross-volume
  entries, hard-linked files, special files, and incomplete subtrees. It
  snapshots observed metadata for preview and rechecks it after approval.
- The native Trash API accepts a path, leaving a narrow replacement race
  between final metadata recheck and OS handoff. The current CLI actions are
  not the final race-resistant boundary required for the cleanup release.
  Dashboard cleanup is experimental and requires `serve --enable-cleanup`;
  it does not broaden eligible data beyond the existing cache/build policy.
- The initial action uses the operating-system Trash. It never empties Trash or
  permanently removes data. A private action journal records plan starts,
  cancellation, and reported Trash outcomes. Restore is through Finder where
  supported; no in-app restore is available yet.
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
The MCP server does not use the network, but a connected remote-model client
may send tool results to its model. Configure only folders whose metadata you
are comfortable sharing with that client.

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
src/mcp.rs             stdio MCP and read-only scan tool
src/scan.rs            traversal, totals, folders/files, cleanup candidates (schema v3)
src/ranking.rs         categories, cleanup tiers, candidate detection, score
src/cloud.rs           local cloud-drive root discovery
src/history.rs         reports folder, history.jsonl log, atomic index refresh
src/dashboard.rs       authenticated loopback dashboard, scan/plan/approval adapters
src/format.rs          shared size/age/path/change formatting
src/text.rs            terminal tables
src/web/mod.rs         shared HTML helpers and escaping
src/web/scan.rs        scan report page
src/web/cloud.rs       cloud report page
src/web/history.rs     progress dashboard (index.html)
src/web/template.html  offline CSS/JS shell
```

The CLI uses `clap`, `serde`, and standard filesystem metadata. The MCP adapter
uses the official Rust SDK, `rmcp`. Local SQLite storage is planned for
completed/partial scans and will persist metadata, not file contents, with
retention and purge controls. Cleanup outcomes are currently appended to a
private `actions.jsonl` journal.

### CLI workflows

```sh
# Current local cleanup flow; the action root must first be allowlisted
what-i-am-storing cleanup plan "$HOME/Library/Caches" --item "example"
what-i-am-storing cleanup apply "$PLAN_ID"

# Planned saved-report workflows
what-i-am-storing report --scan "$SCAN_ID" --sort priority --limit 50
what-i-am-storing dashboard --scan "$SCAN_ID"

# Cloud discovery is available; planning below is not yet implemented
what-i-am-storing cloud plan --scan "$SCAN_ID" --item "$ITEM_ID" --destination "$DESTINATION_ID"
```

Cleanup plans are private, expire after 15 minutes, and are single-use. Saved
reports will add stable IDs and pagination. Future interactive confirmations
will be local; unattended commands will fail when approval is required.

### MCP connection

A client launches `mcp serve --stdio --root <absolute-folder>`. The server
uses the configured root and the scanner's symlink and volume rules; the agent
cannot choose a path, run a shell command, or save a report through the tool.
This is not an OS sandbox. Choose a trusted local scan root.
Stdout is reserved for protocol messages and startup errors go to stderr.
See the [setup guide](../SETUP.md#connect-a-local-mcp-client) for client examples.

Status, report pagination, progress notifications, and cloud discovery are
future MCP tools or capabilities. Later action tools must consume plans
approved through a trusted local workflow; MCP annotations or client
confirmation alone are not authorization.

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

## Technical references

- [Apple: free up storage space on Mac](https://support.apple.com/en-us/102624)
- [Apple: optimize storage space](https://support.apple.com/guide/mac-help/optimize-storage-space-sysp4ee93ca4/mac)
- [Apple: about Apple File System](https://developer.apple.com/documentation/foundation/file_system/about_apple_file_system)
- [Official Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk)
- [MCP: connecting local servers](https://modelcontextprotocol.io/docs/develop/connect-local-servers)
