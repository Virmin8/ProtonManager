//! One-time moves to the names Proton Manager uses since 1.9: settings in ~/.config/proton-manager
//! and the prefix update units named proton-manager-sync.*. Delete this module in a later release.

use crate::ctx::{Ctx, read_lossy};
use crate::services::{self, SYNC_PATH, SYNC_SERVICE, SYNC_TIMER};
use std::fs;

const OLD_SETTINGS: &str = ".config/proton-prefix-sync";
const OLD_SERVICE: &str = "proton-prefix-sync.service";
const OLD_PATH: &str = "proton-prefix-sync.path";
const OLD_TIMER: &str = "proton-prefix-sync.timer";

/// Copy the settings files over. The old folder is removed only by the installed package: a
/// development build run beside an older package leaves it for that version's services.
pub fn settings(ctx: &Ctx) {
    let old = ctx.home.join(OLD_SETTINGS);
    if !old.is_dir() {
        return;
    }
    let Some(new) = ctx.settings_path().parent().map(|p| p.to_path_buf()) else { return };
    let _ = fs::create_dir_all(&new);
    for name in ["settings.json", "game-audio-switched.json"] {
        let (from, to) = (old.join(name), new.join(name));
        if from.is_file() && !to.exists() {
            let _ = fs::copy(&from, &to);
        }
    }
    let me = std::env::current_exe().ok().and_then(|p| fs::canonicalize(p).ok());
    if me.is_some() && me == fs::canonicalize(&ctx.package_bin).ok() {
        for name in ["settings.json", "game-audio-switched.json"] {
            if new.join(name).is_file() {
                let _ = fs::remove_file(old.join(name));
            }
        }
        // only removed when nothing else is in it
        let _ = fs::remove_dir(&old);
    }
}

/// Replace the old prefix update units with the new ones, keeping which are switched on.
pub fn units(ctx: &Ctx) -> Vec<String> {
    let dir = services::unit_dir(ctx);
    let ours = |u: &str| read_lossy(&dir.join(u)).is_some_and(|t| t.starts_with("# Written by Proton Manager"));
    if ![OLD_SERVICE, OLD_PATH, OLD_TIMER].iter().any(|u| ours(u)) {
        return Vec::new();
    }
    let enabled = |u: &str| ["default.target.wants", "timers.target.wants"].iter().any(|w| dir.join(w).join(u).exists());
    let keep: Vec<&str> = [(OLD_PATH, SYNC_PATH), (OLD_TIMER, SYNC_TIMER)].into_iter().filter(|(old, _)| enabled(old)).map(|(_, new)| new).collect();
    let mut log = Vec::new();
    if ctx.check_running {
        let _ = services::systemctl(&["disable", "--now", OLD_PATH, OLD_TIMER]);
    }
    for (wants, u) in [("default.target.wants", OLD_PATH), ("timers.target.wants", OLD_TIMER)] {
        let _ = fs::remove_file(dir.join(wants).join(u));
    }
    for u in [OLD_SERVICE, OLD_PATH, OLD_TIMER] {
        if ours(u) {
            let _ = fs::remove_file(dir.join(u));
        }
    }
    match services::write_units(ctx) {
        Ok(l) => log.extend(l),
        Err(e) => {
            log.push(format!("Could not write the background services: {e:#}"));
            return log;
        }
    }
    if ctx.check_running {
        let _ = services::systemctl(&["daemon-reload"]);
        for new in &keep {
            let _ = services::systemctl(&["enable", "--now", new]);
        }
    }
    log.push(format!("Renamed the prefix update services to {SYNC_SERVICE}"));
    log
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_settings_and_renames_units() {
        let t = tempfile::tempdir().unwrap();
        let mut ctx = Ctx::for_home(t.path());
        ctx.check_running = false;
        let old = t.path().join(OLD_SETTINGS);
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("settings.json"), "{\"notify\":false}").unwrap();
        // a development build copies, and leaves the old file for the installed version
        settings(&ctx);
        assert_eq!(fs::read_to_string(ctx.settings_path()).unwrap(), "{\"notify\":false}");
        assert!(old.join("settings.json").is_file());
        // the installed package removes it
        ctx.package_bin = std::env::current_exe().unwrap();
        settings(&ctx);
        assert!(!old.exists());
        assert_eq!(fs::read_to_string(ctx.settings_path()).unwrap(), "{\"notify\":false}");

        let dir = services::unit_dir(&ctx);
        fs::create_dir_all(dir.join("timers.target.wants")).unwrap();
        for u in [OLD_SERVICE, OLD_PATH, OLD_TIMER] {
            fs::write(dir.join(u), "# Written by Proton Manager.\n").unwrap();
        }
        std::os::unix::fs::symlink(dir.join(OLD_TIMER), dir.join("timers.target.wants").join(OLD_TIMER)).unwrap();
        let log = units(&ctx);
        assert!(!log.is_empty());
        for u in [OLD_SERVICE, OLD_PATH, OLD_TIMER] {
            assert!(!dir.join(u).exists(), "{u}");
        }
        assert!(fs::symlink_metadata(dir.join("timers.target.wants").join(OLD_TIMER)).is_err(), "the old link is gone");
        assert!(read_lossy(&dir.join(SYNC_TIMER)).unwrap().contains(&format!("Unit={SYNC_SERVICE}")));
        // nothing left to do
        assert!(units(&ctx).is_empty());
    }
}
