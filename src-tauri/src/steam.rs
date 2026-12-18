//! Steam: libraries, installed games, compatibility tools, per-game Proton (config.vdf) and
//! launch options (userdata/<account>/config/localconfig.vdf).
//!
//! config.vdf also holds depot decryption keys: never log or return its text.

use crate::ctx::{Ctx, backup_once, processes, read_lossy, subdirs, write_atomic};
use crate::vdf;
use anyhow::{Result, anyhow, bail};
use regex::Regex;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const MAPPING: [&str; 5] = ["InstallConfigStore", "Software", "Valve", "Steam", "CompatToolMapping"];
const APPS: [&str; 5] = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"];

/// Steam apps that are tools, not games (runtimes, Proton builds, redistributables).
static NOT_GAMES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(Proton\b|Steam Linux Runtime|Steamworks Common|SteamVR\b)").unwrap());

#[derive(Debug, Clone)]
pub struct Tool {
    pub internal: String,
    pub display: String,
    pub dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct SteamGame {
    pub appid: String,
    pub name: String,
    pub library: PathBuf,
    /// The game's own folder (steamapps/common/<installdir>).
    pub install_dir: PathBuf,
    pub compat: PathBuf,
    /// Internal tool name Steam runs it with ("" when none is known).
    pub tool: String,
    /// The game has its own CompatToolMapping entry (else it follows Steam's default, entry "0").
    pub own_setting: bool,
}

pub fn config_path(ctx: &Ctx) -> PathBuf {
    ctx.steam.join("config/config.vdf")
}

pub fn libraries(ctx: &Ctx) -> Vec<PathBuf> {
    let Some(text) = read_lossy(&ctx.steam.join("steamapps/libraryfolders.vdf")) else { return vec![ctx.steam.clone()] };
    let libs: Vec<PathBuf> = vdf::parse(&text)
        .ok()
        .and_then(|top| top.first().map(|lf| lf.children().iter().filter_map(|e| e.get("path")?.str().map(PathBuf::from)).collect()))
        .unwrap_or_default();
    if libs.is_empty() { vec![ctx.steam.clone()] } else { libs }
}

/// Custom Proton builds Steam can use, by internal name.
pub fn tools(ctx: &Ctx) -> BTreeMap<String, Tool> {
    let mut out = BTreeMap::new();
    let bases = std::iter::once(ctx.steam.join("compatibilitytools.d")).chain(ctx.sys_tools.iter().cloned());
    for base in bases {
        for dir in subdirs(&base) {
            let Some(text) = read_lossy(&dir.join("compatibilitytool.vdf")) else { continue };
            let Ok(top) = vdf::parse(&text) else { continue };
            let Some(ct) = vdf::find(&top, &["compatibilitytools", "compat_tools"]) else { continue };
            for t in ct.children() {
                let display = t.get("display_name").and_then(|d| d.str()).unwrap_or(&t.key).to_string();
                out.entry(t.key.clone()).or_insert(Tool { internal: t.key.clone(), display, dir: dir.clone() });
            }
        }
    }
    out
}

/// CompatToolMapping: appid -> tool name; "0" is Steam's default for every other game.
pub fn mapping(ctx: &Ctx) -> HashMap<String, String> {
    let Some(text) = read_lossy(&config_path(ctx)) else { return HashMap::new() };
    let Ok(top) = vdf::parse(&text) else { return HashMap::new() };
    let Some(m) = vdf::find(&top, &MAPPING) else { return HashMap::new() };
    m.children().iter().filter_map(|e| Some((e.key.clone(), e.get("name")?.str()?.to_string()))).collect()
}

fn manifest_field<'a>(top: &'a [vdf::Entry], key: &str) -> Option<&'a str> {
    top.first()?.get(key)?.str()
}

pub fn games(ctx: &Ctx) -> Vec<SteamGame> {
    let map = mapping(ctx);
    let default = map.get("0").cloned().unwrap_or_default();
    let mut out = Vec::new();
    for lib in libraries(ctx) {
        let sa = lib.join("steamapps");
        let mut manifests: Vec<PathBuf> = fs::read_dir(&sa)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        n.starts_with("appmanifest_") && n.ends_with(".acf")
                    })
                    .collect()
            })
            .unwrap_or_default();
        manifests.sort();
        for m in manifests {
            let Some(text) = read_lossy(&m) else { continue };
            let Ok(top) = vdf::parse(&text) else { continue };
            let Some(appid) = manifest_field(&top, "appid") else { continue };
            let name = manifest_field(&top, "name").unwrap_or(appid).to_string();
            if NOT_GAMES.is_match(&name) {
                continue;
            }
            let own = map.get(appid);
            out.push(SteamGame {
                appid: appid.to_string(),
                compat: sa.join("compatdata").join(appid),
                library: lib.clone(),
                install_dir: manifest_field(&top, "installdir").map(|d| sa.join("common").join(d)).unwrap_or_default(),
                tool: own.cloned().unwrap_or_else(|| default.clone()),
                own_setting: own.is_some(),
                name,
            });
        }
    }
    out
}

