# Setup guide

From a fresh Mac to your first storage report in about 10 minutes. The tool
is a read-only command-line program: it never moves, deletes or uploads files.

## 1. Requirements

| Need | Why | Check |
| --- | --- | --- |
| macOS | Paths, cache rules and cloud folders are macOS-specific | `sw_vers` |
| Xcode Command Line Tools | Provides the C linker Rust needs | `xcode-select -p` |
| Rust 1.88 or newer (stable) | Required by the Rust MCP SDK | `rustc --version` |
| git | To get the code | `git --version` |
| About 500 MB free | Build output in `target/` | |

It was developed and tested on macOS 26 (Intel), and CI runs on GitHub's
`macos-latest` runners.

## 2. Install the tools

```sh
# Xcode Command Line Tools (skip if `xcode-select -p` prints a path)
xcode-select --install

# Rust via rustup, the official installer
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
source "$HOME/.cargo/env"
rustc --version    # must be 1.88 or newer
```

If you use Homebrew instead: `brew install rustup && rustup-init -y`.
Already have Rust? Run `rustup update stable`.

## 3. Install `what-i-am-storing`

Clone the repository if you don't already have it, then run `cargo install`
from the repository directory:

```sh
git clone https://github.com/RomanKameniev/what-i-am-storing.git
cd what-i-am-storing
cargo install --locked --path .
what-i-am-storing --help
```

`--locked` uses the dependency versions in `Cargo.lock`. By default, Cargo
installs the binary in `~/.cargo/bin`. Once that directory is on your `PATH`,
you can run `what-i-am-storing` from any directory.

If zsh says `command not found` after installation, run
`source "$HOME/.cargo/env"` for a rustup install, or run the line below.
If the problem returns in new zsh terminals, add this line to `~/.zshrc`
and open a new terminal:

```zsh
export PATH="$HOME/.cargo/bin:$PATH"
```

### Optional: build without installing

```sh
cargo build --locked --release
./target/release/what-i-am-storing --help
```

This only builds a local binary. Use it from the repository directory in
place of `what-i-am-storing`.

## 4. Allow access to protected folders (optional)

macOS blocks some folders under `~/Library`, such as Mail, Safari and
Containers, until your terminal app has **Full Disk Access**:

1. Open **System Settings → Privacy & Security → Full Disk Access**.
2. Turn on your terminal app (Terminal, iTerm, or Visual Studio Code if you run
   it from the built-in terminal).
3. Quit and reopen the terminal.

Without it the tool still works. Blocked folders are listed as errors with
`Operation not permitted`, the report says **Partial scan**, and the exit code
is 1. The tool only reads file metadata (sizes and dates), never file contents.

## 5. First run

Start small, then widen:

```sh
# 1. A quick look at one folder (one row per direct child folder)
what-i-am-storing scan ~/Downloads --folder-depth 1

# 2. Developer and cache data across your home folder (takes a few minutes)
what-i-am-storing scan ~ --folder-depth 2

# 3. The same as an offline HTML page
what-i-am-storing scan ~ --folder-depth 2 --output html > "$TMPDIR/storage.html"
open "$TMPDIR/storage.html"

# 4. Save the report and track progress over time
what-i-am-storing scan ~ --folder-depth 2 --save
what-i-am-storing history
open reports/index.html

# 5. Which cloud drives have local folders on this Mac
what-i-am-storing cloud scan
```

- Press **Ctrl+C** to stop a long scan. You still get the partial results,
  and the exit code is 130.
- `--save` writes into `./reports/` in your current folder; set another folder
  with `--reports-dir`. Inside this repository, `reports/` is gitignored.
- Each command has its own help, for example `what-i-am-storing scan --help`.

Expected output for each step is shown in [samples/](samples/README.md).

### Try it without scanning your own files

```sh
sh samples/generate.sh
open samples/reports/index.html
```

This builds a small fake home folder in `/tmp/demo-home` and regenerates the
sample reports from it. It needs the optional release build from step 3.

## Connect a local MCP client

Install the binary in step 3, then let your MCP client launch it. No daemon,
API key, or other MCP server is required. Replace the example paths with the
absolute path to the executable (normally under `~/.cargo/bin` after install)
and to an existing folder you want to scan. Use a small, non-sensitive folder
for the first run. The server will not accept a different root from the agent.

**VS Code (Copilot harness):** add the server entry to `mcpServers` in your
[Copilot MCP configuration](https://code.visualstudio.com/docs/agents/reference/mcp-configuration)
(`~/.copilot/mcp-config.json` or a workspace `.mcp.json`). Keep any existing
entries and approve startup only if you recognize the command and scan root.

```json
{
  "mcpServers": {
    "what-i-am-storing": {
      "type": "stdio",
      "command": "/absolute/path/to/what-i-am-storing",
      "args": ["mcp", "serve", "--stdio", "--root", "/absolute/path/to/folder"],
      "tools": ["scan_storage"]
    }
  }
}
```

**Claude Desktop:** add this entry under `mcpServers` in
[Developer → Edit Config](https://modelcontextprotocol.io/docs/develop/connect-local-servers),
then fully quit and reopen the app.

```json
{
  "mcpServers": {
    "what-i-am-storing": {
      "command": "/absolute/path/to/what-i-am-storing",
      "args": ["mcp", "serve", "--stdio", "--root", "/absolute/path/to/folder"]
    }
  }
}
```

For any other local stdio client, use the same executable and arguments in its
configuration format. In your client, ask: “Use `scan_storage` to summarize
the largest storage candidates in the configured folder. Do not change files.”
Check that the client actually called the tool and whether the scan is complete
or partial. If the server does not start, check the client logs for an invalid
binary path, scan root, or missing arguments.

The server reads filesystem metadata, not content, and makes no network
requests. Results include paths and names; an MCP client can send them to a
remote model. Only configure folders you are comfortable sharing with that
client. See the [tool reference](docs/USAGE.md#scan-from-an-agent-with-mcp).

## 6. Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Complete |
| 1 | Partial: some paths could not be read (listed in the output), or history had unreadable lines |
| 2 | Invalid input or a fatal error; no report is produced |
| 130 | Cancelled with Ctrl+C; the partial report is still printed |

## 7. Update and uninstall

```sh
# Update
git pull
cargo install --locked --path .      # or: cargo build --locked --release

# Uninstall
cargo uninstall what-i-am-storing
rm -rf reports                       # saved reports and history, if you made any
```

## 8. For contributors

These are the same checks CI runs:

```sh
rustup component add rustfmt clippy
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
```

## Troubleshooting

| Symptom | Fix |
| --- | --- |
| `cargo: command not found` | Run `source "$HOME/.cargo/env"` or open a new terminal |
| `linker 'cc' not found` or `xcrun: error` | Install the Command Line Tools: `xcode-select --install` |
| `feature edition2024 is required` | Rust is too old: `rustup update stable` |
| `Operation not permitted` and **Partial scan** | Give your terminal Full Disk Access (step 4), or skip that folder with `--exclude 'Library/Mail'` |
| `what-i-am-storing: command not found` | Install the CLI and check your `PATH` (step 3) |
| The home scan takes minutes | This is normal for millions of files. Scan a smaller folder, or add `--exclude` |
| The HTML report shows itself in the results | Write the report outside the folder you are scanning (for example `$TMPDIR`) |
