//! A game's shader caches: the Mesa sets each graphics driver build compiles (Proton Manager's own
//! folder for the game, the prefix's shadercache folder, Steam's), Proton's other caches there, and the
//! caches games write themselves (Unreal's .ushaderprecache, …). Listed in Game settings to remove one
//! by one, and, with Settings::tidy_shader_caches, the sets of an older driver go by themselves.

use crate::ctx::Ctx;
use crate::games::Game;
use anyhow::{Result, bail};
use serde::Serialize;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ShaderCache {
    /// "driver" (one driver's Mesa set), "proton" (Proton's other caches) or "game" (the game's own).
    pub kind: String,
    /// "Mesa 26.3.3-1", "VKD3D-Proton cache", or the file's name.
    pub label: String,
    /// Where it is: "Proton Manager's cache", "Prefix", "Steam", or the folder in the prefix.
    pub place: String,
    /// A driver set compiled for the driver installed now.
    pub current: bool,
    pub size: u64,
    /// Last written (Unix seconds).
    pub used: i64,
    pub paths: Vec<String>,
}

/// Mesa's versions over time from pacman's log: (installed at, version without epoch).
fn mesa_history(log: &str) -> Vec<(i64, String)> {
    let mut out = Vec::new();
    for line in log.lines() {
        let Some((ts, rest)) = line.strip_prefix('[').and_then(|l| l.split_once("] [ALPM] ")) else { continue };
        let mut w = rest.splitn(3, ' ');
        let (Some(action), Some(pkg), Some(ver)) = (w.next(), w.next(), w.next()) else { continue };
        if !matches!(action, "installed" | "upgraded" | "downgraded" | "reinstalled") || !matches!(pkg, "mesa" | "mesa-git") {
            continue;
        }
        let ver = ver.trim().trim_start_matches('(').trim_end_matches(')');
        let ver = ver.rsplit(" -> ").next().unwrap_or(ver);
        let ver = ver.split_once(':').map_or(ver, |(_, v)| v);
        if let Some(t) = crate::ctx::iso_time(ts) {
            out.push((t as i64, ver.to_string()));
        }
    }
    out
}

fn installed_mesa(root: &Path) -> Vec<(i64, String)> {
    fs::read_to_string(root.join("var/log/pacman.log")).map(|l| mesa_history(&l)).unwrap_or_default()
}

/// When the system's Mesa drivers were last installed: the newest change time (ctime, which pacman
/// sets at install; the file times are the package's build time) of the Vulkan drivers and the
/// Gallium library, 64- and 32-bit. None without Mesa (NVIDIA's own driver).
fn mesa_installed_at(root: &Path) -> Option<i64> {
    ["usr/lib", "usr/lib32"]
        .iter()
        .flat_map(|d| fs::read_dir(root.join(d)).into_iter().flatten().flatten())
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            (n.starts_with("libvulkan_") || n.starts_with("libgallium-")) && n.ends_with(".so")
        })
        .filter_map(|e| fs::metadata(e.path()).ok().map(|m| m.ctime()))
        .max()
}

/// The last time anything in a folder (or a file) was written (seconds), and its size in bytes.
fn last_write_and_size(p: &Path) -> (i64, u64) {
    let Ok(m) = fs::symlink_metadata(p) else { return (0, 0) };
    if !m.is_dir() {
        return (m.mtime(), m.len());
    }
    let (mut newest, mut size) = (m.mtime(), 0);
    for e in fs::read_dir(p).into_iter().flatten().flatten() {
        let (n, s) = last_write_and_size(&e.path());
        newest = newest.max(n);
        size += s;
    }
    (newest, size)
}

