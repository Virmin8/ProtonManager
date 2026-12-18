//! Installed Proton builds: where they are, their version, the defaults built into them, your own
//! defaults (user_settings.py), and the Proton-Wineland fix for SCSKiller.

use crate::ctx::{Ctx, Settings, read_lossy, subdirs, write_atomic};
use anyhow::{Result, bail};
use regex::Regex;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Debug, Clone, Serialize)]
pub struct Build {
    /// Folder name ("Proton-Wineland Latest").
    pub name: String,
    pub dir: PathBuf,
    /// "steam" (Steam's compatibilitytools.d: Steam and Heroic both see it), "heroic" (Heroic only), "system".
    pub location: String,
    /// From the build's version file, e.g. "wineland-11.0-20261211-hf1".
    pub version: String,
    /// Steam's internal name for it (compatibilitytool.vdf), when Steam can use it.
    pub steam_name: Option<String>,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BuiltinDefault {
    pub key: String,
    /// More than one value: it depends on something else (mostly logging when PROTON_LOG is on).
    pub values: Vec<String>,
    pub debug: bool,
}

pub fn wine_inf(dir: &Path) -> Option<PathBuf> {
    ["files", "dist"].iter().map(|s| dir.join(s).join("share/wine/wine.inf")).find(|p| p.exists())
}

pub fn version(dir: &Path) -> String {
    read_lossy(&dir.join("version")).and_then(|t| t.split_whitespace().nth(1).map(str::to_string)).unwrap_or_default()
}

fn display_name(dir: &Path) -> (Option<String>, String) {
    let Some(text) = read_lossy(&dir.join("compatibilitytool.vdf")) else { return (None, String::new()) };
    let Ok(top) = crate::vdf::parse(&text) else { return (None, String::new()) };
    let Some(ct) = crate::vdf::find(&top, &["compatibilitytools", "compat_tools"]) else { return (None, String::new()) };
    match ct.children().first() {
        Some(t) => (Some(t.key.clone()), t.get("display_name").and_then(|d| d.str()).unwrap_or(&t.key).to_string()),
        None => (None, String::new()),
    }
}

pub fn list(ctx: &Ctx) -> Vec<Build> {
    let mut out = Vec::new();
    let mut add = |base: PathBuf, location: &str| {
        for dir in subdirs(&base) {
            if !dir.join("proton").is_file() {
                continue;
            }
            let (internal, disp) = display_name(&dir);
            let name = dir.file_name().unwrap().to_string_lossy().into_owned();
            out.push(Build {
                version: version(&dir),
                steam_name: if location == "heroic" { None } else { internal },
                // Heroic lists its builds by folder name; Steam by the display name in compatibilitytool.vdf.
                display_name: if disp.is_empty() || location == "heroic" { name.clone() } else { disp },
                name,
                location: location.into(),
                dir,
            });
        }
    };
    add(ctx.steam.join("compatibilitytools.d"), "steam");
    // A folder Heroic left behind when it was uninstalled isn't shown.
    if ctx.installed("heroic") {
        add(ctx.heroic.join("tools/proton"), "heroic");
    }
    for s in &ctx.sys_tools {
        add(s.clone(), "system");
    }
    out
}

static SETDEFAULT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"setdefault\(\s*"([A-Z][A-Z0-9_]*)"\s*,\s*"([^"]*)"\s*\)"#).unwrap());
static DEBUGISH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"LOG|DEBUG|TRACE|^WINEDEBUG$|^GST_").unwrap());

/// Variables the build sets itself unless something else has (a static scan of its Python files).
pub fn builtin_defaults(dir: &Path) -> Vec<BuiltinDefault> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut files = vec![dir.join("proton")];
    if let Ok(rd) = fs::read_dir(dir) {
        let mut py: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().map(|x| x == "py").unwrap_or(false)).collect();
        py.sort();
        files.extend(py.into_iter().filter(|p| !p.ends_with("user_settings.py")));
    }
    for f in files {
        let Some(text) = read_lossy(&f) else { continue };
        for c in SETDEFAULT.captures_iter(&text) {
            let (k, v) = (c[1].to_string(), c[2].to_string());
            if k == "STEAM_COMPAT_CLIENT_INSTALL_PATH" {
                continue; // our own Wineland patch
            }
            let vals = found.entry(k).or_default();
            if !vals.contains(&v) {
                vals.push(v);
            }
        }
    }
    found.into_iter().map(|(key, values)| BuiltinDefault { debug: DEBUGISH.is_match(&key), key, values }).collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct BuildOption {
    pub key: String,
    /// A switch the build checks with check_environment ("1" turns it on).
    pub toggle: bool,
    /// The build also sets it itself somewhere, so it may only be internal plumbing.
    pub assigned: bool,
}

