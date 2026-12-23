pub mod audio;
pub mod builds;
pub mod ctx;
pub mod games;
pub mod heroic;
pub mod installer;
pub mod launch;
pub mod launched;
pub mod launchers;
pub mod library;
pub mod notes;
pub mod others;
pub mod protondb;
pub mod scskiller;
pub mod selfupdate;
pub mod services;
pub mod shadercache;
pub mod steam;
pub mod storage;
pub mod sync;
pub mod system;
pub mod upgrades;
pub mod upscalers;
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
    /// The frame rate limit in MangoHud.conf (0: none); null when there is no MangoHud.conf.
    pub mangohud_fps_limit: Option<u32>,
    /// GPU maker, Wayland and ntsync, for recommending Proton options.
    pub system: system::System,
    /// The Proton folder Heroic gives games it hasn't set up yet.
    pub heroic_default: Option<String>,
    /// Launchers (steam, heroic, lutris, faugus) and tools (mangohud, gamemode) installed on this PC:
    /// the page only mentions these.
    pub installed: Vec<String>,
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
        mangohud_fps_limit: games::mangohud_fps_limit(ctx),
        system: system::detect(),
        heroic_default: if ctx.installed("heroic") { heroic::default_tool(ctx).map(|d| d.to_string_lossy().into_owned()) } else { None },
        installed: ["steam", "heroic", "lutris", "faugus"]
            .into_iter()
            .filter(|l| ctx.installed(l))
            .map(String::from)
            // tools the game switches need: Steam and Heroic cannot start a game whose wrapper is missing
            .chain([("mangohud", "mangohud"), ("gamemode", "gamemoderun")].into_iter().filter(|(_, bin)| ctx::which(bin).is_some()).map(|(n, _)| n.to_string()))
            .collect(),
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

/// For testing: PM_THEME="classic|flat:light|dark|system" shows that theme without saving it.
#[tauri::command]
fn start_theme() -> Option<String> {
    std::env::var("PM_THEME").ok()
}

/// Turn off MangoHud for every game, so each game's own toggle decides.
#[tauri::command]
async fn disable_global_mangohud() -> CmdResult<usize> {
    games::disable_global_mangohud(&Ctx::from_env()).map_err(err)
}

/// Sound cards and their output profiles; empty when pactl is not installed.
#[tauri::command]
async fn audio_cards() -> Vec<audio::Card> {
    if audio::available() { audio::cards() } else { Vec::new() }
}

/// The sound card profile games get (empty card: off). Turning it off during a game still puts the
/// sound back when the game closes.
#[tauri::command]
async fn set_game_audio(card: String, profile: String) -> CmdResult<Settings> {
    let ctx = Ctx::from_env();
    let mut s = Settings::load(&ctx);
    s.game_audio = (!card.is_empty() && !profile.is_empty()).then_some(audio::GameAudio { card, profile });
    s.save(&ctx).map_err(err)?;
    Ok(s)
}