/// The game's small icon (Steam's 32x32 one), or its library art when that's all there is.
pub fn icon(ctx: &Ctx, appid: &str) -> Option<PathBuf> {
    let cache = ctx.steam.join("appcache/librarycache");
    let dir = cache.join(appid);
    if let Ok(rd) = fs::read_dir(&dir) {
        let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        files.sort();
        // the icon is named by its hash: 40 hex digits
        if let Some(p) = files.iter().find(|p| {
            p.extension().map(|x| x == "jpg").unwrap_or(false)
                && p.file_stem().map(|s| s.len() == 40 && s.to_string_lossy().chars().all(|c| c.is_ascii_hexdigit())).unwrap_or(false)
        }) {
            return Some(p.clone());
        }
        for n in ["library_600x900.jpg", "header.jpg"] {
            if dir.join(n).is_file() {
                return Some(dir.join(n));
            }
        }
    }
    // the older flat layout
    [format!("{appid}_icon.jpg"), format!("{appid}_library_600x900.jpg")].into_iter().map(|n| cache.join(n)).find(|p| p.is_file())
}

/// A game's cover: the portrait box art, else the wide header. Newer Steam keeps each image in a
/// subfolder named by its hash.
pub fn cover(ctx: &Ctx, appid: &str) -> Option<PathBuf> {
    let cache = ctx.steam.join("appcache/librarycache");
    let dir = cache.join(appid);
    let mut places = vec![dir.clone()];
    if let Ok(rd) = fs::read_dir(&dir) {
        let mut subs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        subs.sort();
        places.extend(subs);
    }
    for name in ["library_600x900.jpg", "library_capsule.jpg", "library_header.jpg", "header.jpg"] {
        if let Some(p) = places.iter().map(|d| d.join(name)).find(|p| p.is_file()) {
            return Some(p);
        }
    }
    [cache.join(format!("{appid}_library_600x900.jpg")), cache.join(format!("{appid}_header.jpg"))].into_iter().find(|p| p.is_file())
}

pub fn running() -> bool {
    if let Ok(home) = std::env::var("HOME")
        && let Ok(pid) = fs::read_to_string(Path::new(&home).join(".steam/steam.pid"))
        && let Ok(comm) = fs::read_to_string(format!("/proc/{}/comm", pid.trim()))
        && matches!(comm.trim(), "steam" | "steamwebhelper")
    {
        return true;
    }
    processes().iter().any(|(_, comm, a0)| comm == "steam" || a0 == "steam")
}

fn refuse_if_running(ctx: &Ctx) -> Result<()> {
    if ctx.check_running && running() {
        bail!("Steam is running. Close it first: Steam writes its own copy of its settings back when it exits.");
    }
    Ok(())
}

/// Steam was running quietly in the tray (-silent) when it was last closed, so it starts that way again.
static WAS_SILENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ask Steam to quit and wait for it; true once it's gone.
pub fn close(timeout_secs: u64) -> bool {
    let silent = processes().iter().any(|(pid, comm, a0)| (comm == "steam" || a0 == "steam") && crate::ctx::cmdline(*pid).iter().any(|a| a == "-silent"));
    WAS_SILENT.store(silent, std::sync::atomic::Ordering::SeqCst);
    let _ = std::process::Command::new("steam").arg("-shutdown").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    while std::time::Instant::now() < end {
        if !running() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(700));
    }
    false
}

