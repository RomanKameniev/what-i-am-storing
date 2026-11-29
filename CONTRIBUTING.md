# Contributing

Thanks for helping make storage cleanup on macOS safer and clearer. Bug
reports, new cleanup-kind detections, documentation fixes and tests are all
welcome.

## Ground rules

These keep the tool trustworthy. Pull requests that break them will not be merged.

- **Read-only by default.** Nothing may move, delete, upload or open file
  contents unless a planned, previewed and locally approved action flow exists
  (see [docs/DESIGN.md](docs/DESIGN.md)).
- **A rank is not permission.** Tiers and scores order results; they never mark
  data as safe to delete.
- **No network or telemetry.** HTML reports stay self-contained: no external
  scripts, styles, fonts or analytics.
- **Privacy.** Never commit real scan reports, `history.jsonl` or screenshots
  of your own disk. Use the synthetic data from
  [`samples/generate.sh`](samples/generate.sh).
- **Honest output.** Unknown stays unknown. Do not invent quota, last-used
  dates or guaranteed savings.

## Set up

Follow [SETUP.md](SETUP.md), then make sure the checks pass before you change
anything:

```sh
rustup component add rustfmt clippy
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
```

CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)) runs the same
commands on macOS for every push and pull request.

## Workflow

1. **Open an issue first** for anything larger than a small fix, so the scope
   can be agreed.
2. **Create a branch** from `main`, for example `feat/gradle-cache-detection`
   or `fix/history-unreadable-line`.
3. **Write the failing test first**, then the smallest change that makes it
   pass. Keep each pull request focused on one change.
4. **Update the docs** affected by your change: [docs/USAGE.md](docs/USAGE.md),
   the [README](README.md), [CHANGELOG.md](CHANGELOG.md) (under
   *Unreleased*) and, for visible changes, [samples/](samples/README.md).
5. **Open a pull request** that describes what changed, why, and how you
   verified it. Include screenshots for HTML changes. Fill in the
   [pull request template](.github/pull_request_template.md).

`main` is protected: direct pushes and force pushes are blocked, and a pull
request can merge only after the CI `check` passes, all review conversations
are resolved, and the code owner ([@RomanKameniev](https://github.com/RomanKameniev),
see [.github/CODEOWNERS](.github/CODEOWNERS)) approves the latest commit.

## Where things live

| Path | Responsibility |
| --- | --- |
| `src/main.rs` | CLI arguments, exit codes, `--save` wiring |
| `src/scan.rs` | Traversal, totals, folder/file rows, cleanup candidates |
| `src/ranking.rs` | Categories, tiers, candidate detection, score |
| `src/cloud.rs` | Local cloud-drive discovery |
| `src/history.rs` | Reports folder, `history.jsonl`, index refresh |
| `src/format.rs`, `src/text.rs` | Shared formatting and terminal tables |
| `src/web/` | HTML pages and the offline `template.html` |
| `tests/*.rs` | End-to-end tests that run the binary against temporary folders |

Unit tests sit next to the code (`#[cfg(test)] mod tests` at the end of the
file). End-to-end tests build fixtures with `tempfile` and must not touch your
real home folder or the repository's `reports/`.

## Common changes

**Add a cleanup kind** (for example a new package-manager cache):

1. Add the path rule in `cleanup_candidate()` in `src/ranking.rs`. Match the
   outermost folder, pick the tier and write a short "how to clean" text that
   names the owning tool's command.
2. Add a test in `tests/scan.rs` (or the `ranking.rs` unit tests), including a
   case that must *not* match.
3. Add a row to the Clean first table in [docs/USAGE.md](docs/USAGE.md).

**Change JSON output:** increase the `schema_version` (scan, cloud or history
entry) when fields are renamed or removed, and document the change in
[docs/USAGE.md](docs/USAGE.md) and [CHANGELOG.md](CHANGELOG.md). Adding a
field is backward compatible.

**Change HTML:**
- Escape every dynamic value with the existing `html()` helper.
- Keep pages working without JavaScript.
- Check keyboard focus and a 375 px wide viewport.
- Regenerate the samples with `sh samples/generate.sh`.

## Code style

- `rustfmt` formatting and zero Clippy warnings (`-D warnings`).
- Small functions with early returns; reuse the helpers in `src/format.rs` and
  `src/web/mod.rs` instead of duplicating them.
- Comment only what is not obvious from the code.
- Do not add a dependency without explaining in the pull request why the
  standard library or the existing crates are not enough.
- Commit messages are short and imperative, for example
  `Add Gradle cache detection`.

## Reporting bugs

[Open an issue](https://github.com/RomanKameniev/what-i-am-storing/issues)
with:

- the version (`what-i-am-storing --version`), macOS version and Mac type
  (Intel or Apple silicon);
- the exact command and its exit code;
- the expected and the actual output.

Replace private paths with placeholders (`~/Projects/<name>`) before posting.

**Security issues** (for example, a way to make the tool modify files or leak
data) must not go into public issues. Contact the maintainer,
[@RomanKameniev](https://github.com/RomanKameniev), privately.

## License

By contributing you agree that your contributions are licensed under the
[MIT License](LICENSE).