/// The frame rate limit for every game with MangoHud on (0: none), in MangoHud.conf.
#[tauri::command]
async fn set_mangohud_fps_limit(limit: u32) -> CmdResult<()> {
    games::set_mangohud_fps_limit(&Ctx::from_env(), limit).map_err(err)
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
    let tool = steam::tools(&ctx).into_values().find(|t| t.dir == Path::new(&build_dir)).ok_or_else(|| "Steam cannot use this build".to_string())?;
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
        return Err(format!("{key:?} is not a valid variable name"));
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
    if let Err(e) = builds::sync_proton_ini(&ctx, &mut s) {
        errors.push(format!("{}: {e}", builds::proton_ini_path(&ctx).display()));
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
                manifest
                    .and_then(|m| std::fs::metadata(m).ok())
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0)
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
    settle: Option<u64>,
    own_shader_cache: Option<bool>,
    tidy_shader_caches: Option<bool>,
    scskiller_compile: Option<bool>,
    start_scskiller: Option<bool>,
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
    if let Some(v) = patch.settle {
        s.settle = v
    }
    let cache = patch.own_shader_cache.filter(|v| *v != s.own_shader_cache);
    if let Some(v) = cache {
        s.own_shader_cache = v
    }
    let tidy_now = patch.tidy_shader_caches == Some(true) && !s.tidy_shader_caches;
    if let Some(v) = patch.tidy_shader_caches {
        s.tidy_shader_caches = v
    }
    if let Some(v) = patch.scskiller_compile {
        s.scskiller_compile = v
    }
    if let Some(v) = patch.start_scskiller {
        s.start_scskiller = v
    }
    s.save(&ctx).map_err(err)?;
    if tidy_now {
        std::thread::spawn(|| shadercache::tidy(&Ctx::from_env()));
    }
    if cache.is_some() {
        // SCSKiller compiles into the folder the game will read
        others::list_for_scskiller(&ctx, &library::Library::load(&ctx)).map_err(err)?;
    }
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
            sync::Options { dry_run: false, settle: Some(0), only: only.map(|v| v.into_iter().collect::<HashSet<_>>()), on_event: &mut on_event },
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
        // Opening Proton Manager again shows the one already running (in the tray, say).
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !args.iter().any(|a| a == "--autostart" || a == "--minimized") {
                show_window(app);
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            roll_back_build,
            stop_skipping,
            scskiller_status,
            shader_caches,
            open_steam_store,
            remove_shader_cache,
            launch_seen,
            backup_snapshot,
            storage_scan,
            storage_remove,
            storage_clear,
            scs_compile,
            scskiller_window,
            scskiller_start,
            scskiller_stop,
            get_overview,
            start_view,
            start_theme,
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
            set_mangohud_fps_limit,
            audio_cards,
            set_game_audio,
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
            restart_app,
            library_info,
            import_games,
            set_library_prefs,
            play,
            edit_library_game,
            remove_library_game,
            create_game_prefix,
            set_autostart,
            cover_options,
            set_cover,
            set_steamgriddb_key,
            protondb_ratings,
            steam_search,
            set_steam_match,
            stop_game,
            add_game,
            run_installer,
            prefix_backups,
            backup_prefix,
            restore_prefix,
            delete_backup,
            removal_info,
            backups_for_new,
            changes_stamp,
            backup_all,
            cancel_backups,
            backup_settings,
            set_backup_settings
        ])
        .setup(|app| {
            use tauri::Manager;
            // The window starts hidden (tauri.conf.json): shown here unless it starts in the tray.
            let prefs = library::Library::load(&Ctx::from_env()).prefs;
            adopt_running(app.handle());
            // surround sound while a game runs (not from test copies, which share the real sound server)
            if std::env::var_os("PM_START").is_none() && std::env::var_os("PM_THEME").is_none() {
                audio::watch();
                // SCSKiller with Proton Manager's add-on, so its window takes compiles from here
                std::thread::spawn(|| {
                    let ctx = Ctx::from_env();
                    let s = Settings::load(&ctx);
                    if s.scskiller_compile && s.start_scskiller && scskiller::program(&ctx).is_some() && !scskiller::window(&ctx).running {
                        let _ = scskiller::start(&ctx);
                    }
                });
            }
            // shaders of an older graphics driver, when switched on: at start, then hourly (a driver
            // update needs no restart)
            std::thread::spawn(|| {
                loop {
                    let ctx = Ctx::from_env();
                    let s = Settings::load(&ctx);
                    let freed = if s.tidy_shader_caches { shadercache::tidy(&ctx) } else { 0 };
                    if freed > 0 && s.notify {
                        let gb = freed as f64 / 1e9;
                        let size = if gb >= 1.0 { format!("{gb:.1} GB") } else { format!("{:.0} MB", freed as f64 / 1e6) };
                        sync::notify("Shader caches tidied", &format!("Removed {size} of shaders compiled for an older graphics driver."), false);
                    }
                    std::thread::sleep(std::time::Duration::from_secs(3600));
                }
            });
            std::thread::spawn(|| {
                let ctx = Ctx::from_env();
                library::prune(&ctx);
                // SCSKiller may have been installed or removed since the library last changed
                let _ = others::list_for_scskiller(&ctx, &library::Library::load(&ctx));
                // an install from before the path unit watched the library
                services::refresh_path_unit(&ctx);
                // All games options from before they were also written into Proton-Wineland's config.ini
                let _ = builds::sync_proton_ini(&ctx, &mut Settings::load(&ctx));
            });
            let at_login = std::env::args().any(|a| a == "--autostart" || a == "--minimized");
            set_tray(app.handle(), prefs.tray);
            let in_tray = app.tray_by_id(TRAY).is_some();
            if let Some(w) = app.get_webview_window("main")
                && !(at_login && prefs.start_in_tray && in_tray)
            {
                // For testing: PM_SIZE=<width>x<height> opens the window at that size.
                if let Some((wd, ht)) =
                    std::env::var("PM_SIZE").ok().and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse::<f64>().ok()?, b.parse::<f64>().ok()?))))
                {
                    let _ = w.set_min_size(None::<tauri::LogicalSize<f64>>);
                    let _ = w.set_size(tauri::LogicalSize::new(wd, ht));
                }
                let _ = w.show();
                if at_login && prefs.start_minimized {
                    let _ = w.minimize();
                }
            }
            Ok(())
        })
        .on_window_event(|w, e| {
            use tauri::Manager;
            if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                // With the tray icon on, closing the window leaves it running there.
                if w.app_handle().tray_by_id(TRAY).is_some() && library::Library::load(&Ctx::from_env()).prefs.close_to_tray {
                    api.prevent_close();
                    let _ = w.hide();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running Proton Manager");
}

// --- the game library ----------------------------------------------------------------------

/// Library games (and installers) running now: id -> (when they started, their process group).
static RUNNING: std::sync::LazyLock<std::sync::Mutex<BTreeMap<String, (u64, i32)>>> = std::sync::LazyLock::new(Default::default);

// --- the system tray -----------------------------------------------------------------------

const TRAY: &str = "proton-manager";

/// The tray needs an AppIndicator library (libayatana-appindicator); without one there's no tray.
fn tray_supported() -> bool {
    ["/usr/lib", "/usr/lib64", "/usr/lib/x86_64-linux-gnu"]
        .iter()
        .any(|d| ["libayatana-appindicator3.so.1", "libappindicator3.so.1"].iter().any(|f| Path::new(d).join(f).exists()))
}

fn show_window(app: &AppHandle) {
    use tauri::Manager;
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// The tray's menu: open, stop what's running, play recent games, quit.
fn tray_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    let lib = library::Library::load(&Ctx::from_env());
    let running: Vec<String> = RUNNING.lock().unwrap().keys().cloned().collect();
    // "&" marks a keyboard shortcut in menu text: doubled, it shows as itself.
    let name = |id: &str| lib.get(id).map(|g| g.name.clone()).unwrap_or_else(|| id.to_string()).replace('&', "&&");
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(app, "show", "Open Proton Manager", true, None::<&str>)?)?;
    if !running.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        for id in &running {
            menu.append(&MenuItem::with_id(app, format!("stop:{id}"), format!("Stop {}", name(id)), true, None::<&str>)?)?;
        }
    }
    let mut games: Vec<&library::LibGame> = lib.games.iter().filter(|g| !g.exe.is_empty() && !running.contains(&g.id)).collect();
    games.sort_by(|a, b| b.last_played.cmp(&a.last_played).then_with(|| a.name.cmp(&b.name)));
    if !games.is_empty() {
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        for g in games.iter().take(8) {
            menu.append(&MenuItem::with_id(app, format!("play:{}", g.id), format!("Play {}", g.name.replace('&', "&&")), true, None::<&str>)?)?;
        }
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?)?;
    Ok(menu)
}

/// Turn the tray icon on or off (no-op without tray support).
fn set_tray(app: &AppHandle, on: bool) {
    if !on || !tray_supported() {
        let _ = app.remove_tray_by_id(TRAY);
        return;
    }
    if app.tray_by_id(TRAY).is_some() {
        refresh_tray(app);
        return;
    }
    let (Ok(menu), Some(icon)) = (tray_menu(app), app.default_window_icon().cloned()) else { return };
    let r = tauri::tray::TrayIconBuilder::with_id(TRAY)
        .icon(icon)
        .tooltip("Proton Manager")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| {
            let id = e.id.as_ref();
            if id == "show" {
                show_window(app);
            } else if id == "quit" {
                app.exit(0);
            } else if let Some(g) = id.strip_prefix("play:") {
                if let Err(e) = start_game(app, g) {
                    let _ = app.emit("tray-error", format!("{e:#}"));
                    show_window(app);
                }
            } else if let Some(g) = id.strip_prefix("stop:") {
                let (app, g) = (app.clone(), g.to_string());
                std::thread::spawn(move || stop_running(&app, &g));
            }
        })
        .on_tray_icon_event(|t, e| {
            if let tauri::tray::TrayIconEvent::Click { button: tauri::tray::MouseButton::Left, button_state: tauri::tray::MouseButtonState::Up, .. } = e {
                show_window(t.app_handle());
            }
        })
        .build(app);
    if let Err(e) = r {
        eprintln!("proton-manager: no tray icon: {e}");
    }
}

