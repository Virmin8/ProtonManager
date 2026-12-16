//! One list of games from both launchers, and the bulk changes the app applies to a selection.

use crate::builds;
use crate::ctx::Ctx;
use crate::heroic::{self, HeroicChange};
use crate::launch;
use crate::library::{self, Library};
use crate::steam;
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Target {
    pub src: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Game {
    pub src: String,
    pub id: String,
    pub name: String,
    /// Tool name as the launcher stores it.
    pub tool: String,
    /// Name to show (Steam: the build's display name).
    pub tool_label: String,
    /// Steam: the game has its own Proton setting (false: it follows Steam's default).
    pub own_setting: bool,
    /// Folder of the Proton build it runs on ("" when unknown or not a custom Proton).
    pub proton_dir: String,
    pub compat: String,
    pub pfx: String,
    pub env: Vec<(String, String)>,
    pub mangohud: bool,
    pub gamemode: bool,
    pub gamescope: bool,
    /// PROTON_USE_OPTISCALER is on.
    pub optiscaler: bool,
    /// PROTON_MLFG_UPGRADE is on (AMD's machine-learning frame generation).
    pub mlfg: bool,
    /// The game's icon or art on disk ("" when none).
    pub icon: String,
    /// Box art for the library grid ("" when none).
    pub cover: String,
    /// The game's own folder ("" when unknown).
    pub dir: String,
    /// Steam: other wrappers and game arguments from the launch options, shown as is.
    pub extra: String,
    /// Steam: the launch options as Steam stores them.
    pub launch: String,
    pub state: String,
}

/// The variable that turns OptiScaler on in GE, CachyOS and Wineland.
pub const OPTISCALER: &str = "PROTON_USE_OPTISCALER";

/// AMD's machine-learning frame generation in place of the game's FSR frame generation.
pub const MLFG: &str = "PROTON_MLFG_UPGRADE";

fn on(env: &[(String, String)], key: &str) -> bool {
    env.iter().any(|(k, v)| k == key && !v.is_empty() && v != "0")
}

fn optiscaler_on(env: &[(String, String)]) -> bool {
    on(env, OPTISCALER)
}

pub fn all(ctx: &Ctx) -> Vec<Game> {
    let mut out = Vec::new();
    let stools = steam::tools(ctx);
    let opts = steam::launch_options(ctx);
    let steam_games = if ctx.installed("steam") { steam::games(ctx) } else { vec![] };
    for g in steam_games {
        let raw = opts.get(&g.appid).cloned().unwrap_or_default();
        let lo = launch::parse(&raw);
        let tool = stools.get(&g.tool);
        let mut extra: Vec<String> = lo.wrappers.iter().filter(|w| !matches!(w.rsplit('/').next(), Some("gamemoderun" | "mangohud"))).cloned().collect();
        if !lo.args.is_empty() {
            extra.push(format!("%command% {}", lo.args));
        }
        out.push(Game {
            src: "steam".into(),
            id: g.appid.clone(),
            name: g.name.clone(),
            tool_label: tool.map(|t| t.display.clone()).unwrap_or_else(|| g.tool.clone()),
            tool: g.tool.clone(),
            own_setting: g.own_setting,
            proton_dir: tool.map(|t| t.dir.to_string_lossy().into_owned()).unwrap_or_default(),
            pfx: g.compat.join("pfx").to_string_lossy().into_owned(),
            compat: g.compat.to_string_lossy().into_owned(),
            // MANGOHUD=1 in the launch options turns it on too; the toggle treats both as one setting.
            mangohud: lo.has_wrapper("mangohud") || lo.env.iter().any(|(k, v)| k == "MANGOHUD" && v != "0" && !v.is_empty()),
            gamemode: lo.has_wrapper("gamemoderun"),
            gamescope: lo.wrappers.iter().any(|w| w.rsplit('/').next() == Some("gamescope")),
            optiscaler: optiscaler_on(&lo.env),
            mlfg: on(&lo.env, MLFG),
            icon: steam::icon(ctx, &g.appid).map(real).unwrap_or_default(),
            cover: steam::cover(ctx, &g.appid).map(real).unwrap_or_default(),
            dir: g.install_dir.to_string_lossy().into_owned(),
            env: lo.env,
            extra: extra.join(" "),
            launch: raw,
            state: String::new(),
        });
    }
    let lib = Library::load(ctx);
    let taken = lib.imported("heroic");
    let icons = heroic::icons(ctx);
    let covers = heroic::covers(ctx);
    let heroic_games = if ctx.installed("heroic") { heroic::games(ctx) } else { vec![] };
    for g in heroic_games.into_iter().filter(|g| !taken.contains(&g.app)) {
        let pfx = if g.prefix.join("pfx").is_dir() { g.prefix.join("pfx") } else { g.prefix.clone() };
        out.push(Game {
            src: "heroic".into(),
            id: g.app.clone(),
            name: g.name.clone(),
            tool_label: g.tool.clone(),
            tool: g.tool.clone(),
            own_setting: true,
            proton_dir: g.proton_dir.to_string_lossy().into_owned(),
            compat: g.prefix.to_string_lossy().into_owned(),
            pfx: pfx.to_string_lossy().into_owned(),
            optiscaler: optiscaler_on(&g.env),
            mlfg: on(&g.env, MLFG),
            icon: icons.get(&g.app).cloned().map(real).unwrap_or_default(),
            cover: covers.get(&g.app).cloned().map(real).unwrap_or_default(),
            dir: g.install_dir.to_string_lossy().into_owned(),
            env: g.env,
            mangohud: g.mangohud,
            gamemode: g.gamemode,
            gamescope: g.gamescope,
            extra: String::new(),
            launch: String::new(),
            state: String::new(),
        });
    }
    // Proton Manager's own games: umu's layout, where the folder is the Wine prefix (its pfx links
    // back to it), or Proton's, with the Wine prefix in a real pfx folder inside (older imports).
    for g in &lib.games {
        let p = Path::new(&g.prefix);
        let inner = p.join("pfx");
        let pfx = if !inner.is_symlink() && inner.join("drive_c").is_dir() { inner } else { p.to_path_buf() };
        let label = Path::new(&g.proton).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut env = g.env.clone();
        env.retain(|(k, _)| k != "MANGOHUD");
        out.push(Game {
            src: "pm".into(),
            id: g.id.clone(),
            name: g.name.clone(),
            tool_label: label.clone(),
            tool: label,
            own_setting: true,
            proton_dir: g.proton.clone(),
            compat: g.prefix.clone(),
            pfx: pfx.to_string_lossy().into_owned(),
            optiscaler: optiscaler_on(&env),
            mlfg: on(&env, MLFG),
            icon: g.icon.clone(),
            cover: g.cover.clone(),
            dir: g.dir.clone(),
            env,
            mangohud: g.mangohud,
            gamemode: g.gamemode,
            gamescope: false,
            extra: String::new(),
            launch: String::new(),
            state: String::new(),
        });
    }
    let active = active_prefixes();
    for g in &mut out {
        g.state = prefix_state(g, &active, 0).0.into();
    }
    out
}

// --- prefix state ---------------------------------------------------------------------------

pub fn read_ts(pfx: &Path) -> Option<i64> {
    fs::read_to_string(pfx.join(".update-timestamp")).ok()?.split_whitespace().next()?.parse().ok()
}

/// Server dirs of running wineservers (wine names them server-<dev>-<inode> of the prefix).
pub fn active_prefixes() -> HashSet<String> {
    let mut active = HashSet::new();
    let Ok(rd) = fs::read_dir("/proc") else { return active };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(exe) = fs::read_link(p.join("exe")) else { continue };
        if exe.file_name().map(|n| n == "wineserver").unwrap_or(false)
            && let Ok(cwd) = fs::read_link(p.join("cwd"))
            && let Some(n) = cwd.file_name()
        {
            active.insert(n.to_string_lossy().into_owned());
        }
    }
    active
}

