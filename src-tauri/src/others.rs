//! Games in Lutris and Faugus Launcher that Proton Manager can take over: their Wine games, each
//! with its program, prefix and settings. Both are only read here, except when a prefix is moved
//! (then the launcher is pointed at the new place, as with Heroic).

use crate::ctx::{Ctx, read_lossy, write_atomic};
use crate::library::Candidate;
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use yaml_rust2::{Yaml, YamlLoader};

fn canon(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn has_prefix(p: &Path) -> bool {
    p.join("drive_c").is_dir() || p.join("pfx/drive_c").is_dir()
}

fn existing(paths: &[PathBuf]) -> String {
    paths.iter().find(|p| p.is_file()).map(|p| canon(p).to_string_lossy().into_owned()).unwrap_or_default()
}

/// A Proton build of Steam's by the name a launcher saved: that folder, else the newest whose name
/// starts with it, case aside ("GE-Proton" means the latest GE build, which Proton Manager names
/// "Proton-GE Latest"), else none.
pub fn proton_named(ctx: &Ctx, name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        return String::new();
    }
    let tools = ctx.steam.join("compatibilitytools.d");
    let exact = tools.join(name);
    if exact.join("proton").is_file() {
        return exact.to_string_lossy().into_owned();
    }
    let want = name.to_lowercase();
    // Just the family's name ("GE-Proton", not "GE-Proton10-3"): either spelling of GE will do.
    let alias = match want.trim_end_matches(" latest").trim_end_matches(" (latest)") {
        "ge-proton" => Some("proton-ge"),
        "proton-ge" => Some("ge-proton"),
        _ => None,
    };
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(&tools)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            p.join("proton").is_file() && (n.starts_with(&want) || alias.is_some_and(|a| n.starts_with(a)))
        })
        .map(|p| (fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p))
        .collect();
    found.sort();
    found.pop().map(|(_, p)| p.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Fill in which other games of the same launcher share each one's prefix.
fn mark_shared(list: &mut [Candidate]) {
    let pre: Vec<PathBuf> = list.iter().map(|c| canon(Path::new(&c.prefix))).collect();
    for i in 0..list.len() {
        if list[i].prefix.is_empty() {
            continue;
        }
        list[i].shared_with = (0..list.len()).filter(|&j| j != i && !list[j].prefix.is_empty() && pre[j] == pre[i]).map(|j| list[j].name.clone()).collect();
    }
}

/// Is a program running whose command (or the script Python runs) is one of these names?
fn process_running(names: &[&str]) -> bool {
    let Ok(rd) = fs::read_dir("/proc") else { return false };
    rd.filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().chars().all(|c| c.is_ascii_digit())).any(|e| {
        let Ok(raw) = fs::read(e.path().join("cmdline")) else { return false };
        raw.split(|b| *b == 0).take(3).any(|a| {
            let a = String::from_utf8_lossy(a);
            let base = a.rsplit('/').next().unwrap_or("");
            names.contains(&base)
        })
    })
}

// --- Lutris -------------------------------------------------------------------------------------

fn lutris_dir(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".local/share/lutris")
}

fn lutris_config(ctx: &Ctx, configpath: &str) -> Option<PathBuf> {
    [lutris_dir(ctx).join("games"), ctx.home.join(".config/lutris/games")].into_iter().map(|d| d.join(format!("{configpath}.yml"))).find(|p| p.is_file())
}

