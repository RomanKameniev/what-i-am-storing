use crate::cloud::CloudReport;
use crate::format::{count, last_active, provider_name, relative_path, review, size};
use crate::scan::{Report, ScanIssue, Sort, escaped};
use std::collections::HashSet;
use std::io::{self, Write};
use unicode_width::UnicodeWidthStr;

const TIER_LEGEND: &str = "Review tier: 1 = clean first (regenerable dev/cache), 2 = use dev tools, 3 = review, 4 = keep/careful.";

fn text_cleanup(out: &mut impl Write, report: &Report, details: bool) -> io::Result<()> {
    writeln!(
        out,
        "\nClean first: developer & cache data ({} in {} files across {} regenerable locations)",
        size(report.cleanup_candidate_bytes),
        count(report.cleanup_candidate_files),
        count(
            report
                .cleanup_groups
                .iter()
                .filter(|group| group.tier.number() == 1)
                .map(|group| group.locations)
                .sum()
        )
    )?;
    if report.cleanup_groups.is_empty() {
        return writeln!(
            out,
            "  No node_modules, Docker, build output or cache folders detected in this scope."
        );
    }
    table(
        out,
        &[
            Column {
                title: "Tier",
                width: 4,
                numeric: true,
            },
            Column {
                title: "Kind",
                width: 22,
                numeric: false,
            },
            Column {
                title: "Places",
                width: 6,
                numeric: true,
            },
            Column {
                title: "On disk",
                width: 10,
                numeric: true,
            },
            Column {
                title: "Files",
                width: 9,
                numeric: true,
            },
            Column {
                title: "Stale size",
                width: 10,
                numeric: true,
            },
            Column {
                title: "Last active",
                width: 11,
                numeric: true,
            },
        ],
        report.cleanup_groups.iter().map(|group| {
            vec![
                group.tier.number().to_string(),
                group.kind.into(),
                count(group.locations),
                size(group.allocated_bytes),
                count(group.distinct_files),
                size(group.stale_allocated_bytes),
                last_active(group.newest_activity_age_days),
            ]
        }),
    )?;
    writeln!(
        out,
        "\nTop cleanup locations ({}/{} rows; locations never overlap, so sizes can be added)",
        report.cleanup_candidates.len(),
        count(report.matching_candidates)
    )?;
    table(
        out,
        &[
            Column {
                title: "#",
                width: 3,
                numeric: true,
            },
            Column {
                title: "Location",
                width: 38,
                numeric: false,
            },
            Column {
                title: "Kind",
                width: 20,
                numeric: false,
            },
            Column {
                title: "On disk",
                width: 10,
                numeric: true,
            },
            Column {
                title: "Files",
                width: 9,
                numeric: true,
            },
            Column {
                title: "Last active",
                width: 11,
                numeric: true,
            },
        ],
        report
            .cleanup_candidates
            .iter()
            .enumerate()
            .map(|(index, row)| {
                vec![
                    (index + 1).to_string(),
                    if details {
                        row.path.path.clone()
                    } else {
                        relative_path(&report.root, &row.path)
                    },
                    row.kind.into(),
                    size(row.totals.allocated_bytes),
                    count(row.totals.distinct_files),
                    last_active(row.totals.newest_activity_age_days),
                ]
            }),
    )?;
    writeln!(out, "How to clean each kind:")?;
    for group in &report.cleanup_groups {
        writeln!(out, "  {}: {}", group.kind, group.guidance)?;
    }
    Ok(())
}

fn fit(value: &str, width: usize) -> String {
    if value.width() <= width {
        return value.to_owned();
    }
    let mut end = 0;
    for (index, character) in value.char_indices() {
        let next = index + character.len_utf8();
        if value[..next].width() > width - 3 {
            break;
        }
        end = next;
    }
    format!("{}...", &value[..end])
}

struct Column {
    title: &'static str,
    width: usize,
    numeric: bool,
}

fn table(
    out: &mut impl Write,
    columns: &[Column],
    rows: impl Iterator<Item = Vec<String>>,
) -> io::Result<()> {
    let write_row = |out: &mut dyn Write, cells: &[String]| -> io::Result<()> {
        write!(out, "|")?;
        for (column, cell) in columns.iter().zip(cells) {
            let cell = fit(&escaped(cell).replace('|', "\\u{7c}"), column.width);
            let padding = " ".repeat(column.width - cell.width());
            if column.numeric {
                write!(out, " {padding}{cell} |")?;
            } else {
                write!(out, " {cell}{padding} |")?;
            }
        }
        writeln!(out)
    };
    write_row(
        out,
        &columns
            .iter()
            .map(|column| column.title.to_owned())
            .collect::<Vec<_>>(),
    )?;
    write!(out, "+")?;
    for column in columns {
        write!(out, "{}+", "-".repeat(column.width + 2))?;
    }
    writeln!(out)?;
    for row in rows {
        write_row(out, &row)?;
    }
    Ok(())
}

