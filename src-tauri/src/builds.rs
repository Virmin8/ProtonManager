//! Installed Proton builds: where they are, their version, the defaults built into them, the options
//! their scripts read, and your own defaults (user_settings.py).

use crate::ctx::{Ctx, Settings, read_lossy, subdirs, write_atomic};
use anyhow::{Result, bail};
use regex::Regex;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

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

/// Scans by build folder, with a stamp of the files they read.
type ScanCache<T> = Mutex<HashMap<PathBuf, (u64, T)>>;

/// A scan of a build's scripts, kept until one of the files changes: every refresh reads every
/// build, and the scripts only change when the build is updated.
fn cached<T: Clone>(cache: &ScanCache<T>, dir: &Path, files: &[PathBuf], scan: impl FnOnce() -> T) -> T {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in files {
        let m = fs::metadata(f).ok();
        f.hash(&mut h);
        m.as_ref().and_then(|m| m.modified().ok()).hash(&mut h);
        m.map(|m| m.len()).hash(&mut h);
    }
    let stamp = h.finish();
    if let Some((s, v)) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(dir)
        && *s == stamp
    {
        return v.clone();
    }
    let v = scan();
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(dir.to_path_buf(), (stamp, v.clone()));
    v
}

static DEFAULTS: LazyLock<ScanCache<Vec<BuiltinDefault>>> = LazyLock::new(Default::default);
static OPTIONS: LazyLock<ScanCache<Vec<BuildOption>>> = LazyLock::new(Default::default);

/// Variables the build sets itself unless something else has (a static scan of its Python files).
pub fn builtin_defaults(dir: &Path) -> Vec<BuiltinDefault> {
    let mut files = vec![dir.join("proton")];
    if let Ok(rd) = fs::read_dir(dir) {
        let mut py: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().map(|x| x == "py").unwrap_or(false)).collect();
        py.sort();
        files.extend(py.into_iter().filter(|p| !p.ends_with("user_settings.py")));
    }
    cached(&DEFAULTS, dir, &files, || scan_defaults(&files))
}