fn scalar(y: &Yaml) -> Option<String> {
    match y {
        Yaml::String(s) | Yaml::Real(s) => Some(s.clone()),
        Yaml::Integer(i) => Some(i.to_string()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

pub fn lutris_running() -> bool {
    process_running(&["lutris"])
}

/// Lutris's installed Wine games (its database lists them; each has a YAML file of settings).
pub fn lutris(ctx: &Ctx, imported: &std::collections::HashSet<String>) -> Vec<Candidate> {
    if !ctx.installed("lutris") {
        return vec![];
    }
    let db = lutris_dir(ctx).join("pga.db");
    // Lutris counts play time in hours, and when last played in Unix seconds (columns an old
    // database may not have: then 0).
    type Row = (String, String, String, String, f64, i64);
    let rows: Vec<Row> = (|| -> rusqlite::Result<Vec<_>> {
        let c = rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        let cols: std::collections::HashSet<String> = c.prepare("PRAGMA table_info(games)")?.query_map([], |r| r.get(1))?.collect::<rusqlite::Result<_>>()?;
        let col = |name: &str| if cols.contains(name) { format!("COALESCE({name}, 0)") } else { "0".to_string() };
        let mut st = c.prepare(&format!(
            "SELECT name, slug, COALESCE(directory, ''), configpath, CAST({} AS REAL), CAST({} AS INTEGER) \
             FROM games WHERE runner = 'wine' AND installed = 1 AND configpath IS NOT NULL AND configpath != ''",
            col("playtime"),
            col("lastplayed")
        ))?;
        let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?;
        r.collect()
    })()
    .unwrap_or_default();
    let mut out = Vec::new();
    for (name, slug, directory, configpath, hours, lastplayed) in rows {
        let Some(cfg) = lutris_config(ctx, &configpath) else { continue };
        let Some(doc) = read_lossy(&cfg).and_then(|t| YamlLoader::load_from_str(&t).ok()).and_then(|mut d| (!d.is_empty()).then(|| d.remove(0))) else {
            continue;
        };
        let game = &doc["game"];
        let Some(exe) = game["exe"].as_str().filter(|e| !e.is_empty()) else { continue };
        let prefix = game["prefix"].as_str().unwrap_or("").to_string();
        // A relative program is relative to the game's folder (or, failing that, its prefix).
        let exe = if Path::new(exe).is_absolute() {
            PathBuf::from(exe)
        } else {
            [&directory, &prefix]
                .iter()
                .filter(|d| !d.is_empty())
                .map(|d| Path::new(d).join(exe))
                .find(|p| p.is_file())
                .unwrap_or_else(|| Path::new(&directory).join(exe))
        };
        let dir = if !directory.is_empty() { directory.clone() } else { exe.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() };
        let sys = &doc["system"];
        let env: Vec<(String, String)> = sys["env"]
            .as_hash()
            .map(|h| h.iter().filter_map(|(k, v)| Some((scalar(k)?, scalar(v)?))).filter(|(k, _)| k != "MANGOHUD").collect())
            .unwrap_or_default();
        let wine = doc["wine"]["version"].as_str().unwrap_or("").to_string();
        let lp = lutris_dir(ctx);
        let p = Path::new(&prefix);
        out.push(Candidate {
            launcher: "lutris".into(),
            id: configpath.clone(),
            name,
            exe: exe.to_string_lossy().into_owned(),
            args: game["args"].as_str().unwrap_or("").to_string(),
            dir,
            prefix_exists: !prefix.is_empty() && has_prefix(p),
            prefix,
            shared_with: vec![],
            proton_dir: proton_named(ctx, &wine),
            tool: wine,
            env,
            mangohud: sys["mangohud"].as_bool().unwrap_or(false),
            gamemode: sys["gamemode"].as_bool().unwrap_or(false),
            icon: existing(&[ctx.home.join(format!(".local/share/icons/hicolor/128x128/apps/lutris_{slug}.png"))]),
            cover: existing(&[lp.join(format!("coverart/{slug}.jpg")), lp.join(format!("coverart/{slug}.png")), lp.join(format!("banners/{slug}.jpg"))]),
            imported: imported.contains(&configpath),
            playtime: if hours.is_finite() && hours > 0.0 { (hours * 3600.0).round() as u64 } else { 0 },
            last_played: lastplayed.max(0) as u64,
        });
    }
    mark_shared(&mut out);
    out
}

/// A YAML string Lutris reads back as the same text.
fn yaml_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Point a Lutris game at its new prefix: the `prefix:` line in its `game:` section (Lutris must be closed).
pub fn lutris_set_prefix(ctx: &Ctx, configpath: &str, prefix: &Path) -> Result<()> {
    let f = lutris_config(ctx, configpath).ok_or_else(|| anyhow!("Lutris has no settings file for {configpath}"))?;
    let text = read_lossy(&f).ok_or_else(|| anyhow!("cannot read {}", f.display()))?;
    let mut in_game = false;
    let mut done = false;
    let lines: Vec<String> = text
        .lines()
        .map(|l| {
            if !l.starts_with(' ') && !l.is_empty() {
                in_game = l.trim_end() == "game:";
            } else if in_game && !done && l.trim_start().starts_with("prefix:") {
                let indent = &l[..l.len() - l.trim_start().len()];
                done = true;
                return format!("{indent}prefix: {}", yaml_quote(&prefix.to_string_lossy()));
            }
            l.to_string()
        })
        .collect();
    if !done {
        bail!("{} has no prefix line to change", f.display());
    }
    crate::ctx::backup_once(&f)?;
    write_atomic(&f, (lines.join("\n") + "\n").as_bytes())
}

// --- Faugus Launcher ----------------------------------------------------------------------------

/// Faugus's data folder: games.json, icons and banners. Faugus 1.x kept them in its config folder,
/// which newer ones move here.
fn faugus_dir(ctx: &Ctx) -> PathBuf {
    let (data, old) = (ctx.home.join(".local/share/faugus-launcher"), ctx.home.join(".config/faugus-launcher"));
    if !data.join("games.json").is_file() && old.join("games.json").is_file() { old } else { data }
}

/// Proton Manager's games in Faugus's list have ids that start with this, and run with
/// FAUGUSID=<that id>.
pub const FAUGUS_ID: &str = "proton-manager.";

pub fn faugus_id(id: &str) -> String {
    format!("{FAUGUS_ID}{id}")
}

fn ours(g: &Value) -> bool {
    g["gameid"].as_str().is_some_and(|i| i.starts_with(FAUGUS_ID))
}

/// SCSKiller (a shader-cache tool) finds games through the launchers they're in, Faugus's among
/// them: each game's program, prefix, Proton and variables from Faugus's games.json, and the game
/// running by the FAUGUSID it's started with. So while SCSKiller is installed, Proton Manager's
/// games are listed there too, hidden from Faugus itself, and started with their FAUGUSID. Faugus's
/// own games in the list are left as they are; ours go when SCSKiller does.
///
/// Amethyst Mod Manager finds installed games the same way, by matching the exe its game handler
/// names against the end of each entry's path, so the list is also kept while Amethyst is
/// installed. Its handlers for Unreal Engine games name the real game in <Project>/Binaries/Win64,
/// not the small launcher stub in the game folder, so such a game is listed by that exe
/// (`real_exe`). SCSKiller already knows these games by the same exe.
pub fn list_for_scskiller(ctx: &Ctx, lib: &crate::library::Library) -> Result<()> {
    let file = ctx.home.join(".local/share/faugus-launcher/games.json");
    let before: Vec<Value> = match read_lossy(&file) {
        None if file.exists() => return Ok(()),
        None => Vec::new(),
        Some(t) => match serde_json::from_str(&t) {
            Ok(Value::Array(a)) => a,
            // not a list Faugus wrote: left alone
            _ => return Ok(()),
        },
    };
    let wanted = ctx.home.join(".local/share/SCSKiller").is_dir() || ctx.home.join(".config/AmethystModManager").is_dir();
    let settings = crate::ctx::Settings::load(ctx);
    let mine = lib.games.iter().filter(|g| wanted && !g.exe.is_empty() && !g.prefix.is_empty() && !g.proton.is_empty()).map(|g| {
        serde_json::json!({
            "gameid": faugus_id(&g.id),
            "title": g.name,
            "path": real_exe(Path::new(&g.exe)).map_or_else(|| g.exe.clone(), |p| p.to_string_lossy().into_owned()),
            "prefix": g.prefix,
            "runner": g.proton,
            // the game's own shader cache first, as the launch sets it: SCSKiller compiles into it
            "launch_arguments": env_words(&[crate::library::own_cache_env(ctx, &settings, &g.id, &g.env), g.env.clone()].concat()),
            "game_arguments": g.args,
            "hidden": true,
        })
    });
    let after: Vec<Value> = before.iter().filter(|g| !ours(g)).cloned().chain(mine).collect();
    if after == before {
        return Ok(());
    }
    if after.is_empty() && before.iter().all(ours) {
        // only ours were there: the list goes with them
        return fs::remove_file(&file).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e.into()) });
    }
    fs::create_dir_all(file.parent().unwrap())?;
    write_atomic(&file, serde_json::to_string_pretty(&Value::Array(after))?.as_bytes())
}

