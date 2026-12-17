//! Where the disk space goes: Proton Manager's game prefixes, Steam's per-game prefixes and shader
//! caches (including those of games that are no longer installed), Proton builds, the installers'
//! prefix and backups. Only what's safe to lose can be removed from here, and that's checked again
//! at the moment it's removed.

use crate::ctx::Ctx;
use crate::{games, library, steam};
use anyhow::{Result, bail};
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    /// "prefix" (a Proton Manager game's), "steam" (an installed Steam game's prefix and shader
    /// cache), "leftover" (those of a Steam game that's no longer installed), "shortcut" (a non-Steam
    /// game added to Steam), "build", "installers", "backups".
    pub kind: String,
    pub name: String,
    /// The folders it counts (the first is the main one).
    pub paths: Vec<String>,
    pub bytes: u64,
    /// Can be removed from here (leftovers, the installers' prefix).
    pub removable: bool,
    /// Builds: how many games use it.
    pub used_by: usize,
}

/// Bytes on disk under `p`, links not followed (a prefix links to / and to the game's folder), each
/// file counted once however many hard links it has.
pub fn size(p: &Path) -> u64 {
    let mut seen = HashSet::new();
    let mut total = 0;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(m) = fs::symlink_metadata(&d) else { continue };
        if m.file_type().is_symlink() {
            continue;
        }
        if m.is_dir() {
            if let Ok(rd) = fs::read_dir(&d) {
                stack.extend(rd.flatten().map(|e| e.path()));
            }
            continue;
        }
        if m.nlink() > 1 && !seen.insert((m.dev(), m.ino())) {
            continue;
        }
        total += m.blocks() * 512;
    }
    total
}

/// Every app id Steam has installed in any library (games, runtimes, redistributables alike).
fn installed_appids(ctx: &Ctx) -> HashSet<String> {
    let mut ids = HashSet::new();
    for lib in steam::libraries(ctx) {
        let Ok(rd) = fs::read_dir(lib.join("steamapps")) else { continue };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if let Some(id) = n.strip_prefix("appmanifest_").and_then(|r| r.strip_suffix(".acf")) {
                ids.insert(id.to_string());
            }
        }
    }
    ids
}

/// Non-Steam games added to Steam get ids with the top bit set; Steam's own apps never do.
fn is_shortcut(appid: &str) -> bool {
    appid.parse::<u64>().map(|n| n >= 1 << 31).unwrap_or(false)
}

/// Is this a Steam prefix or shader cache of a game that's no longer installed, and not in use?
/// The folder has to be a library's steamapps/compatdata/<id> or steamapps/shadercache/<id>.
fn leftover(ctx: &Ctx, dir: &Path, installed: &HashSet<String>) -> bool {
    let (Some(id), Some(kind), Some(sa)) =
        (dir.file_name().and_then(|n| n.to_str()), dir.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()), dir.parent().and_then(Path::parent))
    else {
        return false;
    };
    let libs: Vec<PathBuf> = steam::libraries(ctx).into_iter().map(|l| l.join("steamapps")).collect();
    id.chars().all(|c| c.is_ascii_digit())
        && id != "0"
        && !is_shortcut(id)
        && !installed.contains(id)
        && (kind == "compatdata" || kind == "shadercache")
        && libs.iter().any(|l| l == sa)
        && !in_use(dir)
}

/// A wineserver is running for the prefix inside (a Steam prefix keeps it in pfx/).
fn in_use(dir: &Path) -> bool {
    let active = games::active_prefixes();
    [dir.to_path_buf(), dir.join("pfx")].iter().any(|p| games::server_name(p).is_some_and(|s| active.contains(&s)))
}

