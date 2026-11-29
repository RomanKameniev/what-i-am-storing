use super::{html, search, stat, table_end, table_start, template};
use crate::format::{count, delta, size};
use crate::history::{Entry, History, INDEX_FILE};
use crate::scan::{Report, ScanStatus};
use std::io::{self, Write};

fn report_link(out: &mut impl Write, entry: &Entry, label: &str) -> io::Result<()> {
    let name = &entry.report_file;
    if name.strip_suffix(".html").is_some_and(|stem| {
        !stem.is_empty()
            && stem
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    }) {
        write!(out, "<a href=\"{name}\">{}</a>", html(label))
    } else {
        write!(out, "{} (report link unavailable)", html(label))
    }
}

pub(super) fn saved_progress(
    out: &mut impl Write,
    report: &Report,
    history: &History,
) -> io::Result<()> {
    write!(
        out,
        "<section class=\"scan-notes\" aria-labelledby=\"scan-change\"><h2 id=\"scan-change\">Change since previous saved scan</h2><p><a href=\"{INDEX_FILE}\">All saved scans and cleanup progress</a></p>"
    )?;
    if !history.unreadable_lines.is_empty() {
        write!(
            out,
            "<p class=\"caution\">Some history lines could not be read; only readable scans are considered.</p>"
        )?;
    }
    let Some(previous) = history.latest_for(&report.root.path) else {
        return writeln!(
            out,
            "<p>No previous saved scan of this folder.</p></section>"
        );
    };
    write!(out, "<p>Compared with the ")?;
    report_link(
        out,
        previous,
        &format!(
            "previous saved scan on {}",
            previous.recorded_at.replace('T', " ").replace('Z', " UTC")
        ),
    )?;
    write!(out, " of this folder.</p>")?;
    if !matches!(report.scan_status, ScanStatus::Complete) || previous.scan_status != "complete" {
        return writeln!(
            out,
            "<p class=\"caution\">Both scans must be complete to show a change.</p></section>"
        );
    }
    match &previous.scope_exclusions {
        Some(exclusions) if *exclusions != report.scope_exclusions => write!(
            out,
            "<p class=\"caution\">These scans used different exclusion rules, so some of the difference may be due to scan coverage.</p>"
        )?,
        None => write!(
            out,
            "<p class=\"caution\">The previous scan did not record its exclusion rules. Use the same exclusions in both scans for a like-for-like comparison.</p>"
        )?,
        _ => {}
    }
    write!(out, "<ul>")?;
    for (label, before, now) in [
        (
            "On disk",
            previous.allocated_bytes,
            report.totals.allocated_bytes,
        ),
        (
            "Clean first",
            previous.clean_first_bytes,
            report.cleanup_candidate_bytes,
        ),
    ] {
        write!(
            out,
            "<li><strong>{label}: {}</strong> ({} before; {} now)</li>",
            delta(now, Some(before)),
            size(before),
            size(now)
        )?;
    }
    writeln!(
        out,
        "</ul><p class=\"muted\">These are changes in scanned totals, not confirmed space freed on the volume. Items moved to Trash may still occupy space.</p></section>"
    )
}

fn change_cell(current: u128, previous: Option<u128>) -> String {
    let text = delta(current, previous);
    let class = match previous {
        Some(previous) if current < previous => "number gain",
        _ => "number",
    };
    format!("<td class=\"{class}\">{}</td>", html(&text))
}

fn run_details(out: &mut impl Write, entry: &Entry) -> io::Result<()> {
    write!(
        out,
        "<td class=\"item\"><details><summary>{}</summary><p class=\"path\"><code>{}</code></p>",
        html(&entry.recorded_at.replace('T', " ").replace('Z', " UTC")),
        html(&entry.root)
    )?;
    if !entry.top_locations.is_empty() {
        write!(
            out,
            "<p><strong>Largest clean-first locations</strong></p><ul>"
        )?;
        for location in &entry.top_locations {
            write!(
                out,
                "<li>{} - {} <code>{}</code></li>",
                size(location.allocated_bytes),
                html(&location.kind),
                html(&location.path)
            )?;
        }
        write!(out, "</ul>")?;
    }
    write!(out, "</details></td>")
}

