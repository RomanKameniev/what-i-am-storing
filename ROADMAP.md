# Creation roadmap

**Status:** the read-only scan/report flow implements live inventory and ranking from
milestones 1 and 2. CLI cleanup now has persistent bounded action-root policy,
private 15-minute plans, plan-bound approval, Trash-first application, and a
private action journal. An experimental localhost dashboard now supports
re-scan/save, bounded-root approval, exact cache/build folder selections,
batch previews, explicit Trash confirmation and per-item outcomes.
Restore tracking, race-resistant dashboard cleanup, retention, pagination, and broader
platform feasibility work remain open.
Compact terminal tables and a self-contained read-only HTML dashboard are
available, as is a local MCP scan tool. Cloud transfer is not implemented.
Local cloud-root discovery is available; account quota is deliberately unknown
pending an authenticated integration.

## Delivery strategy

Keep scanning and reports read-only. The current reversible CLI cleanup is
limited to explicitly selected, recognized regenerable folders; do not broaden
mutation until the race-resistant action boundary is demonstrated. MCP and
dashboards are adapters over that same core. Investigate
cloud behavior early, but ship offloading only after a provider's safety
requirements are demonstrated.

The first analysis MVP is milestones 0-2. The usable local-cleanup release adds
3-5. The full requested scope includes milestone 6 for one verified provider.
Milestone 7 is optional. No calendar estimates are assigned before the platform
and provider feasibility work.

## 0. Validate the workflow and platform assumptions

**Depends on:** nothing.

macOS is the initial target. A minimum supported version, comparison against
macOS Storage, and native cleanup/cloud feasibility still need validation.

Work:

- Confirm macOS-first scope, minimum supported macOS version, initial scan roots,
  protected locations, and whether a terminal dashboard satisfies the requested
  dashboard. A graphical dashboard would be a separate scope decision.
- Compare a representative read-only `du`/`stat` report with macOS Storage
  settings. Use only explicitly approved folders and do not read file contents.
  An optional temporary skill can guide this experiment, but is not required.
- Test metadata behavior for access times, sparse files, hard links, APFS
  clones/snapshots, and cloud placeholders. Identify what is measurable and what
  must stay an estimate or unknown.
- Spike native Trash/restore behavior, filesystem containment/revalidation,
  File Provider permissions, and one possible cloud provider. Do not rely on
  undocumented provider commands as a shipping interface.
- Choose initial size/age thresholds and scoring inputs from sample results.
  These are review filters, not permission to delete.

Acceptance:

- Record the platform target, representative dataset, supported metadata,
  known limitations, and provider feasibility findings in the project docs.
- Validate that reports help identify actionable candidates without calling
  old timestamps proof of disuse.
- If safe cloud-state verification or eviction is unavailable, document the
  blocker and manual fallback before promising automated offloading.

## 1. Establish the Rust CLI and read-only inventory

**Depends on:** the read-only platform decisions in 0. Native cleanup and
provider spikes are not prerequisites for scanning an ordinary local folder.

Live scans have explicit roots, literal exclusions, cancellation, progress,
byte accounting, JSON output, and partial-scan reporting. Provider-managed
directories and final platform support have not been validated.

Work:

- Create one Cargo package with CLI, scanner, platform metadata, policy, and
  report modules. Configure formatting, linting, focused tests, and macOS CI.
- Implement explicit scan roots, exclusions, bounded traversal, cancellation,
  and progress. No symlink traversal or cross-volume scans by default.
- Collect path/name, stable scan item ID, volume/file identity, file type,
  logical and allocated bytes, timestamp sources, link count, and errors.
  Represent non-UTF-8 paths losslessly in machine output and safely for display.
- Keep bundles/app data protected; record inaccessible paths and unknown cloud
  metadata without bypassing permissions or downloading placeholders.
- Add human output and versioned JSON, meaningful exit codes, and help text.

Acceptance:

- Fixture scans return the expected records and byte units; read-only scanning
  does not change contents, names, or materialization of cloud-only files.
- Permission-denied entries, disappearing files, and cancellation produce
  visible partial results with an explicit completeness state.
- Symlink loops and excluded paths cannot expand traversal; mount boundaries
  behave as documented.
- Benchmark a 100,000-entry local fixture on a documented reference Mac, record
  time and peak memory, and set a reproducible performance budget from that
  baseline. The scan reports progress and remains cancellable.

**Initial benchmark:** on macOS 26.7 (Intel Core i7-9750H), the release binary
scanned a temporary tree of 100 folders with 1,000 files each (one 1 GiB sparse
file, the rest empty) in 0.77 seconds and about 71 MiB peak RSS. Reproduce with
`/usr/bin/time -l` and `scan ROOT --output json --min-bytes 0`; fixture creation
is not timed. For this fixture on the same Mac, investigate runs exceeding
2 seconds or 128 MiB. This is a local regression budget, not a claim about
real-world folders or cloud drives. The cancellation smoke test also returned
a valid partial report and exit code 130.

