use serde::Serialize;
use std::path::Path;

pub const SCORE_EXPLANATION: &str = "Rows are ordered by cleanup tier first (1 = regenerable developer/cache data, 2 = tool-managed developer data, 3 = review, 4 = keep/careful), then by priority = allocated bytes x (1 + activity age in days, capped at 365). Unknown age scores 0. Folder scores sum distinct file scores. Priority is not permission to delete.";

pub fn priority_score(allocated_bytes: u64, age_days: Option<u64>) -> u128 {
    age_days.map_or(0, |days| {
        u128::from(allocated_bytes) * u128::from(1 + days.min(365))
    })
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupTier {
    CleanFirst,
    ToolManaged,
    Review,
    Careful,
}

impl CleanupTier {
    pub fn number(self) -> u8 {
        self as u8 + 1
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::CleanFirst => "Clean first",
            Self::ToolManaged => "Use dev tools",
            Self::Review => "Review",
            Self::Careful => "Keep/careful",
        }
    }
}

#[derive(Clone, Copy, Serialize)]
pub struct CleanupAdvice {
    pub category: &'static str,
    pub tier: CleanupTier,
    pub guidance: &'static str,
}

impl CleanupAdvice {
    pub fn label(&self) -> &'static str {
        match self.category {
            "cache" => "Cache",
            "dev_artifact" => "Dev build",
            "container_data" => "Docker/VM",
            "backup" => "Backup",
            "cloud_synced" => "Synced",
            "developer_data" => "Developer",
            "repository_metadata" => "Git data",
            "application_data" => "App data",
            "credentials" | "system_data" => "Protected",
            _ => "User data",
        }
    }
}

const fn advice(category: &'static str, guidance: &'static str) -> CleanupAdvice {
    let tier = match category.as_bytes() {
        b"cache" | b"dev_artifact" | b"container_data" => CleanupTier::CleanFirst,
        b"developer_data" => CleanupTier::ToolManaged,
        b"application_data" | b"user_data" => CleanupTier::Review,
        _ => CleanupTier::Careful,
    };
    CleanupAdvice {
        category,
        tier,
        guidance,
    }
}

const DOCKER: &str = "Container images, build cache and VM disk. Run `docker system df`, then `docker builder prune` and `docker image prune -a`; check volumes before `docker system prune --volumes`. Never delete the VM disk file directly.";
const DEV_ARTIFACT: &str = "Regenerable developer build output or package download. Delete with the tool stopped; it is rebuilt or re-downloaded when needed.";

fn is_dev_artifact(part: &str) -> bool {
    matches!(
        part,
        "node_modules"
            | "DerivedData"
            | "__pycache__"
            | ".gradle"
            | ".npm"
            | ".pnpm-store"
            | ".next"
            | ".nuxt"
            | ".turbo"
            | ".parcel-cache"
            | ".angular"
    ) || part.ends_with(" DeviceSupport")
}

pub fn cleanup_advice(path: &Path) -> CleanupAdvice {
    let parts: Vec<_> = path.iter().filter_map(|part| part.to_str()).collect();
    let contains = |sequence: &[&str]| {
        parts
            .windows(sequence.len())
            .any(|window| window == sequence)
    };
    if path.starts_with("/System")
        || path.starts_with("/Applications")
        || path.starts_with("/usr")
        || path.starts_with("/Library")
    {
        return advice(
            "system_data",
            "System/application data: do not delete individual files based on this ranking.",
        );
    }
    if contains(&["Library", "CloudStorage"])
        || contains(&["Library", "Mobile Documents"])
        || parts.iter().any(|part| {
            matches!(*part, "Google Drive" | "Dropbox" | "OneDrive")
                || part.starts_with("OneDrive-")
        })
    {
        return advice(
            "cloud_synced",
            "Do not delete to offload: deletion may sync remotely. Verify upload and use the provider's release-local-copy control.",
        );
    }
    if parts.iter().any(|part| {
        matches!(
            part.to_ascii_lowercase().as_str(),
            "backup" | "backups" | "mobilebackup" | "world_auto_backup"
        )
    }) {
        return advice(
            "backup",
            "Backup data: verify another restore point and retention policy before removing anything.",
        );
    }
    if parts
        .iter()
        .any(|part| matches!(*part, ".ssh" | ".gnupg" | ".aws"))
    {
        return advice(
            "credentials",
            "Credential/configuration data: do not remove based on size or age.",
        );
    }
    if contains(&["Library", "Containers", "com.docker.docker"])
        || parts
            .iter()
            .any(|part| matches!(*part, ".colima" | ".orbstack"))
    {
        return advice("container_data", DOCKER);
    }
    if parts.iter().any(|part| is_dev_artifact(part))
        || contains(&[".cargo", "registry"])
        || contains(&[".m2", "repository"])
        || contains(&["CoreSimulator", "Caches"])
    {
        return advice("dev_artifact", DEV_ARTIFACT);
    }
    if contains(&["Library", "Caches"]) || parts.contains(&".cache") {
        return advice(
            "cache",
            "Regenerable cache: quit the owning application first, then delete it or use the app's cleanup control. Expect it to be rebuilt.",
        );
    }
    if contains(&["Library", "Developer"])
        || contains(&["Library", "Android"])
        || contains(&[".android", "avd"])
    {
        return advice(
            "developer_data",
            "SDK/emulator/simulator data: remove unused devices or packages through Xcode (`xcrun simctl delete unavailable`) or Android Studio, not individual disk images.",
        );
    }
    if parts.contains(&".git") {
        return advice(
            "repository_metadata",
            "Git history and metadata: do not delete individual files; use Git maintenance or remove an entire unneeded checkout after review.",
        );
    }
    if parts.contains(&"Library") {
        return advice(
            "application_data",
            "Library/app state may contain databases, volumes, or user data. Inspect this folder and use the owning application's cleanup tools.",
        );
    }
    advice(
        "user_data",
        "Review contents and whether a copy is needed; old timestamps do not prove a file is disposable.",
    )
}

