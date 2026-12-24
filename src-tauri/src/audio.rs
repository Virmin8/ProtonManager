//! Surround sound while playing: while a game Proton Manager knows runs (not installers or other programs), the sound card is switched to a chosen profile
//! (e.g. HDMI 5.1), and when the last game has closed it goes back to the profile and output it had.
//! Through `pactl` (PipeWire's PulseAudio interface). Only while Proton Manager runs (it watches from
//! the tray); a switch left behind by a crash is undone at the next start.

use crate::ctx::{Ctx, Settings, read_lossy, which, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The profile games get: a card and one of its profiles, as pactl names them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct GameAudio {
    pub card: String,
    pub profile: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Profile {
    pub name: String,
    pub description: String,
    pub available: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Card {
    pub name: String,
    pub description: String,
    pub active: String,
    /// Output profiles only.
    pub profiles: Vec<Profile>,
}

/// What a switch changed, kept on disk so it can be undone even after a crash.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
struct Switched {
    card: String,
    /// The profile and default output before the switch.
    profile: String,
    sink: String,
    /// The profile switched to.
    target: String,
}

pub fn available() -> bool {
    which("pactl").is_some()
}

fn pactl(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl").args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn json(args: &[&str]) -> Vec<Value> {
    let mut a = vec!["-f", "json"];
    a.extend_from_slice(args);
    pactl(&a).and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default()
}

/// Sound cards with at least one output profile.
pub fn cards() -> Vec<Card> {
    json(&["list", "cards"])
        .iter()
        .filter_map(|c| {
            let name = c["name"].as_str()?.to_string();
            let mut profiles: Vec<Profile> = c["profiles"]
                .as_object()?
                .iter()
                .filter(|(_, p)| p["sinks"].as_u64().unwrap_or(0) > 0)
                .map(|(n, p)| Profile {
                    name: n.clone(),
                    description: p["description"].as_str().unwrap_or(n).to_string(),
                    available: p["available"].as_bool().unwrap_or(true),
                })
                .collect();
            if profiles.is_empty() {
                return None;
            }
            profiles.sort_by(|a, b| a.description.cmp(&b.description));
            Some(Card {
                description: c["properties"]["device.description"].as_str().unwrap_or(&name).to_string(),
                active: c["active_profile"].as_str().unwrap_or("").to_string(),
                name,
                profiles,
            })
        })
        .collect()
}

/// Output sinks of a card: (sink name, volume of its first channel, e.g. "100%").
fn sinks_of(card: &str) -> Vec<(String, String)> {
    json(&["list", "sinks"])
        .iter()
        .filter(|s| s["properties"]["device.name"].as_str() == Some(card))
        .filter_map(|s| {
            let vol = s["volume"].as_object().and_then(|v| v.values().next()).and_then(|c| c["value_percent"].as_str()).unwrap_or("").to_string();
            Some((s["name"].as_str()?.to_string(), vol))
        })
        .collect()
}

fn default_sink() -> Option<String> {
    pactl(&["get-default-sink"]).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn state_file(ctx: &Ctx) -> PathBuf {
    ctx.settings_path().with_file_name("game-audio-switched.json")
}

fn load_switched(ctx: &Ctx) -> Option<Switched> {
    read_lossy(&state_file(ctx)).and_then(|t| serde_json::from_str(&t).ok())
}

/// Wait for one of a card's sinks to appear after a profile change.
fn wait_for_sink(card: &str, want: Option<&str>) -> Option<(String, String)> {
    for _ in 0..20 {
        let s = sinks_of(card);
        if let Some(found) = s.into_iter().find(|(n, _)| want.is_none_or(|w| n == w)) {
            return Some(found);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

/// Make the chosen device the output, on the chosen profile, saving what it replaces.
fn switch(ctx: &Ctx, want: &GameAudio) -> bool {
    let Some(card) = cards().into_iter().find(|c| c.name == want.card) else { return false };
    if !card.profiles.iter().any(|p| p.name == want.profile) {
        return false;
    }
    let before = default_sink().unwrap_or_default();
    let on_card = sinks_of(&card.name);
    if card.active == want.profile && on_card.iter().any(|(n, _)| *n == before) {
        // already playing there
        return false;
    }
    let saved = Switched { card: card.name.clone(), profile: card.active.clone(), sink: before.clone(), target: want.profile.clone() };
    if write_atomic(&state_file(ctx), serde_json::to_string(&saved).unwrap_or_default().as_bytes()).is_err() {
        return false;
    }
    // the volume in use, when the device stays the same (only its profile changes)
    let volume = on_card.iter().find(|(n, _)| *n == before).map(|(_, v)| v.clone()).unwrap_or_default();
    if card.active != want.profile && pactl(&["set-card-profile", &card.name, &want.profile]).is_none() {
        let _ = fs::remove_file(state_file(ctx));
        return false;
    }
    if let Some((new, _)) = wait_for_sink(&card.name, None) {
        let _ = pactl(&["set-default-sink", &new]);
        if !volume.is_empty() {
            let _ = pactl(&["set-sink-volume", &new, &volume]);
        }
    }
    true
}

/// Put back the device and profile the switch replaced. A profile changed by hand meanwhile is left.
pub fn restore(ctx: &Ctx) {
    let Some(s) = load_switched(ctx) else { return };
    let card = cards().into_iter().find(|c| c.name == s.card);
    if s.profile != s.target && card.is_some_and(|c| c.active == s.target) {
        let _ = pactl(&["set-card-profile", &s.card, &s.profile]);
    }
    if !s.sink.is_empty() {
        // the earlier output may take a moment to come back with its profile
        for _ in 0..20 {
            if pactl(&["set-default-sink", &s.sink]).is_some() && default_sink().as_deref() == Some(s.sink.as_str()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = fs::remove_file(state_file(ctx));
}

/// The games Proton Manager knows, for telling a game from any other program being run.
#[derive(Default)]
struct Known {
    /// The programs of its own games, and of Lutris's and Faugus's.
    exes: HashSet<PathBuf>,
    /// The folders of installed Steam and Heroic games (what those launchers start from there).
    dirs: Vec<PathBuf>,
}

/// A path for comparing: links followed, case ignored (as Windows does).
fn plain(p: &Path) -> PathBuf {
    let p = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    PathBuf::from(p.to_string_lossy().to_lowercase())
}

/// Setup programs and redistributables, which are never the game even when they sit in its folder.
fn is_setup(p: &Path) -> bool {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    ["setup", "install", "unins"].iter().any(|s| stem.starts_with(s))
        || p.components().any(|c| matches!(c.as_os_str().to_string_lossy().to_lowercase().as_str(), "_commonredist" | "__redist" | "_redist" | "redist"))
}

impl Known {
    fn load(ctx: &Ctx) -> Known {
        let mut exes: Vec<PathBuf> = Vec::new();
        for g in crate::library::Library::load(ctx).games.iter().filter(|g| !g.exe.is_empty()) {
            let exe = PathBuf::from(&g.exe);
            exes.extend(crate::others::real_exe(&exe));
            exes.push(exe);
        }
        let none = HashSet::new();
        exes.extend(crate::others::lutris(ctx, &none).into_iter().chain(crate::others::faugus(ctx, &none)).map(|c| PathBuf::from(c.exe)));
        let mut dirs: Vec<PathBuf> = Vec::new();
        if ctx.installed("steam") {
            dirs.extend(crate::steam::games(ctx).into_iter().map(|g| g.install_dir));
        }
        if ctx.installed("heroic") {
            dirs.extend(crate::heroic::install_dirs(ctx).into_values());
        }
        Known {
            exes: exes.iter().map(|p| plain(p)).collect(),
            // never a whole drive
            dirs: dirs.iter().filter(|d| d.is_absolute() && d.components().count() > 2).map(|d| plain(d)).collect(),
        }
    }

    fn is_exe(&self, p: &Path) -> bool {
        !is_setup(p) && self.exes.contains(&plain(p))
    }

    /// Something a launcher starts: a known program, or a file in an installed game's folder.
    fn is_launched(&self, p: &Path) -> bool {
        // a folder is an argument, not a program (SCSKiller names the game's when it compiles shaders)
        if is_setup(p) || p.is_dir() {
            return false;
        }
        let p = plain(p);
        self.exes.contains(&p) || self.dirs.iter().any(|d| p != *d && p.starts_with(d))
    }
}

/// A Windows path as a Linux one, by the prefix's drive letters. Linux paths come back as they are.
fn linux_path(arg: &str, prefix: Option<&Path>) -> Option<PathBuf> {
    if arg.starts_with('/') {
        return Some(PathBuf::from(arg));
    }
    let (drive, rest) = arg.split_once(':').filter(|(d, _)| d.len() == 1 && d.as_bytes()[0].is_ascii_alphabetic())?;
    let rest = rest.replace('\\', "/");
    let drive = drive.to_lowercase();
    let root = if drive == "z" { PathBuf::from("/") } else { prefix?.join("dosdevices").join(format!("{drive}:")) };
    Some(root.join(rest.trim_start_matches('/')))
}

/// Is this process a known game, or what starts one? Launch commands (Steam's reaper, umu-run,
/// proton, wine) name the game's program, and run from before it opens the sound device until it has
/// closed. Installers, updates and Steam's install scripts go through the same commands with
/// programs that aren't a game's.
fn runs_game(args: &[String], prefix: Option<&Path>, known: &Known) -> bool {
    let name = |a: &str| a.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
    // "python3 /usr/bin/umu-run <exe>", "reaper SteamLaunch AppId=… -- <command>"
    let launcher = args.iter().take(3).any(|a| a == "SteamLaunch" || matches!(name(a).as_str(), "umu-run" | "umu.exe" | "proton" | "wine" | "wine64"));
    if launcher {
        return args.iter().filter_map(|a| linux_path(a, prefix)).any(|p| known.is_launched(&p));
    }
    // the game itself, started some other way (from a store's own launcher, say)
    args.first().filter(|a| a.to_lowercase().ends_with(".exe")).and_then(|a| linux_path(a, prefix)).is_some_and(|p| known.is_exe(&p))
}

/// The Wine prefix a process runs in.
fn prefix_of(pid: u32) -> Option<PathBuf> {
    let env = fs::read(format!("/proc/{pid}/environ")).ok()?;
    env.split(|b| *b == 0).find_map(|v| v.strip_prefix(b"WINEPREFIX=")).map(|v| PathBuf::from(String::from_utf8_lossy(v).into_owned()))
}

/// Looks for running games, reading the list of games again now and then while Windows programs run.
#[derive(Default)]
struct Finder {
    known: Option<(Instant, Known)>,
}

impl Finder {
    fn game_running(&mut self, ctx: &Ctx) -> bool {
        let me = std::process::id();
        let procs: Vec<(u32, Vec<String>)> = fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
            .filter(|p| *p != me)
            .map(|p| (p, crate::ctx::cmdline(p)))
            // Steam's reaper, or anything to do with a Windows program
            .filter(|(_, a)| a.iter().any(|a| a == "SteamLaunch" || a.to_lowercase().ends_with(".exe")))
            .collect();
        if procs.is_empty() {
            return false;
        }
        if self.known.as_ref().is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(15)) {
            self.known = Some((Instant::now(), Known::load(ctx)));
        }
        let Some((_, known)) = &self.known else { return false };
        procs.iter().any(|(pid, args)| runs_game(args, prefix_of(*pid).as_deref(), known))
    }
}

/// Watch for games in the background, switching while one runs (when set in Settings).
pub fn watch() {
    if !available() {
        return;
    }
    std::thread::spawn(|| {
        let ctx = Ctx::from_env();
        let mut games = Finder::default();
        if !games.game_running(&ctx) {
            restore(&ctx);
        }
        let mut idle = 0;
        loop {
            std::thread::sleep(Duration::from_secs(3));
            let switched = load_switched(&ctx).is_some();
            if games.game_running(&ctx) {
                idle = 0;
                if !switched && let Some(want) = Settings::load(&ctx).game_audio.filter(|g| !g.card.is_empty()) {
                    switch(&ctx, &want);
                }
            } else if switched {
                // a launcher may start the game in steps: wait for a second quiet look
                idle += 1;
                if idle >= 2 {
                    restore(&ctx);
                    idle = 0;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(args: &[&str]) -> bool {
        let known = Known {
            exes: [PathBuf::from("/games/control/control.exe"), PathBuf::from("/games/odd/setup.exe")].into(),
            dirs: vec![PathBuf::from("/steam/steamapps/common/some game")],
        };
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        runs_game(&args, None, &known)
    }

    #[test]
    fn known_games_count() {
        assert!(runs(&["/usr/bin/python3", "/usr/bin/umu-run", "/games/Control/Control.exe", "-dx12"]));
        assert!(runs(&["python3", "/x/Proton Latest/proton", "waitforexitandrun", "/games/Control/Control.exe"]));
        assert!(runs(&[r"Z:\games\Control\Control.exe"]));
        // Steam: Windows and native games
        assert!(runs(&["/s/reaper", "SteamLaunch", "AppId=1", "--", "/x/proton", "waitforexitandrun", "/steam/steamapps/common/Some Game/bin/game.exe"]));
        assert!(runs(&["/s/reaper", "SteamLaunch", "AppId=1", "--", "/steam/steamapps/common/Some Game/game.sh"]));
    }

    #[test]
    fn other_programs_do_not() {
        // installers and updates, through umu, Proton or Steam (also as a non-Steam shortcut)
        assert!(!runs(&["/usr/bin/python3", "/usr/bin/umu-run", "/downloads/setup.exe"]));
        assert!(!runs(&["/usr/bin/python3", "/usr/bin/umu-run", "/downloads/Control Update 2.exe"]));
        assert!(!runs(&["/s/reaper", "SteamLaunch", "AppId=99", "--", "/x/proton", "waitforexitandrun", "/downloads/update.exe"]));
        assert!(!runs(&[r"Z:\downloads\update.exe"]));
        // Steam's install script and redistributables
        assert!(!runs(&["/s/reaper", "SteamLaunch", "AppId=1", "--", "/x/proton", "run", "/steam/legacycompat/iscriptevaluator.exe"]));
        assert!(!runs(&["/s/reaper", "SteamLaunch", "AppId=1", "--", "/x/proton", "run", "/steam/steamapps/common/Some Game/_CommonRedist/vc.exe"]));
        // a setup program set as a game's program for a while
        assert!(!runs(&["/usr/bin/python3", "/usr/bin/umu-run", "/games/odd/setup.exe"]));
        // something only reading the game's file, and Wine's own programs
        assert!(!runs(&["sha256sum", "/games/Control/Control.exe"]));
        assert!(!runs(&[r"C:\windows\system32\services.exe"]));
    }

    #[test]
    fn drive_letters() {
        let prefix = std::env::temp_dir().join(format!("pm-audio-{}", std::process::id()));
        fs::create_dir_all(prefix.join("dosdevices")).unwrap();
        fs::create_dir_all(prefix.join("disk/Games")).unwrap();
        fs::write(prefix.join("disk/Games/Fake.exe"), "").unwrap();
        std::os::unix::fs::symlink(prefix.join("disk"), prefix.join("dosdevices/s:")).unwrap();
        let known = Known { exes: [plain(&prefix.join("disk/Games/Fake.exe"))].into(), dirs: vec![] };
        let args = [r"S:\Games\Fake.exe".to_string()];
        assert!(runs_game(&args, Some(&prefix), &known));
        assert!(!runs_game(&args, None, &known));
        // a folder inside a game's folder, as SCSKiller's shader compiler is given
        let known = Known { exes: HashSet::new(), dirs: vec![plain(&prefix.join("disk"))] };
        let run = |last: &str| runs_game(&["/x/proton".to_string(), "run".into(), last.into()], Some(&prefix), &known);
        assert!(run(r"S:\Games\Fake.exe"));
        assert!(!run(r"S:\Games"));
        let _ = fs::remove_dir_all(&prefix);
    }

    /// Against this PC's real games and processes: cargo test --lib live_look -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_look() {
        let ctx = Ctx::from_env();
        let k = Known::load(&ctx);
        println!("{} programs, {} folders; game running: {}", k.exes.len(), k.dirs.len(), Finder::default().game_running(&ctx));
    }
}
