//! Where the disk space goes: Proton Manager's game prefixes, Steam's per-game prefixes and shader
//! caches (including those of games that are no longer installed), Proton builds, the installers'
//! prefix and backups. Only what's safe to lose can be removed from here, and that's checked again
//! at the moment it's removed.

use crate::ctx::Ctx;
use crate::{games, library, shadercache, steam};
use anyhow::{Result, bail};
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize)]
pub struct Item {
    /// "game" (one per game, whatever its launcher), "leftover" (the prefix and shader cache of a
    /// Steam game that's no longer installed), "build", "installers", "backups" (backups of games no
    /// longer in the library), "shared" (Mesa's shared shader cache: the desktop and other programs),
    /// "steamtools" (Steam's prefix 0, for its own test programs, no game's).
    pub kind: String,
    pub name: String,
    /// Games: "steam", "heroic" or "pm".
    pub launcher: String,
    /// The folders it counts (the first is the main one).
    pub paths: Vec<String>,
    /// Games: the prefix (0 when another game's row counts a prefix they share: see shared_with).
    pub prefix: u64,
    /// Games: the shader caches (driver sets, Proton's, the game's own).
    pub shaders: u64,
    /// Games: shaders compiled for an older driver.
    pub old_shaders: u64,
    /// Games: Proton Manager's backups of its prefix.
    pub backups: u64,
    /// Games: the game's own folder (0 when it is inside the prefix, which counts it, or another row
    /// counts the same folder).
    pub install: u64,
    /// All of it, each byte once (shader caches inside the prefix or the game folder count there).
    pub bytes: u64,
    /// Games: the game whose row counts the prefix this one shares.
    pub shared_with: String,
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

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Everything, biggest first within each kind.
pub fn scan(ctx: &Ctx) -> Vec<Item> {
    let mut out = Vec::new();
    let lib = library::Library::load(ctx);
    let history = shadercache::mesa_versions();
    let in_lib: HashSet<String> = lib.games.iter().map(|g| library::safe_id(&g.id)).collect();
    let all = games::all(ctx);
    // a prefix two games share (Heroic can) is counted on the first one's row
    let mut prefixes: std::collections::HashMap<PathBuf, String> = Default::default();
    let mut steam_seen: HashSet<String> = HashSet::new();
    let mut dirs: HashSet<PathBuf> = HashSet::new();
    let home = ctx.home.canonicalize().unwrap_or_else(|_| ctx.home.clone());
    for g in &all {
        let mut it = Item { kind: "game".into(), name: g.name.clone(), launcher: g.src.clone(), ..Default::default() };
        let pfx = PathBuf::from(&g.compat);
        if !g.compat.is_empty() && pfx.is_dir() {
            it.paths.push(path_str(&pfx));
            match prefixes.get(&pfx) {
                Some(first) => it.shared_with = first.clone(),
                None => {
                    prefixes.insert(pfx.clone(), g.name.clone());
                    it.prefix = size(&pfx);
                }
            }
        }
        // the game's own folder, unless it's inside the prefix (counted there) or holds your home
        let dir = if g.dir.is_empty() { PathBuf::new() } else { PathBuf::from(&g.dir).canonicalize().unwrap_or_default() };
        let dir_counted =
            !dir.as_os_str().is_empty() && dir.is_dir() && !(it.prefix > 0 && dir.starts_with(&pfx)) && !home.starts_with(&dir) && dirs.insert(dir.clone());
        if dir_counted {
            it.install = size(&dir);
            it.paths.push(path_str(&dir));
        }
        let in_dir = |p: &Path| dir_counted && p.starts_with(&dir);
        let mut covered = 0;
        // shader caches: each game's folders whole, then the game's own caches outside them
        let roots: Vec<PathBuf> = shadercache::roots(ctx, g).into_iter().filter(|p| p.is_dir()).collect();
        let rows = shadercache::list_with(ctx, g, &history);
        let mut parts: Vec<PathBuf> = roots.clone();
        for r in rows.iter().filter(|r| r.kind == "game") {
            for p in r.paths.iter().map(PathBuf::from) {
                if !parts.iter().any(|q| p.starts_with(q)) {
                    parts.push(p);
                }
            }
        }
        for p in &parts {
            let n = size(p);
            it.shaders += n;
            if (it.prefix > 0 && p.starts_with(&pfx)) || in_dir(p) {
                covered += n;
            }
            if !p.starts_with(&pfx) || g.compat.is_empty() {
                it.paths.push(path_str(p));
            }
        }
        it.old_shaders = rows.iter().filter(|r| r.kind == "driver" && !r.current).map(|r| r.size).sum();
        if g.src == "pm" {
            for d in library::backup_dirs(ctx, &lib.prefs, &g.id) {
                if d.is_dir() {
                    it.backups += size(&d);
                    it.paths.push(path_str(&d));
                }
            }
        }
        if g.src == "steam" {
            steam_seen.insert(g.id.clone());
        }
        // each byte once: the prefix and the game's folder hold the caches inside them, and the folder
        // holds a prefix kept inside it
        let prefix_in_dir = it.prefix > 0 && in_dir(&pfx);
        it.bytes = (it.install + if prefix_in_dir { 0 } else { it.prefix } + it.shaders + it.backups).saturating_sub(covered);
        if it.bytes > 0 || !it.paths.is_empty() {
            out.push(it);
        }
    }

    // Steam's folders no game above claims: uninstalled games, shortcuts, its shared prefix
    let installed = installed_appids(ctx);
    let names: std::collections::HashMap<String, String> = steam::games(ctx).into_iter().map(|g| (g.appid, g.name)).collect();
    let mut steam_items: std::collections::BTreeMap<String, Item> = Default::default();
    // a library's compatdata may be a link to another's: each folder is counted once
    let mut counted: HashSet<PathBuf> = HashSet::new();
    for l in steam::libraries(ctx) {
        for kind in ["compatdata", "shadercache"] {
            let Ok(rd) = fs::read_dir(l.join("steamapps").join(kind)) else { continue };
            for e in rd.flatten() {
                let id = e.file_name().to_string_lossy().into_owned();
                let p = e.path();
                if !p.is_dir()
                    || !id.chars().all(|c| c.is_ascii_digit())
                    || steam_seen.contains(&id)
                    || !counted.insert(p.canonicalize().unwrap_or_else(|_| p.clone()))
                {
                    continue;
                }
                let leftover_kind = !is_shortcut(&id) && !installed.contains(&id) && id != "0";
                let it = steam_items.entry(id.clone()).or_insert_with(|| Item {
                    // 0: no game's; Steam runs its DirectX test programs in it when it starts
                    kind: if id == "0" {
                        "steamtools"
                    } else if leftover_kind {
                        "leftover"
                    } else {
                        "game"
                    }
                    .into(),
                    launcher: "steam".into(),
                    name: names.get(&id).cloned().unwrap_or_else(|| match id.as_str() {
                        "0" => "Steam's own prefix".into(),
                        _ if is_shortcut(&id) => format!("Non-Steam game {id}"),
                        _ => format!("Steam app {id}"),
                    }),
                    ..Default::default()
                });
                let n = size(&p);
                if kind == "compatdata" {
                    it.prefix += n
                } else {
                    it.shaders += n
                }
                it.bytes += n;
                it.paths.push(path_str(&p));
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

    for b in crate::builds::list(ctx) {
        let dir = path_str(&b.dir);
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
            ..Default::default()
        });
    }
    let inst = library::installer_prefix(ctx, &lib.prefs);
    if inst.is_dir() {
        out.push(Item {
            kind: "installers".into(),
            name: "Installers' prefix".into(),
            bytes: size(&inst),
            removable: !in_use(&inst),
            paths: vec![path_str(&inst)],
            ..Default::default()
        });
    }
    // backups of games that are no longer in the library
    let root = library::prefix_root(ctx, &lib.prefs).join(".backups");
    let sched = library::scheduled_root(ctx, &lib.prefs);
    let mut orphans = Item { kind: "backups".into(), name: "Backups of games no longer in the library".into(), ..Default::default() };
    for r in [&root, &sched] {
        for e in fs::read_dir(r).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with('@') || n.starts_with('.') || in_lib.contains(&n) || !e.path().is_dir() {
                continue;
            }
            orphans.bytes += size(&e.path());
            orphans.paths.push(path_str(&e.path()));
        }
    }
    if orphans.bytes > 0 {
        out.push(orphans);
    }
    let shared: Vec<PathBuf> =
        ["mesa_shader_cache", "mesa_shader_cache_sf", "mesa_shader_cache_db"].iter().map(|n| ctx.home.join(".cache").join(n)).filter(|p| p.is_dir()).collect();
    let bytes = shared.iter().map(|p| size(p)).sum();
    if bytes > 0 {
        out.push(Item {
            kind: "shared".into(),
            name: "Shared shader cache (desktop and other programs)".into(),
            paths: shared.iter().map(|p| path_str(p)).collect(),
            bytes,
            ..Default::default()
        });
    }
    out.sort_by(|a, b| a.kind.cmp(&b.kind).then(b.bytes.cmp(&a.bytes)));
    out
}

/// What clearing a column of the disk space table did.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Cleared {
    pub freed: u64,
    /// How many games had something removed.
    pub games: usize,
    /// Games left alone, each with why ("Name: running").
    pub skipped: Vec<String>,
    /// Proton Manager's games whose prefix was removed: set up again at once.
    #[serde(skip)]
    pub recreate: Vec<String>,
}