static READS: LazyLock<Regex> = LazyLock::new(|| {
    // Names in single or double quotes; reads by .get/.pop/getenv/get_version(env, ...), `in env`,
    // check_environment, and env[...] (an assignment when followed by a single =).
    Regex::new(concat!(
        r#"check_environment\(\s*["'](?P<t>[A-Z][A-Z0-9_]*)["']"#,
        r#"|(?:\.get|\.pop|getenv|get_version\(\s*\w+\s*,)\(?\s*["'](?P<g>[A-Z][A-Z0-9_]*)["']"#,
        r#"|["'](?P<i>[A-Z][A-Z0-9_]*)["']\s+(?:not\s+)?in\s+(?:os\.environ|environ|self\.env|g_session\.env|env)\b"#,
        r#"|(?:environ|env)\[["'](?P<s>[A-Z][A-Z0-9_]*)["']\](?P<eq>\s*=[^=])?"#,
    ))
    .unwrap()
});

/// Set by Steam, the launcher or the desktop, or Proton's own wiring: never a launch setting.
fn plumbing(k: &str) -> bool {
    const EXACT: &[&str] = &[
        "PATH",
        "HOME",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "KDE_FULL_SESSION",
        "QT_QPA_PLATFORM",
        "UMU_ID",
        "STORE",
        "HOST_LC_ALL",
        "WINEARCH",
        "WINEDLLPATH",
        "WINEPREFIX",
        "XLOCALEDIR",
        "PRESSURE_VESSEL_RUNTIME_BASE",
        "WINELOADERNOEXEC",
        "WINEDLLOVERRIDES",
        "WINE_LD_PRELOAD",
        "PROTON_ADD_CONFIG",
        "PROTON_DLL_COPY",
        "PROTON_REMOTE_DEBUG_CMD",
        "PROTON_PIPEWIRE_ALSA_PLUGIN",
        "UMU_USE_STEAM",
        "PROTON_VERB",
        "DEBUG",
        "OLDPWD",
        "GTK_CSD",
        "LS_COLORS",
        "WINE",
        "WINELOADER",
        "WINESERVER",
        "WINETRICKS_LATEST_VERSION_CHECK",
        "UMU_STORE",
        "CODENAME",
        "EXE",
        "PWD",
        // set by the build for itself
        "WINE_UPSCALER_REPLACE",
        "PROTON_WAYLAND_VULKAN_LAYER_ORDER",
    ];
    const PREFIX: &[&str] = &["STEAM_", "VR_", "XDG_", "LC_", "LD_", "VK_", "SDL_GAMECONTROLLER_", "MEDIACONV_", "PYROVEIL_"];
    EXACT.contains(&k) || PREFIX.iter().any(|p| k.starts_with(p))
}

