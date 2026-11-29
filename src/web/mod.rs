mod cloud;
mod history;

mod scan;

pub use cloud::write_cloud_html;
pub use history::write_index;

pub use scan::write_html;

use crate::ranking::CleanupAdvice;
use crate::scan::{ReportPath, ScanIssue, ScanStatus};
use std::io::{self, Write};

pub(crate) fn html(value: &str) -> String {
    let mut result = String::new();
    for character in value.chars() {
        match character {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '"' => result.push_str("&quot;"),
            '\'' => result.push_str("&#39;"),
            control if control.is_control() => result.extend(control.escape_default()),
            other => result.push(other),
        }
    }
    result
}

pub(crate) fn template() -> (&'static str, &'static str) {
    include_str!("template.html")
        .split_once("<!-- REPORT -->")
        .expect("HTML template has a report marker")
}

pub(crate) fn html_header(
    out: &mut impl Write,
    title: &str,
    root: &ReportPath,
    status: ScanStatus,
) -> io::Result<()> {
    write!(
        out,
        "{}<header><p class=\"eyebrow\">WHAT I AM STORING / LOCAL REPORT</p><h1>{}</h1><p class=\"root\">{}</p><p><span class=\"badge\">{} scan</span> <span class=\"badge\">Read-only</span></p></header>",
        template().0,
        html(title),
        html(&root.path),
        status.label()
    )?;
    writeln!(
        out,
        "<aside class=\"notice\"><strong>Review, don't delete blindly.</strong> Age is a filesystem hint, not a last-used date. Old bytes are not guaranteed cleanup savings. This page cannot move, delete or upload files.</aside>"
    )
}

pub(crate) fn stat(out: &mut impl Write, label: &str, value: &str, note: &str) -> io::Result<()> {
    write!(
        out,
        "<article class=\"stat\"><h2>{}</h2><p class=\"value\">{}</p><p>{}</p></article>",
        html(label),
        html(value),
        html(note)
    )
}

pub(crate) fn html_errors(out: &mut impl Write, errors: &[ScanIssue]) -> io::Result<()> {
    if errors.is_empty() {
        return Ok(());
    }
    write!(
        out,
        "<section class=\"notice\"><h2>Scan errors ({})</h2><ul>",
        errors.len()
    )?;
    for issue in errors {
        write!(
            out,
            "<li><strong>{}</strong>: <code>{}</code> - {}</li>",
            html(issue.operation),
            html(&issue.path.path),
            html(&issue.message)
        )?;
    }
    write!(out, "</ul></section>")
}

pub(crate) fn details_cell(
    out: &mut impl Write,
    label: &str,
    path: &ReportPath,
    advice: &CleanupAdvice,
    score: u128,
) -> io::Result<()> {
    write!(
        out,
        "<td class=\"item\"><details><summary>{}</summary><p class=\"path\"><strong>Full path</strong><br><code>{}</code></p><p>{}</p><p class=\"muted\">Priority index: {score} (not bytes recoverable)</p>",
        html(label),
        html(&path.path),
        html(advice.guidance)
    )?;
    if let Some(raw) = &path.path_bytes_hex {
        write!(
            out,
            "<p>Non-UTF-8 path; raw bytes (hex): <code>{}</code></p>",
            html(raw)
        )?;
    }
    write!(out, "</details></td>")
}

pub(crate) fn table_start(
    out: &mut impl Write,
    id: &str,
    title: &str,
    note: &str,
    columns: &[&str],
    age_sort: bool,
) -> io::Result<()> {
    write!(
        out,
        "<section class=\"report-section\"><h2>{title}</h2><p class=\"muted\">{}</p><div class=\"table-tools\" hidden><label>Sort {title}<select data-table=\"{id}\"><option value=\"order\">Scan order</option><option value=\"name\">Name</option>",
        html(note)
    )?;
    if !matches!(id, "providers" | "groups" | "runs" | "progress") {
        write!(out, "<option value=\"priority\">Priority</option>")?;
    }
    if id != "providers" {
        write!(out, "<option value=\"size\">On-disk size</option>")?;
    }
    if age_sort {
        write!(out, "<option value=\"age\">Activity age</option>")?;
    }
    write!(
        out,
        "</select></label><p class=\"row-count\" aria-live=\"polite\"></p></div><div class=\"table-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"{title} table\"><table id=\"{id}\"><caption>{title}: included scan rows</caption><thead><tr>"
    )?;
    for column in columns {
        write!(out, "<th scope=\"col\">{}</th>", html(column))?;
    }
    write!(out, "</tr></thead><tbody>")
}

pub(crate) fn table_end(out: &mut impl Write, has_rows: bool) -> io::Result<()> {
    write!(
        out,
        "</tbody></table><p class=\"empty-state\"{}>No included rows to show.</p></div></section>",
        if has_rows { " hidden" } else { "" }
    )
}

pub(crate) fn badge(out: &mut impl Write, advice: &CleanupAdvice) -> io::Result<()> {
    write!(
        out,
        "<span class=\"badge tier-{}\">{}</span><small>Tier {} - {}</small>",
        advice.tier.number(),
        advice.label(),
        advice.tier.number(),
        advice.tier.label()
    )
}

pub(crate) fn search(out: &mut impl Write) -> io::Result<()> {
    write!(
        out,
        "<div class=\"search-tools\" hidden><label for=\"search\">Search included names, paths or review notes</label><input id=\"search\" type=\"search\" placeholder=\"For example: node_modules, Docker, Caches\" autocomplete=\"off\"></div><noscript><p>Search and sort require JavaScript. All included statistics, rows, and expandable details remain readable without it.</p></noscript>"
    )
}
