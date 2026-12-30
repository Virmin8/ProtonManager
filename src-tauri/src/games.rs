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

#[derive(Debug, Clone, Default, Serialize)]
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

/// Proton's getmtimestr: str(os.path.getmtime(path)), Python's shortest float, "0" when it can't be read.
fn mtime_str(path: &Path) -> String {
    match fs::metadata(path) {
        Ok(m) => format!("{:?}", m.mtime() as f64 + m.mtime_nsec() as f64 * 1e-9),
        Err(_) => "0".into(),
    }
}

/// Is the prefix (compat data folder) what this Proton build would leave it at its next start, as
/// SCSKiller checks before it compiles a game's shaders in it? Proton records in `version` and
/// config_info what it set the prefix up with (its prefix_info): the prefix version, the build's
/// folders, Steam's folder and the times of its client files and of the build's default prefix, then
/// the settings the game's variables chose. Any of them changed (another copy of the build ran it,
/// Steam or the build was updated), its next start sets the prefix up again, and SCSKiller waits for
/// that. A build that was updated and hasn't run since (its old dist folder, steampipe fixups not
/// applied) counts too. `defaults`: the settings have to be Proton's defaults, as a run without the
/// game's variables leaves them (SCSKiller's compile runs so; a game launched through umu). True when
/// it can't be told (no config_info yet, a Proton that records other things).
pub fn set_up_for(proton: &Path, compat: &Path, defaults: bool) -> bool {
    let (Ok(info), Ok(script)) = (fs::read_to_string(compat.join("config_info")), fs::read_to_string(proton.join("proton"))) else { return true };
    // the order Valve's Proton (and GE, CachyOS, Wineland) writes prefix_info in
    const ORDER: [&str; 9] = [
        "CURRENT_PREFIX_VERSION,",
        "g_proton.fonts_dir,",
        "g_proton.lib_dir,",
        "steamdir,",
        "getmtimestr(steamdir, 'legacycompat', 'steamclient.dll'),",
        "getmtimestr(steamdir, 'legacycompat', 'steamclient64.dll'),",
        "getmtimestr(steamdir, 'legacycompat', 'Steam.dll'),",
        "g_proton.default_pfx_dir,",
        "getmtimestr(g_proton.default_pfx_dir, 'system.reg'),",
    ];
    const SETTINGS: [&str; 5] = ["str(use_wined3d),", "str(use_dxvk_dxgi),", "builtin_dll_copy,", "str(use_nvapi),", "str(use_dxvk_d3d8),"];
    let Some(start) = script.find("prefix_info = '\\n'.join((") else { return true };
    let listed: Vec<&str> = script[start..].lines().skip(1).map(str::trim).take(ORDER.len() + SETTINGS.len()).collect();
    let version = script
        .lines()
        .find_map(|l| l.trim().strip_prefix("CURRENT_PREFIX_VERSION=").or_else(|| l.trim().strip_prefix("CURRENT_PREFIX_VERSION =")))
        .map(|v| v.trim().trim_matches('"'));
    let (Some(version), true) = (version, listed.len() >= ORDER.len() && listed[..ORDER.len()] == ORDER) else { return true };
    let lines: Vec<&str> = info.split('\n').collect();
    if lines.len() < ORDER.len() {
        return true;
    }
    // the build itself was updated and hasn't run since: its next run changes it first
    if script.contains("def cleanup_legacy_dist(") && proton.join("dist").is_dir() {
        return false;
    }
    let fixups = proton.join("steampipe_fixups.json");
    if script.contains("def do_steampipe_fixups(") && fixups.exists() {
        let done = fs::read_to_string(proton.join("files/steampipe_fixups_mtime")).unwrap_or_default();
        if done.lines().next().unwrap_or("") != mtime_str(&fixups) {
            return false;
        }
    }
    if fs::read_to_string(compat.join("version")).unwrap_or_default().lines().next().map(str::trim) != Some(version) {
        return false;
    }
    let files = proton.join("files");
    let dir = |p: PathBuf| format!("{}/", p.to_string_lossy());
    let default_pfx = files.join("share/default_pfx");
    let steam = Path::new(lines[3]);
    // no Steam folder (umu without STEAM_COMPAT_CLIENT_INSTALL_PATH): Python's getmtime of a relative
    // path that isn't there, "0"
    let client = |p: PathBuf| if lines[3].is_empty() { "0".to_string() } else { mtime_str(&p) };
    let now = [
        version.to_string(),
        dir(files.join("share/fonts")),
        dir(files.join("lib")),
        lines[3].to_string(),
        client(steam.join("legacycompat/steamclient.dll")),
        client(steam.join("legacycompat/steamclient64.dll")),
        client(steam.join("legacycompat/Steam.dll")),
        dir(default_pfx.clone()),
        mtime_str(&default_pfx.join("system.reg")),
    ];
    if !lines.iter().zip(now.iter()).all(|(had, is)| *had == is.as_str()) {
        return false;
    }
    if !defaults || listed.len() < ORDER.len() + SETTINGS.len() || listed[ORDER.len()..] != SETTINGS {
        return true;
    }
    match default_settings(&script) {
        Some(want) => {
            lines.len() >= ORDER.len() + want.len() && lines[ORDER.len()..ORDER.len() + want.len()] == want.iter().map(String::as_str).collect::<Vec<_>>()[..]
        }
        None => true,
    }
}

