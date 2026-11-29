## What changed

<!-- One focused change. Link the issue it resolves, for example "Closes #12". -->

## Why

## How I verified it

<!-- Commands run and their result. Add screenshots for HTML changes. -->

## Checklist

See [CONTRIBUTING.md](../CONTRIBUTING.md).

- [ ] `cargo fmt --check` passes
- [ ] `cargo clippy --locked --all-targets -- -D warnings` passes
- [ ] `cargo test --locked --all-targets` passes
- [ ] A test fails without this change and passes with it
- [ ] Still read-only by default; no network calls, telemetry or external assets
- [ ] No real scan reports, `history.jsonl` or screenshots of my own disk
- [ ] Docs updated where affected: `docs/USAGE.md`, `README.md`, `CHANGELOG.md` (*Unreleased*), `samples/`
- [ ] Any new dependency is explained above
