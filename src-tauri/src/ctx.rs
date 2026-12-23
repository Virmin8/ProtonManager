//! Where everything lives, and small helpers shared by the rest. Tests build a Ctx on a mock home.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Ctx {
    pub home: PathBuf,
    pub steam: PathBuf,
    pub heroic: PathBuf,
    pub runtime_dir: PathBuf,
    /// System-wide Steam compatibility tool folders (/usr/share/steam/compatibilitytools.d).
    pub sys_tools: Vec<PathBuf>,
    /// Refuse to edit Steam/Heroic files while they run. Off in tests.
    pub check_running: bool,
    /// Only count a launcher whose program is installed (not just its leftover settings). Off in tests.
    pub check_installed: bool,
    /// Where the pacman package installs the app (/usr/bin/proton-manager).
    pub package_bin: PathBuf,
}

impl Ctx {
    pub fn for_home(home: impl Into<PathBuf>) -> Ctx {
        let home = home.into();
        let steam = fs::canonicalize(home.join(".steam/root")).unwrap_or_else(|_| home.join(".local/share/Steam"));
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| "/tmp".into());
        Ctx {
            heroic: home.join(".config/heroic"),
            steam,
            runtime_dir,
            sys_tools: vec!["/usr/share/steam/compatibilitytools.d".into()],
            check_running: true,
            check_installed: true,
            package_bin: "/usr/bin/proton-manager".into(),
            home,
        }
    }

    pub fn from_env() -> Ctx {
        Ctx::for_home(std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into()))
    }

    pub fn settings_path(&self) -> PathBuf {
        // Shared with prefix_sync.py, so the old service and the app read the same options.
        self.home.join(".config/proton-prefix-sync/settings.json")
    }

    /// Is this launcher (steam, heroic, lutris or faugus) installed: its program, natively or as a
    /// Flatpak, and its data folder? A launcher that was uninstalled often leaves its folder behind.
    pub fn installed(&self, launcher: &str) -> bool {
        let (data, bins, flatpak): (PathBuf, &[&str], &str) = match launcher {
            "steam" => (self.steam.clone(), &["steam"], "com.valvesoftware.Steam"),
            "heroic" => (self.heroic.clone(), &["heroic"], "com.heroicgameslauncher.hgl"),
            "lutris" => (self.home.join(".local/share/lutris"), &["lutris"], "net.lutris.Lutris"),
            "faugus" => (self.home.join(".config/faugus-launcher"), &["faugus-launcher"], "io.github.Faugus.faugus-launcher"),
            _ => return false,
        };
        if !self.check_installed {
            return data.is_dir();
        }
        let program = bins.iter().any(|b| which(b).is_some())
            || [PathBuf::from("/var/lib/flatpak/app"), self.home.join(".local/share/flatpak/app")].iter().any(|d| d.join(flatpak).is_dir())
            || self.desktop_entry(launcher);
        // Lutris and Faugus make their folders on first start; their games live there.
        program && (data.is_dir() || launcher == "lutris" || launcher == "faugus")
    }

    /// A menu entry for the launcher: how AppImages (Heroic's, often) show they're installed.
    fn desktop_entry(&self, launcher: &str) -> bool {
        let dirs = [self.home.join(".local/share/applications"), PathBuf::from("/usr/share/applications")];
        dirs.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().filter_map(|e| e.ok())).any(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n.ends_with(".desktop")
                && match launcher {
                    // Heroic names its game shortcuts after the games, so any "heroic" entry is Heroic itself.
                    "heroic" => n.contains("heroic"),
                    "steam" => n == "steam.desktop",
                    "lutris" => n == "net.lutris.lutris.desktop" || n == "lutris.desktop",
                    "faugus" => n == "faugus-launcher.desktop" || n.contains("faugus.faugus-launcher"),
                    _ => false,
                }
        })
    }

    pub fn state_dir(&self) -> PathBuf {
        self.home.join(".local/state/proton-manager")
    }
}

