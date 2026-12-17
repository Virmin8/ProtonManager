//! Bring prefixes up to date after a Proton update: when a "Latest" build is replaced its wine.inf gets
//! a new timestamp, and every prefix that used it has to run `wineboot -u` before tools like SCSKiller
//! will touch it. This runs that update with the game's own Proton, exactly as a launch would.

use crate::builds;
use crate::ctx::{Ctx, Settings, which};
use crate::games::{self, Game, Target};
use serde::Serialize;
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct PlanItem {
    pub game: Game,
    pub state: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SyncResult {
    pub done: Vec<String>,
    pub failed: Vec<String>,
    pub skipped: Vec<String>,
    pub would: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Event {
    Log { line: String },
    Updating { src: String, id: String, name: String },
    Updated { src: String, id: String, name: String, secs: u64 },
    Failed { src: String, id: String, name: String, secs: u64, error: String },
}

pub struct Options<'a> {
    pub dry_run: bool,
    pub settle: Option<u64>,
    pub only: Option<HashSet<Target>>,
    pub on_event: &'a mut dyn FnMut(Event),
}

/// Every game a sync looks at (a custom Proton and a prefix), with its state.
pub fn plan(ctx: &Ctx, settle: u64) -> Vec<(Game, &'static str, Option<i64>)> {
    let active = games::active_prefixes();
    games::all(ctx)
        .into_iter()
        .filter(|g| !g.proton_dir.is_empty() && Path::new(&g.pfx).is_dir())
        .map(|g| {
            let (s, w) = games::prefix_state(&g, &active, settle);
            (g, s, w)
        })
        .collect()
}

/// The run lock shared with prefix_sync.py; None while another run holds it.
pub fn take_lock(ctx: &Ctx) -> Option<File> {
    let f = OpenOptions::new().create(true).write(true).truncate(false).open(ctx.runtime_dir.join("proton-prefix-sync.lock")).ok()?;
    let r = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if r == 0 { Some(f) } else { None }
}

pub fn notify(title: &str, body: &str, urgent: bool) {
    let _ = Command::new("notify-send")
        .args(["-a", "Proton Manager", "-i", "wine", "-u", if urgent { "critical" } else { "normal" }, title, body])
        .stderr(Stdio::null())
        .status();
}

/// Run `wineboot -u` in the game's prefix with its own Proton. True when the prefix is then current.
/// A game of Proton Manager's is set up through umu with no Steam folder (library::create_prefix), as
/// its own start and SCSKiller's Faugus launch record it.
pub fn update(ctx: &Ctx, g: &Game, want: i64, s: &Settings) -> (bool, String) {
    if g.src == "pm" {
        let Some(lg) = crate::library::Library::load(ctx).get(&g.id).cloned() else { return (false, format!("{} isn't in the library", g.name)) };
        let r = crate::library::create_prefix(ctx, &lg, s.hide_wineboot);
        let ok = games::read_ts(Path::new(&g.pfx)) == Some(want) && games::set_up_for(Path::new(&g.proton_dir), Path::new(&g.compat), true);
        return match r {
            Err(e) => (false, format!("{e:#}")),
            Ok(()) if !ok => (false, "Proton ran, but the prefix still isn't what it sets it up as".into()),
            Ok(()) => (true, String::new()),
        };
    }
    let mut cmd_line: Vec<String> =
        vec![Path::new(&g.proton_dir).join("proton").to_string_lossy().into_owned(), "waitforexitandrun".into(), "wineboot".into(), "-u".into()];
    let mut cmd_env: Vec<(String, String)> = vec![
        ("DISPLAY".into(), std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into())),
        ("XDG_RUNTIME_DIR".into(), ctx.runtime_dir.to_string_lossy().into_owned()),
        ("STEAM_COMPAT_CLIENT_INSTALL_PATH".into(), ctx.steam.to_string_lossy().into_owned()),
        ("STEAM_COMPAT_DATA_PATH".into(), g.compat.clone()),
        ("PROTONFIXES_DISABLE".into(), "1".into()),
        ("PROTON_LOG".into(), "0".into()),
    ];
    let mut remove = vec!["SteamAppId", "SteamGameId", "WINEPREFIX"];
    // No SteamAppId: with it Proton wraps the run in steam.exe, which can hang waiting on the client.
    if s.hide_wineboot
        && let Some(xvfb) = which("xvfb-run")
    {
        // Keep Wine off the real desktop: no Wayland, and X11 only on the virtual screen.
        remove.push("WAYLAND_DISPLAY");
        cmd_env.push(("PROTON_ENABLE_WAYLAND".into(), "0".into()));
        let mut c = vec![xvfb.to_string_lossy().into_owned(), "-a".into(), "-s".into(), "-screen 0 1024x768x24".into()];
        c.append(&mut cmd_line);
        cmd_line = c;
    }
    let mut cmd = Command::new(&cmd_line[0]);
    cmd.args(&cmd_line[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    for k in &remove {
        cmd.env_remove(k);
    }
    for (k, v) in &cmd_env {
        cmd.env(k, v);
    }
    let mut err = String::new();
    match cmd.spawn() {
        Err(e) => err = format!("could not start Proton: {e}"),
        Ok(mut child) => {
            // read stderr on a thread so a chatty Wine can't block on a full pipe
            let mut stderr = child.stderr.take();
            let reader = std::thread::spawn(move || {
                let mut s = String::new();
                if let Some(e) = stderr.as_mut() {
                    let _ = std::io::Read::read_to_string(e, &mut s);
                }
                s
            });
            let end = Instant::now() + Duration::from_secs(300);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(250)),
                    _ => {
                        let _ = Command::new(Path::new(&g.proton_dir).join("files/bin/wineserver")).arg("-k").env("WINEPREFIX", &g.pfx).status();
                        let _ = child.kill();
                        let _ = child.wait();
                        err = "timed out after 300s; stopped it".into();
                        break;
                    }
                }
            }
            let out = reader.join().unwrap_or_default();
            if err.is_empty() {
                err = out;
            }
        }
    }
    let ok = games::read_ts(Path::new(&g.pfx)) == Some(want) && games::set_up_for(Path::new(&g.proton_dir), Path::new(&g.compat), false);
    let tail: String = {
        let t = err.trim();
        let start = t.char_indices().rev().nth(599).map(|(i, _)| i).unwrap_or(0);
        t[start..].to_string()
    };
    (ok, tail)
}

