//! The background services: systemd user units that update prefixes after Proton changes, keep
//! Latest builds updated and run scheduled backups. They run the package's binary (/usr/bin); a
//! development build or an AppImage without the package runs itself.

use crate::ctx::{Ctx, read_lossy, subdirs, write_atomic};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::fs;
use std::path::PathBuf;

pub const SYNC_SERVICE: &str = "proton-manager-sync.service";
pub const SYNC_PATH: &str = "proton-manager-sync.path";
pub const SYNC_TIMER: &str = "proton-manager-sync.timer";
const UPDATE_SERVICE: &str = "proton-manager-update.service";
const UPDATE_TIMER: &str = "proton-manager-update.timer";

/// Installed from the pacman package (/usr/bin/proton-manager).
pub fn packaged(ctx: &Ctx) -> bool {
    ctx.package_bin.is_file()
}

/// What the services run, for ExecStart=: the package's binary when it's installed, else this one.
fn service_exe(ctx: &Ctx) -> String {
    if packaged(ctx) {
        return ctx.package_bin.to_string_lossy().into_owned();
    }
    crate::program::exec_start(&crate::program::this().unwrap_or_else(|_| ctx.package_bin.clone()))
}

pub fn unit_dir(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".config/systemd/user")
}

pub(crate) fn systemctl(args: &[&str]) -> Result<String> {
    let out = crate::program::command("systemctl").arg("--user").args(args).output().context("running systemctl")?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[derive(Debug, Clone, Serialize)]
pub struct UnitState {
    pub name: String,
    pub enabled: String,
    pub active: String,
    /// A timer's interval as its unit file sets it ("every 6 hours", "weekly"); "" for other units.
    pub every: String,
}

/// How often a timer unit runs, from its OnUnitActiveSec= or OnCalendar= line, for people.
fn every(unit: &str) -> String {
    for line in unit.lines().map(str::trim) {
        if let Some(v) = line.strip_prefix("OnCalendar=") {
            return v.trim().to_string();
        }
        if let Some(v) = line.strip_prefix("OnUnitActiveSec=") {
            let v = v.trim();
            let split = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
            let (n, unit) = v.split_at(split);
            let n: u64 = n.parse().unwrap_or(0);
            let word = match unit.trim() {
                "h" | "hr" | "hour" | "hours" => "hour",
                "min" | "m" | "minute" | "minutes" => "minute",
                "d" | "day" | "days" => "day",
                "s" | "sec" | "" => "second",
                _ => return format!("every {v}"),
            };
            return if n == 1 { format!("every {word}") } else { format!("every {n} {word}s") };
        }
    }
    String::new()
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    /// Every unit file is in place and current (it runs this installation's binary).
    pub set_up: bool,
    pub units: Vec<UnitState>,
}

/// The units that can be switched on and off.
pub const UNITS: [&str; 3] = [SYNC_PATH, SYNC_TIMER, UPDATE_TIMER];

pub fn status(ctx: &Ctx) -> Status {
    let states = UNITS
        .iter()
        .map(|u| UnitState {
            name: u.to_string(),
            enabled: systemctl(&["is-enabled", u]).unwrap_or_default(),
            active: systemctl(&["is-active", u]).unwrap_or_default(),
            every: every(&fs::read_to_string(unit_dir(ctx).join(u)).unwrap_or_default()),
        })
        .collect();
    let dir = unit_dir(ctx);
    let set_up = units(ctx).iter().all(|(name, text)| read_lossy(&dir.join(name)).as_deref() == Some(text.as_str()));
    Status { set_up, units: states }
}

/// The path unit: run a sync when a build or a game's Proton choice changes.
pub fn path_unit(ctx: &Ctx) -> String {
    let mut watch = Vec::new();
    let steam_tools = ctx.steam.join("compatibilitytools.d");
    let heroic_tools = ctx.heroic.join("tools/proton");
    for base in [&heroic_tools, &steam_tools] {
        watch.push(format!("PathModified={}", base.display()));
    }
    for base in [&heroic_tools, &steam_tools] {
        for d in subdirs(base) {
            if let Some(inf) = crate::builds::wine_inf(&d) {
                watch.push(format!("PathChanged={}", inf.display()));
            }
        }
    }
    watch.push(format!("PathModified={}", crate::steam::config_path(ctx).display()));
    // Steam's client files: Proton records their times, so a Steam update leaves its games' prefixes
    // set up for the old ones (SCSKiller waits for them to be set up again)
    for f in ["steamclient.dll", "steamclient64.dll", "legacycompat/Steam.dll"] {
        watch.push(format!("PathChanged={}", ctx.steam.join(f).display()));
    }
    let gc = ctx.heroic.join("GamesConfig");
    watch.push(format!("PathModified={}", gc.display()));
    if let Ok(rd) = fs::read_dir(&gc) {
        let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().map(|x| x == "json").unwrap_or(false)).collect();
        files.sort();
        for f in files {
            watch.push(format!("PathModified={}", f.display()));
        }
    }
    // Proton Manager's games: a Proton chosen, or a game ended (its own variables may have set its
    // prefix up with other settings than SCSKiller compiles with)
    watch.push(format!("PathModified={}", crate::library::path(ctx).display()));
    let home = ctx.home.to_string_lossy().into_owned();
    let watch: Vec<String> = watch.into_iter().map(|w| w.replace(&home, "%h")).collect();
    format!(
        "# Written by Proton Manager; rewritten when builds are installed or removed.\n[Unit]\n\
         Description=Watch Proton builds and per-game Proton choices for changes\n\n[Path]\n{}\n\
         Unit={SYNC_SERVICE}\n\n[Install]\nWantedBy=default.target\n",
        watch.join("\n")
    )
}

