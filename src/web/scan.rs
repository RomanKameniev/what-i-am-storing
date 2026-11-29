use super::{
    badge, details_cell, html, html_errors, html_header, search, stat, table_end, table_start,
    template,
};
use crate::format::{count, last_active, order, relative_path, size};
use crate::scan::{CandidateGroup, CandidateRow, Report};
use std::io::{self, Write};

fn html_groups(out: &mut impl Write, groups: &[CandidateGroup]) -> io::Result<()> {
    table_start(
        out,
        "groups",
        "Cleanup by kind",
        "Each kind summed across non-overlapping locations. Tier 1 rebuilds or re-downloads; tier 2 should be removed with Xcode/Android tools.",
        &[
            "Scan #",
            "Kind / how to clean",
            "Places",
            "On disk",
            "Files",
            "Stale size",
            "Last active",
            "Tier",
        ],
        false,
    )?;
    for (index, group) in groups.iter().enumerate() {
        write!(
            out,
            "<tr data-order=\"{index}\" data-size=\"{}\" data-name=\"{}\"><td class=\"number\">{}</td><td class=\"item\"><details><summary>{}</summary><p>{}</p></details></td><td class=\"number\">{}</td><td class=\"number\">{}</td><td class=\"number\">{}</td><td class=\"number\">{}</td><td class=\"number\">{}</td><td><span class=\"badge tier-{}\">{}</span></td></tr>",
            group.allocated_bytes,
            html(group.kind),
            index + 1,
            html(group.kind),
            html(group.guidance),
            count(group.locations),
            size(group.allocated_bytes),
            count(group.distinct_files),
            size(group.stale_allocated_bytes),
            last_active(group.newest_activity_age_days),
            group.tier.number(),
            group.tier.label()
        )?;
    }
    table_end(out, !groups.is_empty())
}

fn html_candidates(out: &mut impl Write, report: &Report, rows: &[CandidateRow]) -> io::Result<()> {
    table_start(
        out,
        "candidates",
        "Top cleanup locations",
        &format!(
            "{} of {} developer and cache locations, clean-first tier on top. Locations never overlap, so their sizes can be added. Expand a location for its full path and how to clean it.",
            rows.len(),
            count(report.matching_candidates)
        ),
        &[
            "Scan #",
            "Location / details",
            "Kind",
            "On disk",
            "Files",
            "Last active",
            "Tier",
        ],
        true,
    )?;
    for (index, row) in rows.iter().enumerate() {
        let label = relative_path(&report.root, &row.path);
        write!(
            out,
            "<tr data-order=\"{index}\" data-priority=\"{}\" data-size=\"{}\" data-age=\"{}\" data-name=\"{}\"><td class=\"number\">{}</td>",
            row.totals.priority_score,
            row.totals.allocated_bytes,
            row.totals
                .newest_activity_age_days
                .map_or_else(|| "-1".into(), |days| days.to_string()),
            html(&label),
            index + 1
        )?;
        details_cell(
            out,
            &label,
            &row.path,
            &row.cleanup,
            row.totals.priority_score,
        )?;
        write!(
            out,
            "<td>{}</td><td class=\"number\">{}</td><td class=\"number\">{}</td><td class=\"number\">{}</td><td>",
            html(row.kind),
            size(row.totals.allocated_bytes),
            count(row.totals.distinct_files),
            last_active(row.totals.newest_activity_age_days)
        )?;
        badge(out, &row.cleanup)?;
        write!(out, "</td></tr>")?;
    }
    table_end(out, !rows.is_empty())
}