/// Patch Wineland and put back build defaults (when on), then update every out-of-date prefix.
/// None when another run is in progress.
pub fn sync(ctx: &Ctx, opts: Options) -> Option<SyncResult> {
    let s = Settings::load(ctx);
    let settle = opts.settle.unwrap_or(s.settle);
    let emit = opts.on_event;
    macro_rules! log {
        ($e:expr) => {
            emit(Event::Log { line: $e })
        };
    }
    let Some(_lock) = take_lock(ctx) else {
        log!("another run is in progress; exiting".into());
        return None;
    };
    if s.hide_wineboot && which("xvfb-run").is_none() && !opts.dry_run {
        log!("xvfb-run not found: the wineboot window will show (install xorg-server-xvfb to hide it)".into());
    }
    if s.patch_wineland {
        builds::patch_wineland(ctx, opts.dry_run, &mut |l| emit(Event::Log { line: l }));
    }
    if !opts.dry_run {
        for l in builds::reapply_defaults(ctx, &s) {
            log!(l);
        }
    }
    let mut r = SyncResult::default();
    for (g, state, want) in plan(ctx, settle) {
        if let Some(only) = &opts.only
            && !only.contains(&Target { src: g.src.clone(), id: g.id.clone() })
        {
            continue;
        }
        match state {
            "ok" | "not-custom" | "no-prefix" => continue,
            "unpacking" => {
                r.skipped.push(format!("{} (Proton still unpacking)", g.name));
                continue;
            }
            "running" => {
                r.skipped.push(format!("{} (running)", g.name));
                continue;
            }
            _ => {}
        }
        let proton = Path::new(&g.proton_dir).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if opts.dry_run {
            log!(format!("would update {:6} {}  [{proton}]", g.src, g.name));
            r.would.push(g.name.clone());
            continue;
        }
        emit(Event::Updating { src: g.src.clone(), id: g.id.clone(), name: g.name.clone() });
        let t = Instant::now();
        let (ok, err) = update(ctx, &g, want.unwrap_or(0), &s);
        let secs = t.elapsed().as_secs();
        if ok {
            emit(Event::Log { line: format!("updated {:6} {}  ({secs}s)", g.src, g.name) });
            emit(Event::Updated { src: g.src.clone(), id: g.id.clone(), name: g.name.clone(), secs });
            r.done.push(g.name.clone());
            if s.notify {
                notify(&format!("{} updated", g.name), &format!("Prefix is ready for {proton}."), false);
            }
        } else {
            emit(Event::Log { line: format!("FAILED  {:6} {}  ({secs}s)\n    {}", g.src, g.name, err.replace('\n', "\n    ")) });
            emit(Event::Failed { src: g.src.clone(), id: g.id.clone(), name: g.name.clone(), secs, error: err });
            r.failed.push(g.name.clone());
            if s.notify {
                notify(
                    &format!("{}: prefix update failed", g.name),
                    &format!("Couldn't update it for {proton}. Details: journalctl --user -u proton-prefix-sync"),
                    true,
                );
            }
        }
    }
    for x in &r.skipped {
        log!(format!("skipped {x}"));
    }
    if r.done.is_empty() && r.failed.is_empty() && r.skipped.is_empty() && r.would.is_empty() {
        log!("all prefixes up to date".into());
    }
    Some(r)
}
