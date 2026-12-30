//! Starting, following and stopping Proton Manager's games, and running installers.

use super::*;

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

pub(super) fn which(cmd: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(cmd)).find(|f| f.is_file()))
}

/// The command that runs a library game: [gamemoderun] umu-run <exe> <args>, with its prefix,
/// Proton and settings in the environment.
pub fn command(ctx: &Ctx, g: &LibGame) -> Result<Command> {
    if g.exe.is_empty() {
        bail!("{} has no executable set. Choose one in its settings", g.name);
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
pub(super) fn installer_args(installer: &str) -> (String, Vec<String>) {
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
        bail!("no Proton build is installed. Install one on the Install page");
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
        bail!("{} has no Proton build. Choose one in Game settings", g.name);
    }
    if exe != "msiexec" && !Path::new(exe).is_file() {
        bail!("{exe} does not exist");
    }
    let umu = which("umu-run").ok_or_else(|| anyhow!("umu-run is not installed (pacman -S umu-launcher)"))?;
    // GameMode: Proton Manager registers the game with gamemoded itself (launched.rs), as gamemoderun's
    // library can't reach it from inside the runtime container; gamemoderun only when that can't be done
    let mut cmd = if g.gamemode && !crate::launched::gamemode_available() && which("gamemoderun").is_some() {
        let mut c = crate::program::command("gamemoderun");
        c.arg(&umu);
        c
    } else {
        crate::program::command(&umu)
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
pub(super) fn game_pids(id: &str) -> Vec<i32> {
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
        let mut c = crate::program::command("steam");
        c.arg(url);
        c
    } else {
        let mut c = crate::program::command("flatpak");
        c.args(["run", "com.valvesoftware.Steam", &url]);
        c
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(cmd)
}