pub fn write_html(out: &mut impl Write, report: &Report) -> io::Result<()> {
    html_header(
        out,
        "Your storage at a glance",
        &report.root,
        report.scan_status,
    )?;
    write!(out, "<section class=\"stats\" aria-label=\"Scan summary\">")?;
    stat(
        out,
        "Clean first",
        &size(report.cleanup_candidate_bytes),
        &format!(
            "{} files in regenerable developer and cache folders",
            count(report.cleanup_candidate_files)
        ),
    )?;
    stat(
        out,
        "On disk",
        &size(report.totals.allocated_bytes),
        &format!("{} logical size", size(report.totals.logical_bytes)),
    )?;
    stat(
        out,
        "Files scanned",
        &count(report.totals.distinct_files),
        &format!("{} scanned folders", count(report.scanned_folders)),
    )?;
    stat(
        out,
        "Potentially stale",
        &size(report.totals.stale_allocated_bytes),
        &format!(
            "{} files with age {}+ days; not approved for deletion",
            count(report.totals.stale_files),
            report.stale_days
        ),
    )?;
    stat(
        out,
        "Unknown activity age",
        &count(report.totals.unknown_activity_files),
        "No reliable timestamp pair",
    )?;
    write!(
        out,
        "</section><p class=\"muted\">Scan order: {}. Totals cover the scanned scope, not just the included rows. Increase --limit to include more rows. Search and sorting only use this exported subset.</p>",
        order(report.file_sort)
    )?;
    let skipped = &report.skipped;
    write!(
        out,
        "<details class=\"scan-notes\"><summary>Scope and skipped entries</summary><p>{} exclusions; {} symlinks; {} other-volume entries; {} special entries; {} hard-link aliases.</p><p>{}</p></details>",
        count(skipped.excluded),
        count(skipped.symlinks),
        count(skipped.other_volumes),
        count(skipped.special_entries),
        count(skipped.hard_link_aliases),
        html(report.estimate_caveat)
    )?;
    html_errors(out, &report.errors)?;
    search(out)?;
    write!(
        out,
        "<section class=\"cleanup\" aria-labelledby=\"cleanup-title\"><h2 id=\"cleanup-title\">Clean first: developer &amp; cache data</h2><p class=\"muted\">node_modules, Docker, Xcode/Gradle/Rust build output and package or app caches are ranked ahead of everything else: they rebuild or re-download. Quit the owning app or tool first.</p>"
    )?;
    if report.cleanup_groups.is_empty() {
        write!(
            out,
            "<p>No developer or cache folders were detected in this scope.</p>"
        )?;
    }
    html_groups(out, &report.cleanup_groups)?;
    html_candidates(out, report, &report.cleanup_candidates)?;
    write!(out, "</section>")?;
    table_start(
        out,
        "folders",
        "Folders",
        &format!(
            "{} of {} depth-matched folders. Nested totals overlap; do not sum these rows. Expand a name for its full path and warning.",
            report.folders.len(),
            count(report.matching_folders)
        ),
        &[
            "Scan #",
            "Folder / details",
            "On disk",
            "Files",
            "Subfolders",
            "Stale size",
            "Review",
        ],
        false,
    )?;
    for (index, folder) in report.folders.iter().enumerate() {
        let label = relative_path(&report.root, &folder.path);
        write!(
            out,
            "<tr data-order=\"{index}\" data-priority=\"{}\" data-size=\"{}\" data-name=\"{}\"><td class=\"number\">{}</td>",
            folder.totals.priority_score,
            folder.totals.allocated_bytes,
            html(&label),
            index + 1
        )?;
        details_cell(
            out,
            &label,
            &folder.path,
            &folder.cleanup,
            folder.totals.priority_score,
        )?;
        write!(
            out,
            "<td class=\"number\">{}</td><td class=\"number\">{}</td><td class=\"number\">{}</td><td class=\"number\">{}<small>{} stale files; {} unknown-age files</small></td><td>",
            size(folder.totals.allocated_bytes),
            count(folder.totals.distinct_files),
            count(folder.totals.descendant_folders),
            size(folder.totals.stale_allocated_bytes),
            count(folder.totals.stale_files),
            count(folder.totals.unknown_activity_files),
        )?;
        badge(out, &folder.cleanup)?;
        if folder.totals.has_unscanned_descendants {
            write!(
                out,
                "<small class=\"caution\">Skipped/unscanned descendants</small>"
            )?;
        }
        write!(out, "</td></tr>")?;
    }
    table_end(out, !report.folders.is_empty())?;
    table_start(
        out,
        "files",
        "Files",
        &format!(
            "{} of {} matching files. Expand a name for its full path and warning. Age is not proof of disuse.",
            report.files.len(),
            count(report.matching_files)
        ),
        &[
            "Scan #",
            "File / details",
            "On disk",
            "Activity age",
            "Review",
        ],
        true,
    )?;
    for (index, file) in report.files.iter().enumerate() {
        write!(
            out,
            "<tr data-order=\"{index}\" data-priority=\"{}\" data-size=\"{}\" data-age=\"{}\" data-name=\"{}\"><td class=\"number\">{}</td>",
            file.priority_score,
            file.allocated_bytes,
            file.activity_age_days
                .map_or_else(|| "-1".into(), |days| days.to_string()),
            html(&file.path.name),
            index + 1
        )?;
        details_cell(
            out,
            &file.path.name,
            &file.path,
            &file.cleanup,
            file.priority_score,
        )?;
        write!(
            out,
            "<td class=\"number\">{}</td><td class=\"number\">{}</td><td>",
            size(file.allocated_bytes.into()),
            file.activity_age_days
                .map_or_else(|| "Unknown".into(), |days| format!("{days} days")),
        )?;
        badge(out, &file.cleanup)?;
        if file.link_count > 1 {
            write!(
                out,
                "<small class=\"caution\">Hard-linked; reclaim unknown</small>"
            )?;
        }
        write!(out, "</td></tr>")?;
    }
    table_end(out, !report.files.is_empty())?;
    write!(
        out,
        "<details class=\"scan-notes\"><summary>How priority is calculated</summary><p>{}</p><p>Scan # preserves the original scan ordering, even when you sort this page differently.</p></details><footer>Offline report. No external assets, analytics or network calls. Paths can be sensitive: share only deliberately.</footer>{}",
        html(report.score_explanation),
        template().1
    )
}
