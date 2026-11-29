use crate::ranking::CleanupAdvice;
use crate::scan::{ReportPath, Sort};
use std::path::Path;

pub(crate) fn size(bytes: u128) -> String {
    for (index, unit) in ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"]
        .iter()
        .enumerate()
        .rev()
    {
        let divisor = 1u128 << ((index + 1) * 10);
        if bytes >= divisor {
            return format!(
                "{}.{} {unit}",
                bytes / divisor,
                (bytes % divisor) * 10 / divisor
            );
        }
    }
    format!("{bytes} B")
}

pub(crate) fn count(value: usize) -> String {
    let digits = value.to_string();
    let mut result = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            result.push(',');
        }
        result.push(digit);
    }
    result
}

pub(crate) fn review(advice: &CleanupAdvice) -> String {
    format!("{} {}", advice.tier.number(), advice.label())
}

pub(crate) fn last_active(days: Option<u64>) -> String {
    days.map_or_else(|| "Unknown".into(), |days| format!("{days}d ago"))
}

pub(crate) fn relative_path(root: &ReportPath, path: &ReportPath) -> String {
    Path::new(&path.path).strip_prefix(&root.path).map_or_else(
        |_| path.path.clone(),
        |relative| relative.to_string_lossy().into_owned(),
    )
}

pub(crate) fn order(sort: Sort) -> &'static str {
    match sort {
        Sort::Priority => "review priority",
        Sort::Size => "on-disk size",
        Sort::Age => "activity age",
    }
}

pub(crate) fn provider_name(provider: &str) -> &'static str {
    match provider {
        "google_drive" => "Google Drive",
        "icloud" => "iCloud Drive",
        "onedrive" => "OneDrive",
        "dropbox" => "Dropbox",
        "box" => "Box",
        "pcloud" => "pCloud",
        _ => "Unknown provider",
    }
}

/// Signed change against an earlier scan of the same folder.
pub(crate) fn delta(current: u128, previous: Option<u128>) -> String {
    match previous {
        None => "first scan".into(),
        Some(previous) if current == previous => "no change".into(),
        Some(previous) if current >= previous => format!("+{}", size(current - previous)),
        Some(previous) => format!("-{}", size(previous - current)),
    }
}