/// The settings lines a run without the game's variables writes (use_wined3d, use_dxvk_dxgi,
/// builtin_dll_copy, use_nvapi, use_dxvk_d3d8), when the script computes them the way this knows.
fn default_settings(script: &str) -> Option<Vec<String>> {
    let flat = script.replace("\\\n", " ").split_whitespace().collect::<Vec<_>>().join(" ");
    const KNOWN: [&str; 3] = [
        "use_wined3d = \"wined3d\" in g_session.compat_config",
        "use_dxvk_dxgi = not use_wined3d and not (\"WINEDLLOVERRIDES\" in g_session.env and \"dxgi=b\" in g_session.env[\"WINEDLLOVERRIDES\"])",
        "use_nvapi = 'disablenvapi' not in g_session.compat_config or 'forcenvapi' in g_session.compat_config",
    ];
    if !KNOWN.iter().all(|k| flat.contains(k)) {
        return None;
    }
    // DXVK's d3d8: off unless asked for (Valve, Wineland, CachyOS), or on unless turned off (GE)
    let d3d8 = if flat.contains("use_dxvk_d3d8 = \"dxvkd3d8\" in g_session.compat_config") {
        "False"
    } else if flat.contains("use_dxvk_d3d8 = not use_wined3d and \"nod8vk\" not in g_session.compat_config") {
        "True"
    } else {
        return None;
    };
    // os.environ.get("PROTON_DLL_COPY", "a," + "b," ... ): its string literals, comments left out
    let at = script.find("os.environ.get(\"PROTON_DLL_COPY\",")? + "os.environ.get(\"PROTON_DLL_COPY\",".len();
    let (mut list, mut depth, mut chars) = (String::new(), 0i32, script[at..].chars());
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                for s in chars.by_ref() {
                    if s == '"' {
                        break;
                    }
                    list.push(s);
                }
            }
            '#' => {
                for s in chars.by_ref() {
                    if s == '\n' {
                        break;
                    }
                }
            }
            '(' => depth += 1,
            ')' if depth == 0 => return Some(vec!["False".into(), "True".into(), list, "True".into(), d3d8.into()]),
            ')' => depth -= 1,
            '\'' | '\\' => return None,
            _ => {}
        }
    }
    None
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

