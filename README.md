<div align="center">

# what-i-am-storing

**Find what is filling your Mac, and what to clean first.**

A local-first Rust CLI that scans read-only, ranks folders and files by
cleanup priority, and puts `node_modules`, Docker, build output and caches on
top. A separate interactive command can move supported regenerable folders to
Trash after preview and approval.

[![CI](https://github.com/RomanKameniev/what-i-am-storing/actions/workflows/ci.yml/badge.svg)](https://github.com/RomanKameniev/what-i-am-storing/actions/workflows/ci.yml)
![Platform: macOS](https://img.shields.io/badge/platform-macOS-lightgrey)
![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

[Setup](SETUP.md) · [Usage](docs/USAGE.md) · [Samples](samples/README.md) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md)

<img src="samples/screenshots/02-clean-first.png" alt="Clean first section of the HTML report: cleanup by kind and top cleanup locations" width="760">

</div>

## Features

| | |
| --- | --- |
| 🧹 **Clean first** | Detects regenerable developer and cache data (`node_modules`, Docker, Rust/Gradle/Xcode build output, npm/pip/Homebrew and app caches) and shows how to clean each kind. |
| 🏷️ **Priority ranking** | Orders everything by cleanup tier, then by size × age, so the safest big wins come first. |
| 📂 **Readable breakdown** | Compact tables per folder depth with file, subfolder and stale counts. No walls of paths. |
| 🌐 **Offline HTML dashboard** | One self-contained page with search, sorting and expandable details. No server, no network. |
| 📈 **Progress history** | `--save` keeps each report and shows how scanned space changed since the previous saved scan of that folder. |
| ☁️ **Cloud discovery** | Finds local iCloud, Google Drive, Dropbox, OneDrive, Box and pCloud folders. |
| 🔒 **Read-only scans** | Scanning and reports never move, delete or upload anything, and never open file contents. Cleanup is a separate, explicitly approved command. |
| 🤖 **Agent-friendly** | Versioned JSON and a [local, read-only MCP server](SETUP.md#connect-a-local-mcp-client). |

## Quick start

```sh
git clone https://github.com/RomanKameniev/what-i-am-storing.git
cd what-i-am-storing
cargo install --locked --path .

what-i-am-storing scan ~ --folder-depth 2             # what is taking space
what-i-am-storing scan ~ --folder-depth 2 --save      # also save an HTML report
open reports/index.html                               # progress dashboard
```

Need Rust, Xcode tools or Full Disk Access? See the **[setup guide](SETUP.md)**.

### Interactive local dashboard

```sh
what-i-am-storing serve "$HOME" --folder-depth 2 --limit 100 --enable-cleanup
```

Open the localhost URL printed by the command. Re-scan saves a new offline
report with progress; approve a bounded cleanup root, select exact cache/build
folders, preview, then type the displayed confirmation to move them to Trash.
Omit `--enable-cleanup` for read-only re-scans. Stop the service with Ctrl-C.
Cleanup is experimental: the native Trash handoff still has a narrow
path-replacement race. Saved HTML files cannot run commands.

## What you get

```text
Clean first: developer & cache data (135.0 MiB in 7 files across 7 regenerable locations)
| Tier | Kind                   | Places |    On disk |     Files | Stale size | Last active |
+------+------------------------+--------+------------+-----------+------------+-------------+
|    1 | Docker Desktop         |      1 |   48.0 MiB |         1 |        0 B |      5d ago |
|    1 | App cache              |      1 |   26.0 MiB |         1 |        0 B |      2d ago |
|    1 | Rust build output      |      1 |   21.0 MiB |         1 |   21.0 MiB |    120d ago |
|    1 | npm cache              |      1 |   14.0 MiB |         1 |        0 B |     60d ago |
|    2 | iOS simulators         |      1 |   22.0 MiB |         1 |   22.0 MiB |    400d ago |
How to clean each kind:
  Docker Desktop: ... Run `docker system df`, then `docker builder prune` and `docker image prune -a` ...
  Rust build output: Run `cargo clean` in the project (or delete the folder).
```

<table>
<tr>
<td width="62%"><img src="samples/screenshots/06-history-progress.png" alt="Progress dashboard showing 59 MiB freed between two scans"></td>
<td><img src="samples/screenshots/08-mobile-report.png" alt="HTML report on a phone-width screen"></td>
</tr>
<tr>
<td align="center">Progress between saved scans</td>
<td align="center">Works on narrow screens</td>
</tr>
</table>

More screenshots and real output are in **[samples/](samples/README.md)**. They
come from a synthetic home folder, so they contain no real data.

## How the ranking works

Every row gets a **cleanup tier** first, then a **priority score**:
allocated bytes × (1 + age in days, capped at 365).

| Tier | Meaning | Examples |
| :---: | --- | --- |
| **1** | Clean first: rebuilt or re-downloaded automatically | `node_modules`, Docker, `target`, `.next`, `DerivedData`, npm/pip/Homebrew/app caches |
| **2** | Clean with developer tools | iOS simulators, Android SDK and emulators, nvm Node versions |
| **3** | Review yourself | Documents, Downloads, application data |
| **4** | Keep or be careful | Backups, Git metadata, synced folders, credentials, system paths |

> [!IMPORTANT]
> A rank is a hint, not permission to delete. File age comes from filesystem
> timestamps, not real last use, and sizes are estimates. Clean tier 1 data
> through its owning tool (`npm`, `docker`, `cargo`...) when possible.

## Commands

| Command | What it does |
| --- | --- |
| `scan <folder>` | Inventory and ranking. Add `--folder-depth N`, `--limit N`, `--sort priority\|size\|age`, `--exclude PATH`, `--details` |
| `scan … --output html\|json` | Offline HTML dashboard, or JSON for scripts and agents |
| `scan … --save` | Also save an HTML report into `./reports/` and update `history.jsonl` and `index.html` |
| `serve <folder> [--enable-cleanup]` | Localhost dashboard with re-scan/save; opt in to exact-folder previews and approved Trash plans |
| `cleanup <root> --item <relative-path>` | Preview one eligible cache/build folder and move it to Trash after interactive approval |
| `history` | Saved scans and how much space changed (`--output text\|json\|html`) |
| `cloud scan` | Local cloud-drive folders. Cloud quota is reported as unknown |
| `mcp serve --stdio --root <absolute-folder>` | Let an MCP client scan one configured folder without saving or changing files |

Exit codes: `0` complete, `1` partial (some paths unreadable), `2` error,
`130` cancelled. All options are in the **[usage reference](docs/USAGE.md)**.

## Status

| Capability | Status |
| --- | --- |
| Inventory, tiers, Clean first, text/JSON/HTML reports | ✅ Available |
| Saved reports and progress history | ✅ Available |
| Cloud drive discovery | ✅ Available (no quota or transfers) |
| Read-only MCP server for agents | ✅ Available |
| Interactive CLI cleanup allowlist, expiring plans, approval and Trash-first | ✅ Available |
| Localhost re-scan and approved cache/build cleanup controls | ⚠️ Experimental; native Trash race remains |
| Cloud offloading for one verified provider | 🛠️ Planned |
| Interactive terminal dashboard | 🛠️ Planned |

See the **[roadmap](ROADMAP.md)** for milestones and acceptance criteria, and
**[design and safety](docs/DESIGN.md)** for the boundaries every future action
must respect.

## Documentation

| Document | For |
| --- | --- |
| [SETUP.md](SETUP.md) | Installing, permissions, first run, troubleshooting |
| [docs/USAGE.md](docs/USAGE.md) | Every option, detection rules, report formats and schemas |
| [docs/DESIGN.md](docs/DESIGN.md) | Product scope, safety boundaries, cloud and MCP design, architecture |
| [samples/](samples/README.md) | Screenshots and real output |
| [ROADMAP.md](ROADMAP.md) | What comes next |
| [CHANGELOG.md](CHANGELOG.md) | Release notes |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to contribute |

## Contributing

Bug reports, new cleanup-kind detections and documentation fixes are welcome.
Start with **[CONTRIBUTING.md](CONTRIBUTING.md)**.

## Contact

Maintained by **Roman Kameniev** ([@RomanKameniev](https://github.com/RomanKameniev)).

- Questions, ideas and bugs: [open an issue](https://github.com/RomanKameniev/what-i-am-storing/issues)
- Security concerns: contact [@RomanKameniev](https://github.com/RomanKameniev) privately instead of opening a public issue

## License

[MIT](LICENSE)