fn born(p: &Path) -> i64 {
    let m = fs::symlink_metadata(p).ok();
    let created = m.as_ref().and_then(|m| m.created().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
    created.or(m.map(|m| m.mtime())).unwrap_or(0)
}

/// The driver folders in a mesa_shader_cache_sf: Mesa names each after a hash of the driver build.
fn driver_dirs(sf: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(sf)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            matches!(n.len(), 32 | 64) && n.bytes().all(|b| b.is_ascii_hexdigit()) && e.file_type().is_ok_and(|t| t.is_dir())
        })
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// One row per driver build in a mesa_shader_cache_sf, named by the Mesa version installed when its
/// folders were made (a driver writes a 32- and a 64-character folder; both go in its row).
fn driver_sets(sf: &Path, place: &str, history: &[(i64, String)]) -> Vec<ShaderCache> {
    let now = history.last().map(|(_, v)| v.as_str());
    let mut rows: Vec<(String, ShaderCache)> = Vec::new();
    for dir in driver_dirs(sf) {
        let b = born(&dir);
        let version = history.iter().rev().find(|(at, _)| *at <= b).map(|(_, v)| v.clone());
        // without pacman's log: one row per day the folders were made
        let key = version.clone().unwrap_or_else(|| format!("@{}", b / 86_400));
        let (used, size) = last_write_and_size(&dir);
        let path = dir.to_string_lossy().into_owned();
        match rows.iter_mut().find(|(k, _)| *k == key) {
            Some((_, r)) => {
                r.size += size;
                r.used = r.used.max(used);
                r.paths.push(path);
            }
            None => rows.push((
                key,
                ShaderCache {
                    kind: "driver".into(),
                    label: version.as_ref().map_or("Graphics driver".into(), |v| format!("Mesa {v}")),
                    place: place.into(),
                    current: version.is_some() && version.as_deref() == now,
                    size,
                    used,
                    paths: vec![path],
                },
            )),
        }
    }
    let mut out: Vec<ShaderCache> = rows.into_iter().map(|(_, r)| r).collect();
    if history.is_empty()
        && let Some(r) = out.iter_mut().max_by_key(|r| r.used)
    {
        r.current = true;
    }
    out
}

/// Mesa's versions installed over time, as pacman logged them (empty off Arch).
pub fn mesa_versions() -> Vec<(i64, String)> {
    installed_mesa(Path::new("/"))
}

/// Whether a game has shaders compiled for the driver installed now, in the folders it and SCSKiller
/// compile into; None for a game whose cache folder isn't known (Heroic, Lutris, …).
pub fn has_current_set(ctx: &Ctx, g: &Game, history: &[(i64, String)]) -> Option<bool> {
    let roots = cache_roots(ctx, g);
    if roots.is_empty() {
        return None;
    }
    Some(roots.iter().any(|(root, place)| driver_sets(&root.join("mesa_shader_cache_sf"), place, history).iter().any(|s| s.current && s.size > 0)))
}

/// Proton's and Steam's other caches beside the Mesa one (shown when not empty).
fn proton_caches(dir: &Path, place: &str) -> Vec<ShaderCache> {
    // (RADV's built-in shaders, radv_builtin_shaders, are the driver's own and tiny: not listed)
    const NAMES: [(&str, &str); 5] = [
        ("VKD3D_shader_cache", "VKD3D-Proton cache"),
        ("DXVK_state_cache", "DXVK state cache"),
        ("fozpipelinesv6", "Steam's pipeline recordings"),
        ("fozmediav1", "Steam's video cache"),
        ("nvidiav1", "NVIDIA cache"),
    ];
    NAMES
        .iter()
        .filter_map(|(name, label)| {
            let p = dir.join(name);
            let (used, size) = last_write_and_size(&p);
            (p.is_dir() && size > 0).then(|| ShaderCache {
                kind: "proton".into(),
                label: (*label).into(),
                place: place.into(),
                current: false,
                size,
                used,
                paths: vec![p.to_string_lossy().into_owned()],
            })
        })
        .collect()
}

/// A file or folder a game or its translation layer writes as a shader cache. Only these exact kinds,
/// so a save can never be one.
fn is_game_cache(name: &str, dir: bool) -> bool {
    let n = name.to_ascii_lowercase();
    if dir {
        return matches!(n.as_str(), "d3dscache" | "shadercache" | "shadercaches" | "pipelinecache" | "psocache");
    }
    n.ends_with(".ushaderprecache")
        || n.ends_with(".upipelinecache")
        || n.ends_with(".dxvk-cache")
        || n.starts_with("vkd3d-proton.cache")
        || (n.contains("pipelinelibrary") && n.ends_with(".cache"))
}