/// A folder that can be removed or pruned as a unit because it is regenerable or tool-managed.
#[derive(Clone, Copy)]
pub struct Candidate {
    pub kind: &'static str,
    pub advice: CleanupAdvice,
}

pub fn cleanup_candidate(path: &Path) -> Option<Candidate> {
    let name = path.file_name()?.to_str()?;
    let parent = path.parent()?;
    let parent_name = parent.file_name().and_then(|name| name.to_str());
    let grandparent_name = parent
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str());
    let sibling = |file: &str| parent.join(file).is_file();
    let found = |kind, category, guidance| Some((kind, category, guidance));
    let (kind, category, guidance) = match (grandparent_name, parent_name, name) {
        (_, _, "node_modules") => found(
            "Node.js packages",
            "dev_artifact",
            "Project dependencies. Delete the folder; restore with `npm install`, `pnpm install` or `yarn` when you work on the project again.",
        ),
        (_, Some("Xcode"), "DerivedData") => found(
            "Xcode DerivedData",
            "dev_artifact",
            "Xcode build cache. Quit Xcode and delete; projects rebuild it on the next build.",
        ),
        (_, Some("Xcode"), support) if support.ends_with(" DeviceSupport") => found(
            "Xcode device support",
            "dev_artifact",
            "Debug symbols per device OS version. Delete old versions; Xcode re-creates them when a device connects.",
        ),
        (_, Some("CoreSimulator"), "Caches") => found(
            "Simulator caches",
            "dev_artifact",
            "Simulator dyld/runtime caches. Quit Simulator and delete; rebuilt on next launch.",
        ),
        (_, Some("CoreSimulator"), "Devices") => found(
            "iOS simulators",
            "developer_data",
            "Simulator devices may hold test app data. Run `xcrun simctl delete unavailable`, then delete unused devices in Xcode > Devices and Simulators.",
        ),
        (_, Some("Android"), "sdk") => found(
            "Android SDK",
            "developer_data",
            "Remove unused platforms and system images in Android Studio > SDK Manager (or `sdkmanager --uninstall`).",
        ),
        (Some("versions"), Some("node"), _) if path.iter().any(|part| part == ".nvm") => found(
            "nvm Node.js version",
            "developer_data",
            "An installed Node.js version with its global packages. Check `nvm ls`, then remove versions you no longer use with `nvm uninstall <version>`; keep the active one.",
        ),
        (_, Some(".android"), "avd") => found(
            "Android emulators",
            "developer_data",
            "Delete unused virtual devices in Android Studio > Device Manager; wipe data on the ones you keep.",
        ),
        (Some("Library"), Some("Containers"), "com.docker.docker") => {
            found("Docker Desktop", "container_data", DOCKER)
        }
        (_, _, ".colima" | ".orbstack") => found("Container VM", "container_data", DOCKER),
        (Some("Library"), Some("Caches"), "Homebrew") => found(
            "Homebrew cache",
            "cache",
            "Downloaded bottles and sources. Run `brew cleanup --prune=all`.",
        ),
        (Some("Library"), Some("Caches"), "pip") => found(
            "pip cache",
            "cache",
            "Python package downloads. Run `pip cache purge`.",
        ),
        (Some("Library"), Some("Caches"), "Yarn") => found(
            "Yarn cache",
            "cache",
            "Yarn package cache. Run `yarn cache clean`.",
        ),
        (Some("Library"), Some("Caches"), _) | (_, Some(".cache"), _) => found(
            "App cache",
            "cache",
            "Regenerable application cache. Quit the app, then delete the folder or use its cleanup control; it is rebuilt as needed.",
        ),
        (_, _, ".npm") => found(
            "npm cache",
            "dev_artifact",
            "npm download cache. Run `npm cache clean --force`.",
        ),
        (_, _, ".pnpm-store") | (_, Some("pnpm"), "store") => found(
            "pnpm store",
            "dev_artifact",
            "pnpm content store. Run `pnpm store prune`.",
        ),
        (_, Some(".gradle"), "caches" | "wrapper") => found(
            "Gradle cache",
            "dev_artifact",
            "Gradle dependencies and distributions. Run `gradle --stop`, then delete; re-downloaded on the next build.",
        ),
        (_, Some(".m2"), "repository") => found(
            "Maven repository",
            "dev_artifact",
            "Maven dependency cache. Delete; dependencies re-download on the next build.",
        ),
        (_, Some(".cargo"), "registry") => found(
            "Cargo registry",
            "dev_artifact",
            "Rust crate downloads. Delete with no cargo process running; crates re-download on demand.",
        ),
        (_, _, "target") if sibling("Cargo.toml") => found(
            "Rust build output",
            "dev_artifact",
            "Rust build output. Run `cargo clean` in the project (or delete the folder).",
        ),
        (_, _, "build") if sibling("build.gradle") || sibling("build.gradle.kts") => found(
            "Gradle build output",
            "dev_artifact",
            "Gradle build output. Run `./gradlew clean` in the project.",
        ),
        (_, _, "Pods") if sibling("Podfile") => found(
            "CocoaPods",
            "dev_artifact",
            "CocoaPods dependencies. Delete; restore with `pod install`.",
        ),
        (_, _, ".venv" | "venv") if path.join("pyvenv.cfg").is_file() => found(
            "Python virtualenv",
            "dev_artifact",
            "Python environment. Delete; recreate with `python3 -m venv` and reinstall requirements.",
        ),
        (_, _, "__pycache__") => found(
            "Python bytecode",
            "dev_artifact",
            "Compiled Python bytecode. Safe to delete; regenerated automatically.",
        ),
        (_, _, ".next" | ".nuxt" | ".turbo" | ".parcel-cache" | ".angular") => found(
            "JS build cache",
            "dev_artifact",
            "Frontend framework build cache. Delete; rebuilt on the next build.",
        ),
        _ => None,
    }?;
    let context = cleanup_advice(path).category;
    if matches!(context, "system_data" | "backup" | "credentials") {
        return None;
    }
    Some(Candidate {
        kind,
        advice: advice(category, guidance),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_caps_age_and_keeps_unknown_age_distinct() {
        assert_eq!(priority_score(1_000, Some(0)), 1_000);
        assert_eq!(priority_score(1_000, Some(365)), 366_000);
        assert_eq!(priority_score(1_000, Some(u64::MAX)), 366_000);
        assert_eq!(priority_score(u64::MAX, None), 0);
        assert_eq!(
            priority_score(u64::MAX, Some(365)),
            u128::from(u64::MAX) * 366
        );
    }

    #[test]
    fn system_cache_paths_are_not_presented_as_user_cache_cleanup() {
        let advice = cleanup_advice(Path::new("/System/Library/Caches/example"));
        assert_eq!(advice.category, "system_data");
        assert!(advice.guidance.contains("do not delete"));
        assert!(cleanup_candidate(Path::new("/Library/Caches/example")).is_none());
    }

    #[test]
    fn tiers_put_regenerable_data_before_user_data_and_protected_data_last() {
        let tier = |path: &str| cleanup_advice(Path::new(path)).tier;
        assert_eq!(
            tier("/Users/a/web/node_modules/x/index.js"),
            CleanupTier::CleanFirst
        );
        assert_eq!(
            tier("/Users/a/Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw"),
            CleanupTier::CleanFirst
        );
        assert_eq!(
            tier("/Users/a/Library/Developer/CoreSimulator/Devices/x/data"),
            CleanupTier::ToolManaged
        );
        assert_eq!(tier("/Users/a/Documents/a.zip"), CleanupTier::Review);
        assert_eq!(
            tier("/Users/a/backups/web/node_modules/x"),
            CleanupTier::Careful
        );
        assert!(cleanup_candidate(Path::new("/Users/a/backups/web/node_modules")).is_none());
    }
}