/// A folder that holds a Wine prefix (directly, or in pfx/ as Steam's do).
fn is_prefix(dir: &Path) -> bool {
    [dir.to_path_buf(), dir.join("pfx")].iter().any(|p| p.join("system.reg").is_file() || p.join("drive_c").is_dir())
}

/// Clear one column of the disk space table for every game: "prefix" (each game's prefix; a game
/// installed inside its prefix keeps it), "shaders" (every shader cache a game has, its in-game ones
/// included) or "backups" (Proton Manager's backups of each game). A game whose prefix is in use is
/// skipped. Steam's folders of uninstalled games are not touched (they have their own Remove).
pub fn clear(ctx: &Ctx, what: &str) -> Result<Cleared> {
    if !["prefix", "shaders", "backups"].contains(&what) {
        bail!("unknown column {what:?}");
    }
    let lib = library::Library::load(ctx);
    let mut out = Cleared::default();
    let mut done: HashSet<PathBuf> = HashSet::new();
    for g in games::all(ctx) {
        let compat = PathBuf::from(&g.compat);
        let busy = !g.compat.is_empty() && in_use(&compat);
        let mut freed = 0;
        let mut errors = Vec::new();
        match what {
            "prefix" => {
                if g.compat.is_empty() || !compat.is_dir() || !done.insert(compat.clone()) {
                    continue;
                }
                if busy {
                    out.skipped.push(format!("{}: running", g.name));
                    continue;
                }
                let canon = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
                let inside = !g.dir.is_empty() && canon(Path::new(&g.dir)).starts_with(canon(&compat));
                if inside {
                    out.skipped.push(format!("{}: the game is installed in its prefix", g.name));
                    continue;
                }
                if !is_prefix(&compat) || compat.parent().is_none() || compat == ctx.home {
                    out.skipped.push(format!("{}: {} is not a prefix", g.name, compat.display()));
                    continue;
                }
                let n = size(&compat);
                match fs::remove_dir_all(&compat) {
                    Ok(()) => freed = n,
                    Err(e) => errors.push(format!("{}: {e}", compat.display())),
                }
                if g.src == "pm" {
                    out.recreate.push(g.id.clone());
                }
            }
            "shaders" => {
                if busy {
                    out.skipped.push(format!("{}: running", g.name));
                    continue;
                }
                // every cache folder whole (Proton Manager's own, the prefix's, Steam's), then the game's own caches
                for root in shadercache::roots(ctx, &g).into_iter().filter(|p| p.is_dir()) {
                    if !done.insert(root.clone()) {
                        continue;
                    }
                    let n = size(&root);
                    match fs::remove_dir_all(&root) {
                        Ok(()) => freed += n,
                        Err(e) => errors.push(format!("{}: {e}", root.display())),
                    }
                }
                let own: Vec<String> = shadercache::list(ctx, &g).into_iter().filter(|c| c.kind == "game").flat_map(|c| c.paths).collect();
                for p in own {
                    let n = size(Path::new(&p));
                    match shadercache::remove(ctx, &g, std::slice::from_ref(&p)) {
                        Ok(_) => freed += n,
                        Err(e) => errors.push(format!("{e:#}")),
                    }
                }
            }
            _ => {
                if g.src != "pm" {
                    continue;
                }
                for d in library::backup_dirs(ctx, &lib.prefs, &g.id) {
                    if !d.is_dir() || !done.insert(d.clone()) {
                        continue;
                    }
                    let n = size(&d);
                    match fs::remove_dir_all(&d) {
                        Ok(()) => freed += n,
                        Err(e) => errors.push(format!("{}: {e}", d.display())),
                    }
                }
            }
        }
        if !errors.is_empty() {
            out.skipped.push(format!("{}: {}", g.name, errors.join("; ")));
        }
        if freed > 0 {
            out.freed += freed;
            out.games += 1;
        }
    }
    Ok(out)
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
        bail!("{path} is not left over from an uninstalled Steam game");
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
