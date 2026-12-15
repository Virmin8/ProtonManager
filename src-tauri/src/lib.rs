pub mod builds;
pub mod ctx;
pub mod games;
pub mod heroic;
pub mod installer;
pub mod launch;
pub mod launchers;
pub mod selfupdate;
pub mod services;
pub mod steam;
pub mod sync;
pub mod system;
pub mod upscalers;
pub mod upgrades;
pub mod notes;
pub mod vdf;

use ctx::{Ctx, Settings};
use games::{Game, LaunchChange, Target};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tauri::{AppHandle, Emitter};

#[derive(Serialize)]
pub struct BuildInfo {
    #[serde(flatten)]
    pub build: builds::Build,
    pub used_by: usize,
    pub builtin: Vec<builds::BuiltinDefault>,
    /// Every variable its scripts read that you can set.
    pub options: Vec<builds::BuildOption>,
    /// What its user_settings.py holds now.
    pub user: Option<BTreeMap<String, String>>,
    /// Your saved defaults for it (put back after updates).
    pub saved: Option<BTreeMap<String, String>>,
    /// Options on for every game that this build gets (key -> value).
    pub global: BTreeMap<String, String>,
    /// PROTON_USE_OPTISCALER=nightly works: the build fetches OptiScaler's nightly releases.
    pub optiscaler_nightly: bool,
    /// What its upscaler updaters install (None: it has none).
    pub upgrades: Option<upgrades::Catalog>,
    /// Where it came from and whether it's auto-updated.
    pub installed: installer::Installed,
    /// Steam runs games without their own setting on it.
    pub steam_default: bool,
}

#[derive(Serialize)]
pub struct Overview {
    /// Launchers found, each with the folder its own Proton copies go in.
    pub launchers: Vec<launchers::Launcher>,
    pub games: Vec<Game>,
    pub builds: Vec<BuildInfo>,
    pub steam_running: bool,
    pub heroic_running: bool,
    pub settings: Settings,
    pub xvfb: bool,
    pub sync_running: bool,
    pub installing: bool,
    /// MangoHud is turned on for every game in ~/.config/environment.d (Goverlay's Global Enable).
    pub mangohud_global: bool,
    /// GPU maker, Wayland and ntsync, for recommending Proton options.
    pub system: system::System,
    /// The Proton folder Heroic gives games it hasn't set up yet.
    pub heroic_default: Option<String>,
}

static SYNC_RUNNING: AtomicBool = AtomicBool::new(false);
static INSTALLING: AtomicBool = AtomicBool::new(false);
static JOB: AtomicU64 = AtomicU64::new(1);

pub fn overview(ctx: &Ctx) -> Overview {
    let games = games::all(ctx);
    let settings = Settings::load(ctx);
    let default_tool = steam::mapping(ctx).get("0").cloned();
    let builds = builds::list(ctx)
        .into_iter()
        .map(|b| {
            let dir = b.dir.to_string_lossy();
            BuildInfo {
                used_by: games.iter().filter(|g| g.proton_dir == dir).count(),
                builtin: builds::builtin_defaults(&b.dir),
                options: builds::options(&b.dir),
                user: builds::user_settings(&b.dir),
                saved: settings.build_defaults.get(&b.name).cloned(),
                optiscaler_nightly: b.dir.join("protonfixes/optiscaler_nightly.py").is_file(),
                upgrades: upgrades::catalog(ctx, &b.dir),
                global: if b.location == "system" { BTreeMap::new() } else { builds::globals_for(&b.dir, &settings) },
                installed: installer::identify(&b.dir),
                steam_default: b.steam_name.is_some() && b.steam_name == default_tool,
                build: b,
            }
        })
        .collect();
    Overview {
        games,
        launchers: launchers::all(ctx),
        builds,
        steam_running: steam::running(),
        heroic_running: heroic::running(),
        settings,
        xvfb: ctx::which("xvfb-run").is_some(),
        sync_running: SYNC_RUNNING.load(Ordering::SeqCst),
        installing: INSTALLING.load(Ordering::SeqCst),
        mangohud_global: !games::global_mangohud_files(ctx).is_empty(),
        system: system::detect(),
        heroic_default: heroic::default_tool(ctx).map(|d| d.to_string_lossy().into_owned()),
    }
}

