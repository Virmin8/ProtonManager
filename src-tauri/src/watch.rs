//! Tells the window when something it shows changed on disk (the library, settings, Steam's and
//! Heroic's game settings, installed builds and games, other launchers' games, the last backup run),
//! wherever the change came from: Steam or Heroic, the background services, the tray, a terminal.

use crate::ctx::Ctx;
use crate::{library, steam};
use notify::{RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// What the screens are built from: files whose content matters, and folders whose entries come and go.
pub fn watched(ctx: &Ctx) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut files = vec![
        library::path(ctx),
        ctx.settings_path(),
        steam::config_path(ctx),
        ctx.state_dir().join("backup-run.json"),
        ctx.home.join(".local/share/lutris/pga.db"),
        ctx.home.join(".config/faugus-launcher/games.json"),
        ctx.heroic.join("config.json"),
        ctx.heroic.join("sideload_apps/library.json"),
    ];
    files.extend(steam::localconfig_path(ctx));
    let mut dirs = vec![ctx.steam.join("compatibilitytools.d"), ctx.heroic.join("tools/proton"), ctx.heroic.join("GamesConfig")];
    dirs.extend(steam::libraries(ctx).into_iter().map(|l| l.join("steamapps")));
    // Heroic's per-game settings are files in GamesConfig
    files.extend(std::fs::read_dir(ctx.heroic.join("GamesConfig")).into_iter().flatten().flatten().map(|e| e.path()));
    (files, dirs)
}

/// One number for the state of everything watched: it moves when any of it changes.
pub fn stamp(ctx: &Ctx) -> u64 {
    use std::hash::{Hash, Hasher};
    let (mut files, dirs) = watched(ctx);
    files.extend(dirs);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in &files {
        let m = std::fs::metadata(f).ok();
        f.hash(&mut h);
        m.as_ref().and_then(|m| m.modified().ok()).hash(&mut h);
        m.map(|m| m.len()).hash(&mut h);
    }
    // 52 bits: a JavaScript number holds it exactly
    h.finish() >> 12
}

/// Does a change to this path matter? A watched file, or an entry of a watched folder.
fn matters(p: &Path, files: &HashSet<PathBuf>, dirs: &HashSet<PathBuf>) -> bool {
    files.contains(p) || dirs.contains(p) || p.parent().is_some_and(|d| dirs.contains(d))
}

/// Watch in the background and emit "disk-changed" (at most a few times a second) when something
/// watched changes. Folders are watched rather than files, so a file replaced by a rename (how
/// most programs save) is still seen; the set is looked at again every minute for new libraries.
pub fn start(app: AppHandle) {
    std::thread::spawn(move || {
        let (tx, rx) = mpsc::channel();
        let Ok(mut w) = notify::recommended_watcher(tx) else { return };
        let mut on: HashSet<PathBuf> = HashSet::new();
        let (mut files, mut dirs) = (HashSet::new(), HashSet::new());
        let mut looked = Instant::now() - Duration::from_secs(3600);
        let mut pending: Option<Instant> = None;
        loop {
            if looked.elapsed() >= Duration::from_secs(60) {
                looked = Instant::now();
                let (f, d) = watched(&Ctx::from_env());
                files = f.into_iter().collect();
                dirs = d.into_iter().collect();
                let want: HashSet<PathBuf> =
                    files.iter().filter_map(|p| p.parent().map(Path::to_path_buf)).chain(dirs.iter().cloned()).filter(|p| p.is_dir()).collect();
                for p in on.difference(&want) {
                    let _ = w.unwatch(p);
                }
                for p in want.difference(&on) {
                    let _ = w.watch(p, RecursiveMode::NonRecursive);
                }
                on = want;
            }
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(Ok(e)) if e.paths.iter().any(|p| matters(p, &files, &dirs)) => {
                    pending.get_or_insert_with(Instant::now);
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            // changes one after another (a save, then its rename) are told once
            if pending.is_some_and(|t| t.elapsed() >= Duration::from_millis(300)) {
                pending = None;
                let _ = app.emit("disk-changed", ());
            }
        }
    });
}
