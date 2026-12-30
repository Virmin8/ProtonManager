//! Starting other programs, and running from an AppImage. An AppImage's launcher points
//! LD_LIBRARY_PATH, PYTHONHOME, GTK's folders and more at its own files. Proton Manager's window
//! needs that, but it would break games, umu-run and system tools, so they start without it.

use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

/// Set by the AppImage or its launcher, whatever their value.
const OWN: [&str; 6] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "GTK_THEME", "PYTHONDONTWRITEBYTECODE"];

/// The folder the AppImage is mounted at, when this runs from one. Its variables alone could be
/// another app's that started this one.
pub fn app_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(env::var_os("APPDIR")?);
    env::current_exe().ok()?.starts_with(dir.canonicalize().ok()?).then_some(dir)
}

/// The AppImage this runs from.
pub fn app_image() -> Option<PathBuf> {
    app_dir()?;
    env::var_os("APPIMAGE").map(PathBuf::from)
}

/// What starts this Proton Manager again: the AppImage, else its program.
pub fn this() -> std::io::Result<PathBuf> {
    app_image().map_or_else(env::current_exe, Ok)
}

/// How to undo the launcher's changes: a variable's new value, or None to remove it.
fn undo(vars: impl Iterator<Item = (String, String)>, dir: &str) -> Vec<(String, Option<String>)> {
    vars.filter_map(|(name, value)| {
        if OWN.contains(&name.as_str()) {
            return Some((name, None));
        }
        if !value.contains(dir) {
            return None;
        }
        let kept: Vec<&str> = value.split(':').filter(|part| !part.is_empty() && !part.starts_with(dir)).collect();
        Some((name, (!kept.is_empty()).then(|| kept.join(":"))))
    })
    .collect()
}

static UNDO: LazyLock<Vec<(String, Option<String>)>> = LazyLock::new(|| {
    let Some(dir) = app_dir() else { return Vec::new() };
    let text = |s: OsString| s.into_string().ok();
    undo(env::vars_os().filter_map(|(k, v)| Some((text(k)?, text(v)?))), &dir.to_string_lossy())
});

/// A command that runs as if it was started from the desktop.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    for (name, value) in UNDO.iter() {
        match value {
            Some(v) => cmd.env(name, v),
            None => cmd.env_remove(name),
        };
    }
    cmd
}

/// A program's path as systemd's ExecStart= takes it.
pub fn exec_start(path: &Path) -> String {
    let path = path.to_string_lossy();
    if path.chars().all(|c| c.is_alphanumeric() || "/._-+".contains(c)) {
        return path.into_owned();
    }
    format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%").replace('$', "$$"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undoes_the_launchers_environment() {
        let vars = [
            ("APPIMAGE", "/home/u/pm.AppImage"),
            ("GTK_THEME", "Adwaita:dark"),
            ("PYTHONHOME", "/tmp/.mount_pm/usr/"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_pm/usr/lib/:/tmp/.mount_pm/lib/:"),
            ("PATH", "/tmp/.mount_pm/usr/bin/:/usr/local/bin:/usr/bin"),
            ("XDG_DATA_DIRS", "/tmp/.mount_pm/usr/share:/usr/share:/var/lib/flatpak/exports/share"),
            ("HOME", "/home/u"),
        ];
        let got = undo(vars.iter().map(|(k, v)| (k.to_string(), v.to_string())), "/tmp/.mount_pm");
        let want = [
            ("APPIMAGE", None),
            ("GTK_THEME", None),
            ("PYTHONHOME", None),
            ("LD_LIBRARY_PATH", None),
            ("PATH", Some("/usr/local/bin:/usr/bin")),
            ("XDG_DATA_DIRS", Some("/usr/share:/var/lib/flatpak/exports/share")),
        ];
        assert_eq!(got, want.map(|(k, v)| (k.to_string(), v.map(str::to_string))));
    }

    #[test]
    fn quotes_paths_for_systemd() {
        assert_eq!(exec_start(Path::new("/usr/bin/proton-manager")), "/usr/bin/proton-manager");
        assert_eq!(exec_start(Path::new("/home/u/My Apps/100%.AppImage")), "\"/home/u/My Apps/100%%.AppImage\"");
    }
}