type CmdResult<T> = Result<T, String>;

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// For testing: PM_START="launch|build:<dir>|install|settings;src:id,src:id" opens a screen with games selected.
#[tauri::command]
fn start_view() -> Option<String> {
    std::env::var("PM_START").ok()
}

/// Turn off MangoHud for every game, so each game's own toggle decides.
#[tauri::command]
async fn disable_global_mangohud() -> CmdResult<usize> {
    games::disable_global_mangohud(&Ctx::from_env()).map_err(err)
}

#[tauri::command]
async fn get_overview() -> Overview {
    overview(&Ctx::from_env())
}

#[tauri::command]
async fn set_proton(targets: Vec<Target>, build_dir: Option<String>) -> CmdResult<usize> {
    games::set_proton(&Ctx::from_env(), &targets, build_dir.as_deref().map(Path::new)).map_err(err)
}

/// Make another build Steam's default for games without their own setting.
#[tauri::command]
async fn set_steam_default(build_dir: String) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let tool = steam::tools(&ctx)
        .into_values()
        .find(|t| t.dir == Path::new(&build_dir))
        .ok_or_else(|| "Steam can't use that build".to_string())?;
    steam::set_tool(&ctx, &["0".into()], Some(&tool.internal)).map_err(err)
}

#[tauri::command]
async fn launch_preview(targets: Vec<Target>, change: LaunchChange) -> BTreeMap<String, String> {
    let ids: Vec<String> = targets.into_iter().filter(|t| t.src == "steam").map(|t| t.id).collect();
    games::steam_launch_preview(&Ctx::from_env(), &ids, &change)
}

#[tauri::command]
async fn apply_launch(targets: Vec<Target>, change: LaunchChange) -> CmdResult<usize> {
    games::apply_launch(&Ctx::from_env(), &targets, &change).map_err(err)
}

#[tauri::command]
async fn close_steam() -> bool {
    steam::close(40)
}

#[tauri::command]
async fn close_heroic() -> bool {
    heroic::close(20)
}

/// Start Steam again after a change that needed it closed.
#[tauri::command]
async fn start_steam() -> CmdResult<()> {
    steam::start().map_err(err)
}

/// Start Heroic again after a change that needed it closed.
#[tauri::command]
async fn start_heroic() -> CmdResult<()> {
    heroic::start().map_err(err)
}

#[tauri::command]
async fn set_build_defaults(name: String, dir: String, vars: BTreeMap<String, String>) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let mut s = Settings::load(&ctx);
    if vars.is_empty() {
        s.build_defaults.remove(&name);
    } else {
        s.build_defaults.insert(name, vars);
    }
    s.save(&ctx).map_err(err)?;
    let b = builds::list(&ctx).into_iter().find(|b| b.dir == Path::new(&dir)).ok_or_else(|| "That build is gone".to_string())?;
    builds::write_effective(&ctx, &b, &mut s).map_err(err)?;
    Ok(())
}

/// Turn a Proton option on (value) or off (None) for every game, through each build that
/// understands it. Returns how many builds now have it.
#[tauri::command]
async fn set_global_option(key: String, value: Option<String>, any: bool) -> CmdResult<usize> {
    let ctx = Ctx::from_env();
    let mut s = Settings::load(&ctx);
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("{key:?} isn't a valid variable name"));
    }
    match &value {
        Some(v) => s.global_options.insert(key.clone(), ctx::GlobalOption { value: v.clone(), any }),
        None => s.global_options.remove(&key),
    };
    s.save(&ctx).map_err(err)?;
    let mut errors = Vec::new();
    let mut n = 0;
    for b in builds::list(&ctx) {
        if let Err(e) = builds::write_effective(&ctx, &b, &mut s) {
            errors.push(format!("{}: {e}", b.name));
        }
        if b.location != "system" && value.is_some() && builds::understands(&b.dir, &key, any) {
            n += 1;
        }
    }
    if errors.is_empty() { Ok(n) } else { Err(errors.join("; ")) }
}

