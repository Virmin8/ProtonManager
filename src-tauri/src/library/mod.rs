//! Proton Manager's own game library: games it launches itself through umu-run, each with a prefix
//! of its own: imported from other launchers (Heroic, Lutris, Faugus), added by hand, or installed
//! from your own installer. Steam games stay Steam's: they're launched through the Steam client.
//!
//! Kept in ~/.config/proton-manager/library.json.

use crate::ctx::{Ctx, read_lossy, write_atomic};
use crate::heroic;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

mod add;
mod backups;
mod covers;
mod import;
mod remove;
mod run;
pub use add::*;
pub use backups::*;
pub use covers::*;
pub use import::*;
pub use remove::*;
pub use run::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Where new prefixes go ("" for ~/Games/Prefixes).
    pub prefix_root: String,
    /// What importing does with a game's prefix by default: keep, move, copy or fresh.
    pub import_default: String,
    /// The first-run import screen has been dealt with.
    pub setup_done: bool,
    /// Proton build (folder) for games that come in without one ("" for Heroic's default).
    pub default_proton: String,
    /// Started at login: open with the window minimized.
    pub start_minimized: bool,
    /// Started at login: open in the system tray only, with no window.
    pub start_in_tray: bool,
    /// Show an icon in the system tray (open the window, play recent games, stop them, quit).
    pub tray: bool,
    /// With the tray icon on, closing the window leaves Proton Manager running there.
    pub close_to_tray: bool,
    /// Back up every game's prefix: off, daily, weekly or monthly (a systemd user timer).
    pub backup_schedule: String,
    /// Scheduled backups kept of each game (the newest).
    pub backup_keep: u32,
    /// Folder scheduled backups go to ("" for beside the prefixes).
    pub backup_location: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            prefix_root: String::new(),
            import_default: "keep".into(),
            setup_done: false,
            default_proton: String::new(),
            start_minimized: false,
            start_in_tray: false,
            tray: false,
            close_to_tray: true,
            backup_schedule: "off".into(),
            backup_keep: 3,
            backup_location: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Origin {
    /// "heroic", "lutris" or "faugus"
    pub launcher: String,
    /// Its id there (Heroic's app_name, Lutris's config name, Faugus's gameid).
    pub id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LibGame {
    pub id: String,
    pub name: String,
    /// The Windows program to run.
    pub exe: String,
    /// Arguments for it, as typed.
    pub args: String,
    /// The game's folder.
    pub dir: String,
    /// Its own prefix (umu layout: the folder is the Wine prefix, `pfx` links back to it).
    pub prefix: String,
    /// The Proton build's folder.
    pub proton: String,
    pub env: Vec<(String, String)>,
    pub mangohud: bool,
    pub gamemode: bool,
    pub icon: String,
    /// Box art for the grid ("" when none).
    pub cover: String,
    pub from: Option<Origin>,
    /// The game's Steam app ("" not looked up yet, "-" not on Steam) and its name there: used for
    /// its ProtonDB rating and cover art.
    pub steam_appid: String,
    pub steam_name: String,
    /// Unix seconds.
    pub added: u64,
    pub last_played: u64,
    /// The release its Proton build was on the last time it ran a minute or more ("" not known):
    /// what to go back to when an update stops it starting.
    pub proton_tag: String,
    /// Seconds played: through Proton Manager, plus what the launcher it came from had counted.
    pub playtime: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub prefs: Prefs,
    pub games: Vec<LibGame>,
}

/// Held while the library is loaded, changed and saved, so two changes at once (a game closing
/// while you rename another, say, or a scheduled backup) can't undo each other, in any process.
static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn write_lock() -> crate::ctx::FileLock {
    crate::ctx::file_lock(&WRITE, "library.lock")
}

pub fn path(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".config/proton-manager/library.json")
}

impl Library {
    /// The library; empty when there is none yet or it cannot be read (see try_load).
    pub fn load(ctx: &Ctx) -> Library {
        Library::try_load(ctx).unwrap_or_default()
    }
    /// The library; empty when there is none yet, an error when the file is there but unreadable.
    pub fn try_load(ctx: &Ctx) -> Result<Library> {
        crate::ctx::read_json(&path(ctx)).map(Option::unwrap_or_default)
    }
    /// Save, first moving a damaged file aside (library.json.damaged-<time>) rather than overwriting it.
    pub fn save(&self, ctx: &Ctx) -> Result<()> {
        crate::ctx::keep_damaged::<Library>(&path(ctx));
        write_atomic(&path(ctx), serde_json::to_string_pretty(self)?.as_bytes())?;
        // SCSKiller sees the library as Faugus's games (best effort: the library is saved either way)
        if let Err(e) = crate::others::list_for_scskiller(ctx, self) {
            eprintln!("proton-manager: listing games for SCSKiller: {e:#}");
        }
        Ok(())
    }
    /// Move every game (and your default) onto Steam's copy of its build; true if any changed.
    pub fn prefer_steam_copies(&mut self, ctx: &Ctx) -> bool {
        let mut changed = false;
        for g in &mut self.games {
            let s = prefer_steam(ctx, &g.proton);
            if !g.proton.is_empty() && s != g.proton {
                g.proton = s;
                changed = true;
            }
        }
        let s = prefer_steam(ctx, &self.prefs.default_proton);
        if !self.prefs.default_proton.is_empty() && s != self.prefs.default_proton {
            self.prefs.default_proton = s;
            changed = true;
        }
        changed
    }
    pub fn get(&self, id: &str) -> Option<&LibGame> {
        self.games.iter().find(|g| g.id == id)
    }
    pub fn get_mut(&mut self, id: &str) -> Option<&mut LibGame> {
        self.games.iter_mut().find(|g| g.id == id)
    }
    /// A launcher's games now in the library (shown once, as Proton Manager's).
    pub fn imported(&self, launcher: &str) -> HashSet<String> {
        self.games.iter().filter_map(|g| g.from.as_ref()).filter(|o| o.launcher == launcher).map(|o| o.id.clone()).collect()
    }
}