fn text_errors(out: &mut impl Write, errors: &[ScanIssue]) -> io::Result<()> {
    for issue in errors {
        writeln!(
            out,
            "  {}: {} ({})",
            issue.operation,
            escaped(&issue.path.path),
            escaped(&issue.message)
        )?;
    }
    Ok(())
}

pub fn write_text(out: &mut impl Write, report: &Report, details: bool) -> io::Result<()> {
    writeln!(
        out,
        "{} scan: {}",
        report.scan_status.label(),
        escaped(&report.root.path)
    )?;
    writeln!(
        out,
        "On disk: {} | Logical: {} | Files: {} | Folders: {}",
        size(report.totals.allocated_bytes),
        size(report.totals.logical_bytes),
        count(report.totals.distinct_files),
        count(report.scanned_folders)
    )?;
    writeln!(
        out,
        "Potentially stale ({}+ days): {} in {} files | Unknown age: {}",
        report.stale_days,
        size(report.totals.stale_allocated_bytes),
        count(report.totals.stale_files),
        count(report.totals.unknown_activity_files)
    )?;
    let skipped = &report.skipped;
    writeln!(
        out,
        "Skipped: {} exclusions, {} links, {} other-volume entries, {} special entries, {} hard-link aliases",
        count(skipped.excluded),
        count(skipped.symlinks),
        count(skipped.other_volumes),
        count(skipped.special_entries),
        count(skipped.hard_link_aliases)
    )?;
    text_errors(out, &report.errors)?;
    text_cleanup(out, report, details)?;

    writeln!(
        out,
        "\nFolders by {} ({}/{} depth-matched rows; nested totals overlap)",
        if matches!(report.file_sort, Sort::Priority) {
            "review priority"
        } else {
            "on-disk size"
        },
        report.folders.len(),
        count(report.matching_folders)
    )?;
    table(
        out,
        &[
            Column {
                title: "#",
                width: 3,
                numeric: true,
            },
            Column {
                title: "Folder",
                width: 24,
                numeric: false,
            },
            Column {
                title: "On disk",
                width: 10,
                numeric: true,
            },
            Column {
                title: "Files",
                width: 9,
                numeric: true,
            },
            Column {
                title: "Subfolders",
                width: 10,
                numeric: true,
            },
            Column {
                title: "Stale files",
                width: 11,
                numeric: true,
            },
            Column {
                title: "Stale size",
                width: 10,
                numeric: true,
            },
            Column {
                title: "Review",
                width: 12,
                numeric: false,
            },
        ],
        report.folders.iter().enumerate().map(|(index, folder)| {
            vec![
                (index + 1).to_string(),
                relative_path(&report.root, &folder.path),
                size(folder.totals.allocated_bytes),
                count(folder.totals.distinct_files),
                count(folder.totals.descendant_folders),
                count(folder.totals.stale_files),
                size(folder.totals.stale_allocated_bytes),
                format!(
                    "{}{}",
                    review(&folder.cleanup),
                    if folder.totals.has_unscanned_descendants {
                        "*"
                    } else {
                        ""
                    }
                ),
            ]
        }),
    )?;

    writeln!(
        out,
        "\nFiles by {} ({}/{} matching rows)",
        crate::format::order(report.file_sort),
        report.files.len(),
        count(report.matching_files)
    )?;
    table(
        out,
        &[
            Column {
                title: "#",
                width: 3,
                numeric: true,
            },
            Column {
                title: "File",
                width: 43,
                numeric: false,
            },
            Column {
                title: "On disk",
                width: 10,
                numeric: true,
            },
            Column {
                title: "Age",
                width: 9,
                numeric: true,
            },
            Column {
                title: "Review",
                width: 12,
                numeric: false,
            },
        ],
        report.files.iter().enumerate().map(|(index, file)| {
            vec![
                (index + 1).to_string(),
                file.path.name.clone(),
                size(file.allocated_bytes.into()),
                file.activity_age_days
                    .map_or_else(|| "Unknown".into(), |days| format!("{days}d")),
                review(&file.cleanup),
            ]
        }),
    )?;
    if details {
        writeln!(out, "\nFolder details:")?;
        for (index, folder) in report.folders.iter().enumerate() {
            writeln!(
                out,
                "  #{} {}: {} files; {} subfolders; {} stale files; {} unknown-age files\n     Priority index: {}\n     Warning: {}",
                index + 1,
                escaped(&folder.path.path),
                count(folder.totals.distinct_files),
                count(folder.totals.descendant_folders),
                count(folder.totals.stale_files),
                count(folder.totals.unknown_activity_files),
                folder.totals.priority_score,
                folder.cleanup.guidance
            )?;
        }
        writeln!(out, "\nFile details:")?;
        for (index, file) in report.files.iter().enumerate() {
            writeln!(
                out,
                "  #{} {}\n     {}; priority index: {}; hard links: {}\n     Warning: {}",
                index + 1,
                escaped(&file.path.path),
                file.reason,
                file.priority_score,
                file.link_count,
                file.cleanup.guidance
            )?;
        }
    } else {
        writeln!(
            out,
            "\nFull paths, warnings and raw scores: add --details, or use --output html."
        )?;
        let mut seen = HashSet::new();
        for advice in report
            .folders
            .iter()
            .map(|row| &row.cleanup)
            .chain(report.files.iter().map(|row| &row.cleanup))
        {
            if seen.insert(advice.category) {
                writeln!(out, "  {}: {}", advice.label(), advice.guidance)?;
            }
        }
    }
    writeln!(
        out,
        "{TIER_LEGEND}\n* Skipped/unscanned descendants; counts cover observed files only."
    )?;
    writeln!(
        out,
        "Age is a filesystem hint, not a last-used date. Stale size is NOT safe-to-delete space."
    )?;
    writeln!(
        out,
        "{}\n{}",
        report.score_explanation, report.estimate_caveat
    )
}