fn server_name(pfx: &Path) -> Option<String> {
    let m = fs::metadata(pfx).ok()?;
    Some(format!("server-{:x}-{:x}", m.dev(), m.ino()))
}

/// (state, wanted timestamp). States: ok, update, running, unpacking, no-prefix, not-custom.
pub fn prefix_state(g: &Game, active: &HashSet<String>, settle: u64) -> (&'static str, Option<i64>) {
    if g.proton_dir.is_empty() {
        return ("not-custom", None);
    }
    let Some(inf) = builds::wine_inf(Path::new(&g.proton_dir)) else { return ("not-custom", None) };
    let pfx = PathBuf::from(&g.pfx);
    if g.pfx.is_empty() || !pfx.is_dir() {
        return ("no-prefix", None);
    }
    let Ok(m) = fs::metadata(&inf) else { return ("not-custom", None) };
    let want = m.mtime();
    if read_ts(&pfx) == Some(want) {
        return ("ok", Some(want));
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    if settle > 0 && now - want < settle as i64 {
        return ("unpacking", Some(want));
    }
    if server_name(&pfx).map(|s| active.contains(&s)).unwrap_or(false) {
        return ("running", Some(want));
    }
    ("update", Some(want))
}

// --- bulk changes ---------------------------------------------------------------------------

fn split(targets: &[Target]) -> (Vec<String>, Vec<String>) {
    let mut s = Vec::new();
    let mut h = Vec::new();
    for t in targets {
        match t.src.as_str() {
            "steam" => s.push(t.id.clone()),
            "heroic" => h.push(t.id.clone()),
            _ => {}
        }
    }
    (s, h)
}

/// Proton Manager's own games among the targets.
fn ours(targets: &[Target]) -> Vec<String> {
    targets.iter().filter(|t| t.src == "pm").map(|t| t.id.clone()).collect()
}

/// Change library games in one go. Returns how many changed.
fn edit_library(ctx: &Ctx, ids: &[String], f: impl Fn(&mut library::LibGame) -> bool) -> Result<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let _w = library::write_lock();
    let mut lib = Library::load(ctx);
    let mut n = 0;
    for g in lib.games.iter_mut().filter(|g| ids.contains(&g.id)) {
        if f(g) {
            n += 1;
        }
    }
    lib.save(ctx)?;
    Ok(n)
}