/// Bring the tray's menu up to date (what's running, recent games).
fn refresh_tray(app: &AppHandle) {
    if let Some(t) = app.tray_by_id(TRAY)
        && let Ok(m) = tray_menu(app)
    {
        let _ = t.set_menu(Some(m));
    }
}

fn stop_running(app: &AppHandle, id: &str) {
    let group = RUNNING.lock().unwrap().get(id).map(|r| r.1);
    library::stop(id, group);
    refresh_tray(app);
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Serialize)]
struct LibraryInfo {
    prefs: library::Prefs,
    /// Where new prefixes go, for showing (~/… when under the home folder).
    prefix_root: String,
    /// The build games without one get.
    default_proton: String,
    games: Vec<library::LibGame>,
    candidates: Vec<library::Candidate>,
    running: Vec<String>,
    autostart: bool,
    /// A tray icon can be shown (an AppIndicator library is installed).
    tray_supported: bool,
    /// A SteamGridDB key is saved (the key itself stays out of the page).
    steamgriddb_key: bool,
}

fn autostart_file(ctx: &Ctx) -> std::path::PathBuf {
    ctx.home.join(".config/autostart/proton-manager.desktop")
}

#[tauri::command]
async fn library_info() -> LibraryInfo {
    let ctx = Ctx::from_env();
    let mut lib = library::Library::load(&ctx);
    if lib.prefer_steam_copies(&ctx) {
        let _w = library::write_lock();
        let mut fresh = library::Library::load(&ctx);
        if fresh.prefer_steam_copies(&ctx) {
            let _ = fresh.save(&ctx);
        }
        lib = fresh;
    }
    LibraryInfo {
        // shown, not used: under your home folder it reads as ~/…
        prefix_root: {
            let root = library::prefix_root(&ctx, &lib.prefs);
            match root.strip_prefix(&ctx.home) {
                Ok(rel) if !rel.as_os_str().is_empty() => format!("~/{}", rel.to_string_lossy()),
                _ => root.to_string_lossy().into_owned(),
            }
        },
        default_proton: library::default_proton(&ctx, &lib.prefs),
        candidates: library::all_candidates(&ctx, &lib),
        tray_supported: tray_supported(),
        running: RUNNING.lock().unwrap().keys().cloned().collect(),
        autostart: autostart_file(&ctx).is_file(),
        steamgriddb_key: library::sgdb_key(&ctx).is_some(),
        games: lib.games,
        prefs: lib.prefs,
    }
}

#[derive(Serialize, Clone)]
struct PrefixEvent {
    id: String,
    name: String,
    ok: bool,
    error: Option<String>,
}

/// Create new prefixes one after another, off-screen, telling the window as each finishes.
fn create_prefixes(app: AppHandle, ids: Vec<String>) {
    std::thread::spawn(move || {
        let ctx = Ctx::from_env();
        let hidden = Settings::load(&ctx).hide_wineboot;
        for id in ids {
            let Some(g) = library::Library::load(&ctx).get(&id).cloned() else { continue };
            let r = library::create_prefix(&ctx, &g, hidden);
            let _ = app.emit("prefix-created", PrefixEvent { id, name: g.name, ok: r.is_ok(), error: r.err().map(|e| format!("{e:#}")) });
        }
    });
}

#[tauri::command]
async fn import_games(app: AppHandle, reqs: Vec<library::ImportRequest>) -> CmdResult<Vec<library::Imported>> {
    let done = library::import(&Ctx::from_env(), &reqs).map_err(err)?;
    create_prefixes(app, done.iter().filter(|d| d.fresh).map(|d| d.id.clone()).collect());
    Ok(done)
}

#[tauri::command]
async fn create_game_prefix(app: AppHandle, id: String) -> CmdResult<()> {
    create_prefixes(app, vec![id]);
    Ok(())
}

#[tauri::command]
async fn set_library_prefs(app: AppHandle, prefs: library::Prefs) -> CmdResult<()> {
    let tray = prefs.tray;
    library::set_prefs(&Ctx::from_env(), prefs).map_err(err)?;
    set_tray(&app, tray);
    Ok(())
}

/// A game ended soon after starting on a build that was updated since it last ran.
#[derive(Serialize, Clone)]
struct ProtonSuspect {
    id: String,
    name: String,
    /// The build's folder.
    dir: String,
    /// The release it's on now.
    tag: String,
    /// The release the game last ran properly on ("" not known: the one before).
    back_to: String,
}

#[derive(Serialize, Clone)]
struct RolledBack {
    ok: bool,
    text: String,
}

/// Set the build's new release(s) aside and put its copies back on the release before, then bring
/// prefixes up to date for it. The end comes as "rolled-back".
#[tauri::command]
async fn roll_back_build(app: AppHandle, dir: String, to: String) -> CmdResult<String> {
    let ctx = Ctx::from_env();
    if installer::in_use(Path::new(&dir)) {
        return Err("a game is still running on this build: close it first".into());
    }
    let back = installer::set_aside(&ctx, Path::new(&dir), &to).map_err(err)?;
    let back2 = back.clone();
    std::thread::spawn(move || {
        let ctx = Ctx::from_env();
        let mut lines = Vec::new();
        installer::update_all(&ctx, false, &mut |l| lines.push(l));
        let id = installer::identify(Path::new(&dir));
        let ok = id.tag == back2;
        if ok && !SYNC_RUNNING.swap(true, Ordering::SeqCst) {
            let r = sync::sync(&ctx, sync::Options { dry_run: false, settle: Some(0), only: None, on_event: &mut |_| {} });
            SYNC_RUNNING.store(false, Ordering::SeqCst);
            let _ = app.emit("sync-done", r);
        }
        let text = if ok {
            format!("Back on {back2}. It stays there until a newer release than the one set aside is out.")
        } else {
            format!("Could not roll back to {back2}: {}", lines.last().cloned().unwrap_or_default())
        };
        let _ = app.emit("rolled-back", RolledBack { ok, text });
    });
    Ok(back)
}