/// Days since 1970-01-01 of a calendar date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Unix seconds of an ISO 8601 time: "2026-08-23T07:14:40.432Z", "…+02:00", or without a zone
/// ("2026-12-16T20:00:00.123456", as Python writes it), which is local time.
pub fn iso_time(s: &str) -> Option<u64> {
    let (date, time) = s.trim().split_once(['T', ' '])?;
    let mut d = date.split('-');
    let (y, mo, da): (i64, i64, i64) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    if d.next().is_some() {
        return None;
    }
    let (clock, offset) = if let Some(c) = time.strip_suffix(['Z', 'z']) {
        (c, Some(0))
    } else if let Some(i) = time.rfind(['+', '-']) {
        let (h, m) = match time[i + 1..].split_once(':') {
            Some((h, m)) => (h, m),
            None if time.len() - i - 1 == 4 => time[i + 1..].split_at(2),
            None => (&time[i + 1..], "0"),
        };
        let off = h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60;
        (&time[..i], Some(if &time[i..=i] == "-" { -off } else { off }))
    } else {
        (time, None)
    };
    let mut t = clock.split('.').next()?.split(':');
    let (h, mi): (i64, i64) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?);
    let sec: i64 = t.next().map_or(Some(0), |s| s.parse().ok())?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&da) || !(0..24).contains(&h) || !(0..60).contains(&mi) || !(0..=60).contains(&sec) {
        return None;
    }
    let secs = match offset {
        Some(o) => days_from_civil(y, mo, da) * 86_400 + h * 3600 + mi * 60 + sec - o,
        None => {
            // SAFETY: tm is plain data; mktime only reads and normalises it.
            let mut tm: libc::tm = unsafe { std::mem::zeroed() };
            tm.tm_year = (y - 1900) as i32;
            tm.tm_mon = (mo - 1) as i32;
            tm.tm_mday = da as i32;
            tm.tm_hour = h as i32;
            tm.tm_min = mi as i32;
            tm.tm_sec = sec as i32;
            tm.tm_isdst = -1;
            (unsafe { libc::mktime(&mut tm) }) as i64
        }
    };
    u64::try_from(secs).ok()
}

/// A Unix time as local "2026-12-16 20.31.05" (fit for a file name).
pub fn local_stamp(t: u64) -> String {
    let tt = t as libc::time_t;
    // SAFETY: localtime_r fills the tm we own.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&tt, &mut tm) };
    format!("{:04}-{:02}-{:02} {:02}.{:02}.{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// One Proton option turned on for every game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlobalOption {
    pub value: String,
    /// Read by the game or graphics stack rather than the Proton script (DXVK_, VKD3D_, RADV_…),
    /// so every build passes it on.
    #[serde(default)]
    pub any: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Run wineboot on an invisible X screen (needs xvfb-run).
    pub hide_wineboot: bool,
    /// A desktop notification per game updated or failed.
    pub notify: bool,
    /// Skip a Proton whose wine.inf changed less than this many seconds ago (still unpacking).
    pub settle: u64,
    /// Your defaults per Proton build (folder name -> variables), written to its user_settings.py
    /// and put back after every update.
    pub build_defaults: BTreeMap<String, BTreeMap<String, String>>,
    /// Proton options on for every game: written into each build that understands them (with
    /// that build's own defaults), so games added later get them too.
    pub global_options: BTreeMap<String, GlobalOption>,
    /// Named sets of launch settings to apply to games in one go.
    pub presets: BTreeMap<String, crate::games::LaunchChange>,
    /// Default variant per Proton family (source id -> variant id, e.g. "cachyos" -> "x86_64_v3"):
    /// installs use it, and Latest builds are switched to it on their next update.
    pub variants: BTreeMap<String, String>,
    /// Releases auto-updated builds don't install ("source:tag"), because a game stopped working on
    /// them: their builds stay on the release before until a newer one is out.
    pub skipped: Vec<String>,
    /// The All games options last written into Proton's own config.ini (key -> value), so turning
    /// one off removes only what Proton Manager put there.
    pub proton_ini: BTreeMap<String, String>,
    /// Give each of Proton Manager's games its own Mesa shader cache (library::own_cache_env).
    pub own_shader_cache: bool,
    /// Remove shaders compiled for an older graphics driver from Proton Manager's games (shadercache::tidy).
    pub tidy_shader_caches: bool,
    /// Compile buttons that put games in SCSKiller's queue through Proton Manager's add-on (scskiller.rs).
    pub scskiller_compile: bool,
    /// Start SCSKiller in the tray with Proton Manager's add-on when Proton Manager starts (scskiller.rs).
    pub start_scskiller: bool,
    /// Sound card profile while a game runs (e.g. HDMI 5.1); None: off (audio::watch).
    pub game_audio: Option<crate::audio::GameAudio>,
    /// Anything else in the file (kept as is).
    #[serde(flatten)]
    pub other: BTreeMap<String, serde_json::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hide_wineboot: true,
            notify: true,
            settle: 45,
            build_defaults: BTreeMap::new(),
            global_options: BTreeMap::new(),
            presets: BTreeMap::new(),
            variants: BTreeMap::new(),
            skipped: Vec::new(),
            proton_ini: BTreeMap::new(),
            own_shader_cache: false,
            tidy_shader_caches: false,
            scskiller_compile: false,
            start_scskiller: true,
            game_audio: None,
            other: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn load(ctx: &Ctx) -> Settings {
        fs::read_to_string(ctx.settings_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, ctx: &Ctx) -> Result<()> {
        let text = serde_json::to_string_pretty(self)?;
        write_atomic(&ctx.settings_path(), text.as_bytes())
    }
}

/// Write via a temp file and rename, keeping the old file's permissions.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // A temp name of its own per write, so two writes of one file at once can't mix.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = path.with_file_name(format!(
        "{}.tmp-ppm-{}-{}",
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let r = (|| -> Result<()> {
        let mut f = fs::File::create(&tmp).with_context(|| format!("writing {}", tmp.display()))?;
        f.write_all(data).with_context(|| format!("writing {}", tmp.display()))?;
        f.sync_all()?;
        drop(f);
        if let Ok(meta) = fs::metadata(path) {
            fs::set_permissions(&tmp, fs::Permissions::from_mode(meta.permissions().mode()))?;
        }
        fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))
    })();
    if r.is_err() {
        // a full disk, say: don't leave the half-written copy behind
        let _ = fs::remove_file(&tmp);
    }
    r
}