With the expanded scoring/count fields, the same fixture completed in
1.36 seconds at about 80 MiB peak RSS, still within that budget. Sparse-file
accounting, unchanged file access/modification metadata, subtree counts, and
cancellation were rechecked.

## 2. Persist scans and produce explainable rankings

**Depends on:** 1.

Live space-and-age ranking, filtering, directory totals, folder-depth breakdowns,
file/subfolder/stale-space counts, path-based cleanup warnings, cleanup tiers,
a "Clean first" section for regenerable developer/cache data (node_modules,
Docker, build output, package and app caches) with per-kind totals and cleanup
commands, and JSON export are available. Saved scans are available too:
`scan --save` writes a timestamped HTML report plus a `history.jsonl` summary
line into `./reports/`, refreshes a progress dashboard (`index.html`), and
`history` compares each run with the previous scan of the same folder. Persisted IDs, retention, pagination, enforced action eligibility,
and saved folder drill-down remain part of this milestone.

Work:

- Done: JSON-lines scan history with schema versioning, partial/completed
  states and per-kind progress. Remaining: retention and a purge command;
  move to SQLite only if row-level drill-down or querying needs it.
- Aggregate folder sizes without counting the same hard-linked file repeatedly
  within a report scope. Show why clone/snapshot savings remain uncertain.
- Use the deterministic cleanup-tier then space-and-age ordering documented in
  docs/USAGE.md (user decision: developer and cache data ranks first). Keep
  protected candidates out of future action eligibility regardless of rank.
- Future: the dashboard's per-kind cleanup buttons should run the owning tool's
  command (for example `npm cache clean`, `docker builder prune`) only after
  plan preview and local approval.
- Include names, paths, folder drill-down, rank, reason, timestamps with source,
  risk, logical/allocated size, and reclaim estimate confidence in each report.
- Add size/age/risk filters, explicit sorting, pagination, stable IDs, and report
  export. Do not total a selected directory together with its descendants.

Acceptance:

- A controlled fixture with large stale, large recent, small stale, unknown-age,
  and protected items has a documented expected ordering and explanations.
  Updating scoring inputs updates the tests and user-facing explanation.
- Unknown age is displayed as unknown; modification time is never mislabeled
  as last access/use.
- Aggregation and estimates cover hard links, sparse files, overlapping
  selections, cloud-only items, and incomplete subtrees.
- A saved report survives process restart. JSON contract tests cover schema
  version, pagination, partial results, errors, and path encoding.

**Release gate:** a user can identify storage candidates using only the CLI.
No cleanup permissions are needed.

## 3. Add bounded, reversible local cleanup

**Depends on:** 2 and successful native-action feasibility in 0.

**Available CLI workflow:** `cleanup allow-root`, `cleanup plan`, and
`cleanup apply` persist an explicit bounded allowlist, create a private
15-minute plan for one recognized tier-1 cache/build-artifact folder, require
interactive plan-bound approval, recheck observed metadata, and move that
folder to the OS Trash. `cleanup revoke-root` invalidates outstanding plans;
`cleanup list-roots` inspects policy. The private JSONL action journal records
approved starts, cancellations, and Trash success/failure outcomes. Restore is
not implemented. The native Trash API is path-based, so a concurrent
replacement race remains between final
revalidation and the OS handoff; this is a known limitation, not the final
release safety boundary.

Work:

- Done: persist bounded action allowlists separately from scan permissions.
  Scanning a location never grants mutation authority.
- Done: create private, immutable, 15-minute plans for exact item identities;
  bind them to a policy revision and capture observed metadata and totals.
- Done: journal each approved apply before and after the Trash handoff, record
  cancellation and failure outcomes, and leave an unmatched start record if
  the process stops before its result can be written.
- Replace the initial path-based recheck/action boundary with execution that
  closes check-then-act path races using appropriate native/descriptor-based
  operations; reject actions whose safety cannot be established.
- Require trusted local approval bound to a plan; revalidate policy,
  containment, identity, and metadata at execution time.
- Move supported items to native Trash and support restoring tracked items
  without overwriting existing files.
- Offer separately confirmed permanent removal only for exact tracked items
  where native behavior is safely understood. Never empty all Trash or remove
  arbitrary whole-home/volume trees.
- Measure before/after free space, distinguishing estimates, Trash movement,
  actual reclamation, and concurrent changes by other processes.

Acceptance:

