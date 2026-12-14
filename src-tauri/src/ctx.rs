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

    pub fn state_dir(&self) -> PathBuf {
        self.home.join(".local/state/proton-manager")
    }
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
    /// Rewrite Proton-Wineland's steamdir line so SCSKiller can read it.
    pub patch_wineland: bool,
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
    /// Anything else in the file (kept as is).
    #[serde(flatten)]
    pub other: BTreeMap<String, serde_json::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hide_wineboot: true,
            notify: true,
            patch_wineland: true,
            settle: 45,
            build_defaults: BTreeMap::new(),
            global_options: BTreeMap::new(),
            presets: BTreeMap::new(),
            variants: BTreeMap::new(),
            other: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn load(ctx: &Ctx) -> Settings {
        fs::read_to_string(ctx.settings_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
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
    let tmp = path.with_file_name(format!(
        "{}.tmp-ppm",
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    ));
    {
        let mut f = fs::File::create(&tmp).with_context(|| format!("writing {}", tmp.display()))?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    if let Ok(meta) = fs::metadata(path) {
        fs::set_permissions(&tmp, fs::Permissions::from_mode(meta.permissions().mode()))?;
    }
    fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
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
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

pub fn which(cmd: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(cmd)).find(|p| {
        fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    })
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
