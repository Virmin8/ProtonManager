//! Heroic: installed games, their Wine/Proton, environment variables and wrapper switches,
//! all kept in GamesConfig/<app>.json (written by Heroic as JSON with 2-space indent).

use crate::ctx::{Ctx, backup_once, processes, read_lossy, subdirs, write_atomic};
use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Heroic's own spelling of the key.
pub const ENV_KEY: &str = "enviromentOptions";

#[derive(Debug, Clone)]
pub struct HeroicGame {
    pub app: String,
    pub name: String,
    pub config_file: PathBuf,
    /// The game's own folder ("" when unknown).
    pub install_dir: PathBuf,
    pub prefix: PathBuf,
    /// Folder of the Proton build (empty when it isn't a Proton).
    pub proton_dir: PathBuf,
    pub tool: String,
    pub tool_type: String,
    pub env: Vec<(String, String)>,
    pub mangohud: bool,
    pub gamemode: bool,
    pub gamescope: bool,
}

fn load(path: &Path) -> Option<Value> {
    serde_json::from_str(&read_lossy(path)?).ok()
}

pub fn installed(ctx: &Ctx) -> HashSet<String> {
    let h = &ctx.heroic;
    let mut ids = HashSet::new();
    if let Some(lib) = load(&h.join("sideload_apps/library.json")) {
        for g in lib["games"].as_array().into_iter().flatten() {
            if g["is_installed"].as_bool() == Some(true)
                && let Some(a) = g["app_name"].as_str()
            {
                ids.insert(a.to_string());
            }
        }
    }
    if let Some(Value::Object(m)) = load(&h.join("legendaryConfig/legendary/installed.json")) {
        ids.extend(m.keys().cloned());
    }
    if let Some(g) = load(&h.join("gog_store/installed.json")) {
        for x in g["installed"].as_array().into_iter().flatten() {
            if let Some(a) = x["appName"].as_str() {
                ids.insert(a.to_string());
            }
        }
    }
    if let Some(Value::Array(n)) = load(&h.join("nile_config/nile/installed.json")) {
        for x in n {
            if let Some(a) = x["id"].as_str() {
                ids.insert(a.to_string());
            }
        }
    }
    ids
}

/// Each installed game's folder. A sideloaded game is recorded by its executable's folder, which can
/// be a subfolder (bin/x64, platform/steam…): climb out of those to the game's own folder.
pub fn install_dirs(ctx: &Ctx) -> HashMap<String, PathBuf> {
    let h = &ctx.heroic;
    let mut out = HashMap::new();
    if let Some(lib) = load(&h.join("sideload_apps/library.json")) {
        for g in lib["games"].as_array().into_iter().flatten() {
            if let (Some(a), Some(f)) = (g["app_name"].as_str(), g["folder_name"].as_str()) {
                out.insert(a.to_string(), game_root(Path::new(f)));
            }
        }
    }
    if let Some(Value::Object(m)) = load(&h.join("legendaryConfig/legendary/installed.json")) {
        for (a, v) in m {
            if let Some(p) = v["install_path"].as_str() {
                out.insert(a, PathBuf::from(p));
            }
        }
    }
    if let Some(g) = load(&h.join("gog_store/installed.json")) {
        for x in g["installed"].as_array().into_iter().flatten() {
            if let (Some(a), Some(p)) = (x["appName"].as_str(), x["install_path"].as_str()) {
                out.insert(a.to_string(), PathBuf::from(p));
            }
        }
    }
    if let Some(Value::Array(n)) = load(&h.join("nile_config/nile/installed.json")) {
        for x in n {
            if let (Some(a), Some(p)) = (x["id"].as_str(), x["path"].as_str()) {
                out.insert(a.to_string(), PathBuf::from(p));
            }
        }
    }
    out
}

/// Each game's icon in Heroic's image cache (named by the SHA-256 of its address), by app name.
pub fn icons(ctx: &Ctx) -> HashMap<String, PathBuf> {
    art(ctx, &["art_icon", "art_square", "art_cover"])
}

/// Each game's cover (portrait box art where there is one), by app name.
pub fn covers(ctx: &Ctx) -> HashMap<String, PathBuf> {
    art(ctx, &["art_square", "art_cover"])
}