/// SCSKiller's verdict per game ("src:id"); empty when it isn't installed.
#[tauri::command]
async fn scskiller_status() -> CmdResult<std::collections::HashMap<String, others::ScsStatus>> {
    let ctx = Ctx::from_env();
    Ok(others::scskiller_status(&ctx, &games::all(&ctx)))
}

/// Where the disk space goes (takes a while: every folder is measured).
#[tauri::command]
async fn storage_scan() -> CmdResult<Vec<storage::Item>> {
    tauri::async_runtime::spawn_blocking(|| storage::scan(&Ctx::from_env())).await.map_err(|e| e.to_string())
}

/// Ask SCSKiller's window (running with Proton Manager's add-on) to compile: the games named, only
/// those that need it; with none named, every game it knows, compiled or not. They go into its queue.
#[tauri::command]
async fn scs_compile(targets: Option<Vec<Target>>) -> CmdResult<usize> {
    let ctx = Ctx::from_env();
    let all = games::all(&ctx);
    let (chosen, force): (Vec<games::Game>, bool) = match &targets {
        Some(t) => (all.into_iter().filter(|g| t.iter().any(|x| x.src == g.src && x.id == g.id)).collect(), false),
        None => (all, true),
    };
    let keys = scskiller::pick(&ctx, &chosen, force);
    if keys.is_empty() {
        return Err(if force { "SCSKiller has no games to compile".into() } else { "its shaders don't need compiling".into() });
    }
    scskiller::compile(&ctx, &keys).map_err(err)?;
    Ok(keys.len())
}

/// SCSKiller's window: installed, running, running with Proton Manager's add-on.
#[tauri::command]
async fn scskiller_window() -> CmdResult<scskiller::Window> {
    Ok(scskiller::window(&Ctx::from_env()))
}

/// Stop SCSKiller's compile queue.
#[tauri::command]
async fn scskiller_stop() -> CmdResult<()> {
    scskiller::stop(&Ctx::from_env()).map_err(err)
}

/// Start SCSKiller with Proton Manager's add-on; if it runs without it, restart it.
#[tauri::command]
async fn scskiller_start() -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(|| {
        let ctx = Ctx::from_env();
        let w = scskiller::window(&ctx);
        if w.running { scskiller::restart(&ctx) } else { scskiller::start(&ctx) }
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(err)
}

/// Clear one column of the disk space table for every game ("prefix", "shaders" or "backups").
/// Proton Manager's games whose prefix went get a new one at once.
#[tauri::command]
async fn storage_clear(app: AppHandle, what: String) -> CmdResult<storage::Cleared> {
    let r = tauri::async_runtime::spawn_blocking(move || storage::clear(&Ctx::from_env(), &what)).await.map_err(|e| e.to_string())?.map_err(err)?;
    if !r.recreate.is_empty() {
        create_prefixes(app, r.recreate.clone());
    }
    Ok(r)
}

/// Remove a leftover Steam prefix or shader cache, or the installers' prefix.
#[tauri::command]
async fn storage_remove(path: String) -> CmdResult<()> {
    storage::remove(&Ctx::from_env(), &path).map_err(err)
}

/// Let auto-updates install a family's set-aside releases again.
#[tauri::command]
async fn stop_skipping(source: String) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let mut s = Settings::load(&ctx);
    s.skipped.retain(|k| !k.starts_with(&format!("{source}:")));
    s.save(&ctx).map_err(err)
}

#[derive(Serialize, Clone)]
struct GameExit {
    id: String,
    seconds: u64,
    code: Option<i32>,
}

/// Start a game: Steam's through the Steam client, Proton Manager's through umu-run.
#[tauri::command]
async fn play(app: AppHandle, src: String, id: String) -> CmdResult<()> {
    match src.as_str() {
        "steam" => {
            let mut child = library::steam_command(&id).map_err(err)?.spawn().map_err(|e| err(anyhow::anyhow!("starting Steam: {e}")))?;
            // reap it; Steam hands the game over and the command returns
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            check_launch(&app, "steam", &id);
            Ok(())
        }
        "pm" => start_game(&app, &id).map_err(err),
        other => Err(err(anyhow::anyhow!("{other} games are launched by their own launcher"))),
    }
}

#[derive(Serialize, Clone)]
struct InstallerExit {
    /// The installer's file.
    file: String,
    code: Option<i32>,
}

/// Run a library game through umu-run and follow it until it ends.
fn start_game(app: &AppHandle, id: &str) -> anyhow::Result<()> {
    let ctx = Ctx::from_env();
    let mut running = RUNNING.lock().unwrap();
    if running.contains_key(id) {
        anyhow::bail!("it is already running");
    }
    let lib = library::Library::load(&ctx);
    let g = lib.get(id).ok_or_else(|| anyhow::anyhow!("{id} is not in the library"))?;
    // Held until the game is running, so a backup or restore can't start under it.
    let _hold = library::Busy::claim(id).map_err(|_| anyhow::anyhow!("{}'s prefix is being backed up or restored: wait for it to finish", g.name))?;
    let mut child = library::command(&ctx, g)?.spawn().map_err(|e| anyhow::anyhow!("starting umu-run: {e}"))?;
    let start = unix_now();
    running.insert(id.to_string(), (start, child.id() as i32));
    drop(running);
    let _ = app.emit("game-started", id.to_string());
    refresh_tray(app);
    let (app, id) = (app.clone(), id.to_string());
    if g.gamemode {
        // umu-run and what it starts outside the container, from the start (the game's own program
        // follows once it's found: check_launch)
        let pid = child.id() as i32;
        std::thread::spawn(move || {
            if launched::gamemode_available() {
                launched::gamemode_register(pid);
            }
        });
    }
    check_launch(&app, "pm", &id);
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        finished(&app, id, start, code);
    });
    Ok(())
}

/// Once the game's own program runs, read which of its launch options reached it ("launch-seen").
fn check_launch(app: &AppHandle, src: &str, id: &str) {
    let (app, src, id) = (app.clone(), src.to_string(), id.to_string());
    std::thread::spawn(move || {
        let ctx = Ctx::from_env();
        let Some(g) = games::all(&ctx).into_iter().find(|g| g.src == src && g.id == id) else { return };
        if launched::watch(&ctx, &g).is_some() {
            let _ = app.emit("launch-seen", games::key(&g));
        }
    });
}