/// Run the selected games on a Proton build (by folder), or Steam games on Steam's default (None).
/// Heroic games are skipped for None.
pub fn set_proton(ctx: &Ctx, targets: &[Target], build_dir: Option<&Path>) -> Result<usize> {
    let (s, h) = split(targets);
    let mut n = 0;
    if !s.is_empty() {
        let tool = match build_dir {
            None => None,
            Some(dir) => Some(
                steam::tools(ctx)
                    .into_values()
                    .find(|t| t.dir == dir)
                    .ok_or_else(|| anyhow!("Steam can't use {}: it isn't in Steam's compatibilitytools.d", dir.display()))?
                    .internal,
            ),
        };
        steam::set_tool(ctx, &s, tool.as_deref())?;
        n += s.len();
    }
    if let (false, Some(dir)) = (h.is_empty(), build_dir) {
        let tool = heroic::tool_for_dir(ctx, dir)?;
        n += heroic::apply(ctx, &h, &HeroicChange { tool: Some(tool), ..Default::default() })?.len();
    }
    if let Some(dir) = build_dir {
        let d = dir.to_string_lossy().into_owned();
        n += edit_library(ctx, &ours(targets), |g| {
            let ch = g.proton != d;
            g.proton = d.clone();
            ch
        })?;
    }
    Ok(n)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LaunchChange {
    #[serde(default)]
    pub set: Vec<(String, String)>,
    #[serde(default)]
    pub remove: Vec<String>,
    #[serde(default)]
    pub mangohud: Option<bool>,
    #[serde(default)]
    pub gamemode: Option<bool>,
}

/// The Steam launch options each selected game would end up with (for previews, and to apply).
pub fn steam_launch_preview(ctx: &Ctx, appids: &[String], ch: &LaunchChange) -> BTreeMap<String, String> {
    let cur = steam::launch_options(ctx);
    let mut out = BTreeMap::new();
    for aid in appids {
        let old = cur.get(aid).cloned().unwrap_or_default();
        let mut lo = launch::parse(&old);
        for k in &ch.remove {
            lo.remove_env(k);
        }
        for (k, v) in &ch.set {
            lo.set_env(k, v);
        }
        if let Some(on) = ch.mangohud {
            lo.remove_env("MANGOHUD");
            lo.set_wrapper("mangohud", on);
        }
        if let Some(on) = ch.gamemode {
            lo.set_wrapper("gamemoderun", on);
        }
        let new = launch::compose(&lo);
        if new != old {
            out.insert(aid.clone(), new);
        }
    }
    out
}

/// Apply environment and wrapper changes to every selected game. Returns how many changed.
pub fn apply_launch(ctx: &Ctx, targets: &[Target], ch: &LaunchChange) -> Result<usize> {
    for (k, _) in &ch.set {
        if k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || k.chars().next().unwrap().is_ascii_digit() {
            return Err(anyhow!("{k:?} isn't a valid variable name"));
        }
    }
    let (s, h) = split(targets);
    let mut n = 0;
    if !s.is_empty() {
        let new = steam_launch_preview(ctx, &s, ch);
        steam::set_launch_options(ctx, &new)?;
        n += new.len();
    }
    if !h.is_empty() {
        let hc = HeroicChange { tool: None, set_env: ch.set.clone(), remove_env: ch.remove.clone(), mangohud: ch.mangohud, gamemode: ch.gamemode };
        n += heroic::apply(ctx, &h, &hc)?.len();
    }
    n += edit_library(ctx, &ours(targets), |g| {
        let before = (g.env.clone(), g.mangohud, g.gamemode);
        g.env.retain(|(k, _)| !ch.remove.contains(k));
        for (k, v) in &ch.set {
            match g.env.iter_mut().find(|(gk, _)| gk == k) {
                Some(e) => e.1 = v.clone(),
                None => g.env.push((k.clone(), v.clone())),
            }
        }
        if let Some(on) = ch.mangohud {
            g.mangohud = on;
        }
        if let Some(on) = ch.gamemode {
            g.gamemode = on;
        }
        before != (g.env.clone(), g.mangohud, g.gamemode)
    })?;
    Ok(n)
}

fn turns_mangohud_on(line: &str) -> bool {
    line.trim().strip_prefix("MANGOHUD=").map(|v| v.trim().trim_matches(|c| c == '"' || c == '\'')).is_some_and(|v| !v.is_empty() && v != "0")
}

/// Files in ~/.config/environment.d that turn MangoHud on for every game (Goverlay's "Global Enable").
/// While one exists, turning MangoHud off for a single game does nothing.
pub fn global_mangohud_files(ctx: &Ctx) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(ctx.home.join(".config/environment.d"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "conf"))
        .filter(|p| crate::ctx::read_lossy(p).is_some_and(|t| t.lines().any(turns_mangohud_on)))
        .collect();
    out.sort();
    out
}