pub fn write_cloud_text(
    out: &mut impl Write,
    report: &CloudReport,
    details: bool,
) -> io::Result<()> {
    writeln!(
        out,
        "{} cloud discovery: {}",
        report.scan_status.label(),
        escaped(&report.home.path)
    )?;
    table(
        out,
        &[
            Column {
                title: "Provider hint",
                width: 16,
                numeric: false,
            },
            Column {
                title: "Local root",
                width: 43,
                numeric: false,
            },
            Column {
                title: "Cloud free",
                width: 10,
                numeric: false,
            },
            Column {
                title: "Status",
                width: 18,
                numeric: false,
            },
        ],
        report.providers.iter().map(|provider| {
            vec![
                provider_name(provider.provider).into(),
                relative_path(&report.home, &provider.root),
                "Unknown".into(),
                "Not transfer-ready".into(),
            ]
        }),
    )?;
    if report.providers.is_empty() {
        writeln!(
            out,
            "No conventional local sync roots found; this does not rule out cloud accounts."
        )?;
    }
    if details {
        for provider in &report.providers {
            writeln!(
                out,
                "  {}: {}",
                provider_name(provider.provider),
                escaped(&provider.root.path)
            )?;
        }
    }
    text_errors(out, &report.errors)?;
    writeln!(
        out,
        "Skipped {} symlink discovery paths.\n{}",
        report.skipped_symlinks, report.limitation
    )
}

pub fn write_history_text(
    out: &mut impl Write,
    history: &crate::history::History,
    limit: usize,
) -> io::Result<()> {
    use crate::format::delta;
    let start = history.entries.len().saturating_sub(limit);
    writeln!(
        out,
        "Scan history ({}/{} runs, oldest first; change is against the previous scan of the same folder)",
        history.entries.len() - start,
        count(history.entries.len())
    )?;
    table(
        out,
        &[
            Column {
                title: "#",
                width: 3,
                numeric: true,
            },
            Column {
                title: "When (UTC)",
                width: 16,
                numeric: false,
            },
            Column {
                title: "Folder",
                width: 28,
                numeric: false,
            },
            Column {
                title: "Status",
                width: 9,
                numeric: false,
            },
            Column {
                title: "On disk",
                width: 10,
                numeric: true,
            },
            Column {
                title: "Change",
                width: 11,
                numeric: true,
            },
            Column {
                title: "Clean first",
                width: 11,
                numeric: true,
            },
            Column {
                title: "Change",
                width: 11,
                numeric: true,
            },
        ],
        (start..history.entries.len()).map(|index| {
            let entry = &history.entries[index];
            let previous = history.previous(index);
            vec![
                (index + 1).to_string(),
                entry
                    .recorded_at
                    .replace('T', " ")
                    .chars()
                    .take(16)
                    .collect(),
                std::env::var("HOME")
                    .ok()
                    .and_then(|home| {
                        entry
                            .root
                            .strip_prefix(&home)
                            .map(|rest| format!("~{rest}"))
                    })
                    .unwrap_or_else(|| entry.root.clone()),
                entry.scan_status.clone(),
                size(entry.allocated_bytes),
                delta(entry.allocated_bytes, previous.map(|p| p.allocated_bytes)),
                size(entry.clean_first_bytes),
                delta(
                    entry.clean_first_bytes,
                    previous.map(|p| p.clean_first_bytes),
                ),
            ]
        }),
    )?;
    if history.entries.is_empty() {
        writeln!(
            out,
            "No saved scans yet. Run `scan ROOT --save` to start tracking."
        )?;
    }
    if let Some(latest) = history.entries.last() {
        writeln!(out, "\nLatest report: {}", latest.report_file)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_aligns_wide_characters_and_truncates_without_losing_utf8_boundaries() {
        let mut out = Vec::new();
        table(
            &mut out,
            &[Column {
                title: "File",
                width: 12,
                numeric: false,
            }],
            ["short", "資料資料資料資料資料資料資料"]
                .into_iter()
                .map(|name| vec![name.into()]),
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        let widths: Vec<_> = text.lines().map(UnicodeWidthStr::width).collect();
        assert!(widths.iter().all(|width| *width == widths[0]));
        assert!(text.contains("..."));
    }
}