/// What the game had when it last started from Proton Manager (see launched.rs).
#[tauri::command]
async fn launch_seen(key: String) -> Option<launched::Seen> {
    launched::load(&Ctx::from_env(), &key)
}

/// A game ended: note its play time.
fn finished(app: &AppHandle, id: String, start: u64, code: Option<i32>) {
    let end = unix_now();
    RUNNING.lock().unwrap().remove(&id);
    let ctx = Ctx::from_env();
    let played_before = library::Library::load(&ctx).get(&id).map(|g| g.last_played).unwrap_or(0);
    let suspect = library::suspect_update(&ctx, &id, start, end, played_before);
    let _ = library::record_play(&ctx, &id, start, end);
    if let Some((dir, tag, back_to)) = suspect {
        let name = library::Library::load(&ctx).get(&id).map(|g| g.name.clone()).unwrap_or_default();
        sync::notify(&format!("{name} closed right after starting"), &format!("Its Proton was updated to {tag}. Open Proton Manager to go back."), false);
        let _ = app.emit("proton-suspect", ProtonSuspect { id: id.clone(), name, dir, tag, back_to });
    }
    let _ = app.emit("game-exit", GameExit { id: id.clone(), seconds: end.saturating_sub(start), code });
    refresh_tray(app);
    let app = app.clone();
    std::thread::spawn(move || set_up_after_play(&app, &id));
}

/// After a game of Proton Manager's ends, set its prefix up again if the game's start left it other
/// than SCSKiller compiles in (its variables chose other settings, or its Proton was updated while
/// it ran), so SCSKiller never has to wait for its next start.
fn set_up_after_play(app: &AppHandle, id: &str) {
    let ctx = Ctx::from_env();
    let Some(g) = games::all(&ctx).into_iter().find(|g| g.src == "pm" && g.id == id) else { return };
    // Wine's server stays a few seconds after the game
    let mut state = "running";
    for _ in 0..60 {
        state = games::prefix_state(&g, &games::active_prefixes(), 0).0;
        if state != "running" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    if state != "update" || SYNC_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let mut on_event = |e: sync::Event| {
        let _ = app.emit("sync-event", e);
    };
    let only = HashSet::from([games::Target { src: "pm".into(), id: id.into() }]);
    let r = sync::sync(&ctx, sync::Options { dry_run: false, settle: Some(0), only: Some(only), on_event: &mut on_event });
    SYNC_RUNNING.store(false, Ordering::SeqCst);
    let _ = app.emit("sync-done", r);
}

/// Games still running from before this start, after a restart say: followed
/// again, so Stop works on them and their play time counts.
fn adopt_running(app: &AppHandle) {
    let found = library::still_running();
    if found.is_empty() {
        return;
    }
    let lib = library::Library::load(&Ctx::from_env());
    let mut running = RUNNING.lock().unwrap();
    for r in found {
        if lib.get(&r.id).is_none() || running.contains_key(&r.id) {
            continue;
        }
        running.insert(r.id.clone(), (r.started, r.group));
        let app = app.clone();
        std::thread::spawn(move || {
            // Not a child of this process, so it can't be waited for: watched until its last process ends.
            while library::is_running(&r.id) {
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            finished(&app, r.id, r.started, None);
        });
    }
}

/// Stop a running library game and everything it started.
#[tauri::command]
async fn stop_game(app: AppHandle, id: String) -> CmdResult<()> {
    if !RUNNING.lock().unwrap().contains_key(&id) {
        return Err(err(anyhow::anyhow!("it is not running")));
    }
    tauri::async_runtime::spawn_blocking(move || stop_running(&app, &id)).await.map_err(|e| err(anyhow::anyhow!("{e}")))
}

/// Add a game you have (its program), with a new prefix, one you have, or one from a backup.
#[tauri::command]
async fn add_game(app: AppHandle, game: library::NewGame) -> CmdResult<String> {
    let ctx = Ctx::from_env();
    let (g, fresh) = library::add(&ctx, &game).map_err(err)?;
    if !game.restore.is_empty() {
        let (id, file) = (g.id.clone(), game.restore.clone());
        let with_settings = game.restore_settings;
        let restored = tauri::async_runtime::spawn_blocking(move || {
            let ctx = Ctx::from_env();
            library::restore_prefix(&ctx, &id, &file)?;
            // the prefix is in: settings that don't come back don't undo adding the game
            if with_settings && let Err(e) = library::restore_game_settings(&ctx, &id, &file, true) {
                eprintln!("could not restore the settings from {file}: {e:#}");
            }
            Ok::<(), anyhow::Error>(())
        })
        .await;
        let failed = match restored {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(format!("{e:#}")),
            Err(e) => Some(e.to_string()),
        };
        if let Some(e) = failed {
            // Not left half-added: the game goes again, and the prefix folder made for it if it's still empty.
            let _ = library::remove(&ctx, &g.id, false, false);
            let _ = std::fs::remove_dir(&g.prefix);
            return Err(format!("restoring the backup failed, so {} was not added: {e}", g.name));
        }
    } else if fresh {
        create_prefixes(app.clone(), vec![g.id.clone()]);
    }
    refresh_tray(&app);
    Ok(g.id)
}

/// The settings kept beside a backup file, if any.
#[tauri::command]
async fn backup_snapshot(file: String) -> Option<library::BackupSettings> {
    library::backup_settings_of(std::path::Path::new(&file))
}

/// Backups a game added by this name would get back (of a game of that name removed earlier).
#[tauri::command]
async fn backups_for_new(name: String, exe: String) -> CmdResult<Vec<library::Backup>> {
    // may ask the Steam store
    tauri::async_runtime::spawn_blocking(move || library::backups_for_new(&Ctx::from_env(), &name, &exe)).await.map_err(|e| e.to_string())
}

/// A game's prefix backups, newest first.
#[tauri::command]
async fn prefix_backups(id: String) -> CmdResult<Vec<library::Backup>> {
    Ok(library::backups(&Ctx::from_env(), &id))
}

/// Open a game's page in the Steam store: in the Steam client, or the browser without Steam.
#[tauri::command]
async fn open_steam_store(appid: String) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let mut cmd = if ctx.installed("steam") {
        library::steam_store_command(&appid).map_err(err)?
    } else {
        if appid.is_empty() || !appid.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("{appid:?} is not a Steam app ID"));
        }
        let mut c = std::process::Command::new("xdg-open");
        c.arg(format!("https://store.steampowered.com/app/{appid}"));
        c
    };
    cmd.spawn().map(|_| ()).map_err(|e| format!("opening the Steam store: {e}"))
}