/// Upscalers each game ships, by game key.
fn upscalers_of(ctx: &Ctx, games: &[Game], force: bool) -> BTreeMap<String, upscalers::Found> {
    let list: Vec<(String, std::path::PathBuf, i64)> = games
        .iter()
        .map(|g| {
            // A Steam update rewrites the game's manifest: rescan then.
            let changed = if g.src == "steam" {
                let manifest = Path::new(&g.compat).parent().and_then(Path::parent).map(|sa| sa.join(format!("appmanifest_{}.acf", g.id)));
                manifest.and_then(|m| std::fs::metadata(m).ok()).and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0)
            } else {
                0
            };
            (games::key(g), std::path::PathBuf::from(&g.dir), changed)
        })
        .collect();
    upscalers::for_games(ctx, &list, force)
}

/// Descriptions for options the app has none written for: from release notes or script comments.
#[tauri::command]
async fn option_notes(dirs: Vec<String>, keys: Vec<String>) -> BTreeMap<String, notes::Note> {
    let ctx = Ctx::from_env();
    let dirs: Vec<&Path> = dirs.iter().map(Path::new).collect();
    notes::describe(&ctx, &dirs, &keys)
}

/// DLSS, FSR and XeSS each game ships (cached; force: look again).
#[tauri::command]
async fn upscalers(force: bool) -> BTreeMap<String, upscalers::Found> {
    let ctx = Ctx::from_env();
    let games = games::all(&ctx);
    upscalers_of(&ctx, &games, force)
}

/// Make a build Heroic's default for games it hasn't set up yet.
#[tauri::command]
async fn set_heroic_default(build_dir: String) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let tool = heroic::tool_for_dir(&ctx, Path::new(&build_dir)).map_err(err)?;
    heroic::set_default_tool(&ctx, &tool).map_err(err)
}

#[derive(Deserialize)]
struct SettingsPatch {
    hide_wineboot: Option<bool>,
    notify: Option<bool>,
    patch_wineland: Option<bool>,
    settle: Option<u64>,
}

#[tauri::command]
async fn save_settings(patch: SettingsPatch) -> CmdResult<Settings> {
    let ctx = Ctx::from_env();
    let mut s = Settings::load(&ctx);
    if let Some(v) = patch.hide_wineboot {
        s.hide_wineboot = v
    }
    if let Some(v) = patch.notify {
        s.notify = v
    }
    if let Some(v) = patch.patch_wineland {
        s.patch_wineland = v
    }
    if let Some(v) = patch.settle {
        s.settle = v
    }
    s.save(&ctx).map_err(err)?;
    Ok(s)
}

/// Make a variant the default for a Proton family (None: no default). Latest builds switch on their next update.
#[tauri::command]
async fn set_default_variant(source: String, variant: Option<String>) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let src = installer::source(&source).map_err(err)?;
    let mut s = Settings::load(&ctx);
    match variant {
        Some(v) if src.variants.iter().any(|x| x.id == v) => {
            s.variants.insert(source, v);
        }
        Some(v) => return Err(format!("{} has no variant {v}", src.title)),
        None => {
            s.variants.remove(&source);
        }
    }
    s.save(&ctx).map_err(err)
}

#[tauri::command]
async fn save_preset(name: String, change: LaunchChange) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Give the preset a name".into());
    }
    let mut s = Settings::load(&ctx);
    s.presets.insert(name, change);
    s.save(&ctx).map_err(err)
}

#[tauri::command]
async fn delete_preset(name: String) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let mut s = Settings::load(&ctx);
    s.presets.remove(&name);
    s.save(&ctx).map_err(err)
}

/// Start a prefix sync in the background; progress comes as "sync-event", the end as "sync-done".
#[tauri::command]
async fn sync_now(app: AppHandle, only: Option<Vec<Target>>) -> CmdResult<()> {
    if SYNC_RUNNING.swap(true, Ordering::SeqCst) {
        return Err("A sync is already running".into());
    }
    std::thread::spawn(move || {
        let ctx = Ctx::from_env();
        let mut on_event = |e: sync::Event| {
            let _ = app.emit("sync-event", e);
        };
        let r = sync::sync(
            &ctx,
            sync::Options {
                dry_run: false,
                settle: Some(0),
                only: only.map(|v| v.into_iter().collect::<HashSet<_>>()),
                on_event: &mut on_event,
            },
        );
        SYNC_RUNNING.store(false, Ordering::SeqCst);
        let _ = app.emit("sync-done", r);
    });
    Ok(())
}