pub(crate) fn server_name(pfx: &Path) -> Option<String> {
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
    // It also has to match what its Proton last set it up with, as SCSKiller checks: Proton Manager's
    // games with Proton's default settings, as they're set up and as SCSKiller's compile runs.
    if read_ts(&pfx) == Some(want) && set_up_for(Path::new(&g.proton_dir), Path::new(&g.compat), g.src == "pm") {
        return ("ok", Some(want));
    }
    let now = crate::ctx::now() as i64;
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
                    .ok_or_else(|| anyhow!("Steam cannot use {}: it is not installed for Steam", dir.display()))?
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
            return Err(anyhow!("{k:?} is not a valid variable name"));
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
        let run = |args: &[&str]| crate::program::command("systemctl").arg("--user").args(args).status();
        let _ = run(&["daemon-reload"]);
        let _ = run(&["unset-environment", "MANGOHUD"]);
    }
    Ok(files.len())
}

/// MangoHud's own settings file, the one Goverlay writes.
fn mangohud_conf(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".config/MangoHud/MangoHud.conf")
}

/// The first value of an `fps_limit=` line (MangoHud cycles through a list with its toggle key).
fn fps_limit_of(line: &str) -> Option<u32> {
    let v = line.trim().strip_prefix("fps_limit")?.trim_start().strip_prefix('=')?;
    let n: f64 = v.split(',').next()?.trim().parse().ok()?;
    (n >= 0.0).then(|| n.round() as u32)
}

/// The frame rate limit every game with MangoHud on gets from MangoHud.conf: Some(0) when it sets
/// none, None when there is no MangoHud.conf. A later line wins, as in MangoHud.
pub fn mangohud_fps_limit(ctx: &Ctx) -> Option<u32> {
    let text = crate::ctx::read_lossy(&mangohud_conf(ctx))?;
    Some(text.lines().rev().find_map(fps_limit_of).unwrap_or(0))
}

/// Set the limit in MangoHud.conf (0: none), shared with Goverlay. Only the first value of each
/// fps_limit line changes, so a list for MangoHud's toggle key keeps its other values. A file
/// without the line gets one at the end. MangoHud.conf is not created here: with a file of its
/// own MangoHud would no longer show its default overlay.
pub fn set_mangohud_fps_limit(ctx: &Ctx, limit: u32) -> Result<()> {
    let file = mangohud_conf(ctx);
    let text = crate::ctx::read_lossy(&file).ok_or_else(|| anyhow!("MangoHud.conf not found. Open Goverlay once to create it."))?;
    let mut found = false;
    let mut lines: Vec<String> = text
        .lines()
        .map(|l| {
            if fps_limit_of(l).is_none() {
                return l.to_string();
            }
            found = true;
            let v = l.split_once('=').map_or("", |(_, v)| v);
            let rest: Vec<&str> = v.split(',').skip(1).map(str::trim).collect();
            std::iter::once(format!("fps_limit={limit}")).chain(rest.iter().map(|s| s.to_string())).collect::<Vec<_>>().join(",")
        })
        .collect();
    if !found {
        lines.push(format!("fps_limit={limit}"));
    }
    crate::ctx::write_atomic(&file, (lines.join("\n") + "\n").as_bytes())
}

/// "steam:<appid>" or "heroic:<app>", as the frontend keys games.
pub fn key(g: &Game) -> String {
    format!("{}:{}", g.src, g.id)
}

