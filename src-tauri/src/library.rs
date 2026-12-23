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
/// while you rename another, say) can't undo each other.
static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn write_lock() -> std::sync::MutexGuard<'static, ()> {
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn path(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".config/proton-manager/library.json")
}

impl Library {
    pub fn load(ctx: &Ctx) -> Library {
        read_lossy(&path(ctx)).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    pub fn save(&self, ctx: &Ctx) -> Result<()> {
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

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// --- importing ----------------------------------------------------------------------------------

/// A game another launcher has that Proton Manager can take over.
#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    pub launcher: String,
    pub id: String,
    pub name: String,
    pub exe: String,
    pub args: String,
    pub dir: String,
    /// Its prefix now ("" when it has none set).
    pub prefix: String,
    pub prefix_exists: bool,
    /// Other games of that launcher using the same prefix.
    pub shared_with: Vec<String>,
    pub proton_dir: String,
    pub tool: String,
    pub env: Vec<(String, String)>,
    pub mangohud: bool,
    pub gamemode: bool,
    pub icon: String,
    pub cover: String,
    /// Already in the library.
    pub imported: bool,
    /// Time played and when last played there (Unix seconds; 0 when unknown), carried over.
    pub playtime: u64,
    pub last_played: u64,
}

/// Heroic's games you added yourself (sideloaded). Store games need their store to launch, so
/// they stay Heroic's.
pub fn heroic_candidates(ctx: &Ctx, lib: &Library) -> Vec<Candidate> {
    if !ctx.installed("heroic") {
        return vec![];
    }
    let side = read_lossy(&ctx.heroic.join("sideload_apps/library.json")).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let Some(side) = side else { return vec![] };
    let mut exe = BTreeMap::new();
    for g in side["games"].as_array().into_iter().flatten() {
        if let (Some(a), Some(e)) = (g["app_name"].as_str(), g["install"]["executable"].as_str())
            && g["is_installed"].as_bool() != Some(false)
            && !e.is_empty()
        {
            exe.insert(a.to_string(), e.to_string());
        }
    }
    let games: Vec<_> = heroic::games(ctx).into_iter().filter(|g| exe.contains_key(&g.app)).collect();
    let icons = heroic::icons(ctx);
    let covers = heroic::covers(ctx);
    let done = lib.imported("heroic");
    // Heroic's play log: per game, minutes played and when it was last started.
    let played = read_lossy(&ctx.heroic.join("store/timestamp.json")).and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or(Value::Null);
    games
        .iter()
        .map(|g| {
            let pre = canon(&g.prefix);
            let shared_with =
                games.iter().filter(|o| o.app != g.app && !g.prefix.as_os_str().is_empty() && canon(&o.prefix) == pre).map(|o| o.name.clone()).collect();
            let cfg = read_lossy(&g.config_file).and_then(|t| serde_json::from_str::<Value>(&t).ok());
            let args = cfg.as_ref().and_then(|c| c[&g.app]["launcherArgs"].as_str().map(String::from)).unwrap_or_default();
            Candidate {
                launcher: "heroic".into(),
                id: g.app.clone(),
                name: g.name.clone(),
                exe: exe[&g.app].clone(),
                args,
                dir: g.install_dir.to_string_lossy().into_owned(),
                prefix: g.prefix.to_string_lossy().into_owned(),
                prefix_exists: g.prefix.join("drive_c").is_dir() || g.prefix.join("pfx/drive_c").is_dir(),
                shared_with,
                proton_dir: g.proton_dir.to_string_lossy().into_owned(),
                tool: g.tool.clone(),
                env: g.env.iter().filter(|(k, _)| k != "MANGOHUD").cloned().collect(),
                mangohud: g.mangohud,
                gamemode: g.gamemode,
                icon: icons.get(&g.app).map(|p| canon(p).to_string_lossy().into_owned()).unwrap_or_default(),
                cover: covers.get(&g.app).map(|p| canon(p).to_string_lossy().into_owned()).unwrap_or_default(),
                imported: done.contains(&g.app),
                playtime: played[&g.app]["totalPlayed"].as_f64().map_or(0, |m| (m.max(0.0) * 60.0).round() as u64),
                last_played: played[&g.app]["lastPlayed"].as_str().and_then(crate::ctx::iso_time).unwrap_or(0),
            }
        })
        .collect()
}

/// Games of every launcher installed here that Proton Manager can take over.
pub fn all_candidates(ctx: &Ctx, lib: &Library) -> Vec<Candidate> {
    let mut out = heroic_candidates(ctx, lib);
    out.extend(crate::others::lutris(ctx, &lib.imported("lutris")));
    out.extend(crate::others::faugus(ctx, &lib.imported("faugus")));
    out
}

pub fn candidates(ctx: &Ctx) -> Vec<Candidate> {
    all_candidates(ctx, &Library::load(ctx))
}

fn launcher_name(id: &str) -> &'static str {
    match id {
        "heroic" => "Heroic",
        "lutris" => "Lutris",
        "faugus" => "Faugus",
        _ => "that launcher",
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportRequest {
    pub launcher: String,
    pub id: String,
    /// keep, move, copy or fresh
    pub prefix: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Imported {
    pub id: String,
    pub name: String,
    /// A new prefix that still needs creating.
    pub fresh: bool,
    pub prefix: String,
    /// What happened to its prefix, in words.
    pub note: String,
}

/// Copy a folder as is (links, permissions, times), cheaply where the file system can share blocks.
fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    if let Some(p) = to.parent() {
        fs::create_dir_all(p)?;
    }
    let out = Command::new("cp").arg("-a").arg("--reflink=auto").arg("--").arg(from).arg(to).output().context("running cp")?;
    if !out.status.success() {
        bail!("copying {} failed: {}", from.display(), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

fn move_dir(from: &Path, to: &Path) -> Result<()> {
    if let Some(p) = to.parent() {
        fs::create_dir_all(p)?;
    }
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Another file system: copy, then remove the original only once the copy is complete.
    copy_dir(from, to)?;
    fs::remove_dir_all(from).with_context(|| format!("removing {} after copying it", from.display()))
}

/// Point a Heroic game at its new prefix (Heroic must be closed).
fn heroic_set_prefix(ctx: &Ctx, app: &str, prefix: &Path) -> Result<()> {
    let f = ctx.heroic.join("GamesConfig").join(format!("{app}.json"));
    let mut v: Value = serde_json::from_str(&read_lossy(&f).ok_or_else(|| anyhow!("cannot read {}", f.display()))?)?;
    if let Some(o) = v.get_mut(app).and_then(Value::as_object_mut) {
        o.insert("winePrefix".into(), Value::String(prefix.to_string_lossy().into_owned()));
        write_atomic(&f, serde_json::to_string_pretty(&v)?.as_bytes())?;
    }
    Ok(())
}

/// Take games over. Every game ends up with a prefix of its own: one another game already uses
/// is copied, whatever was asked.
pub fn import(ctx: &Ctx, reqs: &[ImportRequest]) -> Result<Vec<Imported>> {
    let _w = write_lock();
    let mut lib = Library::load(ctx);
    let cands = all_candidates(ctx, &lib);
    if ctx.check_running {
        for (l, running) in [("heroic", heroic::running as fn() -> bool), ("lutris", crate::others::lutris_running), ("faugus", crate::others::faugus_running)]
        {
            if reqs.iter().any(|r| r.prefix == "move" && r.launcher == l) && running() {
                bail!("{} is running: quit it first, so moving prefixes can update its settings", launcher_name(l));
            }
        }
    }
    let root = prefix_root(ctx, &lib.prefs);
    let mut taken: HashSet<PathBuf> = lib.games.iter().map(|g| canon(Path::new(&g.prefix))).collect();
    let mut out = Vec::new();
    for r in reqs {
        let c = cands
            .iter()
            .find(|c| c.launcher == r.launcher && c.id == r.id)
            .ok_or_else(|| anyhow!("{} {} does not exist and cannot be imported", r.launcher, r.id))?;
        if c.imported {
            continue;
        }
        let cur = canon(Path::new(&c.prefix));
        let shared = !c.shared_with.is_empty() || taken.contains(&cur);
        let mut how = if c.prefix.is_empty() || !c.prefix_exists { "fresh" } else { r.prefix.as_str() };
        let mut note = String::new();
        if shared && (how == "keep" || how == "move") {
            note = format!(
                "It shared its prefix with {}, so it got its own copy. ",
                if c.shared_with.is_empty() { "a game already here".to_string() } else { c.shared_with.join(", ") }
            );
            how = "copy";
        }
        let dest = unique_dir(&root, &c.name, &taken);
        let prefix = match how {
            "keep" => {
                note += &format!("Prefix kept where it was; {} can still use it.", launcher_name(&c.launcher));
                cur.clone()
            }
            "move" => {
                move_dir(&cur, &dest)?;
                match c.launcher.as_str() {
                    "lutris" => crate::others::lutris_set_prefix(ctx, &c.id, &dest)?,
                    "faugus" => crate::others::faugus_set_prefix(ctx, &c.id, &dest)?,
                    _ => heroic_set_prefix(ctx, &c.id, &dest)?,
                }
                note += &format!("Prefix moved from {}; {} now points there too.", cur.display(), launcher_name(&c.launcher));
                dest
            }
            "copy" => {
                copy_dir(&cur, &dest)?;
                note += &format!("Prefix copied from {}, which is left as it was.", cur.display());
                dest
            }
            "fresh" => {
                fs::create_dir_all(&dest)?;
                note += "New prefix: it is created on the first launch.";
                dest
            }
            other => bail!("unknown prefix choice {other:?}"),
        };
        taken.insert(canon(&prefix));
        let id = id_for(&c.name, &lib);
        let proton = if c.proton_dir.is_empty() { default_proton(ctx, &lib.prefs) } else { prefer_steam(ctx, &c.proton_dir) };
        lib.games.push(LibGame {
            id,
            name: c.name.clone(),
            exe: c.exe.clone(),
            args: c.args.clone(),
            dir: c.dir.clone(),
            prefix: prefix.to_string_lossy().into_owned(),
            proton,
            env: c.env.clone(),
            mangohud: c.mangohud,
            gamemode: c.gamemode,
            icon: c.icon.clone(),
            cover: c.cover.clone(),
            from: Some(Origin { launcher: c.launcher.clone(), id: c.id.clone() }),
            steam_appid: String::new(),
            steam_name: String::new(),
            added: now(),
            last_played: c.last_played,
            proton_tag: String::new(),
            playtime: c.playtime,
        });
        out.push(Imported {
            id: lib.games.last().unwrap().id.clone(),
            name: c.name.clone(),
            prefix: prefix.to_string_lossy().into_owned(),
            fresh: how == "fresh",
            note,
        });
    }
    lib.prefs.setup_done = true;
    lib.save(ctx)?;
    Ok(out)
}

/// The build games without one get: yours, else Heroic's default (Steam's copy of it when there is
/// one), else Steam's own default when it's a build of Steam's folder.
pub fn default_proton(ctx: &Ctx, prefs: &Prefs) -> String {
    if !prefs.default_proton.is_empty() && Path::new(&prefs.default_proton).join("proton").is_file() {
        return prefer_steam(ctx, &prefs.default_proton);
    }
    if ctx.installed("heroic")
        && let Some(p) = heroic::default_tool(ctx)
    {
        return prefer_steam(ctx, &p.to_string_lossy());
    }
    let tools = crate::steam::tools(ctx);
    crate::steam::mapping(ctx)
        .get("0")
        .and_then(|name| tools.get(name))
        .filter(|t| t.dir.join("proton").is_file())
        .map(|t| t.dir.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Steam's copy of a build (same folder name in compatibilitytools.d) when there is one. Proton
/// Manager keeps the copies alike, and Steam's stays put even if Heroic goes, so the library's
/// games all use it.
pub fn prefer_steam(ctx: &Ctx, dir: &str) -> String {
    let tools = ctx.steam.join("compatibilitytools.d");
    let p = Path::new(dir);
    if p.starts_with(&tools) {
        return dir.to_string();
    }
    match p.file_name().map(|n| tools.join(n)) {
        Some(s) if s.join("proton").is_file() => s.to_string_lossy().into_owned(),
        _ => dir.to_string(),
    }
}

/// Create a game's prefix now, so its first launch isn't slow and a failure shows up straight away, or
/// set it up again for its Proton as it is now (another copy of it, an update): `umu-run ""` with its
/// Proton and variables, as the game starts, but running nothing. Off-screen when wineboot is hidden.
/// Waits up to 5 minutes.
pub fn create_prefix(_ctx: &Ctx, g: &LibGame, hidden: bool) -> Result<()> {
    if g.proton.is_empty() || !Path::new(&g.proton).join("proton").is_file() {
        bail!("{} has no Proton build to create its prefix with", g.name);
    }
    let umu = which("umu-run").ok_or_else(|| anyhow!("umu-run is not installed (pacman -S umu-launcher)"))?;
    fs::create_dir_all(&g.prefix)?;
    let xvfb = if hidden { which("xvfb-run") } else { None };
    let mut cmd = match &xvfb {
        Some(x) => {
            let mut c = Command::new(x);
            c.args(["-a", "-s", "-screen 0 1024x768x24"]).arg(&umu);
            c.env_remove("WAYLAND_DISPLAY").env("PROTON_ENABLE_WAYLAND", "0");
            c
        }
        None => Command::new(&umu),
    };
    // wineboot -u: Proton sets the prefix up and Wine updates it, then it ends (0). An empty program
    // name sets it up too but ends 1 (ShellExecuteEx can't find ""). Without the game's variables and
    // without a Steam folder, as a umu launch (Faugus's) records it and SCSKiller expects it.
    cmd.args(["wineboot", "-u"])
        .env("WINEPREFIX", &g.prefix)
        .env("PROTONPATH", &g.proton)
        .env("GAMEID", "umu-0")
        .env("STORE", "none")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().context("starting umu-run")?;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(300);
    loop {
        match child.try_wait()? {
            Some(st) if st.success() => break,
            Some(st) => bail!("umu-run ended with {st}"),
            None if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(250)),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                bail!("creating the prefix timed out after 5 minutes");
            }
        }
    }
    if !Path::new(&g.prefix).join("drive_c").is_dir() {
        bail!("umu-run finished but {} has no drive_c", g.prefix);
    }
    Ok(())
}

/// One piece of box art to choose from: a web address or a file on this computer.
#[derive(Debug, Clone, Serialize)]
pub struct CoverOption {
    pub label: String,
    pub src: String,
    /// A smaller copy to show while choosing ("" to show src itself).
    pub preview: String,
}

const SGDB: &str = "https://www.steamgriddb.com/api/v2";

fn sgdb_key_file(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".config/proton-manager/steamgriddb.key")
}

/// Your own SteamGridDB API key, if you've given one.
pub fn sgdb_key(ctx: &Ctx) -> Option<String> {
    fs::read_to_string(sgdb_key_file(ctx)).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
}

fn sgdb_get(key: &str, path: &str) -> Result<Value> {
    use crate::installer::{UA, agent};
    match agent().get(&format!("{SGDB}{path}")).header("Authorization", &format!("Bearer {key}")).header("User-Agent", UA).call() {
        Ok(mut r) => Ok(r.body_mut().read_json()?),
        Err(ureq::Error::StatusCode(401 | 403)) => bail!("SteamGridDB rejected the API key"),
        Err(e) => Err(anyhow!(e).context("asking SteamGridDB")),
    }
}

/// Keep your SteamGridDB key (checked with SteamGridDB first) where only you can read it; an
/// empty key forgets it.
pub fn set_sgdb_key(ctx: &Ctx, key: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let file = sgdb_key_file(ctx);
    let key = key.trim();
    if key.is_empty() {
        let _ = fs::remove_file(&file);
        return Ok(());
    }
    if key.len() > 100 || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
        bail!("This does not appear to be a valid SteamGridDB API key");
    }
    sgdb_get(key, "/search/autocomplete/control")?;
    fs::create_dir_all(file.parent().unwrap())?;
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&file)?;
    f.set_permissions(fs::Permissions::from_mode(0o600))?;
    f.write_all(key.as_bytes())?;
    Ok(())
}

/// Covers from SteamGridDB's own catalogue, with your key: the best match's covers first, then a
/// few from close matches.
fn sgdb_covers(key: &str, appid: Option<&str>, titles: &[String]) -> Vec<CoverOption> {
    let mut out = Vec::new();
    // With its Steam app, SteamGridDB knows exactly which game it is.
    if let Some(a) = appid
        && let Ok(v) = sgdb_get(key, &format!("/grids/steam/{a}?dimensions=600x900,342x482,660x930&types=static&nsfw=false&humor=false&epilepsy=false"))
    {
        out.extend(grid_options(&v, titles.first().map(String::as_str).unwrap_or(""), 24));
    }
    let mut games: Vec<(u64, String)> = Vec::new();
    for (i, t) in titles.iter().enumerate() {
        let Ok(v) = sgdb_get(key, &format!("/search/autocomplete/{}", enc(t))) else { continue };
        for g in v["data"].as_array().into_iter().flatten().take(if i == 0 { 2 } else { 1 }) {
            if let (Some(id), Some(name)) = (g["id"].as_u64(), g["name"].as_str())
                && !games.iter().any(|(x, _)| *x == id)
            {
                games.push((id, name.to_string()));
            }
        }
    }
    let skip_first = !out.is_empty();
    for (n, (id, name)) in games.iter().take(3).enumerate() {
        let Ok(v) = sgdb_get(key, &format!("/grids/game/{id}?dimensions=600x900,342x482,660x930&types=static&nsfw=false&humor=false&epilepsy=false")) else {
            continue;
        };
        out.extend(grid_options(&v, name, if n == 0 && !skip_first { 18 } else { 6 }));
    }
    out
}

fn grid_options(v: &Value, name: &str, max: usize) -> Vec<CoverOption> {
    let mut out = Vec::new();
    for g in v["data"].as_array().into_iter().flatten().take(max) {
        if let Some(url) = g["url"].as_str().filter(|u| u.starts_with("https://")) {
            let style = g["style"].as_str().unwrap_or("");
            out.push(CoverOption {
                label: if style.is_empty() || style == "alternate" { format!("SteamGridDB: {name}") } else { format!("SteamGridDB: {name} ({style})") },
                src: url.to_string(),
                preview: g["thumb"].as_str().filter(|u| u.starts_with("https://")).unwrap_or("").to_string(),
            });
        }
    }
    out
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Other ways a title is written: "Alan Wake II" as "Alan Wake 2", "Black Myth - Wukong" as
/// "Black Myth: Wukong".
pub fn title_variants(title: &str) -> Vec<String> {
    const ROMAN: [(&str, &str); 9] = [("II", "2"), ("III", "3"), ("IV", "4"), ("V", "5"), ("VI", "6"), ("VII", "7"), ("VIII", "8"), ("IX", "9"), ("X", "10")];
    let mut out = vec![title.trim().to_string()];
    let digits = title.split_whitespace().map(|w| ROMAN.iter().find(|(r, _)| *r == w).map(|(_, n)| *n).unwrap_or(w)).collect::<Vec<_>>().join(" ");
    let colon = title.replace(" - ", ": ");
    for v in [digits, colon.clone(), colon.split(':').next().unwrap_or("").trim().to_string()] {
        if !v.is_empty() && v.len() > 2 && !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// Box art to choose from for a library game: what Heroic already has for it, SteamGridDB (the
/// lookup service Bottles runs, as Heroic uses, no account needed) and matching games in the Steam
/// store. Nothing is downloaded until one is picked.
pub fn cover_options(ctx: &Ctx, g: &LibGame) -> Vec<CoverOption> {
    use crate::installer::{UA, agent};
    let mut out: Vec<CoverOption> = Vec::new();
    if let Some(o) = g.from.as_ref().filter(|o| o.launcher == "heroic") {
        for (key, label) in [("art_square", "Heroic: box art"), ("art_cover", "Heroic: banner")] {
            if let Some(p) = heroic::art(ctx, &[key]).remove(&o.id) {
                out.push(CoverOption { label: label.into(), src: p.to_string_lossy().into_owned(), preview: String::new() });
            }
        }
    }
    let appid = Some(g.steam_appid.as_str()).filter(|a| !a.is_empty() && a.chars().all(|c| c.is_ascii_digit()));
    // Steam's name for it first: it's the one SteamGridDB knows best.
    let mut titles = Vec::new();
    for t in std::iter::once(g.steam_name.clone()).filter(|n| !n.is_empty()).chain(title_variants(&g.name)) {
        if !titles.contains(&t) {
            titles.push(t);
        }
    }
    if let Some(a) = appid {
        out.push(CoverOption {
            label: format!("Steam: {}", if g.steam_name.is_empty() { &g.name } else { &g.steam_name }),
            src: format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{a}/library_600x900_2x.jpg"),
            preview: String::new(),
        });
    }
    let key = sgdb_key(ctx);
    let (own, grids, store) = std::thread::scope(|s| {
        let own = s.spawn(|| key.as_deref().map(|k| sgdb_covers(k, appid, &titles)).unwrap_or_default());
        let grids: Vec<_> = titles
            .iter()
            .map(|t| {
                s.spawn(move || {
                    let body = agent()
                        .get(&format!("https://steamgrid.usebottles.com/api/search/{}", enc(t)))
                        .header("User-Agent", UA)
                        .call()
                        .ok()?
                        .body_mut()
                        .read_to_string()
                        .ok()?;
                    let url = body.trim().trim_matches('"').to_string();
                    url.starts_with("https://").then(|| (t.clone(), url))
                })
            })
            .collect();
        // Steam's search misses some spellings ("Black Myth - Wukong"), so try each one.
        let store: Vec<_> = titles
            .iter()
            .map(|t| {
                s.spawn(move || -> Option<Value> {
                    let url = format!("https://store.steampowered.com/api/storesearch/?term={}&cc=us&l=english", enc(t));
                    agent().get(&url).header("User-Agent", UA).call().ok()?.body_mut().read_json().ok()
                })
            })
            .collect();
        (
            own.join().unwrap_or_default(),
            grids.into_iter().filter_map(|h| h.join().ok().flatten()).collect::<Vec<_>>(),
            store.into_iter().filter_map(|h| h.join().ok().flatten()).collect::<Vec<_>>(),
        )
    });
    out.extend(own);
    for (t, url) in grids {
        out.push(CoverOption { label: format!("SteamGridDB: {t}"), src: url, preview: String::new() });
    }
    const NOT_GAMES: [&str; 8] = ["soundtrack", "benchmark", "demo", "playtest", "artbook", "art book", "dedicated server", "wallpaper"];
    let items = store.iter().flat_map(|v| v["items"].as_array().cloned().unwrap_or_default()).filter(|i| i["type"] == "app");
    let mut steam = 0;
    for item in items {
        let (Some(id), Some(name)) = (item["id"].as_u64(), item["name"].as_str()) else { continue };
        let lower = name.to_lowercase();
        if steam == 6 || NOT_GAMES.iter().any(|w| lower.contains(w)) {
            continue;
        }
        let src = format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{id}/library_600x900_2x.jpg");
        if !out.iter().any(|o| o.src == src) {
            out.push(CoverOption { label: format!("Steam: {name}"), src, preview: String::new() });
            steam += 1;
        }
    }
    let mut seen = HashSet::new();
    out.retain(|o| seen.insert(o.src.clone()));
    out
}

/// What kind of picture these bytes are, by their first bytes.
fn image_ext(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("jpg"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        _ => None,
    }
}

/// Use this box art for a library game: a web address is downloaded, a file is copied. Either way
/// it's kept in ~/.local/share/proton-manager/covers; returns the saved file.
pub fn set_cover(ctx: &Ctx, id: &str, src: &str) -> Result<PathBuf> {
    if Library::load(ctx).get(id).is_none() {
        bail!("{id} is not in the library");
    }
    put_cover(ctx, id, &cover_bytes(src)?, false)?.ok_or_else(|| anyhow!("{id} has a cover already"))
}

/// A game without a cover, once matched to a Steam app, gets Steam's box art. Returns whether it did
/// (not when it has a cover by then, or Steam has none for it).
pub fn steam_cover_if_none(ctx: &Ctx, id: &str) -> Result<bool> {
    let lib = Library::load(ctx);
    let Some(g) = lib.get(id).filter(|g| g.cover.is_empty()) else { return Ok(false) };
    if g.steam_appid.is_empty() || !g.steam_appid.chars().all(|c| c.is_ascii_digit()) {
        return Ok(false);
    }
    let url = format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{}/library_600x900_2x.jpg", g.steam_appid);
    Ok(put_cover(ctx, id, &cover_bytes(&url)?, true)?.is_some())
}

/// A picture's bytes, from the web (https) or a file, at most 20 MB.
fn cover_bytes(src: &str) -> Result<Vec<u8>> {
    use crate::installer::{UA, agent};
    Ok(if src.starts_with("https://") {
        agent().get(src).header("User-Agent", UA).call().context("downloading the cover")?.body_mut().with_config().limit(20 << 20).read_to_vec()?
    } else {
        let p = Path::new(src);
        if fs::metadata(p).map(|m| m.len() > 20 << 20).unwrap_or(true) {
            bail!("{src} is not an image under 20 MB");
        }
        fs::read(p)?
    })
}

/// Save a picture as a game's cover (only if it has none, when asked): the file, or None if skipped.
fn put_cover(ctx: &Ctx, id: &str, bytes: &[u8], only_if_none: bool) -> Result<Option<PathBuf>> {
    let ext = image_ext(bytes).ok_or_else(|| anyhow!("the file is not a PNG, JPEG or WebP image"))?;
    let dir = ctx.home.join(".local/share/proton-manager/covers");
    fs::create_dir_all(&dir)?;
    let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    // A new name each time, so the app doesn't show the old picture from its cache.
    let file = dir.join(format!("{safe}-{}.{ext}", now()));
    write_atomic(&file, bytes)?;
    // Only now, with the picture saved, is the library changed (the download may have taken a while).
    let _w = write_lock();
    let mut lib = Library::load(ctx);
    let Some(g) = lib.get_mut(id) else {
        let _ = fs::remove_file(&file);
        bail!("{id} was removed from the library meanwhile");
    };
    if only_if_none && !g.cover.is_empty() {
        let _ = fs::remove_file(&file);
        return Ok(None);
    }
    let old = std::mem::replace(&mut g.cover, file.to_string_lossy().into_owned());
    lib.save(ctx)?;
    let old = Path::new(&old);
    if old.starts_with(&dir) && old != file {
        let _ = fs::remove_file(old);
    }
    Ok(Some(file))
}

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

/// Take a game out of the library. Its prefix and files stay on disk.
/// What removing a game could also delete, for the remove dialog.
#[derive(Debug, Clone, Serialize)]
pub struct RemovalInfo {
    /// Its prefix is there (a folder with drive_c).
    pub prefix_exists: bool,
    /// Who else uses that prefix ("Heroic: Hades"): then it can't be deleted with the game.
    pub prefix_users: Vec<String>,
    /// The game itself is installed inside its prefix, so deleting the prefix deletes the game.
    pub game_inside: bool,
    pub backups: usize,
    /// Bytes.
    pub backups_size: u64,
}

/// Other games (here, or in another launcher) whose prefix is this one, or lies inside it.
fn prefix_users(ctx: &Ctx, lib: &Library, id: &str, prefix: &Path) -> Vec<String> {
    let inside = |p: &str| !p.is_empty() && canon(Path::new(p)).starts_with(prefix);
    let mut users: Vec<String> =
        lib.games.iter().filter(|o| o.id != id && (inside(&o.prefix) || inside(&o.dir) || inside(&o.exe))).map(|o| o.name.clone()).collect();
    // Launchers' games: a prefix kept where it was on import is still theirs as well.
    for c in all_candidates(ctx, lib) {
        if inside(&c.prefix) {
            users.push(format!("{}: {}", launcher_name(&c.launcher), c.name));
        }
    }
    if ctx.installed("heroic") {
        for h in heroic::games(ctx) {
            let p = h.prefix.to_string_lossy();
            if inside(&p) && !users.iter().any(|u| u == &format!("Heroic: {}", h.name)) {
                users.push(format!("Heroic: {}", h.name));
            }
        }
    }
    users.sort();
    users.dedup();
    users
}

pub fn removal_info(ctx: &Ctx, id: &str) -> Result<RemovalInfo> {
    let lib = Library::load(ctx);
    let g = lib.get(id).ok_or_else(|| anyhow!("{id} is not in the library"))?;
    let prefix = canon(Path::new(&g.prefix));
    let exists = !g.prefix.is_empty() && has_prefix(&prefix);
    let bs = backups(ctx, id);
    Ok(RemovalInfo {
        prefix_exists: exists,
        prefix_users: if exists { prefix_users(ctx, &lib, id, &prefix) } else { vec![] },
        game_inside: exists && [&g.exe, &g.dir].iter().any(|p| !p.is_empty() && canon(Path::new(p)).starts_with(&prefix)),
        backups: bs.len(),
        backups_size: bs.iter().map(|b| b.size).sum(),
    })
}

/// A prefix folder that is safe to delete: a real prefix, not a folder of yours that holds one
/// (your home, the prefix folder, Steam's).
fn deletable_prefix(ctx: &Ctx, lib: &Library, prefix: &Path) -> Result<()> {
    let home = canon(&ctx.home);
    let root = canon(&prefix_root(ctx, &lib.prefs));
    if !prefix.is_absolute() || prefix.components().count() < 3 || !has_prefix(prefix) {
        bail!("{} does not appear to be a prefix", prefix.display());
    }
    if home.starts_with(prefix) || root.starts_with(prefix) || prefix.starts_with(canon(&ctx.steam)) {
        bail!("{} holds more than this game's prefix", prefix.display());
    }
    Ok(())
}

/// Delete a folder: moved out of sight first, so a half-deleted prefix is never left in its place.
fn delete_dir(p: &Path) -> Result<()> {
    let (Some(parent), Some(name)) = (p.parent(), p.file_name()) else { bail!("{} cannot be deleted", p.display()) };
    let gone = parent.join(format!(".{}.deleting-{}", name.to_string_lossy(), std::process::id()));
    fs::rename(p, &gone).with_context(|| format!("deleting {}", p.display()))?;
    // never follows links (a prefix's z: drive links to /)
    fs::remove_dir_all(&gone).with_context(|| format!("deleting {}", p.display()))
}

/// Take a game out of the library: its picture and logs go, and its prefix and backups too if
/// asked. Its own files stay (unless they're inside the prefix). Returns what couldn't be deleted.
pub fn remove(ctx: &Ctx, id: &str, delete_prefix: bool, delete_backups: bool) -> Result<Vec<String>> {
    let lib = Library::load(ctx);
    let g = lib.get(id).ok_or_else(|| anyhow!("{id} is not in the library"))?.clone();
    let (mut _lock, mut _busy) = (None, None);
    let prefix = canon(Path::new(&g.prefix));
    let delete_prefix = delete_prefix && !g.prefix.is_empty() && has_prefix(&prefix);
    if delete_prefix || delete_backups {
        _lock = Some(BackupLock::take(ctx)?);
        _busy = Some(Busy::claim(id)?);
        if is_running(id) {
            bail!("{} is running: close it first", g.name);
        }
    }
    // Everything is checked before anything is changed.
    if delete_prefix {
        let users = prefix_users(ctx, &lib, id, &prefix);
        if !users.is_empty() {
            bail!("{}'s prefix is also used by {}, so it cannot be deleted", g.name, users.join(", "));
        }
        deletable_prefix(ctx, &lib, &prefix)?;
    }
    if !delete_backups {
        note_backup_of(ctx, &lib.prefs, &g);
    }
    {
        let _w = write_lock();
        let mut lib = Library::load(ctx);
        let n = lib.games.len();
        lib.games.retain(|x| x.id != id);
        if lib.games.len() == n {
            bail!("{id} is not in the library");
        }
        lib.save(ctx)?;
    }
    let mut problems = Vec::new();
    if Path::new(&g.cover).starts_with(covers_dir(ctx)) {
        let _ = fs::remove_file(&g.cover);
    }
    let logs = ctx.state_dir().join("logs");
    let _ = fs::remove_file(logs.join(format!("{id}.log")));
    let _ = fs::remove_file(logs.join(format!("{id}-install.log")));
    if delete_backups {
        for b in backups(ctx, id) {
            if let Err(e) = remove_backup(Path::new(&b.file)) {
                problems.push(format!("could not delete the backup {}: {e}", b.file));
            }
        }
        // the folders go (with the note of which game they were of) only if nothing else is in them
        for d in [backup_dir(ctx, &lib.prefs, id), scheduled_root(ctx, &lib.prefs).join(safe_id(id))] {
            if list_backups(&d, false).is_empty() {
                let _ = fs::remove_file(d.join(BACKUP_OF));
            }
            let _ = fs::remove_dir(&d);
        }
    }
    if delete_prefix && let Err(e) = delete_dir(&prefix) {
        problems.push(format!("{e:#}"));
    }
    Ok(problems)
}

fn covers_dir(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".local/share/proton-manager/covers")
}

/// Tidy what Proton Manager keeps for itself: pictures and logs of games no longer in the library,
/// downloads left by an install that didn't finish, cache files older versions used. Backups and
/// prefixes are never touched.
pub fn prune(ctx: &Ctx) {
    const DAY: u64 = 86_400;
    let age = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map_or(0, |d| d.as_secs());
    let files = |d: &Path| -> Vec<PathBuf> { fs::read_dir(d).into_iter().flatten().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file()).collect() };
    let cache = crate::installer::cache_dir(ctx);
    for old in ["protondb.json", "upscalers.json", "upscalers-2.json", "upscalers-3.json"] {
        let _ = fs::remove_file(cache.join(old));
    }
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

// --- prefix backups ---------------------------------------------------------------------------
//
// A backup is a whole prefix in one compressed tar. Ones you make go beside the prefixes, in
// <prefix folder>/.backups/<game>/. Scheduled ones (and Back up all) go to the backup location
// you pick, else <prefix folder>/.backups/@scheduled/, one folder per game, keeping the newest few.

/// Games whose prefix is in use right now: being backed up or restored, or its game starting.
static PREFIX_BUSY: std::sync::LazyLock<std::sync::Mutex<HashSet<String>>> = std::sync::LazyLock::new(Default::default);

/// Holds a game's prefix for one backup, restore or start, so they can't overlap; let go when dropped.
pub struct Busy(String);

impl Busy {
    pub fn claim(id: &str) -> Result<Busy> {
        if !PREFIX_BUSY.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string()) {
            bail!("its prefix is busy being backed up or restored");
        }
        Ok(Busy(id.to_string()))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        PREFIX_BUSY.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

/// Held while backups are made, restored or deleted with their prefix, across processes (the
/// scheduled run is a process of its own): one at a time. Let go when dropped.
pub struct BackupLock(#[allow(dead_code)] fs::File);

impl BackupLock {
    pub fn take(ctx: &Ctx) -> Result<BackupLock> {
        use std::os::fd::AsRawFd;
        let dir = ctx.state_dir();
        fs::create_dir_all(&dir)?;
        let f = fs::File::options().create(true).truncate(false).write(true).open(dir.join("backups.lock"))?;
        // SAFETY: flock on a descriptor we own; released when the file is closed.
        if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            bail!("other backups are being made right now (a scheduled run, or Back up all): try again when they're done");
        }
        Ok(BackupLock(f))
    }
}

/// A backup of a game's prefix.
#[derive(Debug, Clone, Serialize)]
pub struct Backup {
    pub file: String,
    /// Bytes.
    pub size: u64,
    /// When it was started (Unix seconds).
    pub made: u64,
    /// Made by the schedule or Back up all (kept in the backup location, the newest few).
    pub scheduled: bool,
    /// Offered for a game being added: the game it's a backup of, and how it was matched to it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub game: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// The game's settings when it was made (backups made before Proton Manager kept them have none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<BackupSettings>,
}

/// A game's settings, kept beside each backup of its prefix (`<backup>.settings.json`, and its cover
/// as `<backup>.cover.<ext>`), so a restore can put them back as well.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSettings {
    pub env: Vec<(String, String)>,
    pub mangohud: bool,
    pub gamemode: bool,
    pub args: String,
    pub proton: String,
    /// The cover's file name beside the backup ("" when it had none).
    pub cover: String,
}

fn settings_file(archive: &Path) -> PathBuf {
    PathBuf::from(format!("{}.settings.json", archive.display()))
}

fn cover_files(archive: &Path) -> Vec<PathBuf> {
    ["png", "jpg", "webp"].iter().map(|e| PathBuf::from(format!("{}.cover.{e}", archive.display()))).collect()
}

/// Keep the game's settings and cover beside a backup just made.
fn save_backup_settings(archive: &Path, g: &LibGame) {
    let mut s =
        BackupSettings { env: g.env.clone(), mangohud: g.mangohud, gamemode: g.gamemode, args: g.args.clone(), proton: g.proton.clone(), cover: String::new() };
    if !g.cover.is_empty()
        && let Ok(bytes) = fs::read(&g.cover)
        && let Some(ext) = image_ext(&bytes)
    {
        let file = PathBuf::from(format!("{}.cover.{ext}", archive.display()));
        if write_atomic(&file, &bytes).is_ok() {
            s.cover = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        }
    }
    if let Ok(text) = serde_json::to_vec_pretty(&s) {
        let _ = write_atomic(&settings_file(archive), &text);
    }
}

/// The settings kept beside a backup, if any.
pub fn backup_settings_of(archive: &Path) -> Option<BackupSettings> {
    serde_json::from_str(&read_lossy(&settings_file(archive))?).ok()
}

/// Delete a backup with the settings and cover kept beside it.
fn remove_backup(archive: &Path) -> std::io::Result<()> {
    fs::remove_file(archive)?;
    let _ = fs::remove_file(settings_file(archive));
    for c in cover_files(archive) {
        let _ = fs::remove_file(c);
    }
    Ok(())
}

/// Put back the settings kept beside a backup: launch options, MangoHud and GameMode, arguments, its
/// Proton (when that build is still there) and its cover. Returns whether the backup had any.
/// `adding`: for a game being added, whose Proton and arguments were just chosen in the dialog
/// (its Proton is kept, and its arguments unless left empty).
pub fn restore_game_settings(ctx: &Ctx, id: &str, file: &str, adding: bool) -> Result<bool> {
    let f = backup_archive(file)?;
    let Some(s) = backup_settings_of(&f) else { return Ok(false) };
    let cover = (!s.cover.is_empty() && !s.cover.contains('/')).then(|| fs::read(f.with_file_name(&s.cover)).ok()).flatten();
    {
        let _w = write_lock();
        let mut lib = Library::load(ctx);
        let g = lib.get_mut(id).ok_or_else(|| anyhow!("{id} is not in the library"))?;
        g.env = s.env;
        g.mangohud = s.mangohud;
        g.gamemode = s.gamemode;
        if !adding || g.args.trim().is_empty() {
            g.args = s.args;
        }
        if !adding && !s.proton.is_empty() && Path::new(&s.proton).join("proton").is_file() {
            g.proton = s.proton;
        }
        lib.save(ctx)?;
    }
    if let Some(bytes) = cover {
        put_cover(ctx, id, &bytes, false)?;
    }
    Ok(true)
}

/// Which game a folder of backups is of, kept beside them (game.json), so a game added again
/// later is matched to them by its program, folder or Steam app, and not only its name.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupOf {
    pub name: String,
    pub exe: String,
    pub dir: String,
    pub steam_appid: String,
    pub steam_name: String,
}

const BACKUP_OF: &str = "game.json";

/// Note beside a game's backups which game they're of (where it has backups).
fn note_backup_of(ctx: &Ctx, prefs: &Prefs, g: &LibGame) {
    let of = BackupOf { name: g.name.clone(), exe: g.exe.clone(), dir: g.dir.clone(), steam_appid: g.steam_appid.clone(), steam_name: g.steam_name.clone() };
    let Ok(text) = serde_json::to_vec_pretty(&of) else { return };
    for d in [backup_dir(ctx, prefs, &g.id), scheduled_root(ctx, prefs).join(safe_id(&g.id))] {
        if d.is_dir() && read_lossy(&d.join(BACKUP_OF)).is_none_or(|t| t.as_bytes() != text.as_slice()) {
            let _ = write_atomic(&d.join(BACKUP_OF), &text);
        }
    }
}

pub fn safe_id(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

/// Where the backups you make of a game go: a hidden folder beside the prefixes (same drive, usually).
pub fn backup_dir(ctx: &Ctx, prefs: &Prefs, id: &str) -> PathBuf {
    prefix_root(ctx, prefs).join(".backups").join(safe_id(id))
}

/// Both folders a game's backups go in (made by hand, scheduled).
pub fn backup_dirs(ctx: &Ctx, prefs: &Prefs, id: &str) -> [PathBuf; 2] {
    [backup_dir(ctx, prefs, id), scheduled_root(ctx, prefs).join(safe_id(id))]
}

/// Where scheduled backups go: a folder in your backup location, else beside the prefixes.
pub fn scheduled_root(ctx: &Ctx, prefs: &Prefs) -> PathBuf {
    let loc = prefs.backup_location.trim();
    if loc.is_empty() { prefix_root(ctx, prefs).join(".backups/@scheduled") } else { Path::new(loc).join("Proton Manager backups") }
}

fn backup_info(p: &Path, scheduled: bool) -> Option<Backup> {
    let name = p.file_name()?.to_str()?;
    if name.starts_with('.') || !(name.ends_with(".tar.zst") || name.ends_with(".tar.gz")) {
        return None;
    }
    let m = fs::metadata(p).ok().filter(|m| m.is_file())?;
    let made = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some(Backup {
        file: p.to_string_lossy().into_owned(),
        size: m.len(),
        made,
        scheduled,
        game: String::new(),
        why: String::new(),
        settings: backup_settings_of(p),
    })
}

fn list_backups(dir: &Path, scheduled: bool) -> Vec<Backup> {
    let mut out: Vec<Backup> = fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()).filter_map(|e| backup_info(&e.path(), scheduled)).collect();
    out.sort_by(|a, b| b.made.cmp(&a.made).then_with(|| b.file.cmp(&a.file)));
    out
}

/// A game's prefix backups (yours and scheduled ones), newest first.
pub fn backups(ctx: &Ctx, id: &str) -> Vec<Backup> {
    let lib = Library::load(ctx);
    let mut out = list_backups(&backup_dir(ctx, &lib.prefs, id), false);
    out.extend(list_backups(&scheduled_root(ctx, &lib.prefs).join(safe_id(id)), true));
    out.sort_by(|a, b| b.made.cmp(&a.made).then_with(|| b.file.cmp(&a.file)));
    out
}

fn has_prefix(p: &Path) -> bool {
    p.join("drive_c").is_dir() || p.join("pfx/drive_c").is_dir()
}

/// The last line tar wrote to say what went wrong.
fn tar_error(out: &std::process::Output) -> String {
    let e = String::from_utf8_lossy(&out.stderr);
    e.lines().rev().find(|l| !l.trim().is_empty()).map(|l| l.trim().to_string()).unwrap_or_else(|| format!("tar ended with {}", out.status))
}

/// Has anything in this folder changed since then? Stops at the first change found; links aren't followed.
fn changed_since(dir: &Path, t: u64) -> bool {
    let newer = |m: &fs::Metadata| m.modified().ok().and_then(|x| x.duration_since(std::time::UNIX_EPOCH).ok()).is_none_or(|d| d.as_secs() >= t);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if newer(&m) {
                return true;
            }
            if m.is_dir() {
                stack.push(e.path());
            }
        }
    }
    false
}

/// Set to stop backing up: the backup under way is ended and no more are started.
static CANCEL_BACKUPS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The tar of each backup under way.
static BACKUP_TARS: std::sync::LazyLock<std::sync::Mutex<HashSet<u32>>> = std::sync::LazyLock::new(Default::default);

/// Stop the backups under way in this process (what they'd written is deleted).
pub fn cancel_backups() {
    CANCEL_BACKUPS.store(true, std::sync::atomic::Ordering::SeqCst);
    for pid in BACKUP_TARS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        // SAFETY: a signal to a child of ours that is still registered, so not yet reaped.
        unsafe { libc::kill(*pid as i32, libc::SIGTERM) };
    }
}

fn backups_cancelled() -> bool {
    CANCEL_BACKUPS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Back up a game's prefix (everything in it, a game installed inside included) into `dir`, as one
/// compressed file: zstd when it's installed (it is on Arch), else gzip. The game must be closed.
/// With `only_if_changed`, a prefix unchanged since the newest backup in `dir` is left (None).
fn backup_into(ctx: &Ctx, id: &str, dir: &Path, only_if_changed: bool) -> Result<Option<Backup>> {
    let lib = Library::load(ctx);
    let g = lib.get(id).ok_or_else(|| anyhow!("{id} is not in the library"))?;
    let prefix = canon(Path::new(&g.prefix));
    if g.prefix.is_empty() || !has_prefix(&prefix) {
        bail!("{} has no prefix to back up yet; it is created on the first launch", g.name);
    }
    // Claimed first: a game starting holds the claim until it's running, so it's seen below.
    let _busy = Busy::claim(id)?;
    if is_running(id) {
        bail!("{} is running: close it first, so the backup is whole", g.name);
    }
    let scheduled = dir != backup_dir(ctx, &lib.prefs, id);
    if only_if_changed
        && let Some(last) = list_backups(dir, scheduled).first()
        && !changed_since(&prefix, last.made)
    {
        note_backup_of(ctx, &lib.prefs, g);
        return Ok(None);
    }
    fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    if canon(dir).starts_with(&prefix) {
        bail!("the backup folder {} is inside the prefix itself", dir.display());
    }
    note_backup_of(ctx, &lib.prefs, g);
    let (prog, ext) = if which("zstd").is_some() { ("zstd -T0", "tar.zst") } else { ("gzip", "tar.gz") };
    let started = now();
    let stamp = crate::ctx::local_stamp(started);
    let file = (1..).map(|n| dir.join(if n == 1 { format!("{stamp}.{ext}") } else { format!("{stamp} ({n}).{ext}") })).find(|p| !p.exists()).unwrap();
    let part = dir.join(format!(".{}.part", file.file_name().unwrap().to_string_lossy()));
    let child = Command::new("tar")
        .arg("-I")
        .arg(prog)
        .arg("-cf")
        .arg(&part)
        .arg("-C")
        .arg(&prefix)
        .arg(".")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let out = child.and_then(|c| {
        let pid = c.id();
        BACKUP_TARS.lock().unwrap_or_else(|e| e.into_inner()).insert(pid);
        // Asked to stop just before this tar was registered.
        if backups_cancelled() {
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }
        let o = c.wait_with_output();
        BACKUP_TARS.lock().unwrap_or_else(|e| e.into_inner()).remove(&pid);
        o
    });
    match out {
        Ok(o) if o.status.success() => {}
        other => {
            let _ = fs::remove_file(&part);
            if backups_cancelled() {
                bail!("backing up {} was cancelled", g.name);
            }
            match other {
                Ok(o) => bail!("backing up {} failed: {}", g.name, tar_error(&o)),
                Err(e) => bail!("could not run tar: {e}"),
            }
        }
    }
    // Dated when it started: a file changed while it ran counts as changed since.
    if let Ok(f) = fs::File::options().write(true).open(&part) {
        let _ = f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(started));
    }
    fs::rename(&part, &file)?;
    save_backup_settings(&file, g);
    Ok(Some(backup_info(&file, scheduled).ok_or_else(|| anyhow!("the backup {} went missing", file.display()))?))
}

/// Back up a game's prefix now, beside the prefixes.
pub fn backup_prefix(ctx: &Ctx, id: &str) -> Result<Backup> {
    let _lock = BackupLock::take(ctx)?;
    CANCEL_BACKUPS.store(false, std::sync::atomic::Ordering::SeqCst);
    let lib = Library::load(ctx);
    backup_into(ctx, id, &backup_dir(ctx, &lib.prefs, id), false)?.ok_or_else(|| anyhow!("nothing was backed up"))
}

/// What backing up every game did.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupRun {
    /// When it ran (Unix seconds).
    pub at: u64,
    pub made: usize,
    /// Bytes written.
    pub size: u64,
    /// Games left as they were since their last backup.
    pub unchanged: usize,
    /// Games not backed up, and why.
    pub skipped: Vec<String>,
    pub failed: Vec<String>,
    pub cancelled: bool,
    /// Why nothing could be done at all (the backup location isn't there…).
    pub error: String,
}