/// The first of these art fields found on disk, by app name.
pub(crate) fn art(ctx: &Ctx, keys: &[&str]) -> HashMap<String, PathBuf> {
    use sha2::{Digest, Sha256};
    let h = &ctx.heroic;
    let mut out = HashMap::new();
    let mut add = |v: &Value| {
        let Some(app) = v["app_name"].as_str() else { return };
        if out.contains_key(app) {
            return;
        }
        for k in keys {
            let Some(url) = v[k].as_str().filter(|u| !u.is_empty()) else { continue };
            let local = url.strip_prefix("file://").map(PathBuf::from).filter(|p| p.is_file());
            let cached = h.join("images-cache").join(format!("{:x}", Sha256::digest(url.as_bytes())));
            if let Some(p) = local.or_else(|| cached.is_file().then_some(cached)) {
                out.insert(app.to_string(), p);
                return;
            }
        }
    };
    for f in ["sideload_apps/library.json", "store_cache/legendary_library.json", "store_cache/gog_library.json", "store_cache/nile_library.json"] {
        if let Some(v) = load(&h.join(f)) {
            for list in [&v["games"], &v["library"], &v] {
                for g in list.as_array().into_iter().flatten() {
                    add(g);
                }
            }
        }
    }
    out
}

/// Climb out of the usual executable subfolders to the game's own folder.
pub fn game_root(dir: &Path) -> PathBuf {
    const SUB: &[&str] = &["bin", "x64", "x86_64", "win64", "win_x64", "binaries", "platform", "steam", "epic", "gog", "retail", "game"];
    let mut d = dir.to_path_buf();
    for _ in 0..4 {
        let name = d.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        match d.parent() {
            Some(p) if SUB.contains(&name.as_str()) && p.parent().is_some() => d = p.to_path_buf(),
            _ => break,
        }
    }
    d
}

pub fn titles(ctx: &Ctx) -> HashMap<String, String> {
    let h = &ctx.heroic;
    let mut t = HashMap::new();
    if let Some(lib) = load(&h.join("sideload_apps/library.json")) {
        for g in lib["games"].as_array().into_iter().flatten() {
            if let (Some(a), Some(n)) = (g["app_name"].as_str(), g["title"].as_str()) {
                t.insert(a.to_string(), n.to_string());
            }
        }
    }
    if let Some(Value::Object(m)) = load(&h.join("legendaryConfig/legendary/installed.json")) {
        for (a, d) in m {
            if let Some(n) = d["title"].as_str() {
                t.insert(a, n.to_string());
            }
        }
    }
    for store in ["gog_library.json", "nile_library.json"] {
        if let Some(d) = load(&h.join("store_cache").join(store)) {
            let games = d.get("games").cloned().unwrap_or(d);
            for g in games.as_array().into_iter().flatten() {
                if let (Some(a), Some(n)) = (g["app_name"].as_str(), g["title"].as_str()) {
                    t.entry(a.to_string()).or_insert_with(|| n.to_string());
                }
            }
        }
    }
    t
}

/// Proton builds Heroic can use: its own tools folder, then Steam's. name -> folder.
pub fn tools(ctx: &Ctx) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    for base in [ctx.heroic.join("tools/proton"), ctx.steam.join("compatibilitytools.d")] {
        for d in subdirs(&base) {
            if d.join("proton").is_file() {
                let name = d.file_name().unwrap().to_string_lossy().into_owned();
                out.entry(name).or_insert(d);
            }
        }
    }
    out
}

fn config_files(ctx: &Ctx) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(ctx.heroic.join("GamesConfig"))
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().map(|x| x == "json").unwrap_or(false)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn env_of(cfg: &Value) -> Vec<(String, String)> {
    cfg[ENV_KEY]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| Some((e["key"].as_str()?.to_string(), e["value"].as_str().unwrap_or("").to_string())))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

fn gamescope_on(cfg: &Value) -> bool {
    cfg["gamescope"].as_object().map(|g| g.iter().any(|(k, v)| k.starts_with("enable") && v.as_bool() == Some(true))).unwrap_or(false)
}