fn progress(out: &mut impl Write, latest: &Entry, previous: Option<&Entry>) -> io::Result<()> {
    table_start(
        out,
        "progress",
        "Progress by kind",
        &format!(
            "Latest scan of {} compared with {}. Negative change means less data was scanned, not confirmed free space.",
            latest.root,
            previous.map_or("nothing (first scan)".into(), |p| format!(
                "the scan on {}",
                p.recorded_at.replace('T', " ").replace('Z', " UTC")
            ))
        ),
        &[
            "Scan #",
            "Kind",
            "Tier",
            "Places",
            "On disk now",
            "Before",
            "Change",
        ],
        false,
    )?;
    let mut kinds: Vec<&str> = latest.groups.iter().map(|g| g.kind.as_str()).collect();
    for group in previous.iter().flat_map(|p| &p.groups) {
        if !kinds.contains(&group.kind.as_str()) {
            kinds.push(&group.kind);
        }
    }
    for (index, kind) in kinds.iter().enumerate() {
        let now = latest.groups.iter().find(|g| g.kind == *kind);
        let before = previous.map(|p| {
            p.groups
                .iter()
                .find(|g| g.kind == *kind)
                .map_or(0, |g| g.allocated_bytes)
        });
        let current = now.map_or(0, |g| g.allocated_bytes);
        let tier = now
            .or_else(|| previous.and_then(|p| p.groups.iter().find(|g| g.kind == *kind)))
            .map_or(0, |g| g.tier);
        write!(
            out,
            "<tr data-order=\"{index}\" data-size=\"{current}\" data-name=\"{}\"><td class=\"number\">{}</td><td>{}</td><td><span class=\"badge tier-{tier}\">Tier {tier}</span></td><td class=\"number\">{}</td><td class=\"number\">{}</td><td class=\"number\">{}</td>{}</tr>",
            html(kind),
            index + 1,
            html(kind),
            count(now.map_or(0, |g| g.locations)),
            size(current),
            before.map_or_else(|| "-".into(), size),
            change_cell(current, before)
        )?;
    }
    table_end(out, !kinds.is_empty())
}

pub fn write_index(out: &mut impl Write, history: &History) -> io::Result<()> {
    write!(
        out,
        "{}<header><p class=\"eyebrow\">WHAT I AM STORING / SCAN HISTORY</p><h1>Cleanup progress</h1><p><span class=\"badge\">Local reports</span> <span class=\"badge\">Read-only</span></p></header>",
        template().0
    )?;
    if !history.unreadable_lines.is_empty() {
        write!(
            out,
            "<aside class=\"notice\"><strong>Some history lines could not be read</strong> (lines {}). Other runs are shown.</aside>",
            history
                .unreadable_lines
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        )?;
    }
    let latest_index = history.entries.len().checked_sub(1);
    let latest = latest_index.map(|index| (&history.entries[index], history.previous(index)));
    write!(
        out,
        "<section class=\"stats\" aria-label=\"History summary\">"
    )?;
    stat(
        out,
        "Saved scans",
        &count(history.entries.len()),
        "Each links to its full report",
    )?;
    if let Some((entry, previous)) = latest {
        stat(
            out,
            "Clean first now",
            &size(entry.clean_first_bytes),
            &format!(
                "{} since the previous scan of this folder",
                delta(
                    entry.clean_first_bytes,
                    previous.map(|p| p.clean_first_bytes)
                )
            ),
        )?;
        stat(
            out,
            "On disk now",
            &size(entry.allocated_bytes),
            &format!(
                "{} since the previous scan of this folder",
                delta(entry.allocated_bytes, previous.map(|p| p.allocated_bytes))
            ),
        )?;
    }
    write!(out, "</section>")?;
    search(out)?;
    if let Some((entry, previous)) = latest {
        progress(out, entry, previous)?;
    }
    table_start(
        out,
        "runs",
        "Saved scans",
        "Newest first. Change compares each run with the previous scan of the same folder; other folders are tracked separately.",
        &[
            "Scan #",
            "When / details",
            "Folder",
            "Status",
            "On disk",
            "Change",
            "Clean first",
            "Change",
            "Report",
        ],
        false,
    )?;
    for index in (0..history.entries.len()).rev() {
        let entry = &history.entries[index];
        let previous = history.previous(index);
        write!(
            out,
            "<tr data-order=\"{}\" data-size=\"{}\" data-name=\"{}\"><td class=\"number\">{}</td>",
            history.entries.len() - 1 - index,
            entry.allocated_bytes,
            html(&entry.root),
            index + 1
        )?;
        run_details(out, entry)?;
        write!(
            out,
            "<td class=\"path\">{}</td><td>{}</td><td class=\"number\">{}</td>{}<td class=\"number\">{}</td>{}<td>",
            html(&entry.root),
            html(&entry.scan_status),
            size(entry.allocated_bytes),
            change_cell(entry.allocated_bytes, previous.map(|p| p.allocated_bytes)),
            size(entry.clean_first_bytes),
            change_cell(
                entry.clean_first_bytes,
                previous.map(|p| p.clean_first_bytes)
            )
        )?;
        report_link(out, entry, "Open report")?;
        write!(out, "</td></tr>")?;
    }
    table_end(out, !history.entries.is_empty())?;
    write!(
        out,
        "<footer>Generated from history.jsonl in this folder. Reports contain private paths; keep this folder out of version control.</footer>{}",
        template().1
    )
}