fn last_run_file(ctx: &Ctx) -> PathBuf {
    ctx.state_dir().join("backup-run.json")
}

/// The last scheduled run (or Back up all).
pub fn last_backup_run(ctx: &Ctx) -> Option<BackupRun> {
    serde_json::from_str(&read_lossy(&last_run_file(ctx))?).ok()
}

/// Back up every game with a prefix into the backup location, one at a time, skipping ones
/// unchanged since their last backup there, then keep only the newest few of each.
/// `progress` hears (done, total, game). Used by the schedule and by Back up all.
pub fn backup_all(ctx: &Ctx, progress: &dyn Fn(usize, usize, &str)) -> BackupRun {
    let mut out = BackupRun { at: now(), ..Default::default() };
    let lib = Library::load(ctx);
    let loc = lib.prefs.backup_location.trim();
    if !loc.is_empty() && !Path::new(loc).is_dir() {
        // Not made here: on a drive that isn't plugged in, that would fill the disk under it.
        out.error = format!("the backup location {loc} does not exist (check that its drive is connected)");
    }
    let lock = if out.error.is_empty() { BackupLock::take(ctx).map_err(|e| out.error = format!("{e:#}")).ok() } else { None };
    if lock.is_some() {
        CANCEL_BACKUPS.store(false, std::sync::atomic::Ordering::SeqCst);
        let root = scheduled_root(ctx, &lib.prefs);
        let keep = lib.prefs.backup_keep.clamp(1, 50) as usize;
        let games: Vec<&LibGame> = lib.games.iter().filter(|g| !g.prefix.is_empty() && has_prefix(Path::new(&g.prefix))).collect();
        // Games sharing a prefix (kept where another launcher has it) need it backed up only once.
        let mut seen = HashSet::new();
        for (i, g) in games.iter().enumerate() {
            if backups_cancelled() {
                out.cancelled = true;
                break;
            }
            progress(i, games.len(), &g.name);
            if !seen.insert(canon(Path::new(&g.prefix))) {
                out.skipped.push(format!("{} (its prefix is another game's, backed up already)", g.name));
                continue;
            }
            if is_running(&g.id) {
                out.skipped.push(format!("{} (running)", g.name));
                continue;
            }
            let dir = root.join(safe_id(&g.id));
            match backup_into(ctx, &g.id, &dir, true) {
                Ok(Some(b)) => {
                    out.made += 1;
                    out.size += b.size;
                    for old in list_backups(&dir, true).iter().skip(keep) {
                        let _ = remove_backup(Path::new(&old.file));
                    }
                }
                Ok(None) => out.unchanged += 1,
                Err(_) if backups_cancelled() => {
                    out.cancelled = true;
                    break;
                }
                Err(e) => out.failed.push(format!("{e:#}")),
            }
        }
        progress(games.len(), games.len(), "");
    }
    drop(lock);
    if let Ok(t) = serde_json::to_vec_pretty(&out) {
        let _ = fs::create_dir_all(ctx.state_dir());
        let _ = write_atomic(&last_run_file(ctx), &t);
    }
    out
}