pub fn prefix_root(ctx: &Ctx, prefs: &Prefs) -> PathBuf {
    let r = prefs.prefix_root.trim();
    if r.is_empty() {
        ctx.home.join("Games/Prefixes")
    } else if let Some(rest) = r.strip_prefix("~/") {
        ctx.home.join(rest)
    } else {
        PathBuf::from(r)
    }
}

/// A folder name from a game's title: as it is, minus what a folder name can't hold.
pub fn folder_name(title: &str) -> String {
    let s: String = title.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { ' ' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_start_matches('.').trim().to_string();
    if s.is_empty() { "Game".into() } else { s }
}

/// `root/<title>`, or `root/<title> (2)`… when that's taken or already on disk.
pub fn unique_dir(root: &Path, title: &str, taken: &HashSet<PathBuf>) -> PathBuf {
    let base = folder_name(title);
    let mut n = 1;
    loop {
        let name = if n == 1 { base.clone() } else { format!("{base} ({n})") };
        let p = root.join(&name);
        if !taken.contains(&p) && !p.exists() {
            return p;
        }
        n += 1;
    }
}

fn id_for(title: &str, lib: &Library) -> String {
    let base: String = title.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let base = base.split('-').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-");
    let base = if base.is_empty() { "game".to_string() } else { base };
    let mut id = base.clone();
    let mut n = 2;
    while lib.get(&id).is_some() {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

fn canon(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

use crate::ctx::now;

pub fn set_prefs(ctx: &Ctx, prefs: Prefs) -> Result<()> {
    if !["keep", "move", "copy", "fresh"].contains(&prefs.import_default.as_str()) {
        bail!("unknown import choice {:?}", prefs.import_default);
    }
    let _w = write_lock();
    let mut lib = Library::load(ctx);
    // Backups are set by set_backup_prefs alone (checked there, and its timer kept in step).
    let keep = std::mem::take(&mut lib.prefs);
    lib.prefs = Prefs { backup_schedule: keep.backup_schedule, backup_keep: keep.backup_keep, backup_location: keep.backup_location, ..prefs };
    lib.save(ctx)
}

fn covers_dir(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".local/share/proton-manager/covers")
}

/// Tidy what Proton Manager keeps for itself: pictures and logs of games no longer in the library,
/// and downloads left by an install that didn't finish. Backups and prefixes are never touched.
pub fn prune(ctx: &Ctx) {
    const DAY: u64 = 86_400;
    let age = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map_or(0, |d| d.as_secs());
    let files = |d: &Path| -> Vec<PathBuf> { fs::read_dir(d).into_iter().flatten().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file()).collect() };
    let cache = crate::installer::cache_dir(ctx);
    for f in files(&cache.join("downloads")) {
        if age(&f) > DAY {
            let _ = fs::remove_file(f);
        }
    }
    // Held so a cover being saved right now (written before the library) isn't taken for a stray.
    let _w = write_lock();
    let lib = Library::load(ctx);
    // By file name (unique: the game and the time), so a home folder that moved doesn't matter.
    let used: HashSet<&std::ffi::OsStr> = lib.games.iter().filter_map(|g| Path::new(&g.cover).file_name()).collect();
    for f in files(&covers_dir(ctx)) {
        if f.file_name().is_some_and(|n| !used.contains(n)) && age(&f) > DAY {
            let _ = fs::remove_file(f);
        }
    }
    let ids: HashSet<&str> = lib.games.iter().map(|g| g.id.as_str()).collect();
    for f in files(&ctx.state_dir().join("logs")) {
        let Some(stem) = f.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".log")) else { continue };
        let id = stem.strip_suffix("-install").unwrap_or(stem);
        if !ids.contains(id) && !ids.contains(stem) && age(&f) > DAY {
            let _ = fs::remove_file(f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_from_titles() {
        assert_eq!(folder_name("Alan Wake II"), "Alan Wake II");
        assert_eq!(folder_name("AC/DC: Live\u{7}"), "AC DC: Live");
        assert_eq!(folder_name("..."), "Game");
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("Control")).unwrap();
        let taken = HashSet::from([t.path().join("Control (2)")]);
        assert_eq!(unique_dir(t.path(), "Control", &taken), t.path().join("Control (3)"));
    }

    /// A home with four Heroic games: A and B share a prefix, C has its own, D has none.
    fn heroic_home() -> (tempfile::TempDir, Ctx) {
        let t = tempfile::tempdir().unwrap();
        let h = t.path().join(".config/heroic");
        let proton = t.path().join("tools/Proton-X");
        fs::create_dir_all(&proton).unwrap();
        fs::write(proton.join("proton"), "").unwrap();
        let mut games = vec![];
        for (app, title, pfx) in [("a", "Game A", "shared"), ("b", "Game B", "shared"), ("c", "Game C", "Game C"), ("d", "Game D", "")] {
            let dir = t.path().join("games").join(title);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("game.exe"), "").unwrap();
            games.push(
                serde_json::json!({"app_name": app, "title": title, "is_installed": true, "folder_name": dir, "install": {"executable": dir.join("game.exe")}}),
            );
            let pref = if pfx.is_empty() {
                String::new()
            } else {
                let p = t.path().join("Games/Heroic").join(pfx);
                fs::create_dir_all(p.join("drive_c")).unwrap();
                p.to_string_lossy().into_owned()
            };
            let cfg = serde_json::json!({app: {"winePrefix": pref, "wineVersion": {"bin": proton.join("proton"), "name": "Proton-X", "type": "proton"}, "launcherArgs": "-dx12"}});
            fs::create_dir_all(h.join("GamesConfig")).unwrap();
            fs::write(h.join(format!("GamesConfig/{app}.json")), cfg.to_string()).unwrap();
        }
        fs::create_dir_all(h.join("sideload_apps")).unwrap();
        fs::write(h.join("sideload_apps/library.json"), serde_json::json!({"games": games}).to_string()).unwrap();
        let mut ctx = Ctx::for_home(t.path());
        ctx.check_running = false;
        ctx.check_installed = false;
        (t, ctx)
    }

    fn req(id: &str, how: &str) -> ImportRequest {
        ImportRequest { launcher: "heroic".into(), id: id.into(), prefix: how.into() }
    }

    #[test]
    fn every_game_gets_its_own_prefix() {
        let (t, ctx) = heroic_home();
        let c = candidates(&ctx);
        assert_eq!(c.len(), 4);
        assert_eq!(c.iter().find(|c| c.id == "a").unwrap().shared_with, vec!["Game B"]);
        let done = import(&ctx, &[req("a", "keep"), req("b", "keep"), req("c", "keep"), req("d", "keep")]).unwrap();
        let root = t.path().join("Games/Prefixes");
        // shared: both copied into their own, named after the title; the original stays
        assert_eq!(done[0].prefix, root.join("Game A").to_string_lossy());
        assert_eq!(done[1].prefix, root.join("Game B").to_string_lossy());
        assert!(root.join("Game A/drive_c").is_dir() && t.path().join("Games/Heroic/shared/drive_c").is_dir());
        // its own: kept in place
        assert_eq!(done[2].prefix, t.path().join("Games/Heroic/Game C").to_string_lossy());
        // none: a fresh one to create
        assert!(done[3].fresh && root.join("Game D").is_dir());
        let lib = Library::load(&ctx);
        assert!(lib.prefs.setup_done);
        assert_eq!(lib.games[0].args, "-dx12");
        assert!(lib.games[0].proton.ends_with("Proton-X"));
        // imported games aren't offered again
        assert!(candidates(&ctx).iter().all(|c| c.imported));
        assert!(import(&ctx, &[req("a", "keep")]).unwrap().is_empty());
    }

    #[test]
    fn moving_updates_heroic() {
        let (t, ctx) = heroic_home();
        let done = import(&ctx, &[req("c", "move")]).unwrap();
        let to = t.path().join("Games/Prefixes/Game C");
        assert_eq!(done[0].prefix, to.to_string_lossy());
        assert!(to.join("drive_c").is_dir() && !t.path().join("Games/Heroic/Game C").exists());
        let cfg: Value = serde_json::from_str(&fs::read_to_string(t.path().join(".config/heroic/GamesConfig/c.json")).unwrap()).unwrap();
        assert_eq!(cfg["c"]["winePrefix"], to.to_string_lossy().as_ref());
    }

    #[test]
    fn title_variants_cover_numbers_and_subtitles() {
        assert_eq!(title_variants("Alan Wake II"), ["Alan Wake II", "Alan Wake 2"]);
        assert_eq!(title_variants("Black Myth - Wukong"), ["Black Myth - Wukong", "Black Myth: Wukong", "Black Myth"]);
        assert_eq!(title_variants("Control"), ["Control"]);
    }

    #[test]
    fn runs_an_installer_of_yours() {
        assert_eq!(installer_args("/dl/setup_hades.exe"), ("/dl/setup_hades.exe".to_string(), vec![]));
        assert_eq!(installer_args("/dl/My Game.MSI"), ("msiexec".to_string(), vec!["/i".to_string(), "Z:\\dl\\My Game.MSI".to_string()]));
        let t = tempfile::tempdir().unwrap();
        let (ctx, _) = mock_game_named(t.path(), "Celeste");
        assert!(installer_command(&ctx, "/nowhere/setup.exe").unwrap_err().to_string().contains("is not a file"));
        assert_eq!(installer_prefix(&ctx, &Library::load(&ctx).prefs), t.path().join("Games/Prefixes/.installers"));
    }

    #[test]
    fn stop_ends_the_game_and_what_it_started() {
        use std::os::unix::process::CommandExt;
        // a "game" that starts a child of its own, which leaves the process group
        let mut child = Command::new("sh").args(["-c", "setsid sleep 60 & sleep 60"]).env(GAME_VAR, "stop-test").process_group(0).spawn().unwrap();
        let group = child.id() as i32;
        // reaped as soon as it ends, as the app does
        let reaper = std::thread::spawn(move || child.wait());
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(game_pids("stop-test").len() >= 2);
        let t0 = std::time::Instant::now();
        stop("stop-test", Some(group));
        assert!(t0.elapsed() < std::time::Duration::from_secs(4), "SIGTERM should be enough");
        let _ = reaper.join();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(game_pids("stop-test").is_empty(), "left running: {:?}", game_pids("stop-test"));
    }

    #[test]
    fn games_use_steams_copy() {
        let t = tempfile::tempdir().unwrap();
        let ctx = Ctx::for_home(t.path());
        for base in [ctx.steam.join("compatibilitytools.d"), ctx.heroic.join("tools/proton")] {
            fs::create_dir_all(base.join("Proton-X")).unwrap();
            fs::write(base.join("Proton-X/proton"), "").unwrap();
        }
        fs::create_dir_all(ctx.heroic.join("tools/proton/Heroic-Only")).unwrap();
        let heroic_x = ctx.heroic.join("tools/proton/Proton-X").to_string_lossy().into_owned();
        let only = ctx.heroic.join("tools/proton/Heroic-Only").to_string_lossy().into_owned();
        let steam_x = ctx.steam.join("compatibilitytools.d/Proton-X").to_string_lossy().into_owned();
        assert_eq!(prefer_steam(&ctx, &heroic_x), steam_x);
        assert_eq!(prefer_steam(&ctx, &only), only, "no Steam copy: left alone");
        let mut lib = Library::default();
        lib.games.push(LibGame { id: "a".into(), proton: heroic_x, ..Default::default() });
        lib.games.push(LibGame { id: "b".into(), proton: only.clone(), ..Default::default() });
        assert!(lib.prefer_steam_copies(&ctx));
        assert_eq!(lib.games[0].proton, steam_x);
        assert_eq!(lib.games[1].proton, only);
        assert!(!lib.prefer_steam_copies(&ctx), "nothing left to move");
    }

    #[test]
    fn splits_args() {
        assert_eq!(split_args(r#"-dx12 --name "Big Game" 'a b' c\ d """#), vec!["-dx12", "--name", "Big Game", "a b", "c d", ""]);
        assert!(split_args("  ").is_empty());
    }

    #[test]
    fn finds_games_still_running_after_a_restart() {
        use std::os::unix::process::CommandExt;
        let mut child = Command::new("sh").args(["-c", "sleep 60 & sleep 60"]).env(GAME_VAR, "adopt-test").process_group(0).spawn().unwrap();
        let group = child.id() as i32;
        let reaper = std::thread::spawn(move || child.wait());
        std::thread::sleep(std::time::Duration::from_millis(300));
        let found: Vec<StillRunning> = still_running().into_iter().filter(|r| r.id == "adopt-test").collect();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].group, group, "its own process leads the group");
        assert!(now().abs_diff(found[0].started) <= 2, "started {} vs now {}", found[0].started, now());
        assert!(is_running("adopt-test"));
        stop("adopt-test", Some(found[0].group));
        let _ = reaper.join();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!is_running("adopt-test"));
    }

    /// A home with one game, Hades (games running in parallel tests need names of their own:
    /// a prefix being backed up is marked busy for the whole test process).
    fn mock_game(t: &Path) -> (Ctx, LibGame) {
        mock_game_named(t, "Hades")
    }

    fn mock_game_named(t: &Path, name: &str) -> (Ctx, LibGame) {
        let mut ctx = Ctx::for_home(t);
        ctx.check_running = false;
        ctx.check_installed = false;
        let exe = t.join(format!("Games/{name}/{name}.exe"));
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, "MZ").unwrap();
        let proton = ctx.steam.join("compatibilitytools.d/GE-Proton10-9");
        fs::create_dir_all(&proton).unwrap();
        fs::write(proton.join("proton"), "").unwrap();
        let n = NewGame {
            name: name.into(),
            exe: exe.to_string_lossy().into(),
            args: String::new(),
            proton: proton.to_string_lossy().into(),
            prefix: String::new(),
            restore: String::new(),
            restore_settings: false,
        };
        let (g, _) = add(&ctx, &n).unwrap();
        fs::create_dir_all(Path::new(&g.prefix).join("drive_c/users")).unwrap();
        (ctx, g)
    }

    #[test]
    fn clearing_a_column_of_disk_space() {
        let t = tempfile::tempdir().unwrap();
        let (ctx, g) = mock_game_named(t.path(), "Cleared Column");
        let (_, inside) = mock_game_named(t.path(), "Inside");
        // a game installed in its own prefix keeps it
        let mut lib = Library::load(&ctx);
        let ip = PathBuf::from(&inside.prefix);
        let moved = ip.join("drive_c/Games/Inside");
        fs::create_dir_all(&moved).unwrap();
        for lg in lib.games.iter_mut().filter(|x| x.id == inside.id) {
            lg.dir = moved.to_string_lossy().into_owned();
            lg.exe = moved.join("Inside.exe").to_string_lossy().into_owned();
        }
        lib.save(&ctx).unwrap();
        let pfx = PathBuf::from(&g.prefix);
        fs::write(pfx.join("system.reg"), "WINE REGISTRY").unwrap();
        fs::write(ip.join("system.reg"), "WINE REGISTRY").unwrap();
        let cache = shader_cache_dir(&ctx, &g.id).join("mesa_shader_cache_sf/1b0761afc50c12ce360cdb44d0b9844e");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("foz.db"), vec![1u8; 9000]).unwrap();
        fs::write(pfx.join("drive_c/users/save.dat"), "level 1").unwrap();
        let b = backup_prefix(&ctx, &g.id).unwrap();

        assert!(crate::storage::clear(&ctx, "everything").is_err());
        let r = crate::storage::clear(&ctx, "shaders").unwrap();
        assert!(r.freed > 0 && r.games == 1 && !shader_cache_dir(&ctx, &g.id).exists(), "{r:?}");
        assert!(pfx.join("drive_c/users/save.dat").exists() && Path::new(&b.file).exists(), "only shader caches go");

        let r = crate::storage::clear(&ctx, "backups").unwrap();
        assert!(r.games == 1 && !Path::new(&b.file).exists() && pfx.exists(), "{r:?}");

        let r = crate::storage::clear(&ctx, "prefix").unwrap();
        assert!(!pfx.exists() && ip.exists(), "{r:?}");
        assert_eq!(r.recreate, vec![g.id.clone()]);
        assert!(r.skipped.iter().any(|s| s.starts_with("Inside: the game is installed in its prefix")), "{r:?}");
    }

    #[test]
    fn backups_keep_the_games_settings() {
        let t = tempfile::tempdir().unwrap();
        let (ctx, g) = mock_game_named(t.path(), "Kept Settings");
        let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
        let pic = t.path().join("pic.png");
        fs::write(&pic, png).unwrap();
        put_cover(&ctx, &g.id, &png, false).unwrap();
        {
            let _w = write_lock();
            let mut lib = Library::load(&ctx);
            let x = lib.get_mut(&g.id).unwrap();
            x.env = vec![("PROTON_RADV".into(), "1".into()), ("PROTON_USE_OPTISCALER".into(), "1".into())];
            x.mangohud = true;
            x.args = "-dx12".into();
            lib.save(&ctx).unwrap();
        }
        let b = backup_prefix(&ctx, &g.id).unwrap();
        let s = b.settings.clone().expect("settings kept beside the backup");
        assert_eq!(s.env.len(), 2);
        assert!(s.mangohud && !s.gamemode);
        assert!(s.cover.ends_with(".cover.png") && Path::new(&b.file).with_file_name(&s.cover).is_file());
        assert_eq!(backups(&ctx, &g.id).len(), 1, "the files alongside it are not backups");

        // changed since, cover gone
        {
            let _w = write_lock();
            let mut lib = Library::load(&ctx);
            let x = lib.get_mut(&g.id).unwrap();
            x.env.clear();
            x.mangohud = false;
            x.gamemode = true;
            x.args.clear();
            x.cover.clear();
            lib.save(&ctx).unwrap();
        }
        // the prefix alone leaves the settings as they are
        restore_prefix(&ctx, &g.id, &b.file).unwrap();
        assert!(Library::load(&ctx).get(&g.id).unwrap().env.is_empty());
        assert!(restore_game_settings(&ctx, &g.id, &b.file, false).unwrap());
        let now = Library::load(&ctx).get(&g.id).unwrap().clone();
        assert_eq!(now.env, s.env);
        assert!(now.mangohud && !now.gamemode);
        assert_eq!(now.args, "-dx12");
        assert_eq!(fs::read(&now.cover).unwrap(), png, "cover back");
        // a game being added keeps the Proton and arguments chosen in the dialog
        {
            let _w = write_lock();
            let mut lib = Library::load(&ctx);
            let x = lib.get_mut(&g.id).unwrap();
            x.args = "-mine".into();
            x.proton = "/elsewhere".into();
            x.env.clear();
            lib.save(&ctx).unwrap();
        }
        assert!(restore_game_settings(&ctx, &g.id, &b.file, true).unwrap());
        let now = Library::load(&ctx).get(&g.id).unwrap().clone();
        assert_eq!((now.args.as_str(), now.proton.as_str()), ("-mine", "/elsewhere"));
        assert_eq!(now.env, s.env, "its launch options come back");

        // deleting the backup takes what's beside it too
        delete_backup(&ctx, &g.id, &b.file).unwrap();
        let left: Vec<_> =
            fs::read_dir(Path::new(&b.file).parent().unwrap()).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).filter(|n| n != BACKUP_OF).collect();
        assert!(left.is_empty(), "{left:?}");
        // a backup without settings: nothing to put back
        let bare = backup_prefix(&ctx, &g.id).unwrap();
        fs::remove_file(settings_file(Path::new(&bare.file))).unwrap();
        assert!(!restore_game_settings(&ctx, &g.id, &bare.file, false).unwrap());
    }

    #[test]
    fn backs_up_and_restores_a_prefix() {
        let t = tempfile::tempdir().unwrap();
        let (ctx, g) = mock_game(t.path());
        let pfx = PathBuf::from(&g.prefix);
        fs::write(pfx.join("drive_c/users/save.dat"), "level 1").unwrap();
        std::os::unix::fs::symlink(".", pfx.join("pfx")).unwrap();
        std::os::unix::fs::symlink("/", pfx.join("z-drive")).unwrap();
        let b = backup_prefix(&ctx, &g.id).unwrap();
        assert!(b.size > 0 && Path::new(&b.file).starts_with(t.path().join("Games/Prefixes/.backups/hades")), "{b:?}");
        assert_eq!(backups(&ctx, &g.id).len(), 1);
        // played on: the save changes, a file appears
        fs::write(pfx.join("drive_c/users/save.dat"), "level 9").unwrap();
        fs::write(pfx.join("drive_c/users/new.dat"), "x").unwrap();
        restore_prefix(&ctx, &g.id, &b.file).unwrap();
        assert_eq!(fs::read_to_string(pfx.join("drive_c/users/save.dat")).unwrap(), "level 1");
        assert!(!pfx.join("drive_c/users/new.dat").exists());
        assert_eq!(fs::read_link(pfx.join("z-drive")).unwrap(), Path::new("/"), "links come back as links");
        assert!(fs::symlink_metadata(pfx.join("pfx")).unwrap().is_symlink());
        // nothing left beside the prefix
        let beside: Vec<_> = fs::read_dir(pfx.parent().unwrap()).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
        assert_eq!(beside.len(), 2, "{beside:?}");
        // only its own backups can be restored or deleted
        let other = t.path().join("other.tar.zst");
        fs::write(&other, "x").unwrap();
        assert!(restore_prefix(&ctx, &g.id, &other.to_string_lossy()).is_err());
        assert!(delete_backup(&ctx, &g.id, &other.to_string_lossy()).is_err());
        // a broken backup leaves the prefix as it was
        let broken = Path::new(&b.file).with_file_name("broken.tar.gz");
        fs::write(&broken, "not a tarball").unwrap();
        assert!(restore_prefix(&ctx, &g.id, &broken.to_string_lossy()).is_err());
        assert_eq!(fs::read_to_string(pfx.join("drive_c/users/save.dat")).unwrap(), "level 1");
        delete_backup(&ctx, &g.id, &b.file).unwrap();
        delete_backup(&ctx, &g.id, &broken.to_string_lossy()).unwrap();
        assert!(backups(&ctx, &g.id).is_empty());
        // claimed (a backup or start under way): a second one waits its turn
        let _held = Busy::claim(&g.id).unwrap();
        assert!(backup_prefix(&ctx, &g.id).is_err());
    }

    #[test]
    fn tidies_what_removed_games_left() {
        let t = tempfile::tempdir().unwrap();
        let (ctx, g) = mock_game(t.path());
        let pic = t.path().join("pic.png");
        fs::write(&pic, [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0]).unwrap();
        let cover = set_cover(&ctx, &g.id, &pic.to_string_lossy()).unwrap();
        let logs = ctx.state_dir().join("logs");
        fs::create_dir_all(&logs).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 86_400);
        let aged = |p: &Path| fs::File::options().write(true).open(p).unwrap().set_modified(old).unwrap();
        for f in ["hades.log", "gone.log", "gone-install.log"] {
            fs::write(logs.join(f), "").unwrap();
            aged(&logs.join(f));
        }
        let stray = covers_dir(&ctx).join("gone-1.png");
        fs::write(&stray, "").unwrap();
        aged(&stray);
        aged(&cover);
        let dl = crate::installer::cache_dir(&ctx).join("downloads");
        fs::create_dir_all(&dl).unwrap();
        fs::write(dl.join("1-GE-Proton.tar.gz"), "").unwrap();
        aged(&dl.join("1-GE-Proton.tar.gz"));
        fs::write(dl.join("2-fresh.tar.gz"), "").unwrap();
        prune(&ctx);
        assert!(cover.exists() && logs.join("hades.log").exists(), "what the library uses stays");
        assert!(!stray.exists() && !logs.join("gone.log").exists() && !logs.join("gone-install.log").exists());
        assert!(!dl.join("1-GE-Proton.tar.gz").exists() && dl.join("2-fresh.tar.gz").exists());
        // removing a game takes its picture and log with it, never its prefix
        assert!(remove(&ctx, &g.id, false, false).unwrap().is_empty());
        assert!(!cover.exists() && !logs.join("hades.log").exists());
        assert!(Path::new(&g.prefix).join("drive_c").is_dir());
    }

    #[test]
    fn removing_can_delete_the_game_and_its_shader_cache() {
        let t = tempfile::tempdir().unwrap();
        let (ctx, g) = mock_game_named(t.path(), "Folder Gone");
        let other = second_game(&ctx, t.path(), "Folder Kept");
        let cache = shader_cache_dir(&ctx, &g.id).join("mesa_shader_cache_sf");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("index"), vec![0u8; 8192]).unwrap();
        let info = removal_info(&ctx, &g.id).unwrap();
        let dir = canon(Path::new(&g.dir));
        assert_eq!((info.files_dir.as_str(), info.files_blocked.as_str()), (dir.to_str().unwrap(), ""));
        assert!(info.files_size > 0 && info.shaders_size > 0);
        // a folder holding other games (here: Games itself) is never offered
        {
            let _w = write_lock();
            let mut lib = Library::load(&ctx);
            lib.get_mut(&other.id).unwrap().dir = t.path().join("Games").to_string_lossy().into();
            lib.save(&ctx).unwrap();
        }
        let info = removal_info(&ctx, &other.id).unwrap();
        assert!(info.files_dir.is_empty() && !info.files_blocked.is_empty(), "{}", info.files_blocked);
        assert!(remove_with(&ctx, &other.id, &Delete { files: true, ..Default::default() }).is_err());
        assert!(Library::load(&ctx).get(&other.id).is_some(), "nothing changes when it can't be done");
        let problems = remove_with(&ctx, &g.id, &Delete { files: true, shaders: true, ..Default::default() }).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert!(!dir.exists() && !shader_cache_dir(&ctx, &g.id).exists());
        assert!(Path::new(&other.exe).exists() && Path::new(&g.prefix).join("drive_c").is_dir(), "the rest stays");
    }

    fn second_game(ctx: &Ctx, t: &Path, name: &str) -> LibGame {
        let exe = t.join(format!("Games/{name}/{name}.exe"));
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, "MZ").unwrap();
        let proton = ctx.steam.join("compatibilitytools.d/GE-Proton10-9");
        let n = NewGame {
            name: name.into(),
            exe: exe.to_string_lossy().into(),
            args: String::new(),
            proton: proton.to_string_lossy().into(),
            prefix: String::new(),
            restore: String::new(),
            restore_settings: false,
        };
        let (g, _) = add(ctx, &n).unwrap();
        fs::create_dir_all(Path::new(&g.prefix).join("drive_c/users")).unwrap();
        g
    }

    #[test]
    fn removing_can_delete_the_prefix_and_backups() {
        let t = tempfile::tempdir().unwrap();
        let (ctx, g) = mock_game_named(t.path(), "Tunic");
        let b = backup_prefix(&ctx, &g.id).unwrap();
        let info = removal_info(&ctx, &g.id).unwrap();
        assert!(info.prefix_exists && info.prefix_users.is_empty() && !info.game_inside);
        assert_eq!((info.backups, info.backups_size), (1, b.size));
        // a second game in the same prefix: then it can't be deleted, and nothing changes
        let other = second_game(&ctx, t.path(), "Inside");
        {
            let _w = write_lock();
            let mut lib = Library::load(&ctx);
            lib.get_mut(&other.id).unwrap().prefix = g.prefix.clone();
            lib.save(&ctx).unwrap();
        }
        assert_eq!(removal_info(&ctx, &g.id).unwrap().prefix_users, vec!["Inside".to_string()]);
        assert!(remove(&ctx, &g.id, true, true).is_err());
        assert!(Library::load(&ctx).get(&g.id).is_some() && Path::new(&b.file).exists());
        remove(&ctx, &other.id, false, false).unwrap();
        // now it goes, with its backups; the game's own folder stays
        assert!(remove(&ctx, &g.id, true, true).unwrap().is_empty());
        assert!(!Path::new(&g.prefix).exists() && !Path::new(&b.file).exists());
        assert!(!Path::new(&b.file).parent().unwrap().exists(), "its empty backup folder goes too");
        assert!(Path::new(&g.exe).exists());
        let leftovers = fs::read_dir(Path::new(&g.prefix).parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains("deleting"))
            .count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn backs_up_every_game_to_the_backup_location() {
        let t = tempfile::tempdir().unwrap();
        let (ctx, g) = mock_game_named(t.path(), "Outer Wilds");
        let other = second_game(&ctx, t.path(), "Celeste");
        let loc = t.path().join("External");
        // a location that isn't there (a drive not plugged in) is refused, and never made
        assert!(set_backup_prefs(&ctx, "daily", 1, &loc.to_string_lossy()).is_err());
        assert!(set_backup_prefs(&ctx, "hourly", 1, "").is_err());
        fs::create_dir_all(&loc).unwrap();
        set_backup_prefs(&ctx, "daily", 1, &loc.to_string_lossy()).unwrap();
        assert!(set_backup_prefs(&ctx, "daily", 1, &Path::new(&g.prefix).join("drive_c").to_string_lossy()).is_err(), "not inside a prefix");
        // other prefs changes leave the backup settings alone
        let mut p = Library::load(&ctx).prefs;
        p.backup_schedule = "off".into();
        p.tray = true;
        set_prefs(&ctx, p).unwrap();
        let p = Library::load(&ctx).prefs;
        assert!(p.tray && p.backup_schedule == "daily" && p.backup_keep == 1);

        // (a file written in the second a backup starts counts as changed since: wait that out)
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let seen = std::sync::Mutex::new(Vec::new());
        let r = backup_all(&ctx, &|d, n, name| seen.lock().unwrap().push((d, n, name.to_string())));
        assert_eq!((r.made, r.unchanged, r.failed.len(), r.error.as_str()), (2, 0, 0, ""), "{r:?}");
        assert_eq!(seen.lock().unwrap().last().unwrap().0, 2);
        let dir = loc.join("Proton Manager backups");
        assert_eq!(list_backups(&dir.join(&g.id), true).len(), 1);
        assert!(backups(&ctx, &g.id).iter().all(|b| b.scheduled));
        assert_eq!(last_backup_run(&ctx).unwrap().made, 2);
        // nothing changed: nothing made
        let r = backup_all(&ctx, &|_, _, _| {});
        assert_eq!((r.made, r.unchanged), (0, 2), "{r:?}");
        // one changed: only it, and only the newest kept
        std::thread::sleep(std::time::Duration::from_millis(1100));
        fs::write(Path::new(&other.prefix).join("drive_c/users/save.dat"), "x").unwrap();
        let r = backup_all(&ctx, &|_, _, _| {});
        assert_eq!((r.made, r.unchanged), (1, 1), "{r:?}");
        assert_eq!(list_backups(&dir.join(&other.id), true).len(), 1);
        // a scheduled backup restores like any other
        let b = &backups(&ctx, &other.id)[0];
        fs::remove_file(Path::new(&other.prefix).join("drive_c/users/save.dat")).unwrap();
        restore_prefix(&ctx, &other.id, &b.file).unwrap();
        assert!(Path::new(&other.prefix).join("drive_c/users/save.dat").exists());
        // the location gone (drive unplugged): nothing is done, and it says why
        fs::remove_dir_all(&loc).unwrap();
        let r = backup_all(&ctx, &|_, _, _| {});
        assert!(r.made == 0 && r.error.contains("is not available") && !loc.exists(), "{r:?}");
        // one run at a time, across processes
        let _held = BackupLock::take(&ctx).unwrap();
        assert!(backup_prefix(&ctx, &g.id).is_err());
    }

    #[test]
    fn a_game_added_again_gets_its_backup_back() {
        let t = tempfile::tempdir().unwrap();
        let (ctx, g) = mock_game_named(t.path(), "Hollow Knight");
        fs::write(Path::new(&g.prefix).join("drive_c/users/save.dat"), "act 3").unwrap();
        let b = backup_prefix(&ctx, &g.id).unwrap();
        // removed with its prefix, backups kept; its own files stay
        remove(&ctx, &g.id, true, false).unwrap();
        assert!(!Path::new(&g.prefix).exists());
        // added again by the same name (case and punctuation aside), its backup is offered
        let offline = |_: &str| None;
        assert_eq!(backups_matching(&ctx, "hollow knight", "", &offline).len(), 1);
        assert!(backups_matching(&ctx, "Hollow Knight Silksong", "", &offline).is_empty());
        let mut n = NewGame {
            name: "Hollow Knight".into(),
            exe: g.exe.clone(),
            args: String::new(),
            proton: g.proton.clone(),
            prefix: String::new(),
            restore: b.file.clone(),
            restore_settings: false,
        };
        // a backup archive, into a new prefix
        let stray = t.path().join("notes.txt");
        fs::write(&stray, "x").unwrap();
        assert!(add(&ctx, &NewGame { restore: stray.to_string_lossy().into(), ..n.clone() }).is_err());
        assert!(add(&ctx, &NewGame { prefix: t.path().join("p").to_string_lossy().into(), ..n.clone() }).is_err());
        assert!(Library::load(&ctx).games.is_empty(), "nothing added by a refused restore");
        let (g2, fresh) = add(&ctx, &n).unwrap();
        assert!(!fresh, "a prefix about to be restored isn't set up from scratch");
        assert_eq!((g2.id.as_str(), g2.prefix.as_str()), (g.id.as_str(), g.prefix.as_str()));
        restore_prefix(&ctx, &g2.id, &b.file).unwrap();
        assert_eq!(fs::read_to_string(Path::new(&g2.prefix).join("drive_c/users/save.dat")).unwrap(), "act 3");
        // a second game of that name gets another id, and no backups
        n.restore = String::new();
        assert!(backups_matching(&ctx, "Hollow Knight", "", &offline).is_empty(), "its backups are its own again");
        // a backup kept anywhere else restores too, into any game; something that isn't one doesn't
        let mine = t.path().join("USB stick/hk.tar.zst");
        fs::create_dir_all(mine.parent().unwrap()).unwrap();
        fs::copy(&b.file, &mine).unwrap();
        let (g3, _) = add(&ctx, &NewGame { name: "Hollow Knight (copy)".into(), restore: mine.to_string_lossy().into(), ..n.clone() }).unwrap();
        restore_prefix(&ctx, &g3.id, &mine.to_string_lossy()).unwrap();
        assert_eq!(fs::read_to_string(Path::new(&g3.prefix).join("drive_c/users/save.dat")).unwrap(), "act 3");
        let junk = t.path().join("junk.tar.zst");
        fs::write(&junk, "not a backup").unwrap();
        assert!(restore_prefix(&ctx, &g3.id, &junk.to_string_lossy()).is_err());
        assert_eq!(fs::read_to_string(Path::new(&g3.prefix).join("drive_c/users/save.dat")).unwrap(), "act 3", "a failed restore leaves the prefix");
        // and deleting stays limited to a game's own backups
        assert!(delete_backup(&ctx, &g3.id, &mine.to_string_lossy()).is_err() && mine.is_file());
    }

    #[test]
    fn backups_are_offered_by_program_folder_steam_game_or_name() {
        let t = tempfile::tempdir().unwrap();
        let (ctx, g) = mock_game_named(t.path(), "FF7R");
        {
            let _w = write_lock();
            let mut lib = Library::load(&ctx);
            let x = lib.get_mut(&g.id).unwrap();
            (x.steam_appid, x.steam_name) = ("1462040".into(), "FINAL FANTASY VII REMAKE INTERGRADE".into());
            lib.save(&ctx).unwrap();
        }
        let b = backup_prefix(&ctx, &g.id).unwrap();
        remove(&ctx, &g.id, true, false).unwrap();
        let of: BackupOf = serde_json::from_str(&fs::read_to_string(Path::new(&b.file).with_file_name(BACKUP_OF)).unwrap()).unwrap();
        assert_eq!((of.name.as_str(), of.exe.as_str()), ("FF7R", g.exe.as_str()));
        let asked = std::cell::Cell::new(0);
        let steam = |n: &str| {
            asked.set(asked.get() + 1);
            (n == "FFVII Remake").then(|| "1462040".to_string())
        };
        let why = |name: &str, exe: &str| backups_matching(&ctx, name, exe, &steam).first().map(|b| (b.game.clone(), b.why.clone()));
        let other = t.path().join("elsewhere/Game.exe");
        // its program, whatever it's called now
        assert_eq!(why("Something else", &g.exe), Some(("FF7R".into(), "the same program".into())));
        // another program in its folder
        let launcher = Path::new(&g.dir).join("Launcher.exe");
        assert_eq!(why("Something else", &launcher.to_string_lossy()).unwrap().1, "a program in the same game folder");
        // its name, or its Steam name with the edition left off
        assert_eq!(why("ff7r", &other.to_string_lossy()).unwrap().1, "the name");
        assert_eq!(why("Final Fantasy VII Remake", "").unwrap().1, "the Steam name");
        // the Steam game the name is, asked about once
        asked.set(0);
        assert_eq!(why("FFVII Remake", "").unwrap().1, "the Steam game");
        assert_eq!(asked.get(), 1);
        // a program of the same file name, installed again somewhere else
        let moved = t.path().join("Other drive/Games/FF7R/FF7R.exe");
        assert_eq!(why("Something else", &moved.to_string_lossy()).unwrap().1, "the program's file name");
        // but not a generic one
        assert_eq!(why("Something else", &t.path().join("x/Game.exe").to_string_lossy()), None);
        // nothing like it
        assert_eq!(why("Celeste", &other.to_string_lossy()), None);
    }

    #[test]
    fn a_game_steam_doesnt_have_is_found_by_its_folder_or_program() {
        let t = tempfile::tempdir().unwrap();
        // what Heroic installs: an Epic game, in a folder of its name, with a program of its own
        let (ctx, g) = mock_game_named(t.path(), "AW2");
        let exe = t.path().join("Games/Heroic/Alan Wake 2/AlanWake2.exe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, "MZ").unwrap();
        {
            let _w = write_lock();
            let mut lib = Library::load(&ctx);
            let x = lib.get_mut(&g.id).unwrap();
            x.exe = exe.to_string_lossy().into();
            x.dir = exe.parent().unwrap().to_string_lossy().into();
            x.steam_appid = "-".into();
            lib.save(&ctx).unwrap();
        }
        backup_prefix(&ctx, &g.id).unwrap();
        remove(&ctx, &g.id, true, false).unwrap();
        let never = |_: &str| -> Option<String> { panic!("no Steam lookup is available for a game that is not on Steam") };
        let why = |name: &str, exe: &str| backups_matching(&ctx, name, exe, &never).first().map(|b| b.why.clone());
        // named differently from before ("AW2"), found by its folder's name, or its program's
        assert_eq!(why("Alan Wake II", "").as_deref(), Some("the game folder's name"));
        assert_eq!(why("Alan Wake 2", "/new/place/AlanWake2.exe").as_deref(), Some("the program's file name"));
        assert_eq!(why("Mine", "/new/place/Alan Wake 2.exe").as_deref(), Some("the program's file name"));
        assert_eq!(why("Alan Wake", ""), None);
    }

    #[test]
    fn add_by_hand() {
        let t = tempfile::tempdir().unwrap();
        let (ctx, g) = mock_game_named(t.path(), " Hades ");
        assert_eq!(g.name, "Hades");
        assert_eq!(Path::new(&g.prefix), t.path().join("Games/Prefixes/Hades"));
        assert_eq!(Path::new(&g.dir), t.path().join("Games/ Hades "));
        let n = NewGame {
            name: "Hades II".into(),
            exe: g.exe.clone(),
            args: String::new(),
            proton: g.proton.clone(),
            prefix: g.prefix.clone(),
            restore: String::new(),
            restore_settings: false,
        };
        // a second game can't share that prefix
        assert!(add(&ctx, &n).unwrap_err().to_string().contains("already uses that prefix"));
        assert!(add(&ctx, &NewGame { exe: "/nowhere.exe".into(), prefix: String::new(), ..n }).is_err());
    }
}