/// The build's scripts: proton, its *.py files and one level of helper folders such as protonfixes (not
/// the Wine files, the per-game fixes, which sit a level deeper, or caches).
pub(crate) fn script_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![dir.join("proton")];
    let py = |p: &Path| p.extension().map(|x| x == "py").unwrap_or(false) && !p.ends_with("user_settings.py");
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = entry.path();
        if p.is_dir() {
            let name = entry.file_name();
            if ["files", "dist", "__pycache__", "licenses", "verbs", "vdf", "winetricks"].iter().any(|n| name == *n) {
                continue;
            }
            out.extend(fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| py(p)));
        } else if py(&p) {
            out.push(p);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Every environment variable the build's scripts look at that you could set yourself.
pub fn options(dir: &Path) -> Vec<BuildOption> {
    let mut found: BTreeMap<String, (bool, bool, bool)> = BTreeMap::new(); // read, toggle, assigned
    for f in script_files(dir) {
        let Some(text) = read_lossy(&f) else { continue };
        for c in READS.captures_iter(&text) {
            let (key, toggle, assign) = if let Some(m) = c.name("t") {
                (m.as_str(), true, false)
            } else if let Some(m) = c.name("g").or(c.name("i")) {
                (m.as_str(), false, false)
            } else {
                (c.name("s").unwrap().as_str(), false, c.name("eq").is_some())
            };
            let e = found.entry(key.to_string()).or_default();
            if assign {
                e.2 = true;
            } else {
                e.0 = true;
                e.1 |= toggle;
            }
        }
    }
    found.into_iter().filter(|(k, (read, _, _))| *read && !plumbing(k)).map(|(key, (_, toggle, assigned))| BuildOption { key, toggle, assigned }).collect()
}

static USER_SETTING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^\s*"([^"]+)"\s*:\s*"((?:[^"\\]|\\.)*)"\s*,?\s*$"#).unwrap());

/// Variables in the build's user_settings.py (None when it has none).
pub fn user_settings(dir: &Path) -> Option<BTreeMap<String, String>> {
    let text = read_lossy(&dir.join("user_settings.py"))?;
    Some(
        text.lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .filter_map(|l| USER_SETTING.captures(l).map(|c| (c[1].to_string(), c[2].replace("\\\"", "\"").replace("\\\\", "\\"))))
            .collect(),
    )
}

fn py_str(s: &str) -> String {
    serde_json::to_string(s).unwrap() // a JSON string is a valid Python string literal
}

/// Write (or, with no variables, remove) the build's user_settings.py.
pub fn write_user_settings(dir: &Path, vars: &BTreeMap<String, String>) -> Result<()> {
    let path = dir.join("user_settings.py");
    if vars.is_empty() {
        if path.exists() {
            fs::remove_file(&path)?;
        }
        return Ok(());
    }
    for k in vars.keys() {
        if k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            bail!("{k:?} is not a valid variable name");
        }
    }
    let mut s = String::from(
        "# Written by Proton Manager: your defaults for every game run with this Proton build.\n\
         # A game's own variables (launch options, Heroic settings) still win.\n\
         # Proton Manager writes this file again after each update of the build.\nuser_settings = {\n",
    );
    for (k, v) in vars {
        s.push_str(&format!("    {}: {},\n", py_str(k), py_str(v)));
    }
    s.push_str("}\n");
    if read_lossy(&path).as_deref() == Some(s.as_str()) {
        return Ok(());
    }
    write_atomic(&path, s.as_bytes())
}

const OURS: &str = "# Written by Proton Manager";

/// Was the build's user_settings.py written by Proton Manager (or is there none)?
fn ours(dir: &Path) -> bool {
    read_lossy(&dir.join("user_settings.py")).map(|t| t.starts_with(OURS)).unwrap_or(true)
}

/// Does the build understand this option? (`any`: everything passes it on.)
pub fn understands(dir: &Path, key: &str, any: bool) -> bool {
    any || options(dir).iter().any(|o| o.key == key)
}

/// The global options this build gets.
pub fn globals_for(dir: &Path, settings: &Settings) -> BTreeMap<String, String> {
    if settings.global_options.is_empty() {
        return BTreeMap::new();
    }
    let opts = options(dir);
    settings.global_options.iter().filter(|(k, g)| g.any || opts.iter().any(|o| &o.key == *k)).map(|(k, g)| (k.clone(), g.value.clone())).collect()
}

/// What the build's user_settings.py should hold: the global options it understands, then its own
/// defaults (which win).
pub fn effective(b: &Build, settings: &Settings) -> BTreeMap<String, String> {
    let mut m = globals_for(&b.dir, settings);
    if let Some(own) = settings.build_defaults.get(&b.name) {
        m.extend(own.clone());
    }
    m
}

/// Bring one build's user_settings.py in line with the settings. A hand-made file is first taken
/// over as the build's own defaults (and saved), so nothing in it is lost.
pub fn write_effective(ctx: &Ctx, b: &Build, settings: &mut Settings) -> Result<bool> {
    if b.location == "system" {
        return Ok(false); // not ours to write (owned by a package)
    }
    if !ours(&b.dir)
        && !settings.build_defaults.contains_key(&b.name)
        && let Some(vars) = user_settings(&b.dir).filter(|v| !v.is_empty())
    {
        settings.build_defaults.insert(b.name.clone(), vars);
        settings.save(ctx)?;
    }
    let want = effective(b, settings);
    let path = b.dir.join("user_settings.py");
    if want.is_empty() {
        if path.exists() && ours(&b.dir) {
            fs::remove_file(&path)?;
            return Ok(true);
        }
        return Ok(false);
    }
    if user_settings(&b.dir).as_ref() == Some(&want) && ours(&b.dir) {
        return Ok(false);
    }
    write_user_settings(&b.dir, &want)?;
    Ok(true)
}

// --- Proton's own settings file -------------------------------------------------------------
// Builds with proton_config.py (Proton-Wineland) read ~/.config/proton/config.ini's [global]
// section first thing, before anything else in the script. Some options are read that early
// (PROTON_RADV picks the Vulkan driver at the top of the script), long before user_settings.py
// is loaded, so the All games options are written there too. Values set on a game still win.

pub fn proton_ini_path(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".config/proton/config.ini")
}

fn reads_proton_ini(dir: &Path) -> bool {
    dir.join("proton_config.py").is_file()
}

/// Is the line `KEY = value` (or `KEY=value`)? Returns the key and value.
fn ini_entry(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_start();
    if t.is_empty() || t.starts_with(['#', ';', '[']) || line.starts_with([' ', '\t']) {
        return None;
    }
    let (k, v) = t.split_once('=')?;
    Some((k.trim(), v.trim()))
}

/// The variables in config.ini's [global] section.
pub fn proton_ini_global(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut inside = false;
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            inside = t == "[global]";
        } else if inside && let Some((k, v)) = ini_entry(l) {
            out.insert(k.to_string(), v.to_string());
        }
    }
    out
}