fn find_game_caches(dir: &Path, base: &Path, depth: u32, out: &mut Vec<ShaderCache>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        // links are not followed (users/<name> links to steamuser)
        let Ok(t) = e.file_type() else { continue };
        if t.is_symlink() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let p = e.path();
        if is_game_cache(&name, t.is_dir()) {
            let (used, size) = last_write_and_size(&p);
            let place = p.parent().and_then(|d| d.strip_prefix(base).ok()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            out.push(ShaderCache { kind: "game".into(), label: name, place, current: false, size, used, paths: vec![p.to_string_lossy().into_owned()] });
        } else if t.is_dir() && depth > 0 {
            find_game_caches(&p, base, depth - 1, out);
        }
    }
}

/// The folders a game's Mesa and Proton caches are in, with what to call them.
fn cache_roots(ctx: &Ctx, g: &Game) -> Vec<(PathBuf, &'static str)> {
    let mut v = Vec::new();
    match g.src.as_str() {
        "pm" => {
            v.push((crate::library::shader_cache_dir(ctx, &g.id), "Proton Manager's cache"));
            if !g.pfx.is_empty() {
                v.push((Path::new(&g.pfx).join("shadercache"), "Prefix"));
            }
        }
        "steam" if !g.compat.is_empty() => {
            if let Some(sa) = Path::new(&g.compat).parent().and_then(Path::parent) {
                v.push((sa.join("shadercache").join(&g.id), "Steam"));
            }
        }
        _ => {}
    }
    v
}

/// The folders a game's driver shaders and Proton's caches are kept in (they may not exist yet).
pub fn roots(ctx: &Ctx, g: &Game) -> Vec<PathBuf> {
    cache_roots(ctx, g).into_iter().map(|(p, _)| p).collect()
}

/// Everything a game has cached, driver sets first (newest first), then Proton's, then the game's own.
pub fn list(ctx: &Ctx, g: &Game) -> Vec<ShaderCache> {
    list_with(ctx, g, &installed_mesa(Path::new("/")))
}

pub fn list_with(ctx: &Ctx, g: &Game, history: &[(i64, String)]) -> Vec<ShaderCache> {
    let mut drivers = Vec::new();
    let mut proton = Vec::new();
    for (root, place) in cache_roots(ctx, g) {
        drivers.extend(driver_sets(&root.join("mesa_shader_cache_sf"), place, history));
        proton.extend(proton_caches(&root, place));
    }
    drivers.sort_by(|a, b| b.current.cmp(&a.current).then(b.used.cmp(&a.used)));
    drivers.into_iter().chain(proton).chain(game_caches(g)).collect()
}

/// The caches a game makes itself (in-game caches: Unreal's .ushaderprecache, vkd3d-proton's cache
/// beside its program, …), newest first. Removing them makes the game compile its shaders again at
/// its next start, on its compile screen when it has one.
fn game_caches(g: &Game) -> Vec<ShaderCache> {
    let mut games = Vec::new();
    if !g.pfx.is_empty() {
        let users = Path::new(&g.pfx).join("drive_c/users");
        for u in fs::read_dir(&users).into_iter().flatten().flatten() {
            if u.file_type().is_ok_and(|t| t.is_dir()) {
                for sub in ["AppData", "Documents"] {
                    find_game_caches(&u.path().join(sub), &u.path(), 6, &mut games);
                }
            }
        }
    }
    // vkd3d-proton and DXVK write theirs beside the game's program
    if !g.dir.is_empty() {
        let dir = Path::new(&g.dir);
        let mut beside = Vec::new();
        find_game_caches(dir, dir, 3, &mut beside);
        for c in &mut beside {
            c.place = if c.place.is_empty() { "Game folder".into() } else { format!("Game folder/{}", c.place) };
        }
        games.extend(beside);
    }
    games.sort_by_key(|c| std::cmp::Reverse(c.used));
    games
}