/// A game's shader caches (driver sets, Proton's, the game's own).
#[tauri::command]
async fn shader_caches(target: Target) -> CmdResult<Vec<shadercache::ShaderCache>> {
    tauri::async_runtime::spawn_blocking(move || {
        let ctx = Ctx::from_env();
        Ok(games::all(&ctx).into_iter().find(|g| g.src == target.src && g.id == target.id).map(|g| shadercache::list(&ctx, &g)).unwrap_or_default())
    })
    .await
    .map_err(|e| err(anyhow::anyhow!("{e}")))?
}

/// Remove some of a game's shader caches (only ones shader_caches lists). Returns the bytes freed.
#[tauri::command]
async fn remove_shader_cache(target: Target, paths: Vec<String>) -> CmdResult<u64> {
    tauri::async_runtime::spawn_blocking(move || {
        let ctx = Ctx::from_env();
        let g = games::all(&ctx).into_iter().find(|g| g.src == target.src && g.id == target.id).ok_or_else(|| anyhow::anyhow!("the game is gone"))?;
        shadercache::remove(&ctx, &g, &paths)
    })
    .await
    .map_err(|e| err(anyhow::anyhow!("{e}")))?
    .map_err(err)
}

/// Back up a game's prefix (it can take a while: the whole prefix is packed).
#[tauri::command]
async fn backup_prefix(id: String) -> CmdResult<library::Backup> {
    tauri::async_runtime::spawn_blocking(move || library::backup_prefix(&Ctx::from_env(), &id)).await.map_err(|e| err(anyhow::anyhow!("{e}")))?.map_err(err)
}

/// Replace a game's prefix with one of its backups.
#[tauri::command]
async fn restore_prefix(id: String, file: String, settings: bool) -> CmdResult<()> {
    if RUNNING.lock().unwrap().contains_key(&id) {
        return Err(err(anyhow::anyhow!("the game is running; close it first")));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let ctx = Ctx::from_env();
        library::restore_prefix(&ctx, &id, &file)?;
        if settings {
            library::restore_game_settings(&ctx, &id, &file, false)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| err(anyhow::anyhow!("{e}")))?
    .map_err(err)
}

#[tauri::command]
async fn delete_backup(id: String, file: String) -> CmdResult<()> {
    library::delete_backup(&Ctx::from_env(), &id, &file).map_err(err)
}

#[derive(Serialize, Clone)]
struct BackupProgress {
    done: usize,
    total: usize,
    name: String,
}

/// Back up every game's prefix now, as the schedule does (into the backup location, skipping
/// unchanged ones, keeping the newest few). Progress comes as "backup-progress" events.
#[tauri::command]
async fn backup_all(app: AppHandle) -> CmdResult<library::BackupRun> {
    tauri::async_runtime::spawn_blocking(move || {
        library::backup_all(&Ctx::from_env(), &|done, total, name| {
            let _ = app.emit("backup-progress", BackupProgress { done, total, name: name.to_string() });
        })
    })
    .await
    .map_err(|e| err(anyhow::anyhow!("{e}")))
}

/// Stop the backups under way (what the current one had written is deleted).
#[tauri::command]
async fn cancel_backups() -> CmdResult<()> {
    library::cancel_backups();
    Ok(())
}

#[derive(Serialize)]
struct BackupSettings {
    schedule: String,
    keep: u32,
    location: String,
    /// Where scheduled backups go now.
    folder: String,
    /// When the timer fires next, as systemd puts it ("" when off).
    next_run: String,
    last_run: Option<library::BackupRun>,
}

#[tauri::command]
async fn backup_settings() -> CmdResult<BackupSettings> {
    let ctx = Ctx::from_env();
    let p = library::Library::load(&ctx).prefs;
    let on = p.backup_schedule != "off";
    Ok(BackupSettings {
        folder: library::scheduled_root(&ctx, &p).to_string_lossy().into_owned(),
        next_run: if on { services::backup_next_run() } else { String::new() },
        last_run: library::last_backup_run(&ctx),
        schedule: p.backup_schedule,
        keep: p.backup_keep,
        location: p.backup_location,
    })
}

/// Save how prefixes are backed up, and turn the timer on or off to match.
#[tauri::command]
async fn set_backup_settings(schedule: String, keep: u32, location: String) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let before = library::Library::load(&ctx).prefs;
    library::set_backup_prefs(&ctx, &schedule, keep, &location).map_err(err)?;
    if schedule != before.backup_schedule
        && let Err(e) = services::set_backup_timer(&ctx, &schedule)
    {
        // Put the schedule back as it was, so what's saved matches the timer.
        let _ = library::set_backup_prefs(&ctx, &before.backup_schedule, keep, &location);
        return Err(err(e));
    }
    Ok(())
}

/// Run an installer of yours (setup.exe, .msi) and nothing more: you add the game it installs
/// afterwards. "installer-exit" says when it has closed.
#[tauri::command]
async fn run_installer(app: AppHandle, file: String) -> CmdResult<()> {
    let mut child = library::installer_command(&Ctx::from_env(), &file).map_err(err)?.spawn().map_err(|e| format!("starting umu-run: {e}"))?;
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        let _ = app.emit("installer-exit", InstallerExit { file, code });
    });
    Ok(())
}

#[derive(Deserialize)]
struct GameEdit {
    name: Option<String>,
    exe: Option<String>,
    args: Option<String>,
    cover: Option<String>,
}

#[tauri::command]
async fn edit_library_game(id: String, edit: GameEdit) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let _w = library::write_lock();
    let mut lib = library::Library::load(&ctx);
    let g = lib.get_mut(&id).ok_or_else(|| err(anyhow::anyhow!("{id} is not in the library")))?;
    if let Some(n) = edit.name.filter(|n| !n.trim().is_empty()) {
        g.name = n.trim().to_string();
    }
    if let Some(e) = edit.exe {
        if !std::path::Path::new(&e).is_file() {
            return Err(err(anyhow::anyhow!("{e} is not a file")));
        }
        g.exe = e;
    }
    if let Some(a) = edit.args {
        g.args = a;
    }
    if let Some(c) = edit.cover {
        g.cover = c;
    }
    lib.save(&ctx).map_err(err)
}