// --- installing builds --------------------------------------------------------------------------

#[derive(Serialize)]
struct CatalogVariant {
    id: &'static str,
    label: &'static str,
}

#[derive(Serialize)]
struct CatalogSource {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    repo: &'static str,
    latest_name: &'static str,
    variants: Vec<CatalogVariant>,
}

#[tauri::command]
fn catalog() -> Vec<CatalogSource> {
    installer::SOURCES
        .iter()
        .map(|s| CatalogSource {
            id: s.id,
            title: s.title,
            description: s.description,
            repo: s.repo,
            latest_name: s.latest_name,
            variants: s.variants.iter().map(|v| CatalogVariant { id: v.id, label: v.label }).collect(),
        })
        .collect()
}

#[derive(Serialize)]
struct ReleaseInfo {
    tag: String,
    name: String,
    prerelease: bool,
    /// Marked broken by its maker; never picked for Latest.
    bad: bool,
    published: String,
    url: String,
    /// Its release notes (GitHub markdown).
    notes: String,
    /// variant id -> download size in bytes
    variants: BTreeMap<String, u64>,
}

#[tauri::command]
async fn releases(source: String, force: bool) -> CmdResult<Vec<ReleaseInfo>> {
    let ctx = Ctx::from_env();
    let src = installer::source(&source).map_err(err)?;
    let rels = installer::releases(&ctx, src, force).map_err(err)?;
    Ok(rels
        .iter()
        .map(|r| ReleaseInfo {
            tag: r.tag_name.clone(),
            name: r.name.clone().unwrap_or_default(),
            prerelease: r.prerelease,
            bad: r.bad(),
            published: r.published_at.clone().unwrap_or_default(),
            url: r.html_url.clone(),
            notes: r.body.clone().unwrap_or_default(),
            variants: src.variants.iter().filter_map(|v| r.archive(src, v.id).map(|a| (v.id.to_string(), a.size))).collect(),
        })
        .collect())
}

#[derive(Serialize, Clone)]
struct InstallEvent {
    job: u64,
    source: String,
    tag: String,
    progress: Option<installer::Progress>,
    done: bool,
    error: Option<String>,
    dir: Option<String>,
}

fn after_builds_changed(ctx: &Ctx) {
    let s = Settings::load(ctx);
    if s.patch_wineland {
        builds::patch_wineland(ctx, false, &mut |_| {});
    }
    builds::reapply_defaults(ctx, &s);
    services::refresh_path_unit(ctx);
}

/// Download and install in the background: "install-progress" events, then one with done: true.
#[tauri::command]
async fn install_build(app: AppHandle, req: installer::InstallRequest) -> CmdResult<u64> {
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return Err("Another install is running; wait for it to finish".into());
    }
    let job = JOB.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        let ctx = Ctx::from_env();
        let (source, tag) = (req.source.clone(), req.tag.clone());
        let mut on_progress = |p: installer::Progress| {
            let _ = app.emit(
                "install-progress",
                InstallEvent { job, source: source.clone(), tag: tag.clone(), progress: Some(p), done: false, error: None, dir: None },
            );
        };
        let r = installer::install(&ctx, &req, &mut on_progress);
        if r.is_ok() {
            after_builds_changed(&ctx);
        }
        INSTALLING.store(false, Ordering::SeqCst);
        let _ = app.emit(
            "install-progress",
            InstallEvent {
                job,
                source: req.source.clone(),
                tag: req.tag.clone(),
                progress: None,
                done: true,
                error: r.as_ref().err().map(|e| format!("{e:#}")),
                dir: r.ok().and_then(|d| d.first().map(|d| d.to_string_lossy().into_owned())),
            },
        );
    });
    Ok(job)
}

#[derive(Serialize)]
struct Updates {
    updates: Vec<installer::UpdateInfo>,
    errors: Vec<String>,
}