/// Bring config.ini's [global] section in line with the All games options the builds that read it
/// understand. Only what Proton Manager wrote is changed or removed: a value you set there yourself
/// stays. Returns whether the file changed.
pub fn sync_proton_ini(ctx: &Ctx, settings: &mut Settings) -> Result<bool> {
    let mut want = BTreeMap::new();
    for b in list(ctx).into_iter().filter(|b| reads_proton_ini(&b.dir)) {
        want.extend(globals_for(&b.dir, settings));
    }
    let path = proton_ini_path(ctx);
    let text = read_lossy(&path).unwrap_or_default();
    if text.is_empty() && want.is_empty() {
        if !settings.proton_ini.is_empty() {
            settings.proton_ini.clear();
            settings.save(ctx)?;
        }
        return Ok(false);
    }
    for v in want.values() {
        if v.contains(['\n', '\r', '\0']) {
            bail!("a value containing a line break cannot be written to Proton's config.ini");
        }
    }
    let have = proton_ini_global(&text);
    let old = &settings.proton_ini;
    // Ours: absent, or still holding the value Proton Manager wrote.
    let ours = |k: &str| have.get(k).is_none_or(|v| old.get(k) == Some(v));
    let set: BTreeMap<String, String> = want.into_iter().filter(|(k, _)| ours(k)).collect();
    let drop: Vec<&String> = old.keys().filter(|k| !set.contains_key(*k) && ours(k)).collect();

    let mut lines: Vec<String> = Vec::new();
    let mut inside = false;
    let mut seen = false;
    let mut done: Vec<String> = Vec::new();
    let flush = |lines: &mut Vec<String>, done: &[String]| {
        // the section's new keys, before its trailing blank lines
        let at = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
        let add: Vec<String> = set.iter().filter(|(k, _)| !done.contains(k)).map(|(k, v)| format!("{k} = {v}")).collect();
        lines.splice(at..at, add);
    };
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            if inside {
                flush(&mut lines, &done);
            }
            inside = t == "[global]";
            seen |= inside;
        } else if inside && let Some((k, _)) = ini_entry(l) {
            if let Some(v) = set.get(k) {
                if !done.iter().any(|d| d == k) {
                    lines.push(format!("{k} = {v}"));
                    done.push(k.to_string());
                }
                continue;
            }
            if drop.iter().any(|d| *d == k) {
                continue;
            }
        }
        lines.push(l.to_string());
    }
    if inside {
        flush(&mut lines, &done);
    }
    if !seen && !set.is_empty() {
        let mut head = vec!["[global]".to_string()];
        head.extend(set.iter().map(|(k, v)| format!("{k} = {v}")));
        if !lines.is_empty() {
            head.push(String::new());
        }
        lines.splice(0..0, head);
    }
    let mut new = lines.join("\n");
    if !new.is_empty() {
        new.push('\n');
    }
    // Nothing left but an empty [global] section: the file was only ours.
    let empty = new.lines().all(|l| l.trim().is_empty() || l.trim() == "[global]");
    let changed = if empty {
        let had = path.exists();
        if had {
            fs::remove_file(&path)?;
        }
        had
    } else if new != text {
        write_atomic(&path, new.as_bytes())?;
        true
    } else {
        false
    };
    if settings.proton_ini != set {
        settings.proton_ini = set;
        settings.save(ctx)?;
    }
    Ok(changed)
}