/// Box art to choose from for a library game.
#[tauri::command]
async fn cover_options(id: String) -> CmdResult<Vec<library::CoverOption>> {
    let ctx = Ctx::from_env();
    let lib = library::Library::load(&ctx);
    let g = lib.get(&id).ok_or_else(|| err(anyhow::anyhow!("{id} is not in the library")))?;
    Ok(library::cover_options(&ctx, g))
}

/// ProtonDB ratings for these games, by key.
#[tauri::command]
async fn protondb_ratings(games: Vec<protondb::Ask>) -> CmdResult<BTreeMap<String, protondb::Rating>> {
    let ctx = Ctx::from_env();
    let out = protondb::ratings(&ctx, &games);
    // Keep the Steam app found for a library game, so it's used from now on (and can be changed).
    let _w = library::write_lock();
    let mut lib = library::Library::load(&ctx);
    let mut changed = false;
    for g in lib.games.iter_mut().filter(|g| g.steam_appid.is_empty()) {
        if let Some(r) = out.get(&format!("pm:{}", g.id)).filter(|r| !r.appid.is_empty()) {
            g.steam_appid = r.appid.clone();
            g.steam_name = r.name.clone();
            changed = true;
        }
    }
    if changed {
        lib.save(&ctx).map_err(err)?;
    }
    // Games without a cover get Steam's (tried once a run for each match, so a game Steam has none for isn't
    // asked about again and again). Saved in the background: the page sees the library change.
    static TRIED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::LazyLock::new(Default::default);
    let todo: Vec<String> = {
        let mut tried = TRIED.lock().unwrap();
        lib.games
            .iter()
            .filter(|g| g.cover.is_empty() && !g.steam_appid.is_empty() && g.steam_appid != "-")
            .filter(|g| tried.insert(format!("{}:{}", g.id, g.steam_appid)))
            .map(|g| g.id.clone())
            .collect()
    };
    drop(_w);
    if !todo.is_empty() {
        std::thread::spawn(move || {
            let ctx = Ctx::from_env();
            for id in todo {
                let _ = library::steam_cover_if_none(&ctx, &id);
            }
        });
    }
    Ok(out)
}

#[derive(Serialize)]
struct SteamApp {
    id: String,
    name: String,
}

/// Search the Steam store for a game to match a library game to.
#[tauri::command]
async fn steam_search(term: String) -> CmdResult<Vec<SteamApp>> {
    Ok(protondb::steam_search(&term).into_iter().map(|(id, name)| SteamApp { id: id.to_string(), name }).collect())
}

/// Match a library game to a Steam app ("" for not on Steam).
#[tauri::command]
async fn set_steam_match(id: String, appid: String, name: String) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let _w = library::write_lock();
    let mut lib = library::Library::load(&ctx);
    let g = lib.get_mut(&id).ok_or_else(|| err(anyhow::anyhow!("{id} is not in the library")))?;
    if appid.is_empty() {
        g.steam_appid = "-".into();
        g.steam_name.clear();
    } else if appid.chars().all(|c| c.is_ascii_digit()) {
        g.steam_appid = appid;
        g.steam_name = name;
    } else {
        return Err(err(anyhow::anyhow!("{appid} is not a Steam app ID")));
    }
    lib.save(&ctx).map_err(err)
}

/// Save your SteamGridDB API key after checking it works ("" forgets it).
#[tauri::command]
async fn set_steamgriddb_key(key: String) -> CmdResult<()> {
    library::set_sgdb_key(&Ctx::from_env(), &key).map_err(err)
}

/// Use this picture (a web address or a file) as a library game's cover.
#[tauri::command]
async fn set_cover(id: String, src: String) -> CmdResult<String> {
    library::set_cover(&Ctx::from_env(), &id, &src).map(|p| p.to_string_lossy().into_owned()).map_err(err)
}

/// Take a game out of the library, and its prefix and backups too if asked. Returns what
/// couldn't be deleted.
#[tauri::command]
async fn remove_library_game(app: AppHandle, id: String, delete_prefix: bool, delete_backups: bool) -> CmdResult<Vec<String>> {
    if (delete_prefix || delete_backups) && RUNNING.lock().unwrap().contains_key(&id) {
        return Err(err(anyhow::anyhow!("the game is running; close it first")));
    }
    let r = tauri::async_runtime::spawn_blocking(move || library::remove(&Ctx::from_env(), &id, delete_prefix, delete_backups))
        .await
        .map_err(|e| err(anyhow::anyhow!("{e}")))?
        .map_err(err);
    refresh_tray(&app);
    r
}

/// When what the screens show last changed on disk (the library, settings, Steam's and Heroic's
/// game settings, installed builds and games, other launchers' games, the last backup run), as one
/// number. The page polls it and reloads when it moves, so a change made anywhere shows at once:
/// in Steam or Heroic, by the background service, from the tray or a terminal.
#[tauri::command]
async fn changes_stamp() -> CmdResult<u64> {
    use std::hash::{Hash, Hasher};
    let ctx = Ctx::from_env();
    let mut files = vec![
        library::path(&ctx),
        ctx.settings_path(),
        steam::config_path(&ctx),
        ctx.state_dir().join("backup-run.json"),
        ctx.home.join(".local/share/lutris/pga.db"),
        ctx.home.join(".config/faugus-launcher/games.json"),
        ctx.heroic.join("config.json"),
        ctx.heroic.join("sideload_apps/library.json"),
    ];
    files.extend(steam::localconfig_path(&ctx));
    // folders whose entries come and go (builds installed, games installed), and Heroic's per-game files
    let mut dirs = vec![ctx.steam.join("compatibilitytools.d"), ctx.heroic.join("tools/proton"), ctx.heroic.join("GamesConfig")];
    dirs.extend(steam::libraries(&ctx).into_iter().map(|l| l.join("steamapps")));
    files.extend(dirs.iter().cloned());
    files.extend(std::fs::read_dir(ctx.heroic.join("GamesConfig")).into_iter().flatten().filter_map(|e| e.ok()).map(|e| e.path()));
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in &files {
        let m = std::fs::metadata(f).ok();
        f.hash(&mut h);
        m.as_ref().and_then(|m| m.modified().ok()).hash(&mut h);
        m.map(|m| m.len()).hash(&mut h);
    }
    // 52 bits: a JavaScript number holds it exactly
    Ok(h.finish() >> 12)
}