/// Keep one copy of a file from before Proton Manager's first change to it.
pub fn backup_once(path: &Path) -> Result<()> {
    let bak = PathBuf::from(format!("{}.bak-proton-manager", path.display()));
    if !bak.exists() && path.exists() {
        fs::copy(path, &bak).with_context(|| format!("backing up {}", path.display()))?;
    }
    Ok(())
}

pub fn read_lossy(path: &Path) -> Option<String> {
    fs::read(path).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// Sorted subdirectories of a folder (missing folder: none).
pub fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir).map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
    v.sort();
    v
}

pub fn which(cmd: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(cmd)).find(|p| fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false))
}

/// (pid, comm, argv0 basename) of running processes.
pub fn processes() -> Vec<(u32, String, String)> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir("/proc") else { return out };
    for e in rd.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let comm = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default().trim().to_string();
        let argv0 = fs::read(format!("/proc/{pid}/cmdline"))
            .ok()
            .and_then(|b| b.split(|c| *c == 0).next().map(|s| String::from_utf8_lossy(s).into_owned()))
            .unwrap_or_default();
        let base = argv0.rsplit('/').next().unwrap_or("").to_string();
        out.push((pid, comm, base));
    }
    out
}

/// A process's full command line.
pub fn cmdline(pid: u32) -> Vec<String> {
    fs::read(format!("/proc/{pid}/cmdline"))
        .unwrap_or_default()
        .split(|b| *b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect()
}

/// Start a program in its own session with no output, so it keeps running after Proton Manager quits.
pub fn spawn_detached(prog: &Path, args: &[&str]) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(prog);
    cmd.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    // SAFETY: setsid is async-signal-safe and touches nothing else in the child before exec.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_times() {
        assert_eq!(iso_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(iso_time("2026-08-23T07:14:40.432Z"), Some(1787469280));
        assert_eq!(iso_time("2026-12-16T20:00:00+02:00"), Some(1797444000));
        assert_eq!(iso_time("2000-02-29T12:00:00-0530"), Some(951845400));
        assert_eq!(iso_time("2024-03-01 00:00:00Z"), Some(1709251200));
        for bad in ["", "2026-13-01T00:00:00Z", "2026-12-16", "yesterday", "2026-12-16T25:00:00Z"] {
            assert_eq!(iso_time(bad), None, "{bad}");
        }
        // Without a zone it's local time: the same instant local_stamp shows.
        let t = iso_time("2026-12-01T18:30:00.250000").unwrap();
        assert_eq!(local_stamp(t), "2026-12-01 18.30.00");
    }
}