const BACKUP_TIMER: &str = "proton-manager-backup.timer";
const BACKUP_SERVICE: &str = "proton-manager-backup.service";

/// The scheduled prefix backup's units, for a schedule of daily, weekly or monthly.
fn backup_units(ctx: &Ctx, schedule: &str) -> [(&'static str, String); 2] {
    [
        (
            BACKUP_SERVICE,
            format!(
                "# Written by Proton Manager.\n[Unit]\nDescription=Back up game prefixes (Proton Manager)\n\n\
                 [Service]\nType=oneshot\nExecStart={} --scheduled-backup\nNice=19\nIOSchedulingClass=idle\nTimeoutStartSec=12h\n",
                service_exe(ctx)
            ),
        ),
        (
            BACKUP_TIMER,
            format!(
                "# Written by Proton Manager.\n[Unit]\nDescription=Back up game prefixes {schedule} (Proton Manager)\n\n\
                 [Timer]\nOnCalendar={schedule}\n# a run missed while the PC was off happens soon after it starts\nPersistent=true\n\
                 RandomizedDelaySec=20min\n\n[Install]\nWantedBy=timers.target\n"
            ),
        ),
    ]
}

/// Turn the scheduled backup's timer on (written for this schedule) or off (removed).
pub fn set_backup_timer(ctx: &Ctx, schedule: &str) -> Result<()> {
    let dir = unit_dir(ctx);
    if ["daily", "weekly", "monthly"].contains(&schedule) {
        fs::create_dir_all(&dir)?;
        for (name, text) in backup_units(ctx, schedule) {
            write_atomic(&dir.join(name), text.as_bytes())?;
        }
        systemctl(&["daemon-reload"])?;
        let st = crate::program::command("systemctl").args(["--user", "enable", "--now", BACKUP_TIMER]).status().context("enabling the backup timer")?;
        if !st.success() {
            bail!("systemctl could not enable {BACKUP_TIMER}");
        }
    } else {
        if dir.join(BACKUP_TIMER).is_file() {
            let _ = crate::program::command("systemctl").args(["--user", "disable", "--now", BACKUP_TIMER]).status();
        }
        for name in [BACKUP_TIMER, BACKUP_SERVICE] {
            let _ = fs::remove_file(dir.join(name));
        }
        systemctl(&["daemon-reload"])?;
    }
    Ok(())
}

/// When the scheduled backup runs next, as systemd says ("" when it's off).
pub fn backup_next_run() -> String {
    systemctl(&["show", BACKUP_TIMER, "--property=NextElapseUSecRealtime", "--value"]).unwrap_or_default()
}

fn units(ctx: &Ctx) -> Vec<(&'static str, String)> {
    let exe = service_exe(ctx);
    vec![
        (
            SYNC_SERVICE,
            "# Written by Proton Manager.\n[Unit]\nDescription=Update game prefixes after a Proton update (Proton Manager)\n\n\
             [Service]\nType=oneshot\n# let a Proton update finish unpacking first\nExecStartPre=/usr/bin/sleep 60\n\
             ExecStart=@EXE@ --sync\nNice=10\nIOSchedulingClass=idle\nTimeoutStartSec=1h\n"
                .replace("@EXE@", &exe),
        ),
        (SYNC_PATH, path_unit(ctx)),
        (
            SYNC_TIMER,
            format!(
                "# Written by Proton Manager.\n[Unit]\nDescription=Scheduled check for out-of-date prefixes (Proton Manager)\n\n\
                 [Timer]\nOnBootSec=5min\nOnUnitActiveSec=6h\nUnit={SYNC_SERVICE}\n\n[Install]\nWantedBy=timers.target\n"
            ),
        ),
        (
            UPDATE_SERVICE,
            "# Written by Proton Manager.\n[Unit]\nDescription=Update Latest Proton builds (Proton Manager)\n\
             After=network-online.target\nWants=network-online.target\n\n[Service]\nType=oneshot\n\
             ExecStart=@EXE@ --update-builds\nNice=10\nIOSchedulingClass=idle\nTimeoutStartSec=2h\n"
                .replace("@EXE@", &exe),
        ),
        (
            UPDATE_TIMER,
            "# Written by Proton Manager.\n[Unit]\nDescription=Check for Proton build updates (Proton Manager)\n\n\
             [Timer]\nOnBootSec=3min\nOnUnitActiveSec=1h\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n"
                .into(),
        ),
    ]
}

/// Write the units and switch them all on. Returns log lines.
pub fn setup(ctx: &Ctx) -> Result<Vec<String>> {
    let mut log = vec![format!("Services run {}", service_exe(ctx))];
    log.extend(write_units(ctx)?);
    systemctl(&["daemon-reload"])?;
    let st = crate::program::command("systemctl").args(["--user", "enable", "--now"]).args(UNITS).status().context("enabling the units")?;
    if !st.success() {
        bail!("systemctl could not enable the units");
    }
    // pick up a rewritten path unit
    let _ = systemctl(&["restart", SYNC_PATH]);
    log.push("Enabled prefix updates and automatic Proton updates".into());
    Ok(log)
}

/// After builds are added or removed: rewrite the path unit if ours is installed.
pub fn refresh_path_unit(ctx: &Ctx) {
    let path = unit_dir(ctx).join(SYNC_PATH);
    let Some(cur) = read_lossy(&path) else { return };
    if !cur.starts_with("# Written by Proton Manager") {
        return;
    }
    let new = path_unit(ctx);
    if new != cur && write_atomic(&path, new.as_bytes()).is_ok() {
        let _ = systemctl(&["daemon-reload"]);
        let _ = systemctl(&["restart", SYNC_PATH]);
    }
}

pub fn set_unit(unit: &str, on: bool) -> Result<()> {
    if !UNITS.contains(&unit) {
        bail!("unknown unit {unit}");
    }
    let st = crate::program::command("systemctl").args(["--user", if on { "enable" } else { "disable" }, "--now", unit]).status()?;
    if !st.success() {
        bail!("systemctl could not {} {unit}", if on { "enable" } else { "disable" });
    }
    Ok(())
}

pub(crate) fn write_units(ctx: &Ctx) -> Result<Vec<String>> {
    let mut log = Vec::new();
    let dir = unit_dir(ctx);
    for (name, text) in units(ctx) {
        let path = dir.join(name);
        if read_lossy(&path).as_deref() == Some(text.as_str()) {
            continue;
        }
        write_atomic(&path, text.as_bytes())?;
        log.push(format!("Wrote {name}"));
    }
    Ok(log)
}

/// Point the units already set up at this program, when it moved.
pub fn refresh_exe(ctx: &Ctx) -> Result<()> {
    let mut wrote = !write_units(ctx)?.is_empty();
    let backup = unit_dir(ctx).join(BACKUP_SERVICE);
    if let Some(old) = read_lossy(&backup) {
        let new: String = old
            .lines()
            .map(|l| if l.starts_with("ExecStart=") { format!("ExecStart={} --scheduled-backup\n", service_exe(ctx)) } else { format!("{l}\n") })
            .collect();
        if new != old {
            write_atomic(&backup, new.as_bytes())?;
            wrote = true;
        }
    }
    if wrote {
        systemctl(&["daemon-reload"])?;
    }
    Ok(())
}

/// The services were never set up for this user (a fresh install).
pub fn never_set_up(ctx: &Ctx) -> bool {
    let dir = unit_dir(ctx);
    !dir.join(UPDATE_SERVICE).exists() && !dir.join(SYNC_SERVICE).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_timer_units() {
        let t = tempfile::tempdir().unwrap();
        let mut ctx = Ctx::for_home(t.path());
        ctx.package_bin = "/usr/bin/proton-manager".into();
        let [(svc, s), (timer, tm)] = backup_units(&ctx, "weekly");
        assert_eq!((svc, timer), (BACKUP_SERVICE, BACKUP_TIMER));
        assert!(s.contains("ExecStart=") && s.contains(" --scheduled-backup\n") && s.contains("Type=oneshot"), "{s}");
        assert!(tm.contains("OnCalendar=weekly\n") && tm.contains("Persistent=true") && tm.contains("WantedBy=timers.target"), "{tm}");
    }

    #[test]
    fn reads_how_often_a_timer_runs() {
        assert_eq!(super::every("[Timer]\nOnBootSec=5min\nOnUnitActiveSec=6h\n"), "every 6 hours");
        assert_eq!(super::every("OnUnitActiveSec=1h"), "every hour");
        assert_eq!(super::every("OnCalendar=weekly\nPersistent=true"), "weekly");
        assert_eq!(super::every("[Path]\nPathChanged=/x"), "");
    }
}