/// Remove caches of a game: only paths it lists, so nothing else can be named. Returns the bytes freed.
pub fn remove(ctx: &Ctx, g: &Game, paths: &[String]) -> Result<u64> {
    let known: Vec<ShaderCache> = list(ctx, g);
    let mut freed = 0;
    for p in paths {
        let Some(c) = known.iter().find(|c| c.paths.contains(p)) else { bail!("{p} is not one of {}'s shader caches", g.name) };
        let path = Path::new(p);
        let (_, size) = last_write_and_size(path);
        if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }.map_err(|e| anyhow::anyhow!("removing {}: {e}", c.label))?;
        freed += size;
    }
    Ok(freed)
}

/// After a graphics driver update, tidy Proton Manager's games (Steam does this for its own):
/// - the shaders compiled for an older driver (by SCSKiller or the game). Mesa keeps each driver
///   build's shaders in folders of their own and never deletes them: these caches have no size limit.
///   A driver folder nothing wrote to since the drivers were installed goes, but only once the game has
///   one written since (it ran, or SCSKiller compiled it, on the new driver), so a game not played since
///   keeps its shaders, and reinstalling the same driver removes nothing;
/// - its in-game caches from before the update, so the game compiles its shaders again for the new
///   driver on its compile screen instead of stuttering while playing (the game can't tell that the
///   driver changed: vkd3d-proton reports the same one). Made again by the game, they are newer than
///   the update and stay.
///
/// Returns the bytes freed.
pub fn tidy(ctx: &Ctx) -> u64 {
    let Some(since) = mesa_installed_at(Path::new("/")) else { return 0 };
    let lib = crate::library::Library::load(ctx);
    let mut freed = 0;
    for g in &lib.games {
        let mut sfs = vec![crate::library::shader_cache_dir(ctx, &g.id).join("mesa_shader_cache_sf")];
        if !g.prefix.is_empty() {
            sfs.push(Path::new(&g.prefix).join("shadercache/mesa_shader_cache_sf"));
        }
        freed += tidy_since(&sfs, since);
        let game = Game { src: "pm".into(), id: g.id.clone(), name: g.name.clone(), pfx: g.prefix.clone(), dir: g.dir.clone(), ..Default::default() };
        freed += tidy_game_caches(&game, since);
    }
    freed
}

fn tidy_game_caches(g: &Game, since: i64) -> u64 {
    let mut freed = 0;
    for c in game_caches(g).into_iter().filter(|c| c.used < since) {
        let p = Path::new(&c.paths[0]);
        if if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }.is_ok() {
            freed += c.size;
        }
    }
    freed
}

