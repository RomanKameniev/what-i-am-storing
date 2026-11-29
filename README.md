# what-i-am-storing

A planned local-first Rust tool for understanding what occupies your Mac's
storage, identifying large and potentially stale files, and safely recovering
space.

**Status: planning only.** This repository currently contains documentation and
an MIT license, not a working scanner, CLI, dashboard, MCP server, or skill.
Commands and configuration below describe the proposed interface.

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

| Capability | Expected behavior |
| --- | --- |
| Inventory | Scan explicitly selected folders and list names, full paths, logical size, locally allocated size, timestamps, and scan errors. |
| Ranked recommendations | Rank large, apparently stale candidates with a visible reason, confidence, risk, and estimated reclaimable bytes. |
| Dashboard | A terminal dashboard with sorting, filtering, folder drill-down, selection, and keyboard-accessible action controls. The CLI remains sufficient for every workflow. |
| Safe cleanup | Preview an exact selection, confirm it locally, and move eligible items to Trash inside configured boundaries. Permanent removal requires a separate preview and confirmation. |
| Cloud assistance | Discover likely local cloud-drive roots, confirm them with the user, and distinguish offloading existing synced data from transferring new data. |
| Agent integration | A local MCP server with structured results and bounded tools, plus an optional skill describing how to use them. |

macOS is the proposed first supported platform because it is the repository's
original target. A graphical/web dashboard, other operating systems, duplicate
content detection, automatic scheduling, and additional cloud providers are
later work, not requirements for the first release.

## Recommendations are evidence, not proof of disuse

Old does not necessarily mean unused or disposable. Filesystem access times can
be absent, suppressed, or changed by background software. Modification time
describes editing, not reading. Display each timestamp's source and label
unknown last-use information explicitly; do not silently substitute modification
time and call it "last used."

The proposed ranking considers locally allocated bytes, age evidence and its
confidence, and recovery risk. Protected paths are excluded from actions, not
merely given a low score. A recommendation always explains its inputs; users can
also sort directly by size or age. Directory totals must not double-count
selected descendants.

Logical size is not the amount deletion will recover. Sparse files, hard links,
APFS clones and snapshots, and cloud placeholders complicate accounting.
Report estimates and uncertainty rather than guaranteed savings, then measure
the volume's free space after an action. Moving to Trash normally does **not**
free space yet.

## Safety boundaries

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

## Proposed architecture

Start with one Rust package and shared internal modules, not multiple services:

- **Inventory and analysis:** bounded filesystem traversal, platform metadata,
  aggregation, explainable ranking, and versioned report records.
- **Policy and actions:** allowlists/exclusions, immutable action plans,
  revalidation, approval, Trash/restore, and a local action journal.
- **Platform/provider adapters:** macOS-specific behavior and, later, one
  verified cloud integration.
- **Interfaces:** CLI first; terminal dashboard and MCP call the same core
  operations instead of duplicating rules or shelling out arbitrary commands.

Use local SQLite for completed/partial scan records and the action journal.
Persist metadata, not file contents; provide retention and purge controls.
Candidate libraries to evaluate include `clap`, `serde`, `rusqlite`, `ratatui`,
and the official Rust MCP SDK, `rmcp`. These are proposals, not installed
dependencies. Keep platform-specific APIs behind small modules and add
dependencies only when a milestone needs them.

### Proposed CLI workflows

```sh
# Read-only inventory and ranked reports
what-i-am-storing scan ~/Downloads --output json
what-i-am-storing report --scan <scan-id> --sort priority --limit 50
what-i-am-storing dashboard --scan <scan-id>

# Exact selection; policy and local approval still apply
what-i-am-storing cleanup plan --scan <scan-id> --item <item-id>
what-i-am-storing cleanup apply --plan <plan-id>

# Discovery is read-only; no implicit upload or deletion
what-i-am-storing cloud list
what-i-am-storing cloud plan --scan <scan-id> --item <item-id> --destination <destination-id>

# Agent integration; default read-only
what-i-am-storing mcp serve --stdio
```

JSON output will be schema-versioned, with stable IDs, pagination, explicit
errors, and scan completeness. Interactive confirmations are local; unattended
commands fail clearly when approval is required.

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
Start with scan/status/report/cloud-discovery tools. Later action tools consume
plans approved through a trusted local workflow; MCP tool annotations or client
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
risks, and the decisions to settle before implementation. Nothing in that
roadmap is implemented yet.

## Technical references

- [Apple: free up storage space on Mac](https://support.apple.com/en-us/102624)
- [Apple: optimize storage space](https://support.apple.com/guide/mac-help/optimize-storage-space-sysp4ee93ca4/mac)
- [Apple: about Apple File System](https://developer.apple.com/documentation/foundation/file_system/about_apple_file_system)
- [Official Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk)
- [MCP: connecting local servers](https://modelcontextprotocol.io/docs/develop/connect-local-servers)

## License

[MIT](./LICENSE).