/// Give another launcher its own copy of a build.
#[tauri::command]
async fn add_to_launcher(dir: String, launcher: String) -> CmdResult<String> {
    let ctx = Ctx::from_env();
    let made = installer::add_to_launcher(&ctx, Path::new(&dir), &launcher).map_err(err)?;
    after_builds_changed(&ctx);
    Ok(made.to_string_lossy().into_owned())
}

#[tauri::command]
async fn check_updates(force: bool) -> Updates {
    let (updates, errors) = installer::updates(&Ctx::from_env(), force);
    Updates { updates, errors }
}

#[tauri::command]
async fn uninstall_build(dir: String) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    installer::uninstall(&ctx, Path::new(&dir)).map_err(err)?;
    services::refresh_path_unit(&ctx);
    Ok(())
}

// --- system setup ---------------------------------------------------------------------------

#[tauri::command]
async fn service_status() -> services::Status {
    services::status(&Ctx::from_env())
}

#[tauri::command]
async fn setup_services(disable_protonplus: bool) -> CmdResult<Vec<String>> {
    services::setup(&Ctx::from_env(), disable_protonplus).map_err(err)
}

#[tauri::command]
async fn set_unit(unit: String, on: bool) -> CmdResult<()> {
    services::set_unit(&unit, on).map_err(err)
}

pub fn run_gui() {
    prepare_gui();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_overview,
            start_view,
            option_notes,
            set_proton,
            set_steam_default,
            launch_preview,
            apply_launch,
            close_steam,
            close_heroic,
            start_steam,
            start_heroic,
            disable_global_mangohud,
            set_build_defaults,
            set_global_option,
            upscalers,
            set_heroic_default,
            save_settings,
            save_preset,
            set_default_variant,
            delete_preset,
            sync_now,
            catalog,
            releases,
            install_build,
            check_updates,
            add_to_launcher,
            uninstall_build,
            service_status,
            setup_services,
            set_unit,
            app_update,
            restart_app
        ])
        .run(tauri::generate_context!())
        .expect("error while running Proton Manager");
}

/// Is a newer Proton Manager out, or already installed by pacman and waiting for a restart?
#[tauri::command]
async fn app_update(force: bool) -> selfupdate::AppUpdate {
    selfupdate::check(&Ctx::from_env(), force)
}

/// Start the version now on disk (pacman replaced it under the running app) and quit this one.
#[tauri::command]
fn restart_app(app: tauri::AppHandle) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let exe = if services::packaged(&ctx) { ctx.package_bin.clone() } else { std::env::current_exe().map_err(|e| err(e.into()))? };
    std::process::Command::new(&exe).spawn().map_err(|e| err(anyhow::anyhow!("starting {}: {e}", exe.display())))?;
    app.exit(0);
    Ok(())
}

/// Before the window opens: move over to the pacman package if it's installed, and on a fresh
/// install set up the background services (prefix sync, hourly Proton updates) for this user.
fn prepare_gui() {
    let ctx = Ctx::from_env();
    for line in services::adopt_package(&ctx) {
        eprintln!("proton-manager: {line}");
    }
    if services::packaged(&ctx) {
        // The old ~/.local/bin copy (just removed above) was started: run the package's instead.
        // Only that copy: a development build elsewhere keeps running itself.
        let me = std::env::current_exe().unwrap_or_default();
        let me = me.to_string_lossy();
        if me.trim_end_matches(" (deleted)") == services::bin_path(&ctx).to_string_lossy() {
            use std::os::unix::process::CommandExt;
            let e = std::process::Command::new(&ctx.package_bin).args(std::env::args_os().skip(1)).exec();
            eprintln!("proton-manager: couldn't start {}: {e}", ctx.package_bin.display());
        }
        if services::never_set_up(&ctx) {
            match services::setup(&ctx, false) {
                Ok(log) => log.iter().for_each(|l| eprintln!("proton-manager: {l}")),
                Err(e) => eprintln!("proton-manager: setting up the services failed: {e:#}"),
            }
        }
    }
}