- Outside-allowlist items, excluded descendants, protected paths, changed
  policy, stale plans, file replacements, symlink swaps, and overlapping
  selections are refused without affecting unintended data.
- Approval cannot be reused for a changed or expired plan. Noninteractive
  execution without approval fails explicitly.
- Tests use disposable fixtures only. Trash/restore handles naming conflicts,
  partial failure, unsupported volumes, cancellation, and process restart.
- Moving to Trash never reports estimated bytes as already reclaimed. Permanent
  removal requires an independent exact preview/approval and never touches
  unrelated Trash entries.

## 4. Expose the core through local MCP

**Depends on:** 2 for read-only tools; 3 before any action tools.

The first slice is available: the official Rust SDK serves one read-only scan
tool over stdio. The launch configuration pins the root, result rows are
limited, and the tool returns the same versioned inventory and ranking as the
CLI. See [client setup](SETUP.md#connect-a-local-mcp-client). Separate
status/report tools, pagination, progress, and cloud discovery remain open.

Work:

- Extend the stdio server with scan-status, report, and later cloud-discovery
  tools.
- Return typed, schema-versioned, paginated results with identifiers, progress,
  completeness, cancellation, and explicit errors. Keep logs off stdout.
- Add cleanup planning only when milestone 3 exists. Default to read-only;
  any execution tool requires prior trusted local approval of the exact plan.
  Clients cannot change policy or produce their own authorization.
- Publish tested installation/configuration examples for two selected local
  stdio MCP clients and CLI JSON guidance for other agents.
- Document that paths/tool results can leave the machine through a remote-model
  client. Provide scoped/minimized output and explicit sharing guidance.

Acceptance:

- Both selected clients can discover tools, start a scoped scan, retrieve a
  paginated report, and handle cancellation and errors.
- CLI and MCP produce equivalent inventory/ranking results from the same scan.
- Read-only sessions cannot execute cleanup or loosen policy. Unapproved,
  changed, expired, or replayed action requests are rejected.
- Filenames that resemble instructions remain inert data. Requests cannot
  trigger arbitrary shell execution or access outside the configured scope.

## 5. Deliver the terminal dashboard

**Depends on:** 2; action controls depend on 3; cloud controls depend on 6.

An initial presentation slice is available: compact terminal tables with
optional full details, plus `--output html` for storage and cloud reports.
The offline HTML UI includes summary cards, searchable/sortable exported rows,
expandable paths/warnings, explicit errors/unknown values, and responsive
scrollable tables. It is not a live scanner, persisted-report browser, or
cleanup interface. Search and sorting cannot access rows omitted from export.

Separately, `serve` now provides an interactive localhost dashboard with
re-scan/save and opt-in (`--enable-cleanup`) cache/build cleanup controls.
It shares CLI policy, immutable plans, metadata checks and journaling; it
rejects stale/overlapping selections and requires exact batch approval.
This experimental adapter does not satisfy the race-resistant action release
gate. Restore, permanent removal, in-UI scan cancellation, pagination and the
terminal dashboard remain unimplemented.

Work:

- Add a terminal dashboard over saved/current scan records with rank, name,
  path, size, age evidence, risk, and estimated savings columns.
- Support keyboard navigation, sorting/filtering, folder drill-down, selection,
  and clear details. Do not rely on color alone for risk or status.
- Add explicit controls for preview, Trash, restore, and separately confirmed
  permanent removal; show disabled states and their reasons.
- Show progress, unknown-age, partial-scan, empty, permission-denied,
  confirmation, failure, and cancellation states.
- Preserve CLI equivalents for all dashboard operations.

Acceptance:

- A user can scan, find a large stale candidate, inspect the reason, preview
  exact items, confirm eligible cleanup, and see per-item outcomes.
- Selection changes invalidate an earlier preview/approval; UI controls cannot
  bypass policy. Long scans do not freeze navigation or cancellation.
- Narrow terminals, long/non-UTF-8 paths, and large paginated reports remain
  usable. Core flows work entirely by keyboard and are documented.

## 6. Add one verified cloud-provider workflow

**Depends on:** 0 provider spike, 2 inventory, and 3 action safety.
MCP/dashboard integration additionally depends on 4/5 respectively.

Conventional local-root discovery is implemented as `cloud scan`. This is
read-only directory-hint detection, not account verification: quota fields are
unknown and every root is marked not transfer-ready. Authenticated quota APIs
are deferred by the current scope choice. This does not satisfy the full
cloud-workflow release gate below.

Work:

- Discover likely roots using supported platform/provider facilities and ask
  users to confirm mappings. Show authenticated/unknown state and verified
  capabilities; do not treat folder naming as proof.
- For already-synced items, verify remote availability and use only a supported
  local-copy eviction operation. Never substitute sync-folder deletion.
- For new transfers, check destination, quota where available, free staging
  space, collisions, and metadata compatibility. Copy first; preserve the
  source until local-copy integrity and provider-confirmed remote completion
  are verified.
- Persist transfer states so interruption/retry does not overwrite data or
  duplicate cleanup. Require separate local approval before source cleanup.
- Document permissions, account requirements, unsupported metadata, unavailable
  verification, and a manual fallback. Keep credentials out of scan records.

Acceptance:

- A provider-specific integration test confirms that an evicted item remains
  remotely available and can be retrieved. It also checks that the scan itself
  does not hydrate cloud-only items.
- Offline, quota-full, paused sync, interrupted upload, destination conflict,
  source change, and unknown remote state retain the source and report a
  recoverable failure.
- A copied-to-sync-folder item cannot be cleaned up merely because the local
  copy exists. Actual upload verification and exact-plan approval are required.
- The report separates logical size, local allocation, and observed reclaimed
  space. Unsupported providers expose no unsafe eviction/cleanup action.

**Release gate:** the requested cloud workflow works for one named, tested
provider. Discovery-only or manual guidance is not equivalent to this gate.

## 7. Optional agent skill and later expansion

**Depends on:** 4 for an MCP-backed skill, or 2 for a CLI-backed skill.

- Write a small skill for the existing tool: scope a scan, explain evidence,
  summarize recommendations, and direct approval to the local workflow.
  Do not create a second scanner or policy implementation inside the skill.
- Consider other providers, cross-platform support, an optional graphical
  dashboard, incremental rescans, and opt-in duplicate analysis only after
  users validate the first release.
- Reassess snapshot handling separately. Do not automatically remove backups,
  application data, or APFS snapshots as a shortcut to better savings.

Acceptance:

- An agent can produce a useful read-only summary through the documented
  CLI/MCP interface without inventing last-use dates or requesting broad
  permissions. Cleanup still works safely without an agent.

## Decisions to settle before the dependent milestone

| Decision | Proposed default | Must settle before |
| --- | --- | --- |
| Platform and dashboard | macOS first; terminal UI, no mandatory browser | 1 |
| Initial roots and protected data | User-selected folders; system/library/backup/tool data protected | 1, with action policy finalized before 3 |
| Age/size filters and scoring | Explicit filters; transparent score with unknown-age handling | 2 |
| Local report retention | Metadata only; user-visible retention and purge | 2 |
| Cleanup scope | Trash first; exact tracked permanent removal separately approved | 3 |
| Approval mechanism | Trusted local CLI/dashboard, plan-bound and expiring | 3 |
| First MCP clients | Two clients supporting local stdio | 4 |
| First cloud provider | Choose based on supported verification and eviction, not popularity alone | 6 |

## Cross-cutting verification and release readiness

- Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`,
  and `cargo test --locked --all-targets`. macOS CI is configured to run them.
- Use deterministic fixtures for ranking/contracts and disposable directories
  for mutations. Test native Trash/provider behavior on the supported macOS
  target, not only mocked interfaces.
- Test races, partial scans, crashes/restarts, cancellation, filename encoding,
  permission failures, and shared-filesystem accounting explicitly.
- Validate safety boundaries before every release that changes actions. Never
  test deletion or upload against a user's real data without exact approval.
- Benchmark scanner throughput/memory and dashboard responsiveness against the
  recorded reference workload; investigate regressions rather than promising
  unmeasured performance.
- Ship a locally runnable binary, install/uninstall instructions, example JSON
  contracts, MCP setup, permission/troubleshooting guidance, and documented
  limitations. No background daemon is required.
- Keep documentation clear about implemented versus proposed capabilities,
  tested platforms/providers/clients, and known blockers.

## Distribution: Homebrew tap (planned)

**Depends on:** a tagged CLI release that has passed the applicable release
checks above. Cargo remains the supported install method until the tap is
published and verified.

- Align the version in `Cargo.toml` with the changelog and publish a tagged
  GitHub release with a source archive and SHA-256 checksum.
- Create `RomanKameniev/homebrew-tap` with a macOS-only formula that builds
  from the release archive using `Cargo.lock`. Start with a source build;
  prebuilt bottles and submission to `homebrew/core` are out of scope.
- On Intel and Apple Silicon Macs, verify that
  `brew install romankameniev/tap/what-i-am-storing` makes the Brew-installed
  binary available on `PATH`. Use `brew test` to run a read-only scan of a
  temporary fixture, and verify `brew upgrade` when a second release is available.
- Once verified, add the install and upgrade commands to [SETUP.md](SETUP.md).