/// The real game behind an Unreal Engine launcher stub: for `<game>/Stub.exe`, the exe in
/// `<game>/<Project>/Binaries/Win64` named `Stub_.exe`, `Stub-Win64-Shipping.exe` or
/// `Stub<anything>-Shipping.exe` (case ignored). None when the exe is not such a stub.
fn real_exe(exe: &Path) -> Option<PathBuf> {
    let stem = exe.file_stem()?.to_str()?.to_lowercase();
    let root = exe.parent()?;
    let matches = |name: &str| {
        let n = name.to_lowercase();
        n.strip_suffix(".exe").is_some_and(|b| b == format!("{stem}_") || (b.starts_with(&stem) && b.ends_with("-shipping")))
    };
    let mut found: Vec<PathBuf> = fs::read_dir(root)
        .ok()?
        .flatten()
        .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()) && !d.file_name().eq_ignore_ascii_case("Engine"))
        .filter_map(|d| fs::read_dir(d.path().join("Binaries/Win64")).ok())
        .flat_map(|r| r.flatten())
        .filter(|f| f.file_name().to_str().is_some_and(matches) && f.path().is_file())
        .map(|f| f.path())
        .collect();
    found.sort();
    // only when it is unambiguous
    (found.len() == 1).then(|| found.remove(0))
}

/// Variables as the KEY=VALUE words of Faugus's launch arguments, quoted for the shell where needed.
fn env_words(env: &[(String, String)]) -> String {
    env.iter()
        .filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .filter_map(|(k, v)| {
            if !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || "_-./:,+=@%".contains(c)) {
                Some(format!("{k}={v}"))
            } else if !v.contains('\'') {
                Some(format!("{k}='{v}'"))
            } else if !v.contains('"') && !v.contains('\\') && !v.contains('$') && !v.contains('`') {
                Some(format!("{k}=\"{v}\""))
            } else {
                None
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty() && s != "false" && s != "0",
        Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    }
}

pub fn faugus_running() -> bool {
    process_running(&["faugus-launcher", "faugus_launcher.py", "faugus-run", "faugus_run.py"])
}

/// Faugus's Windows games (games.json). Native Linux games and ones it hands to Steam stay Faugus's.
pub fn faugus(ctx: &Ctx, imported: &std::collections::HashSet<String>) -> Vec<Candidate> {
    if !ctx.installed("faugus") {
        return vec![];
    }
    let fd = faugus_dir(ctx);
    let Some(Value::Array(games)) = read_lossy(&fd.join("games.json")).and_then(|t| serde_json::from_str(&t).ok()) else { return vec![] };
    let mut out = Vec::new();
    for g in &games {
        let s = |k: &str| g[k].as_str().unwrap_or("").trim().to_string();
        let (id, exe, runner) = (s("gameid"), s("path"), s("runner"));
        if id.is_empty() || exe.is_empty() || runner == "Linux-Native" || runner == "Steam" || g["hidden"].as_bool() == Some(true) || ours(g) {
            continue;
        }
        let prefix = s("prefix");
        // Its "launch arguments" are variables (KEY=value) and maybe commands; keep the variables.
        let env: Vec<(String, String)> = crate::library::split_args(&s("launch_arguments"))
            .into_iter()
            .filter_map(|a| a.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
            .filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && k != "MANGOHUD")
            .collect();
        let banner = s("banner");
        out.push(Candidate {
            launcher: "faugus".into(),
            name: {
                let t = s("title");
                if t.is_empty() { id.clone() } else { t }
            },
            dir: Path::new(&exe).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            exe,
            args: s("game_arguments"),
            prefix_exists: !prefix.is_empty() && has_prefix(Path::new(&prefix)),
            prefix,
            shared_with: vec![],
            proton_dir: proton_named(ctx, if runner.is_empty() { "GE-Proton" } else { &runner }),
            tool: runner,
            env,
            mangohud: truthy(&g["mangohud"]),
            gamemode: truthy(&g["gamemode"]),
            icon: existing(&[fd.join(format!("icons/{id}.png")), fd.join(format!("icons/{id}.ico"))]),
            cover: existing(&[PathBuf::from(&banner), fd.join(format!("banners/{id}.png")), fd.join(format!("banners/{id}.jpg"))]),
            imported: imported.contains(&id),
            playtime: g["playtime"]
                .as_f64()
                .or_else(|| g["playtime"].as_str().and_then(|p| p.trim().parse().ok()))
                .filter(|p| p.is_finite() && *p > 0.0)
                .map_or(0, |p| p.round() as u64),
            last_played: g["last_played"].as_str().and_then(crate::ctx::iso_time).unwrap_or(0),
            id,
        });
    }
    mark_shared(&mut out);
    out
}

/// Point a Faugus game at its new prefix (Faugus must be closed).
pub fn faugus_set_prefix(ctx: &Ctx, id: &str, prefix: &Path) -> Result<()> {
    let f = faugus_dir(ctx).join("games.json");
    let mut v: Value = serde_json::from_str(&read_lossy(&f).ok_or_else(|| anyhow!("cannot read {}", f.display()))?).context("reading Faugus's games.json")?;
    let g = v.as_array_mut().and_then(|a| a.iter_mut().find(|g| g["gameid"].as_str() == Some(id))).ok_or_else(|| anyhow!("Faugus has no game {id}"))?;
    g["prefix"] = Value::String(prefix.to_string_lossy().into_owned());
    crate::ctx::backup_once(&f)?;
    write_atomic(&f, serde_json::to_string_pretty(&v)?.as_bytes())
}

/// SCSKiller's verdict on a game: "compiled", "ready" (to compile), "compiling" (now), "recording"
/// (needs a recording first) or "unsupported", with its reason.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ScsStatus {
    pub state: String,
    pub reason: String,
    /// When its shaders were last compiled (as SCSKiller wrote it).
    pub compiled_at: String,
    /// SCSKiller's id for the game (steam:1234, faugus:proton-manager.<id>, …).
    pub key: String,
}