const HELP: &str = "Proton Manager

  proton-manager                 open the app
  proton-manager --list          list games and Proton builds (changes nothing)
  proton-manager --options DIR   list the variables a build's scripts read (changes nothing)
  proton-manager --describe KEY  what an option does, from release notes or build scripts
  proton-manager --upscalers     list the DLSS, FSR and XeSS each game ships (rescans; changes nothing)
  proton-manager --dry-run       show which prefixes a sync would update
  proton-manager --sync [--settle N]
                                 update out-of-date prefixes (what the systemd service runs)
  proton-manager --check-updates show which auto-updated builds would change (changes nothing)
  proton-manager --update-builds [--force]
                                 update auto-updated (\"Latest\") builds, then sync prefixes
  proton-manager --install SOURCE [TAG|latest] [--variant V] [--pinned] [--for steam,heroic]
                                 install a build for every launcher found, or the ones given
                                 (sources: ge cachyos wineland dwproton em rtsp sarek)
  proton-manager --uninstall DIR remove a build folder
  proton-manager --setup         install to ~/.local/bin, add the menu entry and systemd units,
                                 and turn off ProtonPlus's update timer
";

fn print_sync(ctx: &Ctx, dry_run: bool, settle: Option<u64>) -> i32 {
    let mut on_event = |e: sync::Event| {
        if let sync::Event::Log { line } = e {
            println!("{line}");
        }
    };
    match sync::sync(ctx, sync::Options { dry_run, settle, only: None, on_event: &mut on_event }) {
        Some(r) if !r.failed.is_empty() => 1,
        _ => 0,
    }
}

/// Command-line mode (for the systemd units and for checks). Returns the exit code, or None to open the app.
pub fn run_cli(args: &[String]) -> Option<i32> {
    let has = |f: &str| args.iter().any(|a| a == f);
    let value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let ctx = Ctx::from_env();
    // The services may still point at an old ~/.local/bin copy: move them to the package's.
    if !has("--help") && !has("-h") {
        for line in services::adopt_package(&ctx) {
            eprintln!("proton-manager: {line}");
        }
    }
    if has("--help") || has("-h") {
        print!("{HELP}");
        return Some(0);
    }
    if let Some(key) = value("--describe") {
        let dirs: Vec<std::path::PathBuf> = builds::list(&ctx).into_iter().map(|b| b.dir).collect();
        let refs: Vec<&Path> = dirs.iter().map(|d| d.as_path()).collect();
        match notes::describe(&ctx, &refs, &[key.clone()]).remove(&key) {
            Some(n) => println!("{}\n(from {})", n.text, n.from),
            None => println!("Nothing found for {key}"),
        }
        return Some(0);
    }
    if let Some(dir) = value("--options") {
        for o in builds::options(Path::new(&dir)) {
            println!("{}{}{}", o.key, if o.toggle { " (switch)" } else { "" }, if o.assigned { " (also set by the build)" } else { "" });
        }
        return Some(0);
    }
    if has("--upscalers") {
        let games = games::all(&ctx);
        let found = upscalers_of(&ctx, &games, true);
        for g in &games {
            let f = found.get(&games::key(g));
            let mut parts = Vec::new();
            if let Some(f) = f {
                if let Some(v) = &f.dlss { parts.push(format!("DLSS {v}{}{}", if f.dlss_fg { " +FG" } else { "" }, if f.dlss_rr { " +RR" } else { "" })); }
                if let Some(x) = &f.fsr { parts.push(format!("{} {}{}{}", x.label, x.version.clone().unwrap_or_default(), if x.upgradable { " (FSR 4 upgradable)" } else { "" }, if f.fsr_fg { " +FG" } else { "" })); }
                if let Some(v) = &f.xess { parts.push(format!("XeSS {v}{}", if f.xess_fg { " +FG" } else { "" })); }
                if f.optiscaler_files { parts.push("OptiScaler files".into()); }
            }
            println!("{:6} {:36} {}", g.src, g.name, if f.is_none() { "(folder not found)".to_string() } else if parts.is_empty() { "none found".to_string() } else { parts.join(" | ") });
        }
        return Some(0);
    }
    if has("--list") {
        let ov = overview(&ctx);
        for g in &ov.games {
            let env: Vec<String> = g.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
            let wr: Vec<&str> = [(g.mangohud, "mangohud"), (g.gamemode, "gamemode"), (g.gamescope, "gamescope")]
                .iter()
                .filter(|(on, _)| *on)
                .map(|(_, n)| *n)
                .collect();
            println!("{:6} {:40} {:26} {:10} {} [{}] {}", g.src, g.name, g.tool_label, g.state, env.join(" "), wr.join(","), g.extra);
        }
        for b in &ov.builds {
            println!(
                "build {:7} {:30} {:32} used_by={} source={} latest={}{}",
                b.build.location,
                b.build.name,
                b.build.version,
                b.used_by,
                b.installed.source.as_deref().unwrap_or("?"),
                b.installed.latest,
                if b.steam_default { " (Steam default)" } else { "" }
            );
        }
        return Some(0);
    }
    if has("--setup") {
        return Some(match services::setup(&ctx, true) {
            Ok(log) => {
                log.iter().for_each(|l| println!("{l}"));
                0
            }
            Err(e) => {
                eprintln!("setup failed: {e:#}");
                1
            }
        });
    }
    if has("--check-updates") {
        let (ups, errors) = installer::updates(&ctx, has("--force"));
        errors.iter().for_each(|e| eprintln!("couldn't check {e}"));
        for u in &ups {
            println!("{} {}: {} -> {}{}", if u.rollback { "rollback" } else if u.variant_change { "variant" } else { "update" }, u.dir.display(), u.current, u.newest, if u.rollback { " (installed release is marked broken)".to_string() } else if u.variant_change { format!(" (switch to your default variant {})", u.variant) } else { String::new() });
        }
        if ups.is_empty() {
            println!("all auto-updated builds are current");
        }
        return Some(0);
    }
    if has("--update-builds") {
        let n = installer::update_all(&ctx, has("--force"), &mut |l| println!("{l}"));
        if n == 0 {
            println!("all auto-updated builds are current");
            return Some(0);
        }
        after_builds_changed(&ctx);
        return Some(print_sync(&ctx, false, Some(0)));
    }
    if let Some(src_id) = value("--install") {
        let src = match installer::source(&src_id) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{e}");
                return Some(2);
            }
        };
        let rels = match installer::releases(&ctx, src, false) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{e:#}");
                return Some(1);
            }
        };
        let want = args.iter().skip_while(|a| *a != "--install").nth(2).filter(|a| !a.starts_with("--")).cloned();
        let rel = match want.as_deref() {
            None | Some("latest") => installer::newest(&rels),
            Some(t) => rels.iter().find(|r| r.tag_name == t),
        };
        let Some(rel) = rel else {
            eprintln!("no such release");
            return Some(1);
        };
        let req = installer::InstallRequest {
            source: src.id.into(),
            tag: rel.tag_name.clone(),
            variant: value("--variant").unwrap_or_else(|| "x86_64".into()),
            launchers: value("--for").map(|v| v.split(',').map(str::to_string).collect()).unwrap_or_default(),
            latest: !has("--pinned"),
            dest: None,
            folder: None,
        };
        println!("installing {} {}", src.title, rel.tag_name);
        let mut last = String::new();
        return Some(match installer::install(&ctx, &req, &mut |p| {
            let line = format!("{} {}%", p.phase, if p.total > 0 { p.done * 100 / p.total } else { 0 });
            if line != last && (p.done == p.total || p.done % (64 << 20) < (4 << 20)) {
                println!("{line}");
                last = line;
            }
        }) {
            Ok(dir) => {
                after_builds_changed(&ctx);
                dir.iter().for_each(|d| println!("installed {}", d.display()));
                0
            }
            Err(e) => {
                eprintln!("install failed: {e:#}");
                1
            }
        });
    }
    if let Some(dir) = value("--uninstall") {
        return Some(match installer::uninstall(&ctx, Path::new(&dir)) {
            Ok(()) => {
                services::refresh_path_unit(&ctx);
                println!("removed {dir}");
                0
            }
            Err(e) => {
                eprintln!("{e:#}");
                1
            }
        });
    }
    if has("--sync") || has("--dry-run") {
        let settle = value("--settle").and_then(|v| v.parse().ok());
        return Some(print_sync(&ctx, has("--dry-run"), settle));
    }
    None
}