/// The real path (through ~/.steam links), so the window's allowed image folders match it.
fn real(p: std::path::PathBuf) -> String {
    fs::canonicalize(&p).unwrap_or(p).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::{mtime_str, set_up_for};
    use std::fs;
    use std::path::Path;

    // laid out as Proton-Wineland's (and GE's, CachyOS's) script is
    const SCRIPT: &str = r#"CURRENT_PREFIX_VERSION="CachyOS-11.0-100"
    def cleanup_legacy_dist(self):
        pass
    def setup_prefix(self):
            use_wined3d = "wined3d" in g_session.compat_config
            use_dxvk_dxgi = not use_wined3d and \
                    not ("WINEDLLOVERRIDES" in g_session.env and "dxgi=b" in g_session.env["WINEDLLOVERRIDES"])
            use_nvapi = 'disablenvapi' not in g_session.compat_config or 'forcenvapi' in g_session.compat_config
            use_dxvk_d3d8 = "dxvkd3d8" in g_session.compat_config

            builtin_dll_copy = os.environ.get("PROTON_DLL_COPY",
                    #dxsetup redist
                    "d3dcompiler_*.dll," +
                    "xinput*.dll," +

                    #some games balk at ntdll symlink(?)
                    "ntdll.dll," +
                    "ir50_32.dll"
                    )
            prefix_info = '\n'.join((
                CURRENT_PREFIX_VERSION,
                g_proton.fonts_dir,
                g_proton.lib_dir,
                steamdir,
                getmtimestr(steamdir, 'legacycompat', 'steamclient.dll'),
                getmtimestr(steamdir, 'legacycompat', 'steamclient64.dll'),
                getmtimestr(steamdir, 'legacycompat', 'Steam.dll'),
                g_proton.default_pfx_dir,
                getmtimestr(g_proton.default_pfx_dir, 'system.reg'),
                str(use_wined3d),
                str(use_dxvk_dxgi),
                builtin_dll_copy,
                str(use_nvapi),
                str(use_dxvk_d3d8),
            ))
"#;
    const DEFAULTS: &str = "False\nTrue\nd3dcompiler_*.dll,xinput*.dll,ntdll.dll,ir50_32.dll\nTrue\nFalse";

    fn config(proton: &Path, steam: &str, client: &str) -> String {
        let p = proton.to_string_lossy();
        let reg = mtime_str(&proton.join("files/share/default_pfx/system.reg"));
        format!(
            "CachyOS-11.0-100\n{p}/files/share/fonts/\n{p}/files/lib/\n{steam}\n{client}\n{client}\n{client}\n{p}/files/share/default_pfx/\n{reg}\n{DEFAULTS}\n"
        )
    }

    #[test]
    fn prefix_set_up_for_its_proton() {
        let t = tempfile::tempdir().unwrap();
        let (proton, old, compat) = (t.path().join("steam/Wineland"), t.path().join("heroic/Wineland"), t.path().join("pfx"));
        for p in [&proton, &old] {
            fs::create_dir_all(p.join("files/share/default_pfx")).unwrap();
            fs::write(p.join("proton"), SCRIPT).unwrap();
            fs::write(p.join("files/share/default_pfx/system.reg"), "").unwrap();
        }
        fs::create_dir_all(&compat).unwrap();
        let set = |info: String| fs::write(compat.join("config_info"), info).unwrap();
        let ok = |defaults: bool| set_up_for(&proton, &compat, defaults);
        // nothing recorded yet: can't tell
        assert!(ok(true));
        fs::write(compat.join("version"), "CachyOS-11.0-100\n").unwrap();
        // umu with no Steam folder and Proton's default settings (as Proton Manager sets it up)
        set(config(&proton, "", "0"));
        assert!(ok(true) && ok(false));
        // set up by another copy of the build (Heroic's)
        set(config(&old, "", "0"));
        assert!(!ok(true) && !ok(false));
        // Steam's client files changed since
        let steam = t.path().join("Steam");
        fs::create_dir_all(steam.join("legacycompat")).unwrap();
        for f in ["steamclient.dll", "steamclient64.dll", "Steam.dll"] {
            // one time for all three, however busy the computer is
            let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_794_000_000);
            fs::File::create(steam.join("legacycompat").join(f)).unwrap().set_modified(time).unwrap();
        }
        let now = mtime_str(&steam.join("legacycompat/steamclient.dll"));
        set(config(&proton, &steam.to_string_lossy(), &now));
        assert!(ok(false));
        set(config(&proton, &steam.to_string_lossy(), "1794535548.0"));
        assert!(!ok(false));
        // another prefix version, in config_info or in version
        set(config(&proton, "", "0").replace("CachyOS-11.0-100", "CachyOS-10.0-1"));
        assert!(!ok(false));
        set(config(&proton, "", "0"));
        fs::write(compat.join("version"), "CachyOS-10.0-1\n").unwrap();
        assert!(!ok(false));
        fs::write(compat.join("version"), "CachyOS-11.0-100\n").unwrap();
        // a game's variable chose other settings: not what SCSKiller compiles with (only asked for defaults)
        set(config(&proton, "", "0").replacen("\nFalse\nTrue\n", "\nTrue\nFalse\n", 1));
        assert!(!ok(true) && ok(false));
        set(config(&proton, "", "0").replace("ir50_32.dll", "ir50_32.dll,d3d9.dll"));
        assert!(!ok(true));
        set(config(&proton, "", "0"));
        assert!(ok(true));
        // the build was updated and hasn't run since
        fs::create_dir_all(proton.join("dist")).unwrap();
        assert!(!ok(false));
        fs::remove_dir(proton.join("dist")).unwrap();
        fs::write(proton.join("proton"), SCRIPT.replace("def cleanup_legacy_dist", "def do_steampipe_fixups")).unwrap();
        fs::write(proton.join("steampipe_fixups.json"), "{}").unwrap();
        assert!(!ok(false));
        fs::write(proton.join("files/steampipe_fixups_mtime"), mtime_str(&proton.join("steampipe_fixups.json"))).unwrap();
        assert!(ok(true));
        // GE: DXVK's d3d8 on unless turned off
        let ge = SCRIPT.replace(
            "use_dxvk_d3d8 = \"dxvkd3d8\" in g_session.compat_config",
            "use_dxvk_d3d8 = not use_wined3d and \"nod8vk\" not in g_session.compat_config",
        );
        fs::write(proton.join("proton"), ge.replace("def cleanup_legacy_dist", "def do_steampipe_fixups")).unwrap();
        assert!(!ok(true));
        set(config(&proton, "", "0").replace("True\nFalse\n", "True\nTrue\n"));
        assert!(ok(true));
        // settings computed another way: only the rest is compared
        fs::write(proton.join("proton"), SCRIPT.replace("'disablenvapi' not in", "'nonvapi' not in")).unwrap();
        set(config(&proton, "", "0").replacen("\nFalse\nTrue\n", "\nTrue\nFalse\n", 1));
        assert!(ok(true));
        // a Proton that records other things: can't tell
        fs::write(proton.join("proton"), SCRIPT.replace("                steamdir,\n", "")).unwrap();
        set(config(&old, "", "0"));
        assert!(ok(true));
    }
}

