mod cleanup;
mod cloud;
mod dashboard;
mod format;
mod history;
mod mcp;
mod ranking;
mod scan;
mod text;
mod web;

use clap::{Parser, Subcommand, ValueEnum};
use scan::{ScanOptions, ScanStatus};
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Include full paths and per-item warnings in text reports.
    #[arg(long, global = true)]
    details: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve an interactive dashboard on 127.0.0.1; saved HTML stays read-only.
    Serve {
        /// Fixed scan root for this dashboard session.
        root: PathBuf,
        #[command(flatten)]
        options: ScanOptions,
        #[arg(long, default_value = "reports")]
        reports_dir: PathBuf,
        /// Local TCP port; 0 picks an available port.
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// Enable experimental, allowlisted Trash plans with explicit UI approval.
        #[arg(long)]
        enable_cleanup: bool,
    },
    /// Scan one folder and report disk usage without opening file contents.
    Scan {
        /// Directory to scan on the local filesystem.
        root: PathBuf,
        #[command(flatten)]
        options: ScanOptions,
        /// Select text, JSON, or a self-contained HTML report.
        #[arg(long, value_enum, default_value = "text")]
        output: Output,
        /// Also save an HTML report to the reports folder and record it in history.jsonl.
        #[arg(long)]
        save: bool,
        /// Folder for saved reports, history.jsonl and index.html.
        #[arg(long, default_value = "reports")]
        reports_dir: PathBuf,
    },
    /// Manage explicitly allowlisted cleanup roots and preview/apply Trash plans.
    Cleanup {
        #[command(subcommand)]
        command: CleanupSubcommand,
    },
    /// Show saved scans and how much space changed between them.
    History {
        /// Folder holding history.jsonl (written by `scan --save`).
        #[arg(long, default_value = "reports")]
        reports_dir: PathBuf,
        /// Text table, JSON entries, or the HTML index page.
        #[arg(long, value_enum, default_value = "text")]
        output: Output,
        /// Maximum number of most recent runs in the text table.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Discover likely local cloud-drive folders (no login, quota API, or transfer).
    Cloud {
        #[command(subcommand)]
        command: CloudCommand,
    },
    /// Expose a read-only scan tool to local Model Context Protocol clients.
    Mcp {
        #[command(subcommand)]
        command: McpCommand,
    },
}

#[derive(Subcommand)]
enum McpCommand {
    /// Serve one configured scan root over standard input and output.
    Serve {
        /// Use standard input and output for MCP messages.
        #[arg(long, required = true)]
        stdio: bool,
        /// Absolute path of the only folder the server may scan.
        #[arg(long)]
        root: PathBuf,
    },
}

#[derive(Subcommand)]
enum CleanupSubcommand {
    /// Explicitly allow a bounded folder as a future cleanup action scope.
    AllowRoot { root: PathBuf },
    /// Revoke a previously allowlisted cleanup action scope.
    RevokeRoot { root: PathBuf },
    /// Show persisted cleanup action scopes.
    ListRoots,
    /// Create a 15-minute immutable Trash plan for one eligible folder.
    Plan {
        /// Previously allowlisted action root.
        root: PathBuf,
        /// Exact root-relative cleanup candidate directory.
        #[arg(long, required = true, value_name = "RELATIVE_PATH")]
        item: PathBuf,
    },
    /// Approve and apply a previously created plan by its ID.
    Apply { id: String },
}