/// Run games on another Proton (None: Steam's default). Keeps one backup of config.vdf.
pub fn set_tool(ctx: &Ctx, appids: &[String], tool: Option<&str>) -> Result<()> {
    refuse_if_running(ctx)?;
    if let Some(t) = tool
        && !tools(ctx).contains_key(t)
    {
        bail!("Steam has no Proton build named {t}");
    }
    let path = config_path(ctx);
    // Read exactly (not lossily): the file is written back, and must come back byte for byte.
    let mut text = fs::read_to_string(&path).map_err(|e| anyhow!("cannot read Steam's config.vdf: {e}"))?;
    vdf::find(&vdf::parse(&text)?, &MAPPING).ok_or_else(|| anyhow!("Steam's config.vdf has no CompatToolMapping"))?;
    for aid in appids {
        let entry: Vec<&str> = MAPPING.iter().copied().chain([aid.as_str()]).collect();
        match tool {
            None => text = vdf::remove(&text, &entry)?,
            Some(t) => {
                let exists = vdf::find(&vdf::parse(&text)?, &entry).is_some();
                let mut p = entry.clone();
                p.push("name");
                text = vdf::set_str(&text, &p, t)?;
                if !exists {
                    *p.last_mut().unwrap() = "config";
                    text = vdf::set_str(&text, &p, "")?;
                    *p.last_mut().unwrap() = "priority";
                    text = vdf::set_str(&text, &p, "250")?;
                }
            }
        }
    }
    backup_once(&path)?;
    write_atomic(&path, text.as_bytes())
}

/// The account whose localconfig.vdf holds launch options: the most recent login, else the only one.
pub fn account_dir(ctx: &Ctx) -> Option<PathBuf> {
    let userdata = ctx.steam.join("userdata");
    if let Some(text) = read_lossy(&ctx.steam.join("config/loginusers.vdf"))
        && let Ok(top) = vdf::parse(&text)
        && let Some(users) = top.first()
    {
        for u in users.children() {
            if u.get("MostRecent").and_then(|m| m.str()) == Some("1")
                && let Ok(id64) = u.key.parse::<u64>()
            {
                let dir = userdata.join((id64.wrapping_sub(76561197960265728)).to_string());
                if dir.join("config/localconfig.vdf").exists() {
                    return Some(dir);
                }
            }
        }
    }
    let mut cands: Vec<PathBuf> =
        subdirs(&userdata).into_iter().filter(|d| d.file_name().map(|n| n != "0").unwrap_or(false) && d.join("config/localconfig.vdf").exists()).collect();
    cands.sort_by_key(|d| fs::metadata(d.join("config/localconfig.vdf")).and_then(|m| m.modified()).ok());
    cands.pop()
}

pub fn localconfig_path(ctx: &Ctx) -> Option<PathBuf> {
    account_dir(ctx).map(|d| d.join("config/localconfig.vdf"))
}

/// appid -> launch options string, for games that have one.
pub fn launch_options(ctx: &Ctx) -> HashMap<String, String> {
    let Some(text) = localconfig_path(ctx).and_then(|p| read_lossy(&p)) else { return HashMap::new() };
    let Ok(top) = vdf::parse(&text) else { return HashMap::new() };
    let Some(apps) = vdf::find(&top, &APPS) else { return HashMap::new() };
    apps.children().iter().filter_map(|a| Some((a.key.clone(), a.get("LaunchOptions")?.str()?.to_string()))).collect()
}

/// Write launch options for several games at once. Keeps one backup of localconfig.vdf.
pub fn set_launch_options(ctx: &Ctx, new: &BTreeMap<String, String>) -> Result<()> {
    if new.is_empty() {
        return Ok(());
    }
    refuse_if_running(ctx)?;
    let path = localconfig_path(ctx).ok_or_else(|| anyhow!("no Steam account with a localconfig.vdf found"))?;
    let mut text = fs::read_to_string(&path).map_err(|e| anyhow!("cannot read {}: {e}", path.display()))?;
    for (aid, opts) in new {
        let p: Vec<&str> = APPS.iter().copied().chain([aid.as_str(), "LaunchOptions"]).collect();
        let exists = vdf::find(&vdf::parse(&text)?, &p).is_some();
        if opts.is_empty() && !exists {
            continue;
        }
        text = vdf::set_str(&text, &p, opts)?;
    }
    backup_once(&path)?;
    write_atomic(&path, text.as_bytes())
}

/// Start Steam again after its settings were changed (in the tray if that's how it was running).
pub fn start() -> Result<()> {
    let steam = crate::ctx::which("steam").ok_or_else(|| anyhow::anyhow!("could not find the steam command"))?;
    let args: &[&str] = if WAS_SILENT.load(std::sync::atomic::Ordering::SeqCst) { &["-silent"] } else { &[] };
    crate::ctx::spawn_detached(&steam, args).map_err(|e| anyhow::anyhow!("starting Steam: {e}"))
}