pub fn games(ctx: &Ctx) -> Vec<HeroicGame> {
    let inst = installed(ctx);
    let names = titles(ctx);
    let dirs = install_dirs(ctx);
    let mut out = Vec::new();
    for f in config_files(ctx) {
        let Some(Value::Object(d)) = load(&f) else { continue };
        for (app, cfg) in &d {
            if !inst.contains(app) || !cfg.is_object() {
                continue;
            }
            let wv = &cfg["wineVersion"];
            let tool_type = wv["type"].as_str().unwrap_or("").to_string();
            let bin = wv["bin"].as_str().unwrap_or("");
            let pref = PathBuf::from(cfg["winePrefix"].as_str().unwrap_or(""));
            out.push(HeroicGame {
                app: app.clone(),
                name: names.get(app).cloned().unwrap_or_else(|| app.clone()),
                config_file: f.clone(),
                install_dir: dirs.get(app).cloned().unwrap_or_default(),
                proton_dir: if tool_type == "proton" { Path::new(bin).parent().map(Path::to_path_buf).unwrap_or_default() } else { PathBuf::new() },
                tool: wv["name"].as_str().unwrap_or("").to_string(),
                tool_type,
                env: env_of(cfg),
                // A MANGOHUD=1 variable turns it on too; the switch and the variable are one setting here.
                mangohud: cfg["showMangohud"].as_bool().unwrap_or(false) || env_of(cfg).iter().any(|(k, v)| k == "MANGOHUD" && v != "0" && !v.is_empty()),
                gamemode: cfg["useGameMode"].as_bool().unwrap_or(false),
                gamescope: gamescope_on(cfg),
                prefix: pref,
            });
        }
    }
    out
}

/// Heroic's main process: a `heroic` binary, or (Arch package) `electron .../heroic-games-launcher/app.asar`.
/// Electron's helper processes carry `--type=` and aren't counted.
fn heroic_main_pids() -> Vec<i32> {
    processes()
        .iter()
        .filter_map(|(pid, comm, a0)| {
            let raw = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            let args: Vec<String> = raw.split(|b| *b == 0).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
            if args.iter().any(|a| a.starts_with("--type=")) {
                return None;
            }
            let named = comm == "heroic" || a0 == "heroic" || a0 == "heroic-games-launcher";
            let electron = a0.starts_with("electron")
                && args.iter().skip(1).any(|a| a.ends_with("heroic-games-launcher/app.asar") || a.ends_with("heroic-games-launcher/resources/app.asar"));
            (named || electron).then_some(*pid as i32)
        })
        .collect()
}

pub fn running() -> bool {
    !heroic_main_pids().is_empty()
}