#[derive(Subcommand)]
enum CloudCommand {
    /// Detect conventional sync roots; cloud capacity is reported as unknown.
    Scan {
        /// Home folder to inspect. Defaults to HOME.
        #[arg(long)]
        home: Option<PathBuf>,
        #[arg(long, value_enum, default_value = "text")]
        output: Output,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Output {
    Text,
    Json,
    Html,
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(ScanStatus::Complete) => ExitCode::SUCCESS,
        Ok(ScanStatus::Partial) => ExitCode::from(1),
        Ok(ScanStatus::Cancelled) => ExitCode::from(130),
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: Cli) -> Result<ScanStatus, Box<dyn std::error::Error>> {
    let cancelled = Arc::new(AtomicBool::new(false));
    if !matches!(cli.command, Command::Mcp { .. }) {
        let signal = Arc::clone(&cancelled);
        ctrlc::set_handler(move || signal.store(true, Ordering::Relaxed))?;
    }

    let mut stdout = io::BufWriter::new(io::stdout().lock());
    let status = match cli.command {
        Command::Serve {
            root,
            options,
            reports_dir,
            port,
            enable_cleanup,
        } => {
            dashboard::serve(
                dashboard::Options {
                    root,
                    scan: options.with_all_candidates(),
                    reports_dir,
                    port,
                    enable_cleanup,
                },
                cancelled,
                &mut stdout,
            )?;
            ScanStatus::Complete
        }
        Command::Scan {
            root,
            options,
            output,
            save,
            reports_dir,
        } => {
            let show_progress = io::stderr().is_terminal();
            let mut last_update = Instant::now();
            let scan = scan::scan(
                &root,
                &options,
                || cancelled.load(Ordering::Relaxed),
                |progress| {
                    if show_progress && last_update.elapsed() >= Duration::from_secs(1) {
                        eprintln!(
                            "Scanning: {} entries examined; {} of {} top-level items finished",
                            progress.examined, progress.top_level_done, progress.top_level_total
                        );
                        last_update = Instant::now();
                    }
                },
            )?;
            match output {
                Output::Text => text::write_text(&mut stdout, &scan, cli.details)?,
                Output::Json => write_json(&mut stdout, &scan)?,
                Output::Html => web::write_html(&mut stdout, &scan, None)?,
            }
            if save {
                let earlier = history::load(&reports_dir)?;
                let (path, _) = history::save(&reports_dir, &scan, |file| {
                    let mut out = io::BufWriter::new(file);
                    web::write_html(&mut out, &scan, Some(&earlier))?;
                    out.flush()
                })?;
                let index = refresh_index(&reports_dir)?;
                eprintln!(
                    "Saved report: {}\nHistory: {}",
                    path.display(),
                    index.display()
                );
            }
            scan.scan_status
        }
        Command::Cleanup { command } => {
            if !matches!(command, CleanupSubcommand::ListRoots)
                && (!io::stdin().is_terminal() || !io::stdout().is_terminal())
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "cleanup policy, planning, and apply commands require an interactive terminal",
                )
                .into());
            }
            let command = match command {
                CleanupSubcommand::AllowRoot { root } => {
                    cleanup::CleanupCommand::AllowRoot { root }
                }
                CleanupSubcommand::RevokeRoot { root } => {
                    cleanup::CleanupCommand::RevokeRoot { root }
                }
                CleanupSubcommand::ListRoots => cleanup::CleanupCommand::ListRoots,
                CleanupSubcommand::Plan { root, item } => {
                    cleanup::CleanupCommand::Plan { root, item }
                }
                CleanupSubcommand::Apply { id } => cleanup::CleanupCommand::Apply { id },
            };
            cleanup::run(command, &mut io::stdin().lock(), &mut stdout)?;
            ScanStatus::Complete
        }
        Command::History {
            reports_dir,
            output,
            limit,
        } => {
            let log = history::load(&reports_dir)?;
            match output {
                Output::Text => text::write_history_text(&mut stdout, &log, limit)?,
                Output::Json => write_json(&mut stdout, &log)?,
                Output::Html => web::write_index(&mut stdout, &log)?,
            }
            unreadable_warning(&reports_dir, &log)
        }
        Command::Cloud {
            command: CloudCommand::Scan { home, output },
        } => {
            let home = home
                .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "HOME is unavailable; supply --home",
                    )
                })?;
            let scan = cloud::discover(&home, &cancelled)?;
            match output {
                Output::Text => text::write_cloud_text(&mut stdout, &scan, cli.details)?,
                Output::Json => write_json(&mut stdout, &scan)?,
                Output::Html => web::write_cloud_html(&mut stdout, &scan)?,
            }
            scan.scan_status
        }
        Command::Mcp {
            command: McpCommand::Serve { root, .. },
        } => {
            drop(stdout);
            mcp::serve(&root)?;
            return Ok(ScanStatus::Complete);
        }
    };
    stdout.flush()?;
    Ok(status)
}

fn refresh_index(dir: &Path) -> io::Result<PathBuf> {
    let log = history::load(dir)?;
    unreadable_warning(dir, &log);
    history::write_index(dir, |file| {
        let mut out = io::BufWriter::new(file);
        web::write_index(&mut out, &log)?;
        out.flush()
    })
}

fn unreadable_warning(dir: &Path, log: &history::History) -> ScanStatus {
    if log.unreadable_lines.is_empty() {
        return ScanStatus::Complete;
    }
    let lines: Vec<_> = log
        .unreadable_lines
        .iter()
        .map(|line| format!("line {line}"))
        .collect();
    eprintln!(
        "warning: skipped unreadable {}: {}",
        dir.join(history::LOG_FILE).display(),
        lines.join(", ")
    );
    ScanStatus::Partial
}

fn write_json(
    out: &mut impl Write,
    report: &impl serde::Serialize,
) -> Result<(), Box<dyn std::error::Error>> {
    serde_json::to_writer_pretty(&mut *out, report)?;
    writeln!(out)?;
    Ok(())
}