/// Stop MangoHud being on for everything. A file holding only that is renamed to *.conf.off
/// (systemd reads only *.conf, so it's easy to put back); a file with other variables keeps
/// them and loses just the MANGOHUD line. Games started after the next login are affected.
pub fn disable_global_mangohud(ctx: &Ctx) -> Result<usize> {
    let files = global_mangohud_files(ctx);
    for f in &files {
        let text = crate::ctx::read_lossy(f).unwrap_or_default();
        let rest: Vec<&str> = text.lines().filter(|l| !turns_mangohud_on(l)).collect();
        if rest.iter().any(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')) {
            crate::ctx::write_atomic(f, (rest.join("\n") + "\n").as_bytes())?;
        } else {
            fs::rename(f, f.with_extension("conf.off"))?;
        }
    }
    // The real session (not tests): have the user manager forget it too, for things it starts from now on.
    if !files.is_empty() && ctx.check_running {
        let run = |args: &[&str]| std::process::Command::new("systemctl").arg("--user").args(args).status();
        let _ = run(&["daemon-reload"]);
        let _ = run(&["unset-environment", "MANGOHUD"]);
    }
    Ok(files.len())
}

/// "steam:<appid>" or "heroic:<app>", as the frontend keys games.
pub fn key(g: &Game) -> String {
    format!("{}:{}", g.src, g.id)
}

/// The real path (through ~/.steam links), so the window's allowed image folders match it.
fn real(p: std::path::PathBuf) -> String {
    fs::canonicalize(&p).unwrap_or(p).to_string_lossy().into_owned()
}
