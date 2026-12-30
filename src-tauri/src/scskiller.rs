//! SCSKiller's window, started by Proton Manager with its add-on (scskiller-hook, a .NET startup
//! hook), so Proton Manager can ask the window to compile games: they go into SCSKiller's own queue,
//! as its "Compile now" puts them. SCSKiller's window takes no such request from another program on
//! Linux, and its command line runs a queue of its own that the window doesn't show. Without the
//! window running with the add-on, Proton Manager offers no compiling at all.

use crate::ctx::{Ctx, read_lossy};
use crate::games::Game;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

/// SCSKiller's window, as the sidebar shows it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Window {
    /// SCSKiller's program was found.
    pub installed: bool,
    pub running: bool,
    /// It runs with Proton Manager's add-on, which answers: compiling can be asked for.
    pub connected: bool,
    /// SCSKiller's version, as the add-on reads it.
    pub version: String,
    /// SCSKiller starts by itself at sign-in (its own entry), so without the add-on.
    pub autostarts: bool,
    /// The add-on to load into it is there.
    pub has_hook: bool,
    /// SCSKiller's compile queue, as the add-on reads it (connected only).
    pub queue: Option<Queue>,
}

/// SCSKiller's compile queue (its Queue page), its own plan checks left out.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Queue {
    pub running: bool,
    pub items: Vec<QueueItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QueueItem {
    /// SCSKiller's id for the game.
    pub id: String,
    /// Waiting, Indexing, Planning, Materializing, Warming, Merging, Paused, Done, Failed, Stopped, Saving, Finishing.
    pub stage: String,
    pub done: i64,
    pub total: i64,
    pub failed: i64,
}

/// SCSKiller's program: the AppImage its desktop entry or its rewarm service starts, else the usual place.
pub fn program(ctx: &Ctx) -> Option<PathBuf> {
    let exec = |file: PathBuf, key: &str| -> Option<PathBuf> {
        let text = read_lossy(&file)?;
        let line = text.lines().find(|l| l.starts_with(key))?;
        let rest = line[key.len()..].trim();
        let path = if let Some(r) = rest.strip_prefix('"') { r.split('"').next()? } else { rest.split_whitespace().next()? };
        Some(PathBuf::from(path)).filter(|p| p.is_file())
    };
    exec(ctx.home.join(".local/share/applications/com.BlueHeisenberg.SCSKiller.desktop"), "Exec=")
        .or_else(|| exec(ctx.home.join(".config/systemd/user/scskiller-rewarm.service"), "ExecStart="))
        .or_else(|| {
            std::fs::read_dir(ctx.home.join("Applications"))
                .ok()?
                .flatten()
                .map(|e| e.path())
                .find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("SCSKiller") && n.ends_with(".AppImage")))
        })
}

/// Where an AppImage keeps its add-on (tauri.appimage.json).
const IN_IMAGE: &str = "usr/lib/Proton Manager/scskiller-hook.dll";

/// The add-on for SCSKiller to load. SCSKiller may outlive an AppImage's mounted files, so it gets
/// a copy of theirs.
fn hook_to_load(ctx: &Ctx) -> Result<PathBuf> {
    let hook = hook().ok_or_else(|| anyhow!("the SCSKiller add-on (scskiller-hook.dll) is missing. Reinstall Proton Manager"))?;
    if !crate::program::app_dir().is_some_and(|dir| hook.starts_with(dir)) {
        return Ok(hook);
    }
    let copy = ctx.home.join(".local/share/proton-manager/scskiller-hook.dll");
    crate::ctx::write_atomic(&copy, &std::fs::read(&hook)?).context("copying the SCSKiller add-on")?;
    Ok(copy)
}