/// Quit Heroic for real (closing its window only sends it to the tray), waiting up to `timeout_secs`.
/// Asks its main process to exit (SIGTERM), so Heroic shuts down normally and saves its settings first.
pub fn close(timeout_secs: u64) -> bool {
    for pid in heroic_main_pids() {
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    let end = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    while std::time::Instant::now() < end {
        if !running() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    false
}

/// One change to apply to every selected Heroic game.
#[derive(Debug, Clone, Default)]
pub struct HeroicChange {
    pub tool: Option<(String, PathBuf)>,
    pub set_env: Vec<(String, String)>,
    pub remove_env: Vec<String>,
    pub mangohud: Option<bool>,
    pub gamemode: Option<bool>,
}

fn apply_one(cfg: &mut Map<String, Value>, ch: &HeroicChange) {
    if let Some((name, dir)) = &ch.tool {
        cfg.insert("wineVersion".into(), json!({"bin": dir.join("proton").to_string_lossy(), "name": name, "type": "proton"}));
    }
    if !ch.set_env.is_empty() || !ch.remove_env.is_empty() {
        let mut env = cfg.get(ENV_KEY).and_then(|v| v.as_array().cloned()).unwrap_or_default();
        env.retain(|e| !ch.remove_env.iter().any(|k| Some(k.as_str()) == e["key"].as_str()));
        for (k, v) in &ch.set_env {
            match env.iter_mut().find(|e| e["key"].as_str() == Some(k)) {
                Some(e) => e["value"] = json!(v),
                None => env.push(json!({"key": k, "value": v})),
            }
        }
        cfg.insert(ENV_KEY.into(), Value::Array(env));
    }
    if let Some(on) = ch.mangohud {
        cfg.insert("showMangohud".into(), json!(on));
        // Drop any MANGOHUD variable so the switch alone decides.
        if let Some(Value::Array(env)) = cfg.get_mut(ENV_KEY) {
            env.retain(|e| e["key"].as_str() != Some("MANGOHUD"));
        }
    }
    if let Some(on) = ch.gamemode {
        cfg.insert("useGameMode".into(), json!(on));
    }
}

/// Apply a change to the given games; returns the ones changed. Keeps one backup of each file.
pub fn apply(ctx: &Ctx, apps: &[String], ch: &HeroicChange) -> Result<Vec<String>> {
    if ctx.check_running && running() {
        bail!("Heroic is running. Close it first so that it does not overwrite the change.");
    }
    let wanted: HashSet<&str> = apps.iter().map(String::as_str).collect();
    let mut changed = Vec::new();
    for f in config_files(ctx) {
        let Some(Value::Object(mut d)) = load(&f) else { continue };
        let mut hit = false;
        for (app, cfg) in d.iter_mut() {
            if let (true, Value::Object(c)) = (wanted.contains(app.as_str()), cfg) {
                apply_one(c, ch);
                hit = true;
                changed.push(app.clone());
            }
        }
        if hit {
            backup_once(&f)?;
            let text = serde_json::to_string_pretty(&Value::Object(d))?;
            write_atomic(&f, text.as_bytes())?;
        }
    }
    Ok(changed)
}

/// Point games at a Proton build by folder.
pub fn tool_for_dir(ctx: &Ctx, dir: &Path) -> Result<(String, PathBuf)> {
    tools(ctx).into_iter().find(|(_, d)| d == dir).ok_or_else(|| anyhow!("Heroic cannot use {}", dir.display()))
}

/// Start Heroic again after its game settings were changed.
pub fn start() -> Result<()> {
    if let Some(bin) = ["heroic", "heroic-games-launcher"].iter().find_map(|c| crate::ctx::which(c)) {
        return crate::ctx::spawn_detached(&bin, &[]).map_err(|e| anyhow::anyhow!("starting Heroic: {e}"));
    }
    // the Flatpak
    let flatpak = crate::ctx::which("flatpak").ok_or_else(|| anyhow::anyhow!("could not find Heroic to start it"))?;
    crate::ctx::spawn_detached(&flatpak, &["run", "com.heroicgameslauncher.hgl"]).map_err(|e| anyhow::anyhow!("starting Heroic: {e}"))
}

fn global_config(ctx: &Ctx) -> PathBuf {
    ctx.heroic.join("config.json")
}

/// The Proton folder Heroic gives games it hasn't set up yet (None when it uses Wine, or has none).
pub fn default_tool(ctx: &Ctx) -> Option<PathBuf> {
    let cfg = load(&global_config(ctx))?;
    let wv = &cfg["defaultSettings"]["wineVersion"];
    if wv["type"].as_str() != Some("proton") {
        return None;
    }
    Path::new(wv["bin"].as_str()?).parent().map(Path::to_path_buf)
}

/// Make a Proton build Heroic's default for games it hasn't set up yet. Keeps one backup.
pub fn set_default_tool(ctx: &Ctx, (name, dir): &(String, PathBuf)) -> Result<()> {
    if ctx.check_running && running() {
        bail!("Heroic is running. Close it first so that it does not overwrite the change.");
    }
    let f = global_config(ctx);
    let Some(Value::Object(mut d)) = load(&f) else { bail!("could not read {}", f.display()) };
    let defaults = d.entry("defaultSettings").or_insert_with(|| json!({}));
    let Value::Object(defaults) = defaults else { bail!("{} has no defaultSettings", f.display()) };
    defaults.insert("wineVersion".into(), json!({"bin": dir.join("proton").to_string_lossy(), "name": name, "type": "proton"}));
    backup_once(&f)?;
    write_atomic(&f, serde_json::to_string_pretty(&Value::Object(d))?.as_bytes())
}