/// What removing a game could also delete (its prefix, if no one else uses it; its backups).
#[tauri::command]
async fn removal_info(id: String) -> CmdResult<library::RemovalInfo> {
    tauri::async_runtime::spawn_blocking(move || library::removal_info(&Ctx::from_env(), &id)).await.map_err(|e| err(anyhow::anyhow!("{e}")))?.map_err(err)
}

/// Start Proton Manager when you log in (an XDG autostart entry). How it opens then (window,
/// minimized, tray only) is in the library's prefs.
#[tauri::command]
async fn set_autostart(on: bool) -> CmdResult<()> {
    let ctx = Ctx::from_env();
    let f = autostart_file(&ctx);
    if on {
        let exe = if services::packaged(&ctx) { ctx.package_bin.clone() } else { std::env::current_exe().map_err(|e| err(e.into()))? };
        let text = format!(
            "[Desktop Entry]\nType=Application\nName=Proton Manager\nExec=\"{}\" --autostart\nIcon=proton-manager\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        ctx::write_atomic(&f, text.as_bytes()).map_err(err)?;
    } else if f.is_file() {
        std::fs::remove_file(&f).map_err(|e| err(e.into()))?;
    }
    Ok(())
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
    // Started once this one has gone (only one may run at a time; a second would just show this window).
    std::process::Command::new("sh")
        .args(["-c", "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec \"$0\""])
        .arg(&exe)
        .arg(std::process::id().to_string())
        .spawn()
        .map_err(|e| err(anyhow::anyhow!("starting {}: {e}", exe.display())))?;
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
            eprintln!("proton-manager: could not start {}: {e}", ctx.package_bin.display());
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
  proton-manager --import HOW    take over every game other launchers have (HOW: keep, move, copy or fresh)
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
  proton-manager --scheduled-backup
                                 back up every game's prefix to the backup location (what the
                                 backup timer runs; does nothing while backups are off)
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
    if has("--scheduled-backup") {
        if library::Library::load(&ctx).prefs.backup_schedule == "off" {
            println!("scheduled backups are off");
            return Some(0);
        }
        let r = library::backup_all(&ctx, &|done, total, name| {
            if !name.is_empty() {
                println!("[{}/{total}] {name}", done + 1);
            }
        });
        if !r.error.is_empty() {
            eprintln!("{}", r.error);
            return Some(1);
        }
        println!("backed up {} ({} MB), {} unchanged", r.made, r.size >> 20, r.unchanged);
        for s in &r.skipped {
            println!("skipped {s}");
        }
        for f in &r.failed {
            eprintln!("failed: {f}");
        }
        return Some(if r.failed.is_empty() { 0 } else { 1 });
    }
    if let Some(how) = value("--import") {
        let reqs: Vec<library::ImportRequest> = library::candidates(&ctx)
            .into_iter()
            .filter(|c| !c.imported)
            .map(|c| library::ImportRequest { launcher: c.launcher, id: c.id, prefix: how.clone() })
            .collect();
        match library::import(&ctx, &reqs) {
            Ok(done) => {
                for d in done {
                    println!("{}: {} {}", d.name, d.prefix, d.note);
                }
                return Some(0);
            }
            Err(e) => {
                eprintln!("proton-manager: {e:#}");
                return Some(1);
            }
        }
    }
    if let Some(key) = value("--describe") {
        let dirs: Vec<std::path::PathBuf> = builds::list(&ctx).into_iter().map(|b| b.dir).collect();
        let refs: Vec<&Path> = dirs.iter().map(|d| d.as_path()).collect();
        match notes::describe(&ctx, &refs, std::slice::from_ref(&key)).remove(&key) {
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
                if let Some(v) = &f.dlss {
                    parts.push(format!("DLSS {v}{}{}", if f.dlss_fg { " +FG" } else { "" }, if f.dlss_rr { " +RR" } else { "" }));
                }
                if let Some(x) = &f.fsr {
                    parts.push(format!(
                        "{} {}{}{}",
                        x.label,
                        x.version.clone().unwrap_or_default(),
                        if x.upgradable { " (FSR 4 upgradable)" } else { "" },
                        if f.fsr_fg { " +FG" } else { "" }
                    ));
                }
                if let Some(v) = &f.xess {
                    parts.push(format!("XeSS {v}{}", if f.xess_fg { " +FG" } else { "" }));
                }
                if f.optiscaler_files {
                    parts.push("OptiScaler files".into());
                }
            }
            println!(
                "{:6} {:36} {}",
                g.src,
                g.name,
                if f.is_none() {
                    "(folder not found)".to_string()
                } else if parts.is_empty() {
                    "none found".to_string()
                } else {
                    parts.join(" | ")
                }
            );
        }
        return Some(0);
    }
    if has("--list") {
        let ov = overview(&ctx);
        for g in &ov.games {
            let env: Vec<String> = g.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
            let wr: Vec<&str> =
                [(g.mangohud, "mangohud"), (g.gamemode, "gamemode"), (g.gamescope, "gamescope")].iter().filter(|(on, _)| *on).map(|(_, n)| *n).collect();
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
        errors.iter().for_each(|e| eprintln!("could not check {e}"));
        for u in &ups {
            println!(
                "{} {}: {} -> {}{}",
                if u.rollback {
                    "rollback"
                } else if u.variant_change {
                    "variant"
                } else {
                    "update"
                },
                u.dir.display(),
                u.current,
                u.newest,
                if u.rollback {
                    " (installed release is marked broken)".to_string()
                } else if u.variant_change {
                    format!(" (switch to the default variant {})", u.variant)
                } else {
                    String::new()
                }
            );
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
        return Some(
            match installer::install(&ctx, &req, &mut |p| {
                let line = format!("{} {}%", p.phase, (p.done * 100).checked_div(p.total).unwrap_or(0));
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
            },
        );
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
        if !has("--dry-run") {
            // keep SCSKiller's list of our games current when the app isn't opened
            let _ = others::list_for_scskiller(&ctx, &library::Library::load(&ctx));
        }
        return Some(print_sync(&ctx, has("--dry-run"), settle));
    }
    None
}
