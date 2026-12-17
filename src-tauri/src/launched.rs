//! What a game was really started with. Once a game started from Proton Manager runs, its own
//! Windows program is found and the variables it was given are read from it: what Proton handed
//! over in the end, including what it took from the build's user_settings.py or config.ini. So
//! a game's panel can show which of its launch options reached it.

use crate::builds;
use crate::ctx::{Ctx, Settings, read_lossy, write_atomic};
use crate::games::{self, Game};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    /// When it was read (Unix seconds).
    pub at: u64,
    /// The program the values were read from (its file name).
    pub process: String,
    /// What the game should have had: its own variables, MangoHud, and the All games options its build gets.
    pub expected: BTreeMap<String, String>,
    /// The same variables as the game had them (missing: it didn't have it).
    pub got: BTreeMap<String, String>,
    /// GameMode was on for the game: whether gamemoded has the game's own process.
    pub gamemode: Option<bool>,
    /// Proton-Wineland's own RADV version, set when it switched the game to its bundled driver.
    pub radv: String,
}

fn file(ctx: &Ctx, key: &str) -> PathBuf {
    ctx.state_dir().join("launched").join(format!("{}.json", key.replace([':', '/'], "_")))
}

/// The last check of this game (by its key, "pm:<id>" or "steam:<appid>").
pub fn load(ctx: &Ctx, key: &str) -> Option<Seen> {
    serde_json::from_str(&read_lossy(&file(ctx, key))?).ok()
}

/// Forget a game's last check (it was removed).
pub fn forget(ctx: &Ctx, key: &str) {
    let _ = fs::remove_file(file(ctx, key));
}

/// The variables the game should get, as the panel lists them.
pub fn expected(ctx: &Ctx, g: &Game) -> BTreeMap<String, String> {
    let settings = Settings::load(ctx);
    let mut m: BTreeMap<String, String> = BTreeMap::new();
    if let Some(b) = builds::list(ctx).into_iter().find(|b| b.dir.to_string_lossy() == g.proton_dir && b.location != "system") {
        m.extend(builds::globals_for(&b.dir, &settings));
    }
    if g.src == "pm" {
        m.extend(crate::library::own_cache_env(ctx, &settings, &g.id, &g.env));
    }
    m.extend(g.env.iter().cloned()); // the game's own value wins
    if g.mangohud {
        m.entry("MANGOHUD".into()).or_insert_with(|| "1".into());
    }
    m
}

fn environ(pid: i32) -> Option<Vec<(String, String)>> {
    let raw = fs::read(format!("/proc/{pid}/environ")).ok()?;
    Some(
        raw.split(|b| *b == 0)
            .filter_map(|v| {
                let s = String::from_utf8_lossy(v);
                let (k, v) = s.split_once('=')?;
                Some((k.to_string(), v.to_string()))
            })
            .collect(),
    )
}

/// The Windows program a process runs, by file name (lower case), if it runs one.
fn exe_of(pid: i32) -> Option<String> {
    let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let first = raw.split(|b| *b == 0).next()?;
    let s = String::from_utf8_lossy(first).replace('\\', "/");
    let name = s.rsplit('/').next()?.to_lowercase();
    name.ends_with(".exe").then_some(name)
}

/// Wine's and Proton's own programs, never the game.
const NOT_THE_GAME: &[&str] = &[
    "steam.exe",
    "services.exe",
    "winedevice.exe",
    "plugplay.exe",
    "svchost.exe",
    "rpcss.exe",
    "explorer.exe",
    "tabtip.exe",
    "conhost.exe",
    "start.exe",
    "wineboot.exe",
    "winedbg.exe",
    "rundll32.exe",
    "cmd.exe",
    "iexplore.exe",
    "msiexec.exe",
    "crashpad_handler.exe",
    "unitycrashhandler64.exe",
    "crashreportclient.exe",
];

/// The game's program among the processes that carry `mark` (NAME=value) in their environment:
/// the one named `hint` if given, else the first that isn't one of Wine's own.
/// A process found: its id, its program's file name and its environment.
type Found = (i32, String, Vec<(String, String)>);

fn find(mark: &str, hint: Option<&str>) -> Option<Found> {
    let mut found: Vec<Found> = Vec::new();
    for pid in fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_string_lossy().parse::<i32>().ok()) {
        let Some(exe) = exe_of(pid) else { continue };
        if NOT_THE_GAME.contains(&exe.as_str()) {
            continue;
        }
        let Some(env) = environ(pid) else { continue };
        if !env.iter().any(|(k, v)| format!("{k}={v}") == mark) || !env.iter().any(|(k, _)| k == "WINEPREFIX") {
            continue;
        }
        found.push((pid, exe, env));
    }
    match hint {
        Some(h) => found.into_iter().find(|(_, e, _)| e == h),
        None => found.into_iter().next(),
    }
}

/// What a found process says about the expected variables.
fn read(expected: BTreeMap<String, String>, gamemode: Option<bool>, exe: String, env: &[(String, String)]) -> Seen {
    let get = |k: &str| env.iter().rev().find(|(ek, _)| ek == k).map(|(_, v)| v.clone());
    Seen {
        at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        process: exe,
        got: expected.keys().filter_map(|k| Some((k.clone(), get(k)?))).collect(),
        expected,
        gamemode,
        radv: get("PROTON_RADV_VERSION").unwrap_or_default(),
    }
}

