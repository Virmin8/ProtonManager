//! Surround sound while playing: while any game runs, the sound card is switched to a chosen profile
//! (e.g. HDMI 5.1), and when the last game has closed it goes back to the profile and output it had.
//! Through `pactl` (PipeWire's PulseAudio interface). Only while Proton Manager runs (it watches from
//! the tray); a switch left behind by a crash is undone at the next start.

use crate::ctx::{Ctx, Settings, read_lossy, which, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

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

/// One process's environment and command line, for telling a running game.
fn is_game(pid: &str) -> bool {
    let cmd = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let args: Vec<&[u8]> = cmd.split(|b| *b == 0).collect();
    // Steam starts every game (and non-Steam shortcut) under its reaper: "reaper SteamLaunch AppId=…"
    if args.iter().any(|a| *a == b"SteamLaunch") {
        return true;
    }
    let Ok(env) = fs::read(format!("/proc/{pid}/environ")) else { return false };
    let var = |k: &str| {
        let key = format!("{k}=");
        env.split(|b| *b == 0).find_map(|v| v.strip_prefix(key.as_bytes())).map(|v| String::from_utf8_lossy(v).into_owned())
    };
    // Proton Manager's own games (installers are marked with '@')
    if var(crate::library::GAME_VAR).is_some_and(|v| !v.is_empty() && !v.starts_with('@')) {
        return true;
    }
    // Heroic, Lutris and Faugus run games through umu: a Windows program with a store set
    // (Proton Manager's own prefix set-up uses STORE=none)
    let windows_program = args.first().is_some_and(|a| a.to_ascii_lowercase().ends_with(b".exe"));
    windows_program && var("GAMEID").is_some() && var("STORE").is_none_or(|s| s != "none")
}

pub fn game_running() -> bool {
    let me = std::process::id().to_string();
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|p| p.bytes().all(|b| b.is_ascii_digit()) && *p != me)
        .any(|p| is_game(&p))
}

/// Watch for games in the background, switching while one runs (when set in Settings).
pub fn watch() {
    if !available() {
        return;
    }
    std::thread::spawn(|| {
        let ctx = Ctx::from_env();
        if !game_running() {
            restore(&ctx);
        }
        let mut idle = 0;
        loop {
            std::thread::sleep(Duration::from_secs(3));
            let switched = load_switched(&ctx).is_some();
            if game_running() {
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

    #[test]
    fn tells_a_running_game() {
        // Proton Manager's own game: marked, and not an installer ('@')
        let mut game = Command::new("sleep").arg("30").env(crate::library::GAME_VAR, "audio-test").spawn().unwrap();
        let mut setup = Command::new("sleep").arg("30").env(crate::library::GAME_VAR, "@installer").spawn().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(is_game(&game.id().to_string()));
        assert!(!is_game(&setup.id().to_string()));
        // Steam's reaper
        let mut reaper = Command::new("sh").args(["-c", "sleep 30; :", "SteamLaunch", "AppId=1"]).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(is_game(&reaper.id().to_string()));
        let _ = reaper.kill();
        let _ = reaper.wait();
        for c in [&mut game, &mut setup] {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