/// SCSKiller's verdicts, by our "src:id" key; empty when SCSKiller isn't installed. Its files are
/// only read. Its own verdict (games.json: Warmed, Stale after a driver or game update, …) comes
/// first; a game it doesn't list there yet falls back to its last check (scan.json) and the game's
/// state, compared with the current driver.
pub fn scskiller_status(ctx: &Ctx, games: &[crate::games::Game]) -> std::collections::HashMap<String, ScsStatus> {
    let mut out = std::collections::HashMap::new();
    let data = ctx.home.join(".local/share/SCSKiller");
    let json = |p: PathBuf| read_lossy(&p).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let scan = json(data.join("scan.json")).unwrap_or(Value::Null);
    let list = json(data.join("games.json")).unwrap_or(Value::Null);
    let driver = list.get("Driver").and_then(Value::as_str).unwrap_or("");
    let verdicts: std::collections::HashMap<&str, &Value> =
        list.get("Games").and_then(Value::as_array).into_iter().flatten().filter_map(|e| Some((e.get("Game")?.get("Id")?.as_str()?, e))).collect();
    let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_string();
    let busy = if ctx.check_running { scskiller_compiling() } else { Default::default() };
    let mesa = if ctx.check_installed { crate::shadercache::mesa_versions() } else { Vec::new() };
    for g in games {
        let keys: Vec<String> = match g.src.as_str() {
            "pm" => vec![format!("faugus:{}", faugus_id(&g.id))],
            "steam" => vec![format!("steam:{}", g.id)],
            "heroic" => ["heroic", "epic", "gog", "amazon"].iter().map(|p| format!("{p}:{}", g.id)).collect(),
            _ => vec![],
        };
        let check = |k: &str| scan.get(k).and_then(|e| e.get("Check"));
        let status = if let Some((key, v)) = keys.iter().find_map(|k| verdicts.get(k.as_str()).map(|v| (k, *v))) {
            let s = match v.get("Status").and_then(Value::as_str).unwrap_or("") {
                "" => continue,
                "Warmed" => "compiled",
                "NeedsRecording" => "recording",
                "Unsupported" => "unsupported",
                // Stale (driver or game changed) and anything else still to do
                _ => "ready",
            };
            // "warmed for driver …" says nothing new: keep the check's reason for a compiled game
            let reason = if s == "compiled" { text(check(key).and_then(|c| c.get("Reason"))) } else { text(v.get("StatusReason")) };
            ScsStatus { state: s.into(), reason, compiled_at: text(v.get("WarmedAt")), key: key.clone() }
        } else {
            let Some((key, check)) = keys.iter().find_map(|k| check(k).map(|c| (k, c))) else { continue };
            let state = json(data.join("games").join(key.replace(':', "_")).join("state.json"));
            let field = |k: &str| state.as_ref().and_then(|s| s.get(k)).cloned().unwrap_or(Value::Null);
            let compiled_at = text(Some(&field("WarmedAt")));
            let plan = field("PlanVersion").as_i64().unwrap_or(0);
            let warmed_on = text(Some(&field("WarmedDriverId")));
            let same_driver = driver.is_empty() || warmed_on.is_empty() || warmed_on == driver;
            let current = !compiled_at.is_empty()
                && plan > 0
                && field("WarmedPlanVersion").as_i64() == Some(plan)
                && field("WarmedIndexHash") == field("IndexContentHash")
                && same_driver;
            let mut reason = text(check.get("Reason"));
            let s = match check.get("Readiness").and_then(Value::as_str).unwrap_or("") {
                "Ready" if current => "compiled",
                "Ready" => {
                    if !same_driver {
                        reason = "the graphics driver changed since the last compile".into();
                    }
                    "ready"
                }
                "NeedsRecording" => "recording",
                "Unsupported" => "unsupported",
                _ => continue,
            };
            ScsStatus { state: s.into(), reason, compiled_at, key: key.clone() }
        };
        let mut status = status;
        // SCSKiller only reads its own records: shaders removed since (by hand, or after a driver
        // update) still count as compiled there
        if status.state == "compiled" && crate::shadercache::has_current_set(ctx, g, &mesa) == Some(false) {
            status.state = "ready".into();
            status.reason = "the compiled shaders were removed. SCSKiller doesn't notice: compile the game again there".into();
        }
        if keys.iter().any(|k| busy.contains(&k.replace(':', "_"))) {
            status.state = "compiling".into();
            status.reason = String::new();
        }
        out.insert(format!("{}:{}", g.src, g.id), status);
    }
    out
}