fn tidy_since(sfs: &[PathBuf], since: i64) -> u64 {
    let dirs: Vec<(PathBuf, i64, u64)> = sfs
        .iter()
        .flat_map(|sf| driver_dirs(sf))
        .map(|d| {
            let (at, size) = last_write_and_size(&d);
            (d, at, size)
        })
        .collect();
    if !dirs.iter().any(|(_, at, _)| *at >= since) {
        return 0;
    }
    dirs.into_iter().filter(|(d, at, _)| *at < since && fs::remove_dir_all(d).is_ok()).map(|(_, _, size)| size).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path, at: i64, len: usize) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![0u8; len]).unwrap();
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(at as u64);
        fs::File::options().write(true).open(p).unwrap().set_modified(when).unwrap();
        let mut d = p.parent();
        while let Some(x) = d.filter(|x| x.file_name().is_some_and(|n| n != "mesa_shader_cache_sf")) {
            // up to the test folder: above it is not ours
            if fs::File::open(x).and_then(|f| f.set_modified(when)).is_err() {
                break;
            }
            d = x.parent();
        }
    }

    const OLD: &str = "73aee1361df7b933ba6ce9b9ac3442b2";
    const OLDER: &str = "4c4c9768d86de8521aedafb32c27c2ee";
    const NEW: &str = "1b0761afc50c12ce360cdb44d0b9844e";
    const NEW_GFX: &str = "ed9268e969534bfe78a6d366722824af52efa6103952ae3dd0edd13953126079";

    #[test]
    fn reads_mesa_versions_from_pacmans_log() {
        let log = "[2026-11-22T20:33:47+0200] [ALPM] installed mesa (3:26.3.1-5)\n\
                   [2026-12-20T19:08:54+0200] [ALPM] upgraded lib32-mesa (3:26.3.2-2 -> 3:26.3.2-3)\n\
                   [2026-12-22T14:11:58+0200] [ALPM] upgraded mesa (3:26.3.2-3 -> 3:26.3.3-1)\n\
                   [2026-12-22T14:11:58+0200] [ALPM] transaction completed\n";
        let h = mesa_history(log);
        assert_eq!(h.iter().map(|(_, v)| v.as_str()).collect::<Vec<_>>(), ["26.3.1-5", "26.3.3-1"]);
        assert_eq!(h[1].0, crate::ctx::iso_time("2026-12-22T14:11:58+0200").unwrap() as i64);
    }

    #[test]
    fn lists_driver_sets_proton_and_game_caches() {
        let t = tempfile::tempdir().unwrap();
        let mut ctx = Ctx::for_home(t.path());
        ctx.check_running = false;
        let pfx = t.path().join("Prefixes/Rebirth");
        let game = t.path().join("Games/Rebirth");
        let g = Game {
            src: "pm".into(),
            id: "rebirth".into(),
            name: "Rebirth".into(),
            pfx: pfx.to_string_lossy().into(),
            dir: game.to_string_lossy().into(),
            ..Default::default()
        };
        let own = crate::library::shader_cache_dir(&ctx, "rebirth").join("mesa_shader_cache_sf");
        // folders are made now, so both versions count as installed before them; the newest is current
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        touch(&own.join(OLD).join("RADV/foz_cache.foz"), now - 100, 1000);
        touch(&own.join(NEW).join("RADV/foz_cache.foz"), now, 3000);
        touch(&own.join(NEW_GFX).join("GFX1201/index"), now, 16);
        touch(&pfx.join("shadercache/VKD3D_shader_cache/x.cache"), now, 50);
        fs::create_dir_all(pfx.join("shadercache/DXVK_state_cache")).unwrap();
        let saved = pfx.join("drive_c/users/steamuser/Documents/My Games/REBIRTH/Saved");
        touch(&saved.join("D3DDriverByteCodeBlob_V4098_D30032_S0_R192.ushaderprecache"), now, 70);
        touch(&saved.join("SaveGames/ff7rebirth000.sav"), now, 10);
        std::os::unix::fs::symlink(pfx.join("drive_c/users/steamuser"), pfx.join("drive_c/users/michaelw")).unwrap();
        touch(&game.join("End/Binaries/Win64/vkd3d-proton.cache"), now, 20);
        let history = vec![(0, "26.3.2-3".to_string()), (1, "26.3.3-1".to_string())];
        let l = list_with(&ctx, &g, &history);
        let rows: Vec<(&str, &str, &str, bool, u64)> = l.iter().map(|c| (c.kind.as_str(), c.label.as_str(), c.place.as_str(), c.current, c.size)).collect();
        // both versions were installed before the folders were made: both sets count as the newest
        // version here; what matters is one row per version, the 64-character folder in its row
        assert_eq!(rows[0], ("driver", "Mesa 26.3.3-1", "Proton Manager's cache", true, 4016));
        assert_eq!(l[0].paths.len(), 3);
        assert_eq!(
            &rows[1..],
            [
                ("proton", "VKD3D-Proton cache", "Prefix", false, 50),
                ("game", "D3DDriverByteCodeBlob_V4098_D30032_S0_R192.ushaderprecache", "Documents/My Games/REBIRTH/Saved", false, 70),
                ("game", "vkd3d-proton.cache", "Game folder/End/Binaries/Win64", false, 20),
            ]
        );
        // removing: only listed paths, never a save
        let save = saved.join("SaveGames/ff7rebirth000.sav").to_string_lossy().into_owned();
        assert!(remove(&ctx, &g, &[save]).is_err());
        assert!(saved.join("SaveGames/ff7rebirth000.sav").exists());
        assert_eq!(remove(&ctx, &g, &l[2].paths).unwrap(), 70);
        assert!(!Path::new(&l[2].paths[0]).exists());
    }

    #[test]
    fn names_each_driver_set_by_the_mesa_installed_when_it_was_made() {
        let t = tempfile::tempdir().unwrap();
        let sf = t.path().join("mesa_shader_cache_sf");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        touch(&sf.join(OLD).join("RADV/foz_cache.foz"), now, 10);
        // made after 26.3.2-3 was installed, before 26.3.3-1 (which comes later)
        let rows = driver_sets(&sf, "Prefix", &[(now - 1000, "26.3.2-3".into()), (now + 1000, "26.3.3-1".into())]);
        assert_eq!((rows[0].label.as_str(), rows[0].current), ("Mesa 26.3.2-3", false));
        // no pacman: the newest set is taken as current
        let rows = driver_sets(&sf, "Prefix", &[]);
        assert_eq!((rows[0].label.as_str(), rows[0].current), ("Graphics driver", true));
    }

    #[test]
    fn in_game_caches_from_before_a_driver_update_go_once() {
        let t = tempfile::tempdir().unwrap();
        let pfx = t.path().join("pfx");
        let dir = t.path().join("game");
        let g = Game { src: "pm".into(), pfx: pfx.to_string_lossy().into(), dir: dir.to_string_lossy().into(), ..Default::default() };
        let since = 2_000_000_000;
        let saved = pfx.join("drive_c/users/steamuser/Documents/My Games/REBIRTH/Saved");
        let blob = saved.join("D3DDriverByteCodeBlob_V4098_D30032_S0_R192.ushaderprecache");
        let save = saved.join("SaveGames/ff7rebirth000.sav");
        let vkd3d = dir.join("End/Binaries/Win64/vkd3d-proton.cache");
        touch(&blob, since - 100, 70);
        touch(&save, since - 100, 10);
        touch(&vkd3d, since - 100, 20);
        assert_eq!(tidy_game_caches(&g, since), 90);
        assert!(!blob.exists() && !vkd3d.exists() && save.exists());
        // made again by the game on the new driver: kept
        touch(&blob, since + 100, 70);
        assert_eq!(tidy_game_caches(&g, since), 0);
        assert!(blob.exists());
    }

    #[test]
    fn shaders_of_an_older_driver_go_once_the_new_one_is_used() {
        let t = tempfile::tempdir().unwrap();
        let since = 2_000_000_000;
        let sf = |g: &str| t.path().join(g).join("mesa_shader_cache_sf");
        // compiled on the new driver: the older sets go (also in the prefix's cache), the new one stays
        touch(&sf("stellar").join(OLDER).join("RADV/foz_cache.foz"), since - 200, 1000);
        touch(&sf("stellar").join(OLD).join("RADV/foz_cache.foz"), since - 100, 1000);
        touch(&sf("stellar").join(NEW).join("RADV/foz_cache.foz"), since + 10, 1000);
        touch(&sf("stellar").join(NEW_GFX).join("GFX1201/index"), since + 10, 16);
        touch(&sf("stellar-pfx").join(OLD).join("RADV/foz_cache.foz"), since - 100, 500);
        // not played since the update: kept until it is
        touch(&sf("cyberpunk").join(OLD).join("RADV/foz_cache.foz"), since - 100, 1000);
        // something that isn't a driver folder is never touched
        fs::create_dir_all(sf("stellar").join("notes")).unwrap();
        assert_eq!(tidy_since(&[sf("stellar"), sf("stellar-pfx")], since), 2500);
        assert_eq!(tidy_since(&[sf("cyberpunk")], since), 0);
        let names = |g: &str| {
            let mut v: Vec<String> = fs::read_dir(sf(g)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        };
        assert_eq!(names("stellar"), [NEW, NEW_GFX, "notes"]);
        assert!(names("stellar-pfx").is_empty());
        assert_eq!(names("cyberpunk"), [OLD]);
        // the same driver reinstalled later: nothing written since, nothing goes
        assert_eq!(tidy_since(&[sf("stellar")], since + 1000), 0);
        assert_eq!(names("stellar"), [NEW, NEW_GFX, "notes"]);
    }
}