/// Everything, biggest first within each kind.
pub fn scan(ctx: &Ctx) -> Vec<Item> {
    let mut out = Vec::new();
    let lib = library::Library::load(ctx);
    for g in &lib.games {
        if !g.prefix.is_empty() && Path::new(&g.prefix).is_dir() {
            out.push(Item {
                kind: "prefix".into(),
                name: g.name.clone(),
                paths: vec![g.prefix.clone()],
                bytes: size(Path::new(&g.prefix)),
                removable: false,
                used_by: 0,
            });
        }
    }
    let installed = installed_appids(ctx);
    let names: std::collections::HashMap<String, String> = steam::games(ctx).into_iter().map(|g| (g.appid, g.name)).collect();
    let mut steam_items: std::collections::BTreeMap<String, Item> = Default::default();
    for l in steam::libraries(ctx) {
        for kind in ["compatdata", "shadercache"] {
            let Ok(rd) = fs::read_dir(l.join("steamapps").join(kind)) else { continue };
            for e in rd.flatten() {
                let id = e.file_name().to_string_lossy().into_owned();
                let p = e.path();
                if !p.is_dir() || !id.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let k = if is_shortcut(&id) {
                    "shortcut"
                } else if installed.contains(&id) || id == "0" {
                    "steam"
                } else {
                    "leftover"
                };
                let it = steam_items.entry(id.clone()).or_insert_with(|| Item {
                    kind: k.into(),
                    name: names.get(&id).cloned().unwrap_or_else(|| if id == "0" { "Steam's shared prefix".into() } else { format!("Steam app {id}") }),
                    paths: vec![],
                    bytes: 0,
                    removable: false,
                    used_by: 0,
                });
                it.bytes += size(&p);
                it.paths.push(p.to_string_lossy().into_owned());
            }
        }
    }
    for (_, mut it) in steam_items {
        if it.bytes == 0 {
            continue;
        }
        it.removable = it.kind == "leftover" && it.paths.iter().all(|p| leftover(ctx, Path::new(p), &installed));
        out.push(it);
    }
    let all = games::all(ctx);
    for b in crate::builds::list(ctx) {
        let dir = b.dir.to_string_lossy().into_owned();
        out.push(Item {
            kind: "build".into(),
            name: match b.location.as_str() {
                "steam" => format!("{} · Steam's copy", b.display_name),
                "heroic" => format!("{} · Heroic's copy", b.display_name),
                _ => b.display_name.clone(),
            },
            used_by: all.iter().filter(|g| g.proton_dir == dir).count(),
            bytes: size(&b.dir),
            paths: vec![dir],
            removable: false,
        });
    }
    let inst = library::installer_prefix(ctx, &lib.prefs);
    if inst.is_dir() {
        out.push(Item {
            kind: "installers".into(),
            name: "Installers' prefix".into(),
            bytes: size(&inst),
            removable: !in_use(&inst),
            paths: vec![inst.to_string_lossy().into_owned()],
            used_by: 0,
        });
    }
    let root = library::prefix_root(ctx, &lib.prefs);
    let mut backups = vec![root.join(".backups")];
    let sched = library::scheduled_root(ctx, &lib.prefs);
    if !sched.starts_with(&backups[0]) {
        backups.push(sched);
    }
    let backups: Vec<PathBuf> = backups.into_iter().filter(|p| p.is_dir()).collect();
    if !backups.is_empty() {
        out.push(Item {
            kind: "backups".into(),
            name: "Backups".into(),
            bytes: backups.iter().map(|p| size(p)).sum(),
            paths: backups.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
            removable: false,
            used_by: 0,
        });
    }
    out.sort_by(|a, b| a.kind.cmp(&b.kind).then(b.bytes.cmp(&a.bytes)));
    out
}

/// Remove a leftover Steam prefix or shader cache, or the installers' prefix, after checking again
/// that it is one and nothing uses it. Anything else is refused.
pub fn remove(ctx: &Ctx, path: &str) -> Result<()> {
    let p = Path::new(path);
    let lib = library::Library::load(ctx);
    let inst = library::installer_prefix(ctx, &lib.prefs);
    if p == inst {
        if in_use(p) {
            bail!("an installer is still running in it");
        }
    } else if !leftover(ctx, p, &installed_appids(ctx)) {
        bail!("{path} isn't the leftover of a Steam game that's no longer installed");
    }
    fs::remove_dir_all(p)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_skips_links_and_counts_hard_links_once() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("pfx");
        fs::create_dir_all(d.join("drive_c")).unwrap();
        fs::write(d.join("drive_c/a"), vec![1u8; 100_000]).unwrap();
        fs::hard_link(d.join("drive_c/a"), d.join("drive_c/b")).unwrap();
        std::os::unix::fs::symlink("/", d.join("z:")).unwrap();
        let s = size(&d);
        assert!((100_000..200_000).contains(&s), "{s}");
    }

    #[test]
    fn only_leftovers_of_uninstalled_steam_games_are_removable() {
        let t = tempfile::tempdir().unwrap();
        let ctx = Ctx::for_home(t.path());
        let sa = ctx.steam.join("steamapps");
        for id in ["10", "20", "3000000000"] {
            fs::create_dir_all(sa.join("compatdata").join(id).join("pfx")).unwrap();
        }
        fs::create_dir_all(sa.join("shadercache/20")).unwrap();
        fs::write(sa.join("appmanifest_10.acf"), "\"AppState\"\n{\n\t\"appid\"\t\t\"10\"\n\t\"name\"\t\t\"Kept\"\n}\n").unwrap();
        let installed = installed_appids(&ctx);
        assert!(!leftover(&ctx, &sa.join("compatdata/10"), &installed), "installed");
        assert!(leftover(&ctx, &sa.join("compatdata/20"), &installed));
        assert!(leftover(&ctx, &sa.join("shadercache/20"), &installed));
        assert!(!leftover(&ctx, &sa.join("compatdata/3000000000"), &installed), "a non-Steam shortcut's");
        assert!(!leftover(&ctx, &t.path().join("compatdata/20"), &installed), "not in a Steam library");
        assert!(remove(&ctx, &sa.join("compatdata/10").to_string_lossy()).is_err());
        assert!(remove(&ctx, t.path().to_str().unwrap()).is_err());
        remove(&ctx, &sa.join("compatdata/20").to_string_lossy()).unwrap();
        assert!(!sa.join("compatdata/20").exists() && sa.join("compatdata/10").exists());
    }
}