#[cfg(test)]
mod fps_limit_tests {
    use super::{mangohud_fps_limit, set_mangohud_fps_limit};
    use crate::ctx::Ctx;
    use std::fs;

    #[test]
    fn frame_rate_limit_in_mangohud_conf() {
        let t = tempfile::tempdir().unwrap();
        let ctx = Ctx::for_home(t.path());
        let f = t.path().join(".config/MangoHud/MangoHud.conf");
        // no MangoHud.conf: none read, and none made
        assert_eq!(mangohud_fps_limit(&ctx), None);
        assert!(set_mangohud_fps_limit(&ctx, 60).is_err());
        assert!(!f.exists());
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, "fps\nfps_limit_method=late\n").unwrap();
        assert_eq!(mangohud_fps_limit(&ctx), Some(0));
        set_mangohud_fps_limit(&ctx, 144).unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "fps\nfps_limit_method=late\nfps_limit=144\n");
        assert_eq!(mangohud_fps_limit(&ctx), Some(144));
        // a list for the toggle key keeps its other values
        fs::write(&f, "fps_limit_method=late\nfps_limit = 160,120, 60\ngpu_stats\n").unwrap();
        assert_eq!(mangohud_fps_limit(&ctx), Some(160));
        set_mangohud_fps_limit(&ctx, 0).unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "fps_limit_method=late\nfps_limit=0,120,60\ngpu_stats\n");
        assert_eq!(mangohud_fps_limit(&ctx), Some(0));
    }
}
