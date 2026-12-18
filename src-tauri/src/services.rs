//! Setting the app up on the system: the systemd user units that sync prefixes after Proton updates and
//! keep "Latest" builds updated. Installed from the pacman package, the app lives in /usr/bin and the
//! package brings the menu entry; run from a downloaded binary, setup copies it to ~/.local/bin and adds one.

use crate::ctx::{Ctx, backup_once, read_lossy, subdirs, write_atomic};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

const ICON: &[u8] = include_bytes!("../icons/128x128.png");

pub fn bin_path(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".local/bin/proton-manager")
}

/// Installed from the pacman package (/usr/bin/proton-manager).
pub fn packaged(ctx: &Ctx) -> bool {
    ctx.package_bin.is_file()
}

/// The binary the services run: the package's when it's installed, else the copy in ~/.local/bin.
fn service_exe(ctx: &Ctx) -> String {
    if packaged(ctx) { ctx.package_bin.to_string_lossy().into_owned() } else { "%h/.local/bin/proton-manager".into() }
}

fn icon_path(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".local/share/icons/hicolor/128x128/apps/proton-manager.png")
}

fn unit_dir(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".config/systemd/user")
}

fn systemctl(args: &[&str]) -> Result<String> {
    let out = Command::new("systemctl").arg("--user").args(args).output().context("running systemctl")?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[derive(Debug, Clone, Serialize)]
pub struct UnitState {
    pub name: String,
    pub enabled: String,
    pub active: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    /// The app is installed: from the pacman package, or copied to ~/.local/bin.
    pub installed: bool,
    /// Installed from the pacman package.
    pub packaged: bool,
    /// The prefix-sync service runs Proton Manager (not the old Python script).
    pub service_uses_app: bool,
    pub menu_entry: bool,
    pub units: Vec<UnitState>,
    /// ProtonPlus's own update timer is still enabled.
    pub protonplus_timer: bool,
}

pub const UNITS: [&str; 3] = ["proton-prefix-sync.path", "proton-prefix-sync.timer", "proton-manager-update.timer"];

pub fn status(ctx: &Ctx) -> Status {
    let units = UNITS
        .iter()
        .map(|u| UnitState {
            name: u.to_string(),
            enabled: systemctl(&["is-enabled", u]).unwrap_or_default(),
            active: systemctl(&["is-active", u]).unwrap_or_default(),
        })
        .collect();
    let svc = read_lossy(&unit_dir(ctx).join("proton-prefix-sync.service")).unwrap_or_default();
    Status {
        installed: packaged(ctx) || bin_path(ctx).is_file(),
        packaged: packaged(ctx),
        service_uses_app: svc.contains("proton-manager --sync"),
        menu_entry: packaged(ctx) || desktop_path(ctx).is_file(),
        units,
        protonplus_timer: systemctl(&["is-enabled", "protonplus.timer"]).map(|s| s == "enabled").unwrap_or(false),
    }
}

fn desktop_path(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".local/share/applications/proton-manager.desktop")
}

/// Copy the running binary to ~/.local/bin (when it isn't that file already).
pub fn install_binary(ctx: &Ctx) -> Result<()> {
    let me = std::env::current_exe()?;
    let target = bin_path(ctx);
    if fs::canonicalize(&me).ok() == fs::canonicalize(&target).ok() {
        return Ok(());
    }
    let data = fs::read(&me)?;
    write_atomic(&target, &data)?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

pub fn install_menu_entry(ctx: &Ctx) -> Result<()> {
    let icon = icon_path(ctx);
    write_atomic(&icon, ICON)?;
    let desktop = format!(
        "[Desktop Entry]\nType=Application\nName=Proton Manager\nGenericName=Game launcher and Proton manager\n\
         Comment=Play your games with Proton, install Proton builds, and manage per-game settings and prefixes\n\
         Exec={} %U\nIcon=proton-manager\nTerminal=false\nCategories=Game;Utility;\nKeywords=proton;wine;steam;heroic;lutris;faugus;launcher;games;\n",
        bin_path(ctx).display()
    );
    write_atomic(&desktop_path(ctx), desktop.as_bytes())?;
    let _ = Command::new("update-desktop-database").arg(ctx.home.join(".local/share/applications")).status();
    Ok(())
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
         Unit=proton-prefix-sync.service\n\n[Install]\nWantedBy=default.target\n",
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
        let st = Command::new("systemctl").args(["--user", "enable", "--now", BACKUP_TIMER]).status().context("enabling the backup timer")?;
        if !st.success() {
            bail!("systemctl could not enable {BACKUP_TIMER}");
        }
    } else {
        if dir.join(BACKUP_TIMER).is_file() {
            let _ = Command::new("systemctl").args(["--user", "disable", "--now", BACKUP_TIMER]).status();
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
            "proton-prefix-sync.service",
            "# Written by Proton Manager.\n[Unit]\nDescription=Update game prefixes after a Proton update (Proton Manager)\n\n\
             [Service]\nType=oneshot\n# let a Proton update finish unpacking first\nExecStartPre=/usr/bin/sleep 60\n\
             ExecStart=@EXE@ --sync\nNice=10\nIOSchedulingClass=idle\nTimeoutStartSec=1h\n"
                .replace("@EXE@", &exe),
        ),
        ("proton-prefix-sync.path", path_unit(ctx)),
        (
            "proton-prefix-sync.timer",
            "# Written by Proton Manager.\n[Unit]\nDescription=Backup check for out-of-date Proton prefixes\n\n\
             [Timer]\nOnBootSec=5min\nOnUnitActiveSec=6h\nUnit=proton-prefix-sync.service\n\n[Install]\nWantedBy=timers.target\n"
                .into(),
        ),
        (
            "proton-manager-update.service",
            "# Written by Proton Manager.\n[Unit]\nDescription=Update auto-updated Proton builds (Proton Manager)\n\
             After=network-online.target\nWants=network-online.target\n\n[Service]\nType=oneshot\n\
             ExecStart=@EXE@ --update-builds\nNice=10\nIOSchedulingClass=idle\nTimeoutStartSec=2h\n"
                .replace("@EXE@", &exe),
        ),
        (
            "proton-manager-update.timer",
            "# Written by Proton Manager.\n[Unit]\nDescription=Check for Proton build updates every hour\n\n\
             [Timer]\nOnBootSec=3min\nOnUnitActiveSec=1h\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n"
                .into(),
        ),
    ]
}

