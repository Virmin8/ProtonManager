//! Is there a newer Proton Manager? Releases are published on GitHub along with a pacman repository,
//! so the user's normal system update installs them. The app says when one is out, and once pacman
//! has replaced it on disk, offers a restart into the new version.

use crate::ctx::{Ctx, read_lossy, write_atomic};
use crate::installer::{UA, agent, now};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const REPO: &str = "Virmin8/ProtonManager";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const PACKAGE: &str = "proton-manager";

#[derive(Debug, Clone, Serialize)]
pub struct AppUpdate {
    /// The running version.
    pub current: String,
    /// The newest release on GitHub (None when offline and nothing is cached).
    pub latest: Option<String>,
    /// The version pacman has installed, when installed from the package.
    pub installed: Option<String>,
    /// Runs from an AppImage: a new version is downloaded by hand.
    pub app_image: bool,
    /// The release page.
    pub url: String,
}

/// Is version a newer than b? Compares the dotted numbers; anything after a '-' is ignored.
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> { v.trim_start_matches('v').split('-').next().unwrap_or("").split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    let (a, b) = (parts(a), parts(b));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

/// The version pacman's local database lists for the package (`proton-manager-<version>-<rel>`).
pub fn installed_package_version(db: &Path) -> Option<String> {
    let prefix = format!("{PACKAGE}-");
    fs::read_dir(db).ok()?.flatten().find_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        let rest = name.strip_prefix(&prefix)?;
        // <version>-<pkgrel>: exactly one more dash, so "proton-manager-git-..." doesn't match
        let (ver, rel) = rest.split_once('-')?;
        (!rel.contains('-') && ver.starts_with(|c: char| c.is_ascii_digit())).then(|| ver.to_string())
    })
}

#[derive(Serialize, Deserialize)]
struct Cached {
    fetched: u64,
    tag: String,
}

/// The newest release's version, asked of GitHub at most every 6 hours.
fn latest(ctx: &Ctx, force: bool) -> Option<String> {
    let cache = ctx.home.join(".cache/proton-manager/app-release.json");
    let cached: Option<Cached> = read_lossy(&cache).and_then(|t| serde_json::from_str(&t).ok());
    if let Some(c) = &cached
        && !force
        && now().saturating_sub(c.fetched) < 6 * 3600
    {
        return Some(c.tag.trim_start_matches('v').to_string());
    }
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
    }
    let fetched = agent()
        .get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .header("User-Agent", UA)
        .header("Accept", "application/vnd.github+json")
        .call()
        .ok()
        .and_then(|mut r| r.body_mut().read_json::<Release>().ok());
    match fetched {
        Some(r) => {
            if let Ok(t) = serde_json::to_string(&Cached { fetched: now(), tag: r.tag_name.clone() }) {
                let _ = write_atomic(&cache, t.as_bytes());
            }
            Some(r.tag_name.trim_start_matches('v').to_string())
        }
        None => cached.map(|c| c.tag.trim_start_matches('v').to_string()),
    }
}

pub fn check(ctx: &Ctx, force: bool) -> AppUpdate {
    let app_image = crate::program::app_image().is_some();
    AppUpdate {
        current: VERSION.into(),
        latest: latest(ctx, force),
        installed: if app_image { None } else { installed_package_version(Path::new("/var/lib/pacman/local")) },
        app_image,
        url: format!("https://github.com/{REPO}/releases/latest"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("1.0.1", "1.0.0"));
        assert!(newer("v1.10.0", "1.9.9"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("0.9", "1.0.0"));
        assert!(newer("2", "1.9.9"));
    }

    #[test]
    fn pacman_db() {
        let d = tempfile::tempdir().unwrap();
        for n in ["proton-manager-git-r12.abc-1", "proton-manager-1.2.0-1", "otherpkg-0.5-1"] {
            fs::create_dir(d.path().join(n)).unwrap();
        }
        assert_eq!(installed_package_version(d.path()).as_deref(), Some("1.2.0"));
    }
}