/// One of this game's backups (and nothing else): its file, checked.
fn own_backup(ctx: &Ctx, lib: &Library, id: &str, file: &str) -> Result<PathBuf> {
    let f = fs::canonicalize(file).with_context(|| format!("{file} does not exist"))?;
    let mine = [backup_dir(ctx, &lib.prefs, id), scheduled_root(ctx, &lib.prefs).join(safe_id(id))].iter().any(|d| f.parent() == Some(canon(d).as_path()));
    if !mine || backup_info(&f, false).is_none() {
        bail!("{file} is not one of this game's backups");
    }
    Ok(f)
}

/// A backup archive to restore from: one of a game's own, or one you keep elsewhere.
fn backup_archive(file: &str) -> Result<PathBuf> {
    let f = fs::canonicalize(file).with_context(|| format!("{file} does not exist"))?;
    let name = f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !f.is_file() || ![".tar.zst", ".tar.gz", ".tgz", ".tar.xz", ".tar"].iter().any(|e| name.ends_with(e)) {
        bail!("{file} is not a prefix backup (a .tar.zst or .tar.gz file)");
    }
    Ok(f)
}

/// Put a backup back: the prefix is replaced by the one in the backup. It's unpacked beside the
/// prefix first and swapped in only once that worked, so a failed restore leaves it as it was.
pub fn restore_prefix(ctx: &Ctx, id: &str, file: &str) -> Result<()> {
    let lib = Library::load(ctx);
    let g = lib.get(id).ok_or_else(|| anyhow!("{id} is not in the library"))?;
    let file = backup_archive(file)?;
    if g.prefix.is_empty() {
        bail!("{} has no prefix folder set", g.name);
    }
    let _lock = BackupLock::take(ctx)?;
    let _busy = Busy::claim(id)?;
    if is_running(id) {
        bail!("{} is running: close it first", g.name);
    }
    let prefix = PathBuf::from(&g.prefix);
    let (Some(parent), Some(name)) = (prefix.parent(), prefix.file_name().map(|n| n.to_string_lossy().into_owned())) else {
        bail!("{} is not a prefix folder that can be replaced", prefix.display());
    };
    fs::create_dir_all(parent)?;
    let pid = std::process::id();
    let tmp = parent.join(format!(".{name}.restoring-{pid}"));
    let old = parent.join(format!(".{name}.replaced-{pid}"));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir(&tmp).with_context(|| format!("making {}", tmp.display()))?;
    // tar recognises the compression itself.
    let out = Command::new("tar").arg("-xpf").arg(&file).arg("--no-same-owner").arg("-C").arg(&tmp).stdin(Stdio::null()).stdout(Stdio::null()).output();
    let unpacked = match out {
        Ok(o) if o.status.success() => has_prefix(&tmp).then_some(()).ok_or_else(|| anyhow!("that backup has no prefix in it")),
        Ok(o) => Err(anyhow!("unpacking the backup failed: {}", tar_error(&o))),
        Err(e) => Err(anyhow!("could not run tar: {e}")),
    };
    if let Err(e) = unpacked {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let had = fs::symlink_metadata(&prefix).is_ok();
    if had && let Err(e) = fs::rename(&prefix, &old) {
        let _ = fs::remove_dir_all(&tmp);
        bail!("could not move the current prefix aside: {e}");
    }
    if let Err(e) = fs::rename(&tmp, &prefix) {
        if had {
            let _ = fs::rename(&old, &prefix);
        }
        let _ = fs::remove_dir_all(&tmp);
        bail!("could not move the restored prefix into place: {e}");
    }
    if had {
        // A symlink is removed itself, never followed.
        let _ = fs::remove_dir_all(&old).or_else(|_| fs::remove_file(&old));
    }
    Ok(())
}

pub fn delete_backup(ctx: &Ctx, id: &str, file: &str) -> Result<()> {
    let lib = Library::load(ctx);
    let f = own_backup(ctx, &lib, id, file)?;
    remove_backup(&f).with_context(|| format!("deleting {}", f.display()))
}

/// Check and save how backups are scheduled. The location, when set, must be a folder that's there
/// (a drive that's plugged in), and not inside a prefix.
pub fn set_backup_prefs(ctx: &Ctx, schedule: &str, keep: u32, location: &str) -> Result<()> {
    if !["off", "daily", "weekly", "monthly"].contains(&schedule) {
        bail!("unknown backup schedule {schedule:?}");
    }
    if !(1..=50).contains(&keep) {
        bail!("keep between 1 and 50 backups of each game");
    }
    let loc = location.trim();
    let _w = write_lock();
    let mut lib = Library::load(ctx);
    if !loc.is_empty() {
        let p = Path::new(loc);
        if !p.is_absolute() || !p.is_dir() {
            bail!("{loc} is not an existing folder");
        }
        let c = canon(p);
        if let Some(g) = lib.games.iter().find(|g| !g.prefix.is_empty() && c.starts_with(canon(Path::new(&g.prefix)))) {
            bail!("{loc} is inside {}'s prefix", g.name);
        }
    }
    lib.prefs.backup_schedule = schedule.to_string();
    lib.prefs.backup_keep = keep;
    lib.prefs.backup_location = loc.to_string();
    lib.save(ctx)
}

// --- adding games yourself ------------------------------------------------------------------------

/// A game to add by hand.
#[derive(Debug, Clone, Deserialize)]
pub struct NewGame {
    pub name: String,
    /// The game's program.
    pub exe: String,
    #[serde(default)]
    pub args: String,
    /// Proton build folder ("" for your default).
    #[serde(default)]
    pub proton: String,
    /// A prefix folder to use ("" for a new one in your prefix folder).
    #[serde(default)]
    pub prefix: String,
    /// A backup to make its new prefix from ("" for none): one left by a game of this name
    /// removed earlier, or a file of yours.
    #[serde(default)]
    pub restore: String,
    /// With a backup: also bring back the settings and cover kept beside it.
    #[serde(default)]
    pub restore_settings: bool,
}

/// Backups to offer for a game being added: those of games removed earlier that it matches, by
/// program, folder, Steam game or name, best match first.
pub fn backups_for_new(ctx: &Ctx, name: &str, exe: &str) -> Vec<Backup> {
    backups_matching(ctx, name, exe, &crate::protondb::steam_app)
}

/// How a game being added matches the game a folder of backups is of, best first: 5 the same
/// program, 4 a program in its folder, 3 a program of the same file name (moved or installed
/// again elsewhere), 2 the same Steam game, 1 the same name (editions, case and II/2 aside; its
/// folder's or program's name count too, so a game Steam doesn't have is still found), 0 none.
fn backup_match(of: &BackupOf, name: &str, exe: &str, steam: &mut dyn FnMut() -> Option<String>) -> (u8, &'static str) {
    use crate::protondb::{base_title, canon as words};
    let exe = exe.trim();
    let (new_exe, old_exe) = (Path::new(exe), Path::new(&of.exe));
    if !exe.is_empty() && !of.exe.is_empty() && canon(new_exe) == canon(old_exe) {
        return (5, "the same program");
    }
    if !exe.is_empty() && !of.dir.is_empty() && canon(new_exe).starts_with(canon(Path::new(&of.dir))) {
        return (4, "a program in the same game folder");
    }
    // A file or folder name that says which game it is (not "Game.exe", "Launcher.exe" or "bin").
    let telling = |n: &str| {
        let w = words(n);
        const GENERIC: &[&str] = &[
            "game", "launcher", "start", "play", "main", "app", "client", "setup", "bin", "binaries", "win64", "win32", "x64", "x86", "shipping", "release",
            "retail",
        ];
        (w.len() >= 4 && !GENERIC.contains(&w.as_str())).then_some(w)
    };
    let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if let (Some(a), Some(b)) = (telling(&stem(new_exe)), telling(&stem(old_exe)))
        && a == b
        && new_exe.extension().map(|x| x.to_ascii_lowercase()) == old_exe.extension().map(|x| x.to_ascii_lowercase())
    {
        return (3, "the program's file name");
    }
    let title = |n: &str| base_title(&words(n));
    let folder = Path::new(&of.dir).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let new_names: Vec<String> = [name.to_string(), stem(new_exe)].iter().filter(|n| telling(n).is_some()).map(|n| title(n)).collect();
    let old_names = [(&of.name, "the name"), (&of.steam_name, "the Steam name"), (&folder, "the game folder's name"), (&stem(old_exe), "the program's name")];
    if let Some((_, why)) = old_names.iter().find(|(n, _)| telling(n).is_some() && new_names.contains(&title(n))) {
        return (1, why);
    }
    if !of.steam_appid.is_empty() && of.steam_appid != "-" && !name.trim().is_empty() && steam().is_some_and(|a| a == of.steam_appid) {
        return (2, "the Steam game");
    }
    (0, "")
}

/// Backups of games no longer in the library that match one being added, best match first.
fn backups_matching(ctx: &Ctx, name: &str, exe: &str, steam_app: &dyn Fn(&str) -> Option<String>) -> Vec<Backup> {
    let lib = Library::load(ctx);
    let in_lib: HashSet<String> = lib.games.iter().map(|g| safe_id(&g.id)).collect();
    // the Steam store is asked at most once, and only if a backup is of a Steam game
    let mut steam_cache: Option<Option<String>> = None;
    let mut steam = || steam_cache.get_or_insert_with(|| steam_app(name.trim())).clone();
    let mut found: Vec<(u8, Backup)> = Vec::new();
    for (root, scheduled) in [(prefix_root(ctx, &lib.prefs).join(".backups"), false), (scheduled_root(ctx, &lib.prefs), true)] {
        for e in fs::read_dir(&root).into_iter().flatten().flatten() {
            let id = e.file_name().to_string_lossy().into_owned();
            if id.starts_with('@') || id.starts_with('.') || in_lib.contains(&id) || !e.path().is_dir() {
                continue;
            }
            // backups from before game.json: the folder's name is the game's id, from its name
            let of = read_lossy(&e.path().join(BACKUP_OF))
                .and_then(|t| serde_json::from_str::<BackupOf>(&t).ok())
                .unwrap_or_else(|| BackupOf { name: id.replace('-', " "), ..Default::default() });
            let (score, why) = backup_match(&of, name, exe, &mut steam);
            if score == 0 {
                continue;
            }
            for mut b in list_backups(&e.path(), scheduled) {
                b.game = of.name.clone();
                b.why = why.into();
                found.push((score, b));
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.made.cmp(&a.1.made)).then_with(|| b.1.file.cmp(&a.1.file)));
    found.into_iter().map(|(_, b)| b).collect()
}

/// Put a game in the library. Returns it, and whether its prefix still has to be created.
pub fn add(ctx: &Ctx, n: &NewGame) -> Result<(LibGame, bool)> {
    let name = n.name.trim();
    if name.is_empty() {
        bail!("give the game a name");
    }
    if !Path::new(&n.exe).is_file() {
        bail!("{} is not a file", n.exe);
    }
    let _w = write_lock();
    let mut lib = Library::load(ctx);
    let id = id_for(name, &lib);
    // A backup to restore goes into a new prefix.
    if !n.restore.is_empty() {
        if !n.prefix.trim().is_empty() {
            bail!("a backup is restored into a new prefix, not an existing one");
        }
        backup_archive(&n.restore)?;
    }
    let taken: HashSet<PathBuf> = lib.games.iter().map(|g| canon(Path::new(&g.prefix))).collect();
    let prefix = if n.prefix.trim().is_empty() {
        unique_dir(&prefix_root(ctx, &lib.prefs), name, &taken)
    } else {
        let p = PathBuf::from(n.prefix.trim());
        if taken.contains(&canon(&p)) {
            let other = lib.games.iter().find(|g| canon(Path::new(&g.prefix)) == canon(&p)).map(|g| g.name.clone()).unwrap_or_default();
            bail!("{other} already uses that prefix: every game needs one of its own");
        }
        p
    };
    fs::create_dir_all(&prefix).with_context(|| format!("creating {}", prefix.display()))?;
    // (a prefix about to be restored isn't set up from scratch)
    let fresh = n.restore.is_empty() && !prefix.join("drive_c").is_dir() && !prefix.join("pfx/drive_c").is_dir();
    let proton = if n.proton.is_empty() { default_proton(ctx, &lib.prefs) } else { prefer_steam(ctx, &n.proton) };
    if proton.is_empty() || !Path::new(&proton).join("proton").is_file() {
        bail!("there's no Proton build to run it with: install one on the Install page first");
    }
    let exe_dir = Path::new(&n.exe).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let g = LibGame {
        id,
        name: name.to_string(),
        exe: n.exe.clone(),
        args: n.args.clone(),
        dir: exe_dir,
        prefix: prefix.to_string_lossy().into_owned(),
        proton,
        added: now(),
        ..Default::default()
    };
    lib.games.push(g.clone());
    lib.prefs.setup_done = true;
    lib.save(ctx)?;
    Ok((g, fresh))
}

// --- launching ----------------------------------------------------------------------------------

/// Split launch arguments like a shell would (quotes and backslashes), without running one.
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut any = false;
    let mut q: Option<char> = None;
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match (q, c) {
            (Some(qc), c) if c == qc => q = None,
            (Some('"'), '\\') => {
                if let Some(n) = it.next() {
                    cur.push(n);
                }
            }
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                q = Some(c);
                any = true;
            }
            (None, '\\') => {
                if let Some(n) = it.next() {
                    cur.push(n);
                    any = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn which(cmd: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(cmd)).find(|f| f.is_file()))
}

/// The command that runs a library game: [gamemoderun] umu-run <exe> <args>, with its prefix,
/// Proton and settings in the environment.
pub fn command(ctx: &Ctx, g: &LibGame) -> Result<Command> {
    if g.exe.is_empty() {
        bail!("{} has no executable set; choose one in its settings", g.name);
    }
    run_command(ctx, g, &g.exe, &split_args(&g.args), &g.id)
}

/// A Linux path as Wine sees it: Z: is /.
pub fn windows_path(p: &str) -> String {
    format!("Z:{}", p.replace('/', "\\"))
}

/// Set on every process a game starts, so Stop can find them all.
pub const GAME_VAR: &str = "PROTON_MANAGER_GAME";

/// Installers run in a prefix of their own, shared by all of them and kept beside the games'
/// (hidden): you install the game where you like, then add it as a game you have.
pub fn installer_prefix(ctx: &Ctx, prefs: &Prefs) -> PathBuf {
    prefix_root(ctx, prefs).join(".installers")
}

/// What runs an installer: .msi packages go through Windows Installer, which wants a Windows path.
fn installer_args(installer: &str) -> (String, Vec<String>) {
    if installer.to_lowercase().ends_with(".msi") {
        ("msiexec".into(), vec!["/i".into(), windows_path(installer)])
    } else {
        (installer.to_string(), Vec::new())
    }
}

/// The command that runs an installer of yours (setup.exe, .msi) with your default Proton.
pub fn installer_command(ctx: &Ctx, installer: &str) -> Result<Command> {
    if !Path::new(installer).is_file() {
        bail!("{installer} is not a file");
    }
    let lib = Library::load(ctx);
    let proton = default_proton(ctx, &lib.prefs);
    if proton.is_empty() || !Path::new(&proton).join("proton").is_file() {
        bail!("there's no Proton build to run it with: install one on the Install page first");
    }
    let g = LibGame {
        id: "@installer".into(),
        name: "The installer".into(),
        prefix: installer_prefix(ctx, &lib.prefs).to_string_lossy().into_owned(),
        proton,
        ..Default::default()
    };
    let (exe, args) = installer_args(installer);
    let mut cmd = run_command(ctx, &g, &exe, &args, "installer")?;
    if let Some(d) = Path::new(installer).parent() {
        cmd.current_dir(d);
    }
    Ok(cmd)
}

/// The folder a game keeps its own Mesa shader cache in (Settings::own_shader_cache): outside its
/// prefix, so backups don't carry gigabytes of shaders.
pub fn shader_cache_dir(ctx: &Ctx, id: &str) -> PathBuf {
    let name: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
    ctx.home.join(".cache/proton-manager/shadercache").join(name)
}

/// The variables that give a game its own Mesa shader cache, when Settings::own_shader_cache is on: its
/// folder, in Mesa's single-file form, which has no size limit (MESA_SHADER_CACHE_MAX_SIZE is the
/// shared folder's, where one big game pushes out another's shaders). None for an installer or a game
/// that names its own folder; MESA_DISK_CACHE_SINGLE_FILE only when the game picks no cache form itself.
/// SCSKiller gets them too (others::list_for_scskiller), so it compiles into the folder the game reads.
pub fn own_cache_env(ctx: &Ctx, settings: &crate::ctx::Settings, id: &str, env: &[(String, String)]) -> Vec<(String, String)> {
    if !settings.own_shader_cache || id.is_empty() || id.starts_with('@') || env.iter().any(|(k, _)| k == "MESA_SHADER_CACHE_DIR") {
        return Vec::new();
    }
    let mut v = vec![("MESA_SHADER_CACHE_DIR".to_string(), shader_cache_dir(ctx, id).to_string_lossy().into_owned())];
    if !env.iter().any(|(k, _)| k.starts_with("MESA_DISK_CACHE_")) {
        v.push(("MESA_DISK_CACHE_SINGLE_FILE".into(), "1".into()));
    }
    v
}

fn run_command(ctx: &Ctx, g: &LibGame, exe: &str, args: &[String], log_name: &str) -> Result<Command> {
    if g.proton.is_empty() || !Path::new(&g.proton).join("proton").is_file() {
        bail!("{} has no Proton build: pick one in Game settings", g.name);
    }
    if exe != "msiexec" && !Path::new(exe).is_file() {
        bail!("{exe} no longer exists");
    }
    let umu = which("umu-run").ok_or_else(|| anyhow!("umu-run is not installed (pacman -S umu-launcher)"))?;
    // GameMode: Proton Manager registers the game with gamemoded itself (launched.rs), as gamemoderun's
    // library can't reach it from inside the runtime container; gamemoderun only when that can't be done
    let mut cmd = if g.gamemode && !crate::launched::gamemode_available() && which("gamemoderun").is_some() {
        let mut c = Command::new("gamemoderun");
        c.arg(&umu);
        c
    } else {
        Command::new(&umu)
    };
    cmd.arg(exe).args(args);
    fs::create_dir_all(&g.prefix)?;
    cmd.env("WINEPREFIX", &g.prefix)
        .env("PROTONPATH", &g.proton)
        .env("GAMEID", "umu-0")
        .env("STORE", "none")
        .env("PROTON_VERB", "waitforexitandrun")
        .env(GAME_VAR, &g.id);
    // what SCSKiller knows the game by (others::list_for_scskiller); installers aren't games
    if !g.id.starts_with('@') {
        cmd.env("FAUGUSID", crate::others::faugus_id(&g.id));
    }
    if g.mangohud {
        cmd.env("MANGOHUD", "1");
    }
    for (k, v) in own_cache_env(ctx, &crate::ctx::Settings::load(ctx), &g.id, &g.env) {
        // Mesa keeps no cache in a folder that isn't there
        if k == "MESA_SHADER_CACHE_DIR" {
            fs::create_dir_all(&v)?;
        }
        cmd.env(k, v);
    }
    for (k, v) in &g.env {
        cmd.env(k, v);
    }
    if let Some(d) = Path::new(exe).parent().filter(|d| !d.as_os_str().is_empty()) {
        cmd.current_dir(d);
    }
    let logs = ctx.state_dir().join("logs");
    fs::create_dir_all(&logs)?;
    let log = fs::File::create(logs.join(format!("{log_name}.log")))?;
    cmd.stdout(Stdio::from(log.try_clone()?)).stderr(Stdio::from(log)).stdin(Stdio::null());
    // Its own process group, so Stop reaches everything it starts.
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    Ok(cmd)
}

/// Processes started for this game (they carry its id in their environment).
fn game_pids(id: &str) -> Vec<i32> {
    let want = format!("{GAME_VAR}={id}");
    let me = std::process::id() as i32;
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_string_lossy().parse::<i32>().ok())
        .filter(|&pid| pid != me)
        .filter(|pid| fs::read(format!("/proc/{pid}/environ")).is_ok_and(|env| env.split(|b| *b == 0).any(|v| v == want.as_bytes())))
        .collect()
}

/// Is anything this game started still running?
pub fn is_running(id: &str) -> bool {
    !game_pids(id).is_empty()
}

/// A game still running from before Proton Manager last started.
#[derive(Debug, Clone, PartialEq)]
pub struct StillRunning {
    pub id: String,
    /// When its oldest process started (Unix seconds).
    pub started: u64,
    /// Its process group, when one of its own processes leads it (else 0: Stop signals each process).
    pub group: i32,
}

/// A process's group and start time (Unix seconds), from /proc/<pid>/stat.
fn proc_stat(pid: i32, boot: u64, tick: u64) -> Option<(i32, u64)> {
    let s = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // After the command name (in parentheses, and it may hold spaces): state, ppid, pgrp, …, starttime (22nd).
    let f: Vec<&str> = s[s.rfind(')')? + 1..].split_whitespace().collect();
    Some((f.get(2)?.parse().ok()?, boot + f.get(19)?.parse::<u64>().ok()? / tick))
}

/// Games started earlier that are still running, found by the mark on their processes.
pub fn still_running() -> Vec<StillRunning> {
    let me = std::process::id() as i32;
    let mark = format!("{GAME_VAR}=");
    let procs: Vec<(i32, String)> = fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_string_lossy().parse::<i32>().ok())
        .filter(|&pid| pid != me)
        .filter_map(|pid| {
            let env = fs::read(format!("/proc/{pid}/environ")).ok()?;
            let id = env.split(|b| *b == 0).find_map(|v| v.strip_prefix(mark.as_bytes()))?;
            (!id.is_empty()).then(|| (pid, String::from_utf8_lossy(id).into_owned()))
        })
        .collect();
    if procs.is_empty() {
        return Vec::new();
    }
    let boot = fs::read_to_string("/proc/stat").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok())).unwrap_or(0);
    // SAFETY: sysconf only reads a system setting.
    let tick = (unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).max(1) as u64;
    let mut by: BTreeMap<&str, Vec<(i32, i32, u64)>> = BTreeMap::new();
    for (pid, id) in &procs {
        if let Some((group, started)) = proc_stat(*pid, boot, tick) {
            by.entry(id.as_str()).or_default().push((*pid, group, started));
        }
    }
    by.into_iter()
        .filter_map(|(id, ps)| {
            let oldest = ps.iter().min_by_key(|p| (p.2, p.0))?;
            let group = if ps.iter().any(|p| p.0 == oldest.1) { oldest.1 } else { 0 };
            Some(StillRunning { id: id.to_string(), started: oldest.2, group })
        })
        .collect()
}