/// Install everything: binary, menu entry, units; enable ours and turn off ProtonPlus's timer.
/// Returns log lines.
pub fn setup(ctx: &Ctx, disable_protonplus: bool) -> Result<Vec<String>> {
    let mut log = Vec::new();
    if packaged(ctx) {
        log.extend(remove_local_copy(ctx));
        log.push(format!("using {} from the package", ctx.package_bin.display()));
    } else {
        install_binary(ctx)?;
        log.push(format!("installed {}", bin_path(ctx).display()));
        install_menu_entry(ctx)?;
        log.push("added Proton Manager to the app menu".into());
    }
    log.extend(write_units(ctx)?);
    systemctl(&["daemon-reload"])?;
    let st = Command::new("systemctl").args(["--user", "enable", "--now"]).args(UNITS).status().context("enabling the units")?;
    if !st.success() {
        bail!("systemctl could not enable the units");
    }
    // pick up a rewritten path unit
    let _ = systemctl(&["restart", "proton-prefix-sync.path"]);
    log.push("enabled prefix sync and hourly Proton updates".into());
    if disable_protonplus {
        let _ = Command::new("systemctl").args(["--user", "disable", "--now", "protonplus.timer"]).status();
        log.push("turned off ProtonPlus's update timer".into());
    }
    Ok(log)
}

/// After builds are added or removed: rewrite the path unit if ours is installed.
pub fn refresh_path_unit(ctx: &Ctx) {
    let path = unit_dir(ctx).join("proton-prefix-sync.path");
    let Some(cur) = read_lossy(&path) else { return };
    if !cur.starts_with("# Written by Proton Manager") {
        return;
    }
    let new = path_unit(ctx);
    if new != cur && write_atomic(&path, new.as_bytes()).is_ok() {
        let _ = systemctl(&["daemon-reload"]);
        let _ = systemctl(&["restart", "proton-prefix-sync.path"]);
    }
}

pub fn set_unit(unit: &str, on: bool) -> Result<()> {
    if !UNITS.contains(&unit) && unit != "protonplus.timer" {
        bail!("unknown unit {unit}");
    }
    let st = Command::new("systemctl").args(["--user", if on { "enable" } else { "disable" }, "--now", unit]).status()?;
    if !st.success() {
        bail!("systemctl could not {} {unit}", if on { "enable" } else { "disable" });
    }
    Ok(())
}

fn write_units(ctx: &Ctx) -> Result<Vec<String>> {
    let mut log = Vec::new();
    let dir = unit_dir(ctx);
    for (name, text) in units(ctx) {
        let path = dir.join(name);
        if read_lossy(&path).as_deref() == Some(text.as_str()) {
            continue;
        }
        backup_once(&path)?;
        write_atomic(&path, text.as_bytes())?;
        log.push(format!("wrote {name}"));
    }
    Ok(log)
}

/// With the package installed, the copy setup put in ~/.local/bin and its menu entry and icon are
/// leftovers: the user's menu entry would hide the package's and keep starting the old copy.
fn remove_local_copy(ctx: &Ctx) -> Vec<String> {
    let mut log = Vec::new();
    for p in [bin_path(ctx), desktop_path(ctx), icon_path(ctx)] {
        if p.is_file() && fs::remove_file(&p).is_ok() {
            log.push(format!("removed the old {}", p.display()));
        }
    }
    if !log.is_empty() && ctx.check_running {
        let _ = Command::new("update-desktop-database").arg(ctx.home.join(".local/share/applications")).status();
    }
    log
}

/// Moving to the package: once it's installed, point the services at it and remove the ~/.local/bin
/// copy. Which units are on or off is left alone. Runs at every start; does nothing after the first.
pub fn adopt_package(ctx: &Ctx) -> Vec<String> {
    if !packaged(ctx) {
        return Vec::new();
    }
    let mut log = Vec::new();
    let svc = read_lossy(&unit_dir(ctx).join("proton-prefix-sync.service")).unwrap_or_default();
    if svc.contains("/.local/bin/proton-manager") {
        match write_units(ctx) {
            Ok(l) => {
                log.extend(l);
                if ctx.check_running {
                    let _ = systemctl(&["daemon-reload"]);
                }
            }
            Err(e) => log.push(format!("could not rewrite the services: {e:#}")),
        }
    }
    log.extend(remove_local_copy(ctx));
    log
}

/// The services were never set up for this user (a fresh install).
pub fn never_set_up(ctx: &Ctx) -> bool {
    let dir = unit_dir(ctx);
    !dir.join("proton-manager-update.service").exists() && !dir.join("proton-prefix-sync.service").exists()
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
}
