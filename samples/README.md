# Samples

What the tool finds and how it responds, captured from a **synthetic** home
folder (`/tmp/demo-home`) so no real paths or account names are published.
The demo folder holds:

- `node_modules`, Rust `target` and `.next` build output
- npm, pip and Homebrew caches, plus an app cache
- a Docker Desktop disk and Xcode DerivedData
- an old iOS simulator
- old personal files: a video, an installer and a PDF
- an `.ssh` key and empty iCloud, Google Drive and Dropbox folders

Two scans were saved. Between them, `node_modules` and DerivedData were
deleted, so the history shows the space that was freed.

| Folder | Contents |
| --- | --- |
| [`screenshots/`](screenshots) | PNG captures of the HTML pages and the terminal output |
| [`reports/`](reports) | The real generated files: two saved scan reports, `history.jsonl`, `index.html` and a cloud report. Open them in a browser. |
| [`cli/`](cli) | Raw terminal and JSON output |
| [`generate.sh`](generate.sh) | Rebuilds `reports/` and `cli/` from scratch |

## HTML report (`scan --output html` or `scan --save`)

**Overview:** totals at a glance, with a safety notice. The page is read-only.

![Report overview](screenshots/01-report-overview.png)

**Clean first:** developer and cache data is ranked ahead of everything else.
Each kind expands to show how to clean it. Locations never overlap, so their
sizes can be added.

![Clean first section](screenshots/02-clean-first.png)

**Folders by review priority:** rows are ordered by tier (1 = clean first,
2 = use dev tools, 3 = review, 4 = keep/careful), then by space × age.
Expanding a row shows the full path, the warning and the score.

![Folders by priority](screenshots/03-folders-by-priority.png)

**Files by review priority:** old personal files (tier 3) appear after the
regenerable data; credentials (tier 4) come last.

![Files by priority](screenshots/04-files-by-priority.png)

**Local search:** typing `cache` filters the included rows.

![Search for cache](screenshots/05-search-cache.png)

**Phone width (390 px):** wide tables scroll inside their own regions.

![Mobile layout](screenshots/08-mobile-report.png)

## Progress dashboard (`reports/index.html`)

Refreshed after every `scan --save`. Each scan is compared with the previous
scan of the same folder: −59 MiB, coming from Node.js packages (−42 MiB) and
Xcode DerivedData (−17 MiB).

![History progress](screenshots/06-history-progress.png)

## Cloud discovery (`cloud scan --output html`)

Detects local sync folders only. Cloud free space is reported as unknown
because no account or quota API is used.

![Cloud discovery](screenshots/07-cloud-discovery.png)

## Terminal

![CLI scan](screenshots/09-cli-scan.png)

![CLI history](screenshots/10-cli-history.png)

![CLI cloud scan](screenshots/11-cli-cloud-scan.png)

## Regenerate

```sh
cargo build --release
sh samples/generate.sh
```

The script recreates `/tmp/demo-home` and rewrites `samples/reports` and
`samples/cli`; file names include the scan time. It does not take
screenshots. These were captured in headless Chrome at 1280 px (390 px for
the phone view).