/// Is anything in this process group still running? Processes that have ended but not been
/// reaped yet (zombies: where nothing reaps orphans, as in some containers) don't count.
fn group_running(group: i32) -> bool {
    fs::read_dir("/proc").into_iter().flatten().filter_map(|e| e.ok()).filter_map(|e| e.file_name().to_string_lossy().parse::<i32>().ok()).any(|pid| {
        let Ok(s) = fs::read_to_string(format!("/proc/{pid}/stat")) else { return false };
        // after the command name (in parentheses): state, ppid, pgrp
        let f: Vec<&str> = s.get(s.rfind(')').map_or(0, |i| i + 1)..).unwrap_or("").split_whitespace().collect();
        f.get(2).and_then(|g| g.parse::<i32>().ok()) == Some(group) && f.first().is_some_and(|st| *st != "Z" && *st != "X")
    })
}

/// Stop a running game: ask everything it started to close, then end what's left after 5 seconds.
pub fn stop(id: &str, group: Option<i32>) {
    let signal_all = |sig: i32| {
        if let Some(g) = group.filter(|g| *g > 1) {
            unsafe { libc::kill(-g, sig) };
        }
        for pid in game_pids(id) {
            unsafe { libc::kill(pid, sig) };
        }
    };
    signal_all(libc::SIGTERM);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if game_pids(id).is_empty() && group.is_none_or(|g| !group_running(g)) {
            return;
        }
    }
    signal_all(libc::SIGKILL);
}