fn scan_defaults(files: &[PathBuf]) -> Vec<BuiltinDefault> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for f in files {
        let Some(text) = read_lossy(f) else { continue };
        for c in SETDEFAULT.captures_iter(&text) {
            let (k, v) = (c[1].to_string(), c[2].to_string());
            if k == "STEAM_COMPAT_CLIENT_INSTALL_PATH" {
                continue; // set empty for Steam's own use, not an option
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

/// Settings only Wine's own compiled files read, and one file that reads each. The scripts never name
/// them, and the files also hold many internal names, so useful ones are added here by hand
/// (`proton-manager --options DIR` lists the names a build has; vars.ts describes these).
const WINE_OPTIONS: &[(&str, &str)] = &[
    ("PROTON_DUALSENSE_SPEAKER", "x86_64-unix/winepulse.so"),
    ("PROTON_WAYLAND_CURSOR_SCALE", "x86_64-unix/winewayland.so"),
    ("PROTON_XINPUT_ASYNC_POLL", "x86_64-windows/xinput1_4.dll"),
    ("PROTON_XINPUT_PERSISTENT_PLAYER1", "x86_64-windows/xinput1_4.dll"),
    ("WAYLANDDRV_COMPOSITE_OWNED_WINDOWS", "x86_64-unix/winewayland.so"),
    ("WINE_AVOID_UNSYNCED_TSC_CPUS", "x86_64-unix/ntdll.so"),
    ("WINE_PIPEWIRE_VIRTUAL_SURROUND", "x86_64-unix/winepipewire.so"),
];

/// The folder with the build's compiled Wine files.
fn wine_dir(dir: &Path) -> Option<PathBuf> {
    ["files/lib/wine", "files/lib64/wine", "dist/lib/wine", "dist/lib64/wine"].iter().map(|s| dir.join(s)).find(|p| p.join("x86_64-unix").is_dir())
}

/// Is this whole name in a compiled file: as plain text (Linux files) or UTF-16 (Windows files)?
fn names(bytes: &[u8], key: &str) -> bool {
    let wide = key.chars().map(String::from).collect::<Vec<_>>().join(r"\x00");
    regex::bytes::Regex::new(&format!(r"(?-u)\b{key}\b|{wide}\x00(?:[^A-Za-z0-9_]|$)")).is_ok_and(|re| re.is_match(bytes))
}

/// The WINE_OPTIONS this build has.
fn scan_wine_options(wine: &Path) -> Vec<BuildOption> {
    let mut read: HashMap<&str, Vec<u8>> = HashMap::new();
    WINE_OPTIONS
        .iter()
        .filter(|(key, file)| names(read.entry(file).or_insert_with(|| fs::read(wine.join(file)).unwrap_or_default()), key))
        .map(|(key, _)| BuildOption { key: key.to_string(), toggle: false, assigned: false })
        .collect()
}

/// Every PROTON_, WINE_ and WAYLANDDRV_ name in the build's compiled Wine files that `options` doesn't
/// list, internal ones too: for finding new settings after a build update (`--options`).
pub fn unlisted(dir: &Path) -> Vec<String> {
    let Some(wine) = wine_dir(dir) else { return Vec::new() };
    let plain = regex::bytes::Regex::new(r"(?-u)\b((?:PROTON|WINE|WAYLANDDRV)_[A-Z0-9_]*[A-Z0-9])\b").unwrap();
    let wide = regex::bytes::Regex::new(
        r"(?-u)((?:P\x00R\x00O\x00T\x00O\x00N|W\x00I\x00N\x00E|W\x00A\x00Y\x00L\x00A\x00N\x00D\x00D\x00R\x00V)\x00_\x00(?:[A-Z0-9_]\x00)*[A-Z0-9]\x00)\x00\x00",
    )
    .unwrap();
    let listed: BTreeSet<String> = options(dir).into_iter().map(|o| o.key).collect();
    let mut found = BTreeSet::new();
    for f in ["x86_64-unix", "x86_64-windows"].iter().filter_map(|d| fs::read_dir(wine.join(d)).ok()).flatten().flatten() {
        let Ok(bytes) = fs::read(f.path()) else { continue };
        for c in plain.captures_iter(&bytes).chain(wide.captures_iter(&bytes)) {
            found.insert(c[1].iter().filter(|b| **b != 0).map(|b| *b as char).collect::<String>());
        }
    }
    found.into_iter().filter(|k| !listed.contains(k) && !plumbing(k)).collect()
}

/// Every environment variable the build reads that you could set yourself: the ones its scripts look
/// at, and the known ones in its compiled files.
pub fn options(dir: &Path) -> Vec<BuildOption> {
    let scripts = script_files(dir);
    let wine = wine_dir(dir);
    let mut files = scripts.clone();
    if let Some(w) = &wine {
        let compiled: BTreeSet<&str> = WINE_OPTIONS.iter().map(|(_, f)| *f).collect();
        files.extend(compiled.into_iter().map(|f| w.join(f)));
    }
    cached(&OPTIONS, dir, &files, || {
        let mut out = scan_options(&scripts);
        for o in wine.as_deref().map(scan_wine_options).unwrap_or_default() {
            if !out.iter().any(|x| x.key == o.key) {
                out.push(o);
            }
        }
        out.sort_by(|a, b| a.key.cmp(&b.key));
        out
    })
}

fn scan_options(files: &[PathBuf]) -> Vec<BuildOption> {
    let mut found: BTreeMap<String, (bool, bool, bool)> = BTreeMap::new(); // read, toggle, assigned
    for f in files {
        let Some(text) = read_lossy(f) else { continue };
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
            bail!("values cannot contain line breaks");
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

/// Put back every build's user_settings.py and Proton's config.ini (after updates, installs and
/// option changes). Nothing is written when the settings cannot be read, or are missing while builds
/// still hold options Proton Manager wrote: acting on the defaults would remove them from every build.
pub fn reapply_defaults(ctx: &Ctx) -> Vec<String> {
    let _l = crate::ctx::settings_lock();
    let mut s = match Settings::try_load(ctx) {
        Ok(s) => s,
        Err(e) => return vec![format!("Build options left unchanged: {e:#}")],
    };
    let ours = |b: &Build| read_lossy(&b.dir.join("user_settings.py")).is_some_and(|t| t.starts_with(OURS));
    if !Settings::exists(ctx) && list(ctx).iter().any(ours) {
        return vec![format!("Build options left unchanged: {} is missing", ctx.settings_path().display())];
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(v: &[BuildOption]) -> Vec<&str> {
        v.iter().map(|o| o.key.as_str()).collect()
    }

    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn lists_settings_only_the_compiled_files_read() {
        let t = tempfile::tempdir().unwrap();
        let wine = t.path().join("files/lib/wine");
        for d in ["x86_64-unix", "x86_64-windows"] {
            fs::create_dir_all(wine.join(d)).unwrap();
        }
        fs::write(t.path().join("proton"), r#"self.check_environment("PROTON_USE_CNC_DDRAW", "cncddraw")"#).unwrap();
        // a longer name that only starts the same is another setting
        fs::write(wine.join("x86_64-unix/winepulse.so"), b"\x7fELF\0PROTON_DUALSENSE_SPEAKER\0PROTON_EAC_RUNTIME\0").unwrap();
        fs::write(wine.join("x86_64-unix/winewayland.so"), b"\0PROTON_WAYLAND_CURSOR_SCALE_OLD\0").unwrap();
        fs::write(wine.join("x86_64-windows/xinput1_4.dll"), [b"MZ\0\0".to_vec(), wide("PROTON_XINPUT_ASYNC_POLL")].concat()).unwrap();

        let found = options(t.path());
        assert_eq!(keys(&found), ["PROTON_DUALSENSE_SPEAKER", "PROTON_USE_CNC_DDRAW", "PROTON_XINPUT_ASYNC_POLL"]);
        assert!(found[1].toggle && !found[0].toggle && !found[0].assigned);
        assert_eq!(unlisted(t.path()), ["PROTON_EAC_RUNTIME", "PROTON_WAYLAND_CURSOR_SCALE_OLD"]);

        // an updated build is read again, though its scripts are the same
        fs::write(wine.join("x86_64-unix/winepipewire.so"), b"\0WINE_PIPEWIRE_VIRTUAL_SURROUND\0").unwrap();
        assert!(keys(&options(t.path())).contains(&"WINE_PIPEWIRE_VIRTUAL_SURROUND"));
    }

    #[test]
    fn a_build_without_wine_files_lists_its_scripts() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("proton"), r#"os.environ.get("PROTON_DOSBOX_WINDOWED", "0")"#).unwrap();
        assert_eq!(keys(&options(t.path())), ["PROTON_DOSBOX_WINDOWED"]);
        assert!(unlisted(t.path()).is_empty());
    }

    /// Each setting found in the compiled files needs a description, or it shows as "No description yet".
    #[test]
    fn compiled_settings_are_described() {
        let vars = include_str!("../../src/lib/vars.ts");
        for (key, _) in WINE_OPTIONS {
            assert!(vars.contains(&format!("\n  {key}: {{")), "{key} is not in vars.ts");
        }
    }
}