/// The add-on: in the AppImage, installed with the package, or a development build's, next to the
/// sources.
pub fn hook() -> Option<PathBuf> {
    [
        std::env::var_os("PM_SCSKILLER_HOOK").map(PathBuf::from),
        crate::program::app_dir().map(|dir| dir.join(IN_IMAGE)),
        Some(PathBuf::from("/usr/lib/proton-manager/scskiller-hook.dll")),
        Some(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../scskiller-hook/bin/Release/net8.0/scskiller-hook.dll"))),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.is_file())
}

/// SCSKiller's window process (its program is SCSKiller.Ui inside the AppImage), this user's.
fn window_pid() -> Option<u32> {
    let uid = unsafe { libc::getuid() };
    std::fs::read_dir("/proc").ok()?.flatten().find_map(|e| {
        let pid: u32 = e.file_name().to_str()?.parse().ok()?;
        let comm = read_lossy(&e.path().join("comm"))?;
        let mine = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(e.path()).ok()?) == uid;
        (comm.trim() == "SCSKiller.Ui" && mine).then_some(pid)
    })
}

fn socket(ctx: &Ctx) -> PathBuf {
    ctx.runtime_dir.join("proton-manager/scskiller.sock")
}

/// One request to the add-on, its one-line answer.
fn ask(ctx: &Ctx, line: &str) -> Result<String> {
    let mut s = UnixStream::connect(socket(ctx)).context("SCSKiller is running without the add-on")?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    s.set_write_timeout(Some(Duration::from_secs(3)))?;
    s.write_all(format!("{line}\n").as_bytes())?;
    let mut answer = String::new();
    BufReader::new(s).read_line(&mut answer)?;
    Ok(answer.trim().to_string())
}

pub fn window(ctx: &Ctx) -> Window {
    let installed = program(ctx).is_some();
    let running = window_pid().is_some();
    let version = if running { ask(ctx, "ping").ok().and_then(|a| a.strip_prefix("ok").map(|v| v.trim().to_string())) } else { None };
    let queue = if version.is_some() { ask(ctx, "queue").ok().and_then(|a| serde_json::from_str(a.strip_prefix("ok ")?).ok()) } else { None };
    Window {
        installed,
        running,
        queue,
        connected: version.is_some(),
        version: version.unwrap_or_default(),
        autostarts: ctx.home.join(".config/autostart/com.BlueHeisenberg.SCSKiller.desktop").is_file(),
        has_hook: hook().is_some(),
    }
}

/// Start SCSKiller in the tray with the add-on.
pub fn start(ctx: &Ctx) -> Result<()> {
    if window_pid().is_some() {
        bail!("SCSKiller is running already");
    }
    let exe = program(ctx).ok_or_else(|| anyhow!("SCSKiller is not installed"))?;
    let hook = hook_to_load(ctx)?;
    let mut cmd = crate::program::command(&exe);
    cmd.arg("--tray").env("DOTNET_STARTUP_HOOKS", &hook).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // its own session: it stays when Proton Manager quits
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn().with_context(|| format!("starting {}", exe.display()))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Quit SCSKiller (as SIGTERM asks a .NET program to) and start it again with the add-on. Refused
/// while it compiles.
pub fn restart(ctx: &Ctx) -> Result<()> {
    if !crate::others::scskiller_compiling().is_empty() {
        bail!("SCSKiller is compiling. Try again when it finishes");
    }
    if let Some(pid) = window_pid() {
        unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        let mut waited = 0;
        while window_pid().is_some() {
            if waited >= 200 {
                bail!("SCSKiller did not close. Quit it from its tray icon and try again");
            }
            std::thread::sleep(Duration::from_millis(100));
            waited += 1;
        }
    }
    start(ctx)
}

/// Ask the window to compile these games (SCSKiller's ids): its queue takes them and starts.
pub fn compile(ctx: &Ctx, keys: &[String]) -> Result<()> {
    if keys.is_empty() {
        bail!("there is nothing to compile");
    }
    match ask(ctx, &format!("compile {}", keys.join("|")))?.as_str() {
        "ok" => Ok(()),
        a => bail!("SCSKiller: {}", a.strip_prefix("error ").unwrap_or(a)),
    }
}

/// Stop SCSKiller's queue, as its Stop button does (the game compiling finishes its shaders in flight).
pub fn stop(ctx: &Ctx) -> Result<()> {
    match ask(ctx, "stop")?.as_str() {
        "ok" => Ok(()),
        a => bail!("SCSKiller: {}", a.strip_prefix("error ").unwrap_or(a)),
    }
}

/// The games to compile: one game only when SCSKiller says it needs it ("ready"); with `force`
/// every game SCSKiller knows, compiled or not (not those it can't compile).
pub fn pick(ctx: &Ctx, games: &[Game], force: bool) -> Vec<String> {
    let status = crate::others::scskiller_status(ctx, games);
    games
        .iter()
        .filter_map(|g| {
            let st = status.get(&format!("{}:{}", g.src, g.id))?;
            let wanted = if force { st.state != "unsupported" && st.state != "compiling" } else { st.state == "ready" };
            (wanted && !st.key.is_empty()).then(|| st.key.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_scskillers_program() {
        let t = tempfile::tempdir().unwrap();
        let ctx = Ctx::for_home(t.path());
        assert!(program(&ctx).is_none());
        let app = t.path().join("Apps/SCSKiller x.AppImage");
        std::fs::create_dir_all(app.parent().unwrap()).unwrap();
        std::fs::write(&app, "").unwrap();
        let d = t.path().join(".local/share/applications");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("com.BlueHeisenberg.SCSKiller.desktop"), format!("[Desktop Entry]\nExec=\"{}\" %U\n", app.display())).unwrap();
        assert_eq!(program(&ctx), Some(app));
    }

    #[test]
    fn talks_to_the_add_on() {
        let t = tempfile::tempdir().unwrap();
        let mut ctx = Ctx::for_home(t.path());
        ctx.runtime_dir = t.path().to_path_buf();
        assert!(compile(&ctx, &["steam:1".into()]).is_err(), "no add-on");
        std::fs::create_dir_all(t.path().join("proton-manager")).unwrap();
        let l = std::os::unix::net::UnixListener::bind(socket(&ctx)).unwrap();
        let srv = std::thread::spawn(move || {
            let mut got = Vec::new();
            for answer in ["ok", "error SCSKiller did not accept the request"] {
                let (s, _) = l.accept().unwrap();
                let mut line = String::new();
                BufReader::new(s.try_clone().unwrap()).read_line(&mut line).unwrap();
                got.push(line.trim().to_string());
                (&s).write_all(format!("{answer}\n").as_bytes()).unwrap();
            }
            got
        });
        compile(&ctx, &["steam:1".into(), "faugus:proton-manager.x".into()]).unwrap();
        let e = compile(&ctx, &["steam:2".into()]).unwrap_err().to_string();
        assert_eq!(e, "SCSKiller: SCSKiller did not accept the request");
        assert_eq!(srv.join().unwrap(), vec!["compile steam:1|faugus:proton-manager.x", "compile steam:2"]);
    }
}