/// Note a finished session.
/// A session this long (seconds) or more counts as the game running properly.
pub const RAN_PROPERLY: u64 = 60;

/// A game that ended this soon after starting on an auto-updated build that moved to a new release
/// since it last ran: the build it runs on and the release it last ran properly on ("" not known).
pub fn suspect_update(ctx: &Ctx, id: &str, started: u64, ended: u64, played_before: u64) -> Option<(String, String, String)> {
    if ended.saturating_sub(started) >= RAN_PROPERLY || played_before == 0 {
        return None;
    }
    let g = Library::load(ctx).get(id)?.clone();
    let dir = Path::new(&g.proton);
    let b = crate::installer::identify(dir);
    if !b.latest || b.source.is_none() || b.tag.is_empty() || b.tag == g.proton_tag {
        return None;
    }
    (crate::installer::installed_at(dir)? > played_before).then(|| (g.proton.clone(), b.tag, g.proton_tag))
}

pub fn record_play(ctx: &Ctx, id: &str, started: u64, ended: u64) -> Result<()> {
    let _w = write_lock();
    let mut lib = Library::load(ctx);
    if let Some(g) = lib.get_mut(id) {
        g.last_played = started;
        g.playtime += ended.saturating_sub(started);
        if ended.saturating_sub(started) >= crate::library::RAN_PROPERLY {
            g.proton_tag = crate::installer::identify(Path::new(&g.proton)).tag;
        }
        lib.save(ctx)?;
    }
    Ok(())
}

/// Start a Steam game through the Steam client (which opens Steam first if it's closed).
pub fn steam_command(appid: &str) -> Result<Command> {
    steam_url(appid, "rungameid")
}

/// Open a game's store page in the Steam client.
pub fn steam_store_command(appid: &str) -> Result<Command> {
    steam_url(appid, "store")
}

fn steam_url(appid: &str, what: &str) -> Result<Command> {
    if appid.is_empty() || !appid.chars().all(|c| c.is_ascii_digit()) {
        bail!("{appid:?} is not a Steam app ID");
    }
    let url = format!("steam://{what}/{appid}");
    let mut cmd = if which("steam").is_some() {
        let mut c = Command::new("steam");
        c.arg(url);
        c
    } else {
        let mut c = Command::new("flatpak");
        c.args(["run", "com.valvesoftware.Steam", &url]);
        c
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(cmd)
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
        assert!(r.made == 0 && r.error.contains("does not exist") && !loc.exists(), "{r:?}");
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
