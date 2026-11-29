# Creation roadmap

**Status:** proposed work; no implementation exists yet.

## Delivery strategy

Build a useful read-only Rust CLI before adding any mutations. Add reversible
cleanup only after the policy boundary is tested. MCP and a terminal dashboard
are adapters over that same core. Investigate cloud behavior early, but ship
offloading only after a provider's safety requirements are demonstrated.

The first analysis MVP is milestones 0-2. The usable local-cleanup release adds
3-5. The full requested scope includes milestone 6 for one verified provider.
Milestone 7 is optional. No calendar estimates are assigned before the platform
and provider feasibility work.

## 0. Validate the workflow and platform assumptions

**Depends on:** nothing.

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

**Depends on:** 0.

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

## 2. Persist scans and produce explainable rankings

**Depends on:** 1.

Work:

- Store local scan metadata in SQLite with schema versioning, partial/completed
  states, retention, and a purge command.
- Aggregate folder sizes without counting the same hard-linked file repeatedly
  within a report scope. Show why clone/snapshot savings remain uncertain.
- Define a deterministic priority calculation using allocated bytes, age
  evidence/confidence, and recovery risk. Keep protected candidates out of action
  eligibility regardless of their size.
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

Work:

- Persist separate action allowlists and protected-path rules, with deny rules
  taking precedence. Scanning a location never grants mutation authority.
- Create immutable, expiring plans for exact item identities. Capture metadata,
  policy revision, destination, per-item risks, and selection totals.
- Require trusted local approval bound to that plan; revalidate policy,
  containment, identity, and metadata at execution time. Avoid check-then-act
  path races with appropriate native/descriptor-based operations; reject actions
  whose safety cannot be established.
- Move supported items to native Trash, journal outcomes, and support restoring
  tracked items without overwriting existing files.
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

Work:

- Implement stdio MCP using the official Rust SDK. Start with bounded scan,
  scan-status, report, and later cloud-discovery tools.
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

- Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and
  relevant `cargo test` targets once the Rust package exists. These are future
  gates, not checks available in this documentation-only repository today.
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
