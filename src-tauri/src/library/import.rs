//! Importing games from Heroic, Lutris and Faugus, the default Proton for new games, and new prefixes.

use super::*;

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

pub(super) fn launcher_name(id: &str) -> &'static str {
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
    let out = crate::program::command("cp").arg("-a").arg("--reflink=auto").arg("--").arg(from).arg(to).output().context("running cp")?;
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
                bail!("{} is running. Close it before moving prefixes", launcher_name(l));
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
                note += &format!("Prefix kept in place. {} can still use it.", launcher_name(&c.launcher));
                cur.clone()
            }
            "move" => {
                move_dir(&cur, &dest)?;
                match c.launcher.as_str() {
                    "lutris" => crate::others::lutris_set_prefix(ctx, &c.id, &dest)?,
                    "faugus" => crate::others::faugus_set_prefix(ctx, &c.id, &dest)?,
                    _ => heroic_set_prefix(ctx, &c.id, &dest)?,
                }
                note += &format!("Prefix moved from {}. {} was updated to use it.", cur.display(), launcher_name(&c.launcher));
                dest
            }
            "copy" => {
                copy_dir(&cur, &dest)?;
                note += &format!("Prefix copied from {}. The original is unchanged.", cur.display());
                dest
            }
            "fresh" => {
                fs::create_dir_all(&dest)?;
                note += "A new prefix is created on first launch.";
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
            let mut c = crate::program::command(x);
            c.args(["-a", "-s", "-screen 0 1024x768x24"]).arg(&umu);
            c.env_remove("WAYLAND_DISPLAY").env("PROTON_ENABLE_WAYLAND", "0");
            c
        }
        None => crate::program::command(&umu),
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
    const LIMIT: u64 = 300;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(LIMIT);
    loop {
        match child.try_wait()? {
            Some(st) if st.success() => break,
            Some(st) => bail!("umu-run ended with {st}"),
            None if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(250)),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                bail!("creating the prefix timed out after {} minutes", LIMIT / 60);
            }
        }
    }
    if !Path::new(&g.prefix).join("drive_c").is_dir() {
        bail!("umu-run finished but {} has no drive_c", g.prefix);
    }
    Ok(())
}