// --- GameMode -------------------------------------------------------------------------------
// gamemoderun preloads a library into the game that loads libgamemode.so, but games run inside
// umu's (or Steam's) runtime container, where that library isn't found: only the processes outside
// it got GameMode. So Proton Manager registers the game's processes with gamemoded itself, over its
// D-Bus interface (the same as gamemoderun's library uses). gamemoded drops a process once it ends.

fn gamemode_call(method: &str, pid: i32) -> Option<i32> {
    let me = std::process::id().to_string();
    let out = std::process::Command::new("busctl")
        .args([
            "--user",
            "call",
            "com.feralinteractive.GameMode",
            "/com/feralinteractive/GameMode",
            "com.feralinteractive.GameMode",
            method,
            "ii",
            &me,
            &pid.to_string(),
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    // "i 0"
    String::from_utf8_lossy(&out.stdout).trim().strip_prefix("i ")?.trim().parse().ok()
}

/// Can GameMode be asked directly (busctl, and gamemoded answering)?
pub fn gamemode_available() -> bool {
    crate::ctx::which("busctl").is_some() && gamemode_call("QueryStatusByPID", std::process::id() as i32).is_some()
}

/// Put a process in GameMode. Returns whether gamemoded took it.
pub fn gamemode_register(pid: i32) -> bool {
    gamemode_call("RegisterGameByPID", pid) == Some(0)
}

/// Is GameMode on for this process (registered and active)?
pub fn gamemode_on(pid: i32) -> bool {
    gamemode_call("QueryStatusByPID", pid) == Some(2)
}

/// Wait (up to 3 minutes) for the game's own program to run, then read what it was given and keep it.
/// Returns what was seen, or None if it never showed up (it ended first, or was started elsewhere).
pub fn watch(ctx: &Ctx, g: &Game) -> Option<Seen> {
    let (mark, hint) = match g.src.as_str() {
        "pm" => {
            let lib = crate::library::Library::load(ctx);
            let exe = lib.get(&g.id).map(|l| l.exe.replace('\\', "/").rsplit('/').next().unwrap_or("").to_lowercase());
            (format!("{}={}", crate::library::GAME_VAR, g.id), exe.filter(|e| e.ends_with(".exe")))
        }
        "steam" => (format!("SteamGameId={}", g.id), None),
        _ => return None,
    };
    let expected = expected(ctx, g);
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(180) {
        // a launcher may come first and start the game itself: wait for the named program, or
        // for Steam games, a few seconds after the first one shows
        if let Some((pid, exe, env)) = find(&mark, hint.as_deref()) {
            let (pid, env) = if hint.is_none() {
                std::thread::sleep(Duration::from_secs(5));
                find(&mark, None).map(|f| (f.0, f.2)).unwrap_or((pid, env))
            } else {
                (pid, env)
            };
            // the game itself into GameMode (gamemoderun's library can't reach gamemoded from in its container)
            let gamemode = g.gamemode.then(|| (gamemode_on(pid) || gamemode_register(pid)) && gamemode_on(pid));
            let seen = read(expected, gamemode, exe, &env);
            if let Ok(text) = serde_json::to_string_pretty(&seen) {
                let _ = write_atomic(&file(ctx, &games::key(g)), text.as_bytes());
            }
            return Some(seen);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_games_program() {
        // stands in for a game: a process named like a Windows program, with the game's mark
        let mut child = std::process::Command::new("bash")
            .args(["-c", r"exec -a 'Z:\Games\Fake\Fake.exe' sleep 30"])
            .env("PROTON_MANAGER_GAME", "launched-test")
            .env("WINEPREFIX", "/tmp/x")
            .env("PROTON_RADV", "1")
            .spawn()
            .unwrap();
        let mut got = None;
        for _ in 0..50 {
            got = find("PROTON_MANAGER_GAME=launched-test", Some("fake.exe"));
            if got.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
        let (_, exe, env) = got.expect("found");
        assert_eq!(exe, "fake.exe");
        assert!(env.iter().any(|(k, v)| k == "PROTON_RADV" && v == "1"));
        assert!(find("PROTON_MANAGER_GAME=nobody", None).is_none());
    }

    #[test]
    fn reads_what_reached_the_game() {
        let expected: BTreeMap<String, String> =
            [("PROTON_RADV", "1"), ("PROTON_UPSCALER_UPGRADE", "1"), ("DXVK_HUD", "fps")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let env: Vec<(String, String)> = [
            ("PROTON_RADV", "1"),
            ("PROTON_RADV_VERSION", "25.3+4"),
            ("DXVK_HUD", "full"),
            ("LD_PRELOAD", "/usr/lib/libgamemodeauto.so.0"),
            ("HOME", "/home/x"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let s = read(expected, Some(true), "game.exe".into(), &env);
        assert_eq!(s.got.get("PROTON_RADV").map(String::as_str), Some("1"));
        assert_eq!(s.got.get("DXVK_HUD").map(String::as_str), Some("full"), "a different value is shown as it was");
        assert!(!s.got.contains_key("PROTON_UPSCALER_UPGRADE"), "missing");
        assert!(!s.got.contains_key("HOME"), "only the expected variables are kept");
        assert_eq!(s.gamemode, Some(true));
        assert_eq!(s.radv, "25.3+4");
        assert_eq!(read(BTreeMap::new(), None, "g.exe".into(), &env).gamemode, None);
    }
}
