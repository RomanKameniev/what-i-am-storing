use super::{html, html_errors, html_header, search, stat, table_end, table_start, template};
use crate::cloud::CloudReport;
use crate::format::{count, provider_name};
use std::io::{self, Write};

pub fn write_cloud_html(out: &mut impl Write, report: &CloudReport) -> io::Result<()> {
    html_header(
        out,
        "Your cloud-drive hints",
        &report.home,
        report.scan_status,
    )?;
    write!(
        out,
        "<section class=\"stats\" aria-label=\"Cloud discovery summary\">"
    )?;
    stat(
        out,
        "Local roots found",
        &count(report.providers.len()),
        "Directory hints, not verified accounts",
    )?;
    stat(
        out,
        "Cloud available space",
        "Unknown",
        "Requires an authenticated quota integration",
    )?;
    write!(
        out,
        "</section><p class=\"muted\">{}</p>",
        html(report.limitation)
    )?;
    html_errors(out, &report.errors)?;
    search(out)?;
    table_start(
        out,
        "providers",
        "Providers",
        "Local roots only; no login, account verification, quota check or transfer.",
        &["Scan #", "Provider / details", "Cloud available", "Status"],
        false,
    )?;
    for (index, provider) in report.providers.iter().enumerate() {
        write!(
            out,
            "<tr data-order=\"{index}\" data-priority=\"0\" data-size=\"0\" data-name=\"{}\"><td class=\"number\">{}</td><td class=\"item\"><details><summary>{}</summary><p class=\"path\"><code>{}</code></p><p>Local directory hint only.</p></details></td><td>Unknown</td><td><span class=\"badge\">Not transfer-ready</span></td></tr>",
            html(provider_name(provider.provider)),
            index + 1,
            provider_name(provider.provider),
            html(&provider.root.path)
        )?;
    }
    table_end(out, !report.providers.is_empty())?;
    write!(
        out,
        "<p class=\"muted\">{} symlink discovery paths skipped. No roots found does not rule out cloud accounts.</p><footer>Offline report. Paths can be sensitive: share only deliberately.</footer>{}",
        report.skipped_symlinks,
        template().1
    )
}
