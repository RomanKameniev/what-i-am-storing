# Changelog

Release notes for what-i-am-storing. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/). Before 1.0, minor versions may
change the command line or the JSON fields; each JSON format has its own
`schema_version`.

## [Unreleased]

### Added

- Local stdio MCP server with a read-only `scan_storage` tool for one
  configured folder. See [client setup](SETUP.md#connect-a-local-mcp-client).
- Bounded CLI cleanup with persistent action-root policy, private expiring
  plans, plan-bound approval, and Trash-first application. Cleanup outcomes
  and cancellations are recorded in a private JSONL action journal; restore
  and race-resistant native execution remain unavailable.

### Changed

- Building from source now requires Rust 1.88 or newer for the MCP SDK.

## [0.1.0] - 2026-11-29

The first usable release: a read-only CLI that shows what is filling a Mac and
what to clean first. It does not delete, move or upload anything.
(Version `0.1.0` in `Cargo.toml`; no git tag yet.)

### Highlights

- **Clean first:** regenerable developer and cache data is detected and ranked
  on top, with the command to clean each kind.
- **Cleanup tiers:** 1 clean first, 2 use dev tools, 3 review, 4 keep/careful.
- **Offline HTML dashboard:** search, sorting and expandable details, with no
  server or network access.
- **Saved reports and a progress history** that show how much space was freed.
- **Cloud drive discovery** for local iCloud, Google Drive, Dropbox, OneDrive,
  Box and pCloud folders.

### Added

- `scan <folder>`:
  - Inventory of logical and allocated size, file and subfolder counts, stale
    bytes and file activity age. Symlinks, other volumes and special files are
    skipped, and hard links are counted once.
  - Ranking by cleanup tier, then allocated bytes × (1 + age in days, capped at
    365).
  - "Clean first" detection for:
    - `node_modules` and Docker Desktop, Colima and OrbStack;
    - npm, pnpm, Yarn, pip, Homebrew and app caches;
    - Rust, Gradle, CocoaPods, JS framework and Python build output;
    - Xcode DerivedData and DeviceSupport;
    - tier 2: iOS simulators, Android SDK and emulators, and nvm Node
      versions.
  - Options: `--folder-depth`, `--limit`, `--sort priority|size|age`,
    `--min-bytes`, `--min-age-days`, `--stale-days`, `--exclude` and
    `--details`.
  - Output as compact text tables, JSON (scan schema v3) or a self-contained
    HTML report.
- `scan --save` and `--reports-dir`: save a timestamped HTML report, append a
  summary line to `history.jsonl` (entry schema v1), and refresh an
  `index.html` progress dashboard.
- `history`: list saved scans with the change against the previous scan of the
  same folder (`--output text|json|html`, `--limit`).
- `cloud scan`: find local cloud sync folders (cloud schema v1, `--home`,
  `--output text|json|html`).
- Exit codes: `0` complete, `1` partial, `2` error, `130` cancelled (Ctrl+C
  still prints partial results).
- Documentation: [README](README.md), [SETUP.md](SETUP.md),
  [docs/USAGE.md](docs/USAGE.md), [docs/DESIGN.md](docs/DESIGN.md),
  [ROADMAP.md](ROADMAP.md), [CONTRIBUTING.md](CONTRIBUTING.md), and
  [samples/](samples/README.md) with screenshots from synthetic data.
- CI on macOS: format, Clippy with `-D warnings`, and tests.

### Security and privacy

- Read-only: file contents are never opened, and nothing is deleted, moved or
  uploaded.
- The `reports/` folder is created with mode `0700` and its files with `0600`,
  and it is gitignored because it contains local paths.

### Known limitations

- macOS only. Developed and tested on macOS 26 (Intel).
- Age comes from filesystem timestamps, not real last use. Sizes are estimates:
  APFS clones, snapshots and cloud placeholders can hide or share space.
- Cleanup detection is based on paths, not file contents.
- Cloud quota is always "unknown". There is no sign-in, upload or offloading.
- Some `~/Library` folders need Full Disk Access; without it the scan is
  reported as partial.
- Not yet available: cleanup actions, the MCP server and an interactive
  terminal dashboard (see the [roadmap](ROADMAP.md)).

[Unreleased]: https://github.com/RomanKameniev/what-i-am-storing/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/RomanKameniev/what-i-am-storing/commits/main