/// The games SCSKiller is compiling now, by its folder name (games/<name>): each compile runs
/// scskiller_warm.exe with the game's work folder, X:\.local\share\SCSKiller\games\<name>\work.
pub fn scskiller_compiling() -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    for e in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Ok(cmd) = fs::read(e.path().join("cmdline")) else { continue };
        let args: Vec<String> = cmd.split(|b| *b == 0).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
        if let Some(name) = warm_target(&args) {
            out.insert(name);
        }
    }
    out
}

/// The game folder a scskiller_warm.exe command line works on.
fn warm_target(args: &[String]) -> Option<String> {
    let at = args.iter().position(|a| a.to_ascii_lowercase().ends_with("scskiller_warm.exe"))?;
    let work = args.get(at + 1)?.replace('\\', "/");
    let (_, rest) = work.split_once("/SCSKiller/games/")?;
    rest.split('/').next().filter(|n| !n.is_empty()).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn home() -> (tempfile::TempDir, Ctx) {
        let t = tempfile::tempdir().unwrap();
        let mut ctx = Ctx::for_home(t.path());
        ctx.check_running = false;
        ctx.check_installed = false;
        for b in ["GE-Proton10-3", "GE-Proton10-9", "Proton-CachyOS Latest", "Proton-GE Latest"] {
            let d = ctx.steam.join("compatibilitytools.d").join(b);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("proton"), "").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        (t, ctx)
    }

    #[test]
    fn lutris_wine_games() {
        let (t, ctx) = home();
        let lp = t.path().join(".local/share/lutris");
        fs::create_dir_all(lp.join("games")).unwrap();
        fs::create_dir_all(lp.join("coverart")).unwrap();
        fs::write(lp.join("coverart/witcher.jpg"), "x").unwrap();
        let pfx = t.path().join("Games/witcher");
        fs::create_dir_all(pfx.join("drive_c/GOG/Witcher")).unwrap();
        fs::write(pfx.join("drive_c/GOG/Witcher/witcher.exe"), "").unwrap();
        let c = rusqlite::Connection::open(lp.join("pga.db")).unwrap();
        c.execute_batch(
            "CREATE TABLE games (id INTEGER PRIMARY KEY, name TEXT, slug TEXT, runner TEXT, directory TEXT, installed INTEGER, configpath TEXT);
             INSERT INTO games VALUES (1, 'The Witcher', 'witcher', 'wine', '', 1, 'witcher-1700000000');
             INSERT INTO games VALUES (2, 'Native', 'native', 'linux', '/x', 1, 'native-1');
             INSERT INTO games VALUES (3, 'Gone', 'gone', 'wine', '', 0, 'gone-1');",
        )
        .unwrap();
        drop(c);
        let yml = format!(
            "game:\n  exe: drive_c/GOG/Witcher/witcher.exe\n  prefix: {}\n  args: -skipintro\nsystem:\n  env:\n    DXVK_ASYNC: 1\n    MANGOHUD: 1\n  gamemode: true\nwine:\n  version: Proton-CachyOS Latest\n",
            pfx.display()
        );
        fs::write(lp.join("games/witcher-1700000000.yml"), &yml).unwrap();
        let found = lutris(&ctx, &HashSet::new());
        assert_eq!(found.len(), 1, "{found:?}");
        let w = &found[0];
        assert_eq!(w.name, "The Witcher");
        assert!(w.exe.ends_with("Games/witcher/drive_c/GOG/Witcher/witcher.exe"));
        assert_eq!(w.args, "-skipintro");
        assert!(w.prefix_exists && w.gamemode && !w.mangohud);
        assert_eq!(w.env, vec![("DXVK_ASYNC".to_string(), "1".to_string())]);
        assert!(w.proton_dir.ends_with("Proton-CachyOS Latest"));
        assert!(w.cover.ends_with("witcher.jpg"));
        assert_eq!((w.playtime, w.last_played), (0, 0), "a database without play time columns still lists its games");
        let c = rusqlite::Connection::open(lp.join("pga.db")).unwrap();
        c.execute_batch("ALTER TABLE games ADD COLUMN playtime REAL; ALTER TABLE games ADD COLUMN lastplayed INTEGER; UPDATE games SET playtime = 2.5, lastplayed = 1765000000 WHERE id = 1;").unwrap();
        drop(c);
        let w = &lutris(&ctx, &HashSet::new())[0];
        assert_eq!((w.playtime, w.last_played), (9000, 1765000000));

        let to = t.path().join("Prefixes/The Witcher");
        lutris_set_prefix(&ctx, "witcher-1700000000", &to).unwrap();
        let back = YamlLoader::load_from_str(&fs::read_to_string(lp.join("games/witcher-1700000000.yml")).unwrap()).unwrap();
        assert_eq!(back[0]["game"]["prefix"].as_str(), Some(to.to_str().unwrap()));
        assert_eq!(back[0]["system"]["gamemode"].as_bool(), Some(true));
    }

    #[test]
    fn faugus_windows_games() {
        let (t, ctx) = home();
        let fd = t.path().join(".config/faugus-launcher");
        fs::create_dir_all(&fd).unwrap();
        let pfx = t.path().join("Faugus/hades");
        fs::create_dir_all(pfx.join("drive_c")).unwrap();
        let games = serde_json::json!([
            {"gameid": "hades", "title": "Hades", "path": "/games/Hades/Hades.exe", "prefix": pfx, "launch_arguments": "PROTON_ENABLE_WAYLAND=1 gamescope -f --", "game_arguments": "-vk", "mangohud": "MANGOHUD=1", "gamemode": "", "runner": "GE-Proton", "playtime": 5400, "last_played": "2026-12-01T18:30:00.250000"},
            {"gameid": "celeste", "title": "Celeste", "path": "/games/celeste", "prefix": "", "runner": "Linux-Native"},
            {"gameid": "other", "title": "Other", "path": "/games/o.exe", "prefix": pfx, "runner": "Proton-CachyOS Latest"}
        ]);
        fs::write(fd.join("games.json"), games.to_string()).unwrap();
        let found = faugus(&ctx, &HashSet::from(["other".to_string()]));
        assert_eq!(found.len(), 2);
        let h = &found[0];
        assert_eq!((h.name.as_str(), h.args.as_str(), h.dir.as_str()), ("Hades", "-vk", "/games/Hades"));
        assert_eq!(h.env, vec![("PROTON_ENABLE_WAYLAND".to_string(), "1".to_string())]);
        assert!(h.mangohud && !h.gamemode && h.prefix_exists);
        assert!(h.proton_dir.ends_with("Proton-GE Latest"), "{}", h.proton_dir);
        assert!(proton_named(&ctx, "ge-proton10-3").ends_with("GE-Proton10-3"));
        assert!(proton_named(&ctx, "proton-cachyos").ends_with("Proton-CachyOS Latest"));
        assert_eq!(proton_named(&ctx, "wine-ge-8-26"), "");
        assert_eq!(h.shared_with, vec!["Other".to_string()]);
        assert!(found[1].imported);
        assert_eq!(h.playtime, 5400);
        assert_eq!(h.last_played, crate::ctx::iso_time("2026-12-01T18:30:00").unwrap());
        assert_eq!((found[1].playtime, found[1].last_played), (0, 0));

        faugus_set_prefix(&ctx, "hades", Path::new("/new/place")).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(fd.join("games.json")).unwrap()).unwrap();
        assert_eq!(v[0]["prefix"], "/new/place");
        assert_eq!(v[1]["prefix"], "");
    }

    #[test]
    fn scskiller_sees_the_library_as_faugus_games() {
        use crate::library::{LibGame, Library};
        let (t, ctx) = home();
        let data = t.path().join(".local/share/faugus-launcher");
        let file = data.join("games.json");
        let game = LibGame {
            id: "alan-wake-ii".into(),
            name: "Alan Wake II".into(),
            exe: "/games/Alan Wake 2/AlanWake2.exe".into(),
            args: "-dx12".into(),
            prefix: "/pfx/Alan Wake II".into(),
            proton: "/steam/compatibilitytools.d/GE-Proton10-9".into(),
            env: vec![("PROTON_ENABLE_WAYLAND".into(), "1".into()), ("DXVK_CONFIG".into(), "dxgi.syncInterval = 0".into()), ("BAD KEY".into(), "x".into())],
            ..Default::default()
        };
        let lib = Library { games: vec![game], ..Default::default() };
        // no SCSKiller: nothing is written
        list_for_scskiller(&ctx, &lib).unwrap();
        assert!(!file.exists());
        // with SCSKiller, beside a Faugus game of its own (which stays as it was)
        fs::create_dir_all(t.path().join(".local/share/SCSKiller")).unwrap();
        fs::create_dir_all(&data).unwrap();
        let theirs = serde_json::json!({"gameid": "hades", "title": "Hades", "path": "/games/Hades/Hades.exe", "prefix": "/pfx/hades", "runner": "GE-Proton", "extra": [1, 2]});
        fs::write(&file, serde_json::to_string(&serde_json::json!([theirs])).unwrap()).unwrap();
        list_for_scskiller(&ctx, &lib).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v[0], theirs);
        let mine = &v[1];
        assert_eq!(mine["gameid"], "proton-manager.alan-wake-ii");
        assert_eq!(
            (mine["title"].as_str(), mine["path"].as_str(), mine["prefix"].as_str()),
            (Some("Alan Wake II"), Some("/games/Alan Wake 2/AlanWake2.exe"), Some("/pfx/Alan Wake II"))
        );
        // a full path to the build, as SCSKiller takes a runner; variables as Faugus's launch arguments
        assert_eq!(mine["runner"], "/steam/compatibilitytools.d/GE-Proton10-9");
        assert_eq!(mine["launch_arguments"], "PROTON_ENABLE_WAYLAND=1 DXVK_CONFIG='dxgi.syncInterval = 0'");
        assert_eq!((mine["game_arguments"].as_str(), mine["hidden"].as_bool()), (Some("-dx12"), Some(true)));
        // unchanged: not written again
        let at = fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        list_for_scskiller(&ctx, &lib).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), at);
        // Proton Manager's own import reads Faugus's data folder now, and never offers its own games
        fs::create_dir_all(t.path().join(".config/faugus-launcher")).unwrap();
        let found = faugus(&ctx, &HashSet::new());
        assert_eq!(found.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["hades"]);
        // a game removed goes from the list
        list_for_scskiller(&ctx, &Library::default()).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v, serde_json::json!([theirs]));
        // SCSKiller gone: ours go, and a list that was only ours goes with them
        list_for_scskiller(&ctx, &lib).unwrap();
        fs::write(&file, "[]").unwrap();
        list_for_scskiller(&ctx, &lib).unwrap();
        fs::remove_dir_all(t.path().join(".local/share/SCSKiller")).unwrap();
        list_for_scskiller(&ctx, &lib).unwrap();
        assert!(!file.exists());
        // a file that isn't Faugus's list is left alone
        fs::write(&file, "{not json").unwrap();
        fs::create_dir_all(t.path().join(".local/share/SCSKiller")).unwrap();
        list_for_scskiller(&ctx, &lib).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "{not json");
    }

    #[test]
    fn unreal_stubs_are_listed_by_the_real_game() {
        use crate::library::{LibGame, Library};
        let (t, ctx) = home();
        let g = t.path().join("games");
        let touch = |p: &str| {
            let p = g.join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "").unwrap();
        };
        touch("FF7R/ff7rebirth.exe");
        touch("FF7R/End/Binaries/Win64/ff7rebirth_.exe");
        touch("FF7R/Engine/Binaries/Win64/ff7rebirth_.exe");
        touch("SB/SB.exe");
        touch("SB/SB/Binaries/Win64/SB-Win64-Shipping.exe");
        touch("SB/SB/Binaries/Win64/crs-handler.exe");
        touch("CP/bin/x64/Cyberpunk2077.exe");
        touch("Two/Game.exe");
        touch("Two/A/Binaries/Win64/Game-Win64-Shipping.exe");
        touch("Two/B/Binaries/Win64/Game-Win64-Shipping.exe");
        let s = |p: &str| g.join(p).to_string_lossy().into_owned();
        let r = |p: &str| real_exe(&g.join(p)).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(r("FF7R/ff7rebirth.exe"), Some(s("FF7R/End/Binaries/Win64/ff7rebirth_.exe")));
        assert_eq!(r("SB/SB.exe"), Some(s("SB/SB/Binaries/Win64/SB-Win64-Shipping.exe")));
        // not a stub, or not clear which: the exe as it is
        assert_eq!(r("CP/bin/x64/Cyberpunk2077.exe"), None);
        assert_eq!(r("Two/Game.exe"), None);
        // Amethyst alone is enough for the list, and it names the real game
        fs::create_dir_all(t.path().join(".config/AmethystModManager")).unwrap();
        let game = LibGame {
            id: "sb".into(),
            name: "Stellar Blade".into(),
            exe: s("SB/SB.exe"),
            prefix: "/pfx".into(),
            proton: "/proton".into(),
            ..Default::default()
        };
        list_for_scskiller(&ctx, &Library { games: vec![game], ..Default::default() }).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(t.path().join(".local/share/faugus-launcher/games.json")).unwrap()).unwrap();
        assert_eq!(v[0]["path"].as_str(), Some(s("SB/SB/Binaries/Win64/SB-Win64-Shipping.exe").as_str()));
    }

    #[test]
    fn own_shader_cache_reaches_scskiller() {
        use crate::library::{LibGame, Library};
        let (t, ctx) = home();
        fs::create_dir_all(t.path().join(".local/share/SCSKiller")).unwrap();
        let file = t.path().join(".local/share/faugus-launcher/games.json");
        let game = |id: &str, env: Vec<(String, String)>| LibGame {
            id: id.into(),
            name: id.into(),
            exe: "/games/x.exe".into(),
            prefix: "/pfx".into(),
            proton: "/proton".into(),
            env,
            ..Default::default()
        };
        let lib =
            Library { games: vec![game("stellar-blade", vec![]), game("mine", vec![("MESA_SHADER_CACHE_DIR".into(), "/mine".into())])], ..Default::default() };
        let args = || {
            list_for_scskiller(&ctx, &lib).unwrap();
            let v: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
            (v[0]["launch_arguments"].as_str().unwrap().to_string(), v[1]["launch_arguments"].as_str().unwrap().to_string())
        };
        // off: the shared cache, as before
        assert_eq!(args(), (String::new(), "MESA_SHADER_CACHE_DIR=/mine".to_string()));
        // on: a folder of its own in Mesa's single-file form; a game naming its own folder keeps it
        let mut s = crate::ctx::Settings::load(&ctx);
        s.own_shader_cache = true;
        s.save(&ctx).unwrap();
        let dir = t.path().join(".cache/proton-manager/shadercache/stellar-blade");
        assert_eq!(args(), (format!("MESA_SHADER_CACHE_DIR={} MESA_DISK_CACHE_SINGLE_FILE=1", dir.display()), "MESA_SHADER_CACHE_DIR=/mine".to_string()));
        // a game that picks the cache form itself keeps that too
        let env = [("MESA_DISK_CACHE_MULTI_FILE".to_string(), "1".to_string())];
        assert_eq!(crate::library::own_cache_env(&ctx, &s, "x", &env).len(), 1);
        assert!(crate::library::own_cache_env(&ctx, &s, "@installer", &[]).is_empty());
    }

    #[test]
    fn variables_as_launch_arguments() {
        let e = |k: &str, v: &str| (k.to_string(), v.to_string());
        assert_eq!(env_words(&[e("A", "1"), e("B", "it's"), e("C", "a b"), e("D", "it's \"x\"")]), "A=1 B=\"it's\" C='a b'");
        assert_eq!(env_words(&[e("E", "")]), "E=''");
    }
    #[test]
    fn scskiller_verdicts_follow_its_own_list() {
        let (t, ctx) = home();
        let data = t.path().join(".local/share/SCSKiller");
        let game = |src: &str, id: &str| crate::games::Game { src: src.into(), id: id.into(), ..Default::default() };
        let games = [game("pm", "stellar-blade"), game("steam", "10"), game("steam", "20"), game("steam", "30")];
        // not installed: nothing
        assert!(scskiller_status(&ctx, &games).is_empty());
        fs::create_dir_all(data.join("games/steam_30")).unwrap();
        let driver = "1002:7550:00000000:26.3.3 (1b0761af)";
        let entry = |id: &str, status: &str, reason: &str| serde_json::json!({"Game": {"Id": id}, "Status": status, "StatusReason": reason, "WarmedAt": "2026-12-20T21:51:33+02:00"});
        let list = serde_json::json!({"Driver": driver, "Games": [
            entry("faugus:proton-manager.stellar-blade", "Stale", "driver changed: 26.3.2 (73aee136) -> 26.3.3 (1b0761af)"),
            entry("steam:10", "Warmed", "warmed for driver 26.3.3 (1b0761af)"),
            entry("steam:20", "NeedsRecording", "turn on recording"),
        ]});
        fs::write(data.join("games.json"), list.to_string()).unwrap();
        let ready = serde_json::json!({"Check": {"Readiness": "Ready", "Reason": "planned from a recording"}});
        fs::write(data.join("scan.json"), serde_json::json!({"steam:10": ready, "steam:30": ready}).to_string()).unwrap();
        // steam:30 is not in the list yet: its state, compiled on the previous driver
        let state = |on: &str| serde_json::json!({"WarmedAt": "2026-12-20", "PlanVersion": 66, "WarmedPlanVersion": 66, "IndexContentHash": "a", "WarmedIndexHash": "a", "WarmedDriverId": on});
        fs::write(data.join("games/steam_30/state.json"), state("1002:7550:00000000:26.3.2 (73aee136)").to_string()).unwrap();
        let s = scskiller_status(&ctx, &games);
        let of = |k: &str| (s[k].state.clone(), s[k].reason.clone());
        assert_eq!(of("pm:stellar-blade"), ("ready".into(), "driver changed: 26.3.2 (73aee136) -> 26.3.3 (1b0761af)".into()));
        assert_eq!(s["pm:stellar-blade"].compiled_at, "2026-12-20T21:51:33+02:00");
        assert_eq!(of("steam:10"), ("compiled".into(), "planned from a recording".into()));
        assert_eq!(of("steam:20"), ("recording".into(), "turn on recording".into()));
        assert_eq!(of("steam:30"), ("ready".into(), "the graphics driver changed since the last compile".into()));
        fs::write(data.join("games/steam_30/state.json"), state(driver).to_string()).unwrap();
        assert_eq!(scskiller_status(&ctx, &games)["steam:30"].state, "compiled");
        // compiled by SCSKiller's records, but the shaders are gone from the game's cache folder
        let mut list = list;
        list["Games"].as_array_mut().unwrap().push(entry("faugus:proton-manager.control", "Warmed", "warmed for driver 26.3.3"));
        fs::write(data.join("games.json"), list.to_string()).unwrap();
        let control = [game("pm", "control")];
        let s = scskiller_status(&ctx, &control);
        assert_eq!(s["pm:control"].state, "ready");
        assert!(s["pm:control"].reason.starts_with("the compiled shaders were removed"));
        let set = crate::library::shader_cache_dir(&ctx, "control").join("mesa_shader_cache_sf/1b0761afc50c12ce360cdb44d0b9844e/RADV");
        fs::create_dir_all(&set).unwrap();
        fs::write(set.join("foz_cache.foz"), [1u8; 64]).unwrap();
        assert_eq!(scskiller_status(&ctx, &control)["pm:control"].state, "compiled");
    }

    #[test]
    fn tells_which_game_scskiller_compiles() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let warm = r"X:\.local\share\SCSKiller\native\5606bc96\scskiller_warm.exe";
        let work = r"X:\.local\share\SCSKiller\games\faugus_proton-manager.stellar-blade\work";
        let name = Some("faugus_proton-manager.stellar-blade");
        assert_eq!(warm_target(&args(&[warm, work, "SB-Win64-Shipping.exe", "--threads", "8"])).as_deref(), name);
        // Steam's wrapper around it says the same; other programs say nothing
        assert_eq!(warm_target(&args(&[r"c:\windows\system32\steam.exe", warm, work])).as_deref(), name);
        assert_eq!(warm_target(&args(&["proton", "run", "game.exe", work])), None);
        assert_eq!(warm_target(&args(&[warm])), None);
    }
}