/// Put back every build's user_settings.py (after updates, installs and option changes).
pub fn reapply_defaults(ctx: &Ctx, settings: &Settings) -> Vec<String> {
    let mut s = settings.clone();
    let mut log = Vec::new();
    match sync_proton_ini(ctx, &mut s) {
        Ok(true) => log.push(format!("wrote the All games options to {}", proton_ini_path(ctx).display())),
        Ok(false) => {}
        Err(e) => log.push(format!("could not write {}: {e}", proton_ini_path(ctx).display())),
    }
    for b in list(ctx) {
        match write_effective(ctx, &b, &mut s) {
            Ok(true) => log.push(format!("wrote the options to {} ({})", b.name, b.location)),
            Ok(false) => {}
            Err(e) => log.push(format!("could not write options into {}: {e}", b.name)),
        }
    }
    log
}

// --- Proton-Wineland patch for SCSKiller ------------------------------------------------------
// Proton-Wineland reads Steam's folder as os.environ.get(..., ""), a form SCSKiller doesn't read, so it refuses to
// compile any game on it. Rewrite that one line into the form it reads, keeping the same behaviour when the
// variable is missing. Reapplied on every run, since each Wineland update brings the original back.

const WINELAND_OLD: &str = r#"steamdir = os.environ.get("STEAM_COMPAT_CLIENT_INSTALL_PATH", "")"#;
static WINELAND_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?m)^([ \t]*){}[ \t]*$", regex::escape(WINELAND_OLD))).unwrap());

pub fn wineland_scripts(ctx: &Ctx) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for base in [ctx.steam.join("compatibilitytools.d"), ctx.heroic.join("tools/proton")] {
        for d in subdirs(&base) {
            let script = d.join("proton");
            if read_lossy(&script).map(|t| WINELAND_RE.is_match(&t)).unwrap_or(false) {
                found.push(script);
            }
        }
    }
    found
}

pub fn patch_wineland(ctx: &Ctx, dry_run: bool, log: &mut dyn FnMut(String)) -> Vec<PathBuf> {
    let mut patched = Vec::new();
    for script in wineland_scripts(ctx) {
        if dry_run {
            log(format!("would patch {}", script.display()));
            continue;
        }
        // Read exactly: the script is written back whole.
        let text = match fs::read_to_string(&script) {
            Ok(t) => t,
            Err(e) => {
                log(format!("could not patch {}: {e}", script.display()));
                continue;
            }
        };
        let new = WINELAND_RE
            .replace(&text, |c: &regex::Captures| {
                format!(
                    "{0}os.environ.setdefault(\"STEAM_COMPAT_CLIENT_INSTALL_PATH\", \"\")\n{0}steamdir = os.environ[\"STEAM_COMPAT_CLIENT_INSTALL_PATH\"]",
                    &c[1]
                )
            })
            .into_owned();
        // Written beside it and renamed over it (keeping its permissions), so an interrupted
        // write can't leave the build with half a launcher script.
        match write_atomic(&script, new.as_bytes()) {
            Ok(()) => {
                log(format!("patched {} for SCSKiller", script.display()));
                patched.push(script);
            }
            Err(e) => log(format!("could not patch {}: {e}", script.display())),
        }
    }
    patched
}
