//! Everything against a fake home (tests/common): nothing here touches the real one.

mod common;
use common::mock;
use proton_manager_lib::ctx::Settings;
use proton_manager_lib::games::{self, LaunchChange, Target};
use proton_manager_lib::{builds, heroic, services, steam, sync, vdf};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;

fn t(src: &str, id: &str) -> Target {
    Target { src: src.into(), id: id.into() }
}

fn game<'a>(gs: &'a [games::Game], id: &str) -> &'a games::Game {
    gs.iter().find(|g| g.id == id).unwrap_or_else(|| panic!("no game {id}"))
}

#[test]
fn lists() {
    let m = mock();
    let gs = games::all(&m.ctx);
    let steam: Vec<_> = gs.iter().filter(|g| g.src == "steam").collect();
    assert_eq!(steam.len(), 6, "Steam Linux Runtime left out");
    assert!(gs.iter().all(|g| g.id != "1070560"));
    let legacy = game(&gs, "594650");
    assert_eq!(legacy.tool, "Proton-Wineland Latest");
    assert!(!legacy.own_setting, "follows Steam's default");
    assert!(game(&gs, "431240").own_setting);
    assert_eq!(steam::mapping(&m.ctx).get("0").map(String::as_str), Some("Proton-Wineland Latest"));
    let tools: HashSet<String> = steam::tools(&m.ctx).into_keys().collect();
    assert_eq!(tools, ["Proton-Wineland Latest", "Proton-GE Latest", "Proton-CachyOS Latest"].map(String::from).into());

    // launch options
    assert_eq!(game(&gs, "431240").env, vec![("PROTON_UPSCALER_UPGRADE".to_string(), "1".to_string())]);
    let hunt = game(&gs, "1066890");
    assert!(hunt.gamemode && hunt.env.is_empty());
    assert_eq!(hunt.extra, "%command% -dx12");

    // Heroic
    let heroic: Vec<_> = gs.iter().filter(|g| g.src == "heroic").collect();
    assert_eq!(heroic.len(), 4, "only installed Heroic games");
    let aw = gs.iter().find(|g| g.name == "Alan Wake II").unwrap();
    assert_eq!(aw.tool, "GE-Proton-latest");
    assert_eq!(aw.env, vec![("PROTON_USE_OPTISCALER".to_string(), "1".to_string())]);
    assert!(aw.mangohud && aw.gamemode);
    assert!(gs.iter().any(|g| g.name == "Final Fantasy VII - Remake"));
}

#[test]
fn prefix_states() {
    let m = mock();
    let plan: Vec<_> = sync::plan(&m.ctx, 0).into_iter().map(|(g, s, _)| (g.id, s)).collect();
    let st = |id: &str| plan.iter().find(|(i, _)| i == id).map(|(_, s)| *s);
    assert_eq!(st("431240"), Some("update"));
    assert_eq!(st("1066890"), Some("ok"));
    assert_eq!(st("594650"), Some("ok"));
    assert_eq!(st("1867240"), None, "never-started game isn't in the plan");
    assert_eq!(st("3TaRBEahaG8zw3UkDDmeDF"), Some("update"));
    assert_eq!(st("4idkwWjwLusvoeruAVfFmJ"), Some("ok"));
    let gs = games::all(&m.ctx);
    assert_eq!(game(&gs, "1867240").state, "no-prefix");
    let settled: Vec<_> = sync::plan(&m.ctx, 1_000_000_000).into_iter().filter(|(g, _, _)| g.id == "431240").collect();
    assert_eq!(settled[0].1, "unpacking");
}

#[test]
fn steam_switching() {
    let m = mock();
    let cfg = steam::config_path(&m.ctx);
    let before = fs::read_to_string(&cfg).unwrap();
    steam::set_tool(&m.ctx, &["431240".into()], Some("Proton-GE Latest")).unwrap();
    assert_eq!(steam::mapping(&m.ctx)["431240"], "Proton-GE Latest");
    let bak = PathBuf::from(format!("{}.bak-proton-manager", cfg.display()));
    assert_eq!(fs::read_to_string(&bak).unwrap(), before);

    steam::set_tool(&m.ctx, &["594650".into(), "1867240".into()], Some("Proton-CachyOS Latest")).unwrap();
    let map = steam::mapping(&m.ctx);
    assert_eq!(map["594650"], "Proton-CachyOS Latest");
    assert_eq!(map["1867240"], "Proton-CachyOS Latest");
    steam::set_tool(&m.ctx, &["594650".into()], None).unwrap();
    let map = steam::mapping(&m.ctx);
    assert!(!map.contains_key("594650"));
    assert_eq!(map["0"], "Proton-Wineland Latest");

    let after = fs::read_to_string(&cfg).unwrap();
    assert!(after.contains("\"DecryptionKey\"\t\t\"not-a-real-key\"") && after.contains("\"LastConfigstoreUploadTime\""));
    assert_eq!(after.matches('{').count(), after.matches('}').count());
    let new_entry = &after[after.find("\"1867240\"").unwrap()..];
    assert!(
        new_entry.starts_with("\"1867240\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"Proton-CachyOS Latest\"\n\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t\t\"priority\"\t\t\"250\"\n\t\t\t\t\t}\n"),
        "new entry laid out like Steam's: {new_entry:.200}"
    );
    // the line before is indented 5 tabs too
    let line_start = after[..after.find("\"1867240\"").unwrap()].rfind('\n').unwrap() + 1;
    assert_eq!(&after[line_start..line_start + 6], "\t\t\t\t\t\"");

    steam::set_tool(&m.ctx, &["431240".into()], Some("Proton-GE Latest")).unwrap();
    assert_eq!(fs::read_to_string(&bak).unwrap(), before, "backup kept from before the first change");
    assert!(steam::set_tool(&m.ctx, &["431240".into()], Some("Nope")).is_err());
}

#[test]
fn bulk_proton_both_launchers() {
    let m = mock();
    let ge = m.home.join(".local/share/Steam/compatibilitytools.d/Proton-GE Latest");
    let n = games::set_proton(&m.ctx, &[t("steam", "431240"), t("steam", "2406770"), t("heroic", "3TaRBEahaG8zw3UkDDmeDF")], Some(&ge)).unwrap();
    assert_eq!(n, 3);
    let gs = games::all(&m.ctx);
    assert_eq!(game(&gs, "431240").tool, "Proton-GE Latest");
    assert_eq!(game(&gs, "2406770").tool, "Proton-GE Latest");
    let ff = game(&gs, "3TaRBEahaG8zw3UkDDmeDF");
    assert_eq!(ff.tool, "Proton-GE Latest");
    assert_eq!(ff.proton_dir, ge.to_string_lossy(), "Heroic game now uses the shared build in Steam's folder");
    let d: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(m.home.join(".config/heroic/GamesConfig/3TaRBEahaG8zw3UkDDmeDF.json")).unwrap()).unwrap();
    assert_eq!(d["3TaRBEahaG8zw3UkDDmeDF"]["showMangohud"], true, "other settings kept");
    assert_eq!(d["version"], "v0");
    // Heroic-only build can't be used by Steam
    let heroic_only = m.home.join(".config/heroic/tools/proton/GE-Proton-latest");
    assert!(games::set_proton(&m.ctx, &[t("steam", "431240")], Some(&heroic_only)).is_err());
    // Steam's default
    games::set_proton(&m.ctx, &[t("steam", "431240")], None).unwrap();
    assert!(!game(&games::all(&m.ctx), "431240").own_setting);
}

#[test]
fn bulk_launch_settings() {
    let m = mock();
    let targets =
        [t("steam", "431240"), t("steam", "1066890"), t("steam", "2406770"), t("heroic", "btVajtMbrXjkChq6XCcP1P"), t("heroic", "3TaRBEahaG8zw3UkDDmeDF")];
    let ch = LaunchChange {
        set: vec![("PROTON_LOCAL_SHADER_CACHE".into(), "1".into())],
        remove: vec!["PROTON_UPSCALER_UPGRADE".into()],
        mangohud: None,
        gamemode: Some(true),
    };
    let lc = steam::localconfig_path(&m.ctx).unwrap();
    assert!(lc.ends_with("userdata/12345/config/localconfig.vdf"), "most recent account picked");
    let before = fs::read_to_string(&lc).unwrap();
    let n = games::apply_launch(&m.ctx, &targets, &ch).unwrap();
    assert_eq!(n, 5);
    let opts = steam::launch_options(&m.ctx);
    assert_eq!(opts["431240"], "PROTON_LOCAL_SHADER_CACHE=1 gamemoderun %command%");
    assert_eq!(opts["1066890"], "PROTON_LOCAL_SHADER_CACHE=1 gamemoderun %command% -dx12");
    assert_eq!(opts["2406770"], "PROTON_LOCAL_SHADER_CACHE=1 gamemoderun %command%", "created where there was none");
    let after = fs::read_to_string(&lc).unwrap();
    assert!(after.contains("\"PersonaName\"\t\t\"mock\"") && after.matches("\"LastPlayed\"").count() == 2, "rest kept");
    assert_eq!(fs::read_to_string(format!("{}.bak-proton-manager", lc.display())).unwrap(), before);

    let gs = games::all(&m.ctx);
    let aw = game(&gs, "btVajtMbrXjkChq6XCcP1P");
    assert_eq!(aw.env, vec![("PROTON_USE_OPTISCALER".to_string(), "1".to_string()), ("PROTON_LOCAL_SHADER_CACHE".to_string(), "1".to_string())]);
    assert!(game(&gs, "3TaRBEahaG8zw3UkDDmeDF").gamemode);
    let raw = fs::read_to_string(m.home.join(".config/heroic/GamesConfig/btVajtMbrXjkChq6XCcP1P.json")).unwrap();
    assert!(raw.contains(heroic::ENV_KEY) && raw.contains("\n  \""), "Heroic's spelling and 2-space indent");

    // nothing to change: nothing written
    assert_eq!(games::steam_launch_preview(&m.ctx, &["431240".into()], &ch).len(), 0);
    assert!(games::apply_launch(&m.ctx, &[t("steam", "431240")], &LaunchChange { set: vec![("1BAD".into(), "x".into())], ..Default::default() }).is_err());
    // vdf still parses
    assert!(vdf::parse(&after).is_ok());
}

#[test]
fn build_defaults() {
    let m = mock();
    let bl = builds::list(&m.ctx);
    let wl = bl.iter().find(|b| b.name == "Proton-Wineland Latest" && b.location == "steam").unwrap();
    assert_eq!(wl.version, "Proton-Wineland-Latest");
    let bd = builds::builtin_defaults(&wl.dir);
    let get = |k: &str| bd.iter().find(|d| d.key == k);
    assert_eq!(get("PROTON_ENABLE_WAYLAND").unwrap().values, vec!["1"]);
    assert!(get("DXVK_LOG_LEVEL").unwrap().debug);
    assert!(builds::user_settings(&wl.dir).is_none());

    let vars: BTreeMap<String, String> = [("PROTON_UPSCALER_UPGRADE".into(), "1".into()), ("X_QUOTE".into(), "a\"b".into())].into();
    builds::write_user_settings(&wl.dir, &vars).unwrap();
    assert_eq!(builds::user_settings(&wl.dir).unwrap(), vars);
    let text = fs::read_to_string(wl.dir.join("user_settings.py")).unwrap();
    assert!(text.contains("user_settings = {\n") && text.contains("    \"X_QUOTE\": \"a\\\"b\",\n"), "{text}");

    // a "Latest" update replaces the folder: the defaults come back on the next sync
    let mut s = Settings::load(&m.ctx);
    s.build_defaults.insert(wl.name.clone(), vars.clone());
    s.save(&m.ctx).unwrap();
    fs::remove_file(wl.dir.join("user_settings.py")).unwrap();
    let log = builds::reapply_defaults(&m.ctx, &s);
    assert_eq!(log.len(), 2, "Steam's and Heroic's Wineland folders share the name: {log:?}");
    assert_eq!(builds::user_settings(&wl.dir).unwrap(), vars);
    assert!(builds::reapply_defaults(&m.ctx, &s).is_empty(), "no rewrite when already there");
    builds::write_user_settings(&wl.dir, &BTreeMap::new()).unwrap();
    assert!(!wl.dir.join("user_settings.py").exists());
}

#[test]
fn wineland_patch() {
    let m = mock();
    assert_eq!(builds::wineland_scripts(&m.ctx).len(), 2);
    let mut log = Vec::new();
    builds::patch_wineland(&m.ctx, true, &mut |l| log.push(l));
    assert_eq!(builds::wineland_scripts(&m.ctx).len(), 2, "dry run patches nothing");
    builds::patch_wineland(&m.ctx, false, &mut |l| log.push(l));
    assert!(builds::wineland_scripts(&m.ctx).is_empty());
    let p = m.home.join(".local/share/Steam/compatibilitytools.d/Proton-Wineland Latest/proton");
    assert!(fs::read_to_string(&p).unwrap().contains("steamdir = os.environ[\"STEAM_COMPAT_CLIENT_INSTALL_PATH\"]"));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o500, "mode kept");
}

#[test]
fn sync_runs() {
    let m = mock();
    let ups: Vec<String> = sync::plan(&m.ctx, 0).into_iter().filter(|(_, s, _)| *s == "update").map(|(g, _, _)| g.id).collect();
    assert_eq!(ups.len(), 5);

    let mut lines = Vec::new();
    let r = sync::sync(
        &m.ctx,
        sync::Options {
            dry_run: true,
            settle: None,
            only: None,
            on_event: &mut |e| {
                if let sync::Event::Log { line } = e {
                    lines.push(line)
                }
            },
        },
    )
    .unwrap();
    assert_eq!(r.would.len(), 5);
    assert!(lines.iter().any(|l| l.contains("would update steam  Call of Duty FAILME")));
    assert!(!lines.iter().any(|l| l.contains("all prefixes up to date")));

    let mut events = Vec::new();
    let r = sync::sync(&m.ctx, sync::Options { dry_run: false, settle: None, only: None, on_event: &mut |e| events.push(e) }).unwrap();
    assert_eq!(r.failed, vec!["Call of Duty FAILME"]);
    assert_eq!(r.done.len(), 4);
    assert_eq!(events.iter().filter(|e| matches!(e, sync::Event::Updating { .. })).count(), 5);
    assert!(events.iter().any(|e| matches!(e, sync::Event::Failed { id, .. } if id == "1938090")));
    let left: Vec<_> = sync::plan(&m.ctx, 0).into_iter().filter(|(_, s, _)| *s != "ok").map(|(g, s, _)| (g.id, s)).collect();
    assert_eq!(left, vec![("1938090".to_string(), "update")]);
    assert!(builds::wineland_scripts(&m.ctx).is_empty(), "sync patches Wineland");

    let lock = sync::take_lock(&m.ctx).unwrap();
    assert!(sync::sync(&m.ctx, sync::Options { dry_run: false, settle: None, only: None, on_event: &mut |_| {} }).is_none());
    drop(lock);

    let only: HashSet<Target> = [t("steam", "1938090")].into();
    let r = sync::sync(&m.ctx, sync::Options { dry_run: false, settle: None, only: Some(only), on_event: &mut |_| {} }).unwrap();
    assert!(r.done.is_empty() && r.failed == vec!["Call of Duty FAILME"]);
}

#[test]
fn mangohud_toggle_covers_the_variable() {
    let m = mock();
    // MANGOHUD=1 in the launch options counts as MangoHud on, and switching it off removes it.
    let on = LaunchChange { set: vec![("MANGOHUD".into(), "1".into())], ..Default::default() };
    games::apply_launch(&m.ctx, &[t("steam", "431240")], &on).unwrap();
    let gs = games::all(&m.ctx);
    assert!(game(&gs, "431240").mangohud);
    let off = LaunchChange { mangohud: Some(false), ..Default::default() };
    games::apply_launch(&m.ctx, &[t("steam", "431240"), t("steam", "1066890")], &off).unwrap();
    let opts = steam::launch_options(&m.ctx);
    assert_eq!(opts["431240"], "PROTON_UPSCALER_UPGRADE=1 %command%");
    assert_eq!(opts["1066890"], "gamemoderun %command% -dx12", "untouched when already off");
    // and on again uses the wrapper, leaving GameMode alone
    let on = LaunchChange { mangohud: Some(true), ..Default::default() };
    games::apply_launch(&m.ctx, &[t("steam", "1066890")], &on).unwrap();
    assert_eq!(steam::launch_options(&m.ctx)["1066890"], "mangohud gamemoderun %command% -dx12");

    // Heroic: the variable goes too, and the switch decides.
    let id = "btVajtMbrXjkChq6XCcP1P";
    let env = LaunchChange { set: vec![("MANGOHUD".into(), "1".into())], ..Default::default() };
    games::apply_launch(&m.ctx, &[t("heroic", id)], &env).unwrap();
    games::apply_launch(&m.ctx, &[t("heroic", id)], &off).unwrap();
    let gs = games::all(&m.ctx);
    let aw = game(&gs, id);
    assert!(!aw.mangohud && aw.gamemode, "MangoHud off, GameMode kept");
    assert!(aw.env.iter().all(|(k, _)| k != "MANGOHUD"));
}

#[test]
fn global_mangohud_off() {
    let m = mock();
    let dir = m.home.join(".config/environment.d");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("mangohud.conf"), "MANGOHUD=1\n").unwrap();
    fs::write(dir.join("gaming.conf"), "MESA_SHADER_CACHE_MAX_SIZE=12G\nMANGOHUD=\"1\"\n").unwrap();
    fs::write(dir.join("other.conf"), "MANGOHUD=0\n").unwrap();
    assert_eq!(games::global_mangohud_files(&m.ctx).len(), 2);
    assert_eq!(games::disable_global_mangohud(&m.ctx).unwrap(), 2);
    assert!(games::global_mangohud_files(&m.ctx).is_empty());
    assert_eq!(fs::read_to_string(dir.join("mangohud.conf.off")).unwrap(), "MANGOHUD=1\n", "kept, just not read");
    assert_eq!(fs::read_to_string(dir.join("gaming.conf")).unwrap(), "MESA_SHADER_CACHE_MAX_SIZE=12G\n", "other variables kept");
}

#[test]
fn moves_to_the_package() {
    let m = mock();
    let units = m.home.join(".config/systemd/user");
    fs::create_dir_all(&units).unwrap();
    let old_svc = "[Service]\nExecStart=%h/.local/bin/proton-manager --sync\n";
    fs::write(units.join("proton-prefix-sync.service"), old_svc).unwrap();
    for p in [".local/bin/proton-manager", ".local/share/applications/proton-manager.desktop"] {
        let p = m.home.join(p);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "old").unwrap();
    }
    // no package yet: nothing happens
    assert!(services::adopt_package(&m.ctx).is_empty());
    assert!(m.home.join(".local/bin/proton-manager").exists());

    fs::create_dir_all(m.ctx.package_bin.parent().unwrap()).unwrap();
    fs::write(&m.ctx.package_bin, "new").unwrap();
    let log = services::adopt_package(&m.ctx);
    assert!(!log.is_empty());
    let pkg = m.ctx.package_bin.display().to_string();
    let svc = fs::read_to_string(units.join("proton-prefix-sync.service")).unwrap();
    assert!(svc.contains(&format!("ExecStart={pkg} --sync")), "{svc}");
    let upd = fs::read_to_string(units.join("proton-manager-update.service")).unwrap();
    assert!(upd.contains(&format!("ExecStart={pkg} --update-builds")));
    assert!(!m.home.join(".local/bin/proton-manager").exists());
    assert!(!m.home.join(".local/share/applications/proton-manager.desktop").exists());
    // second run: nothing left to do
    assert!(services::adopt_package(&m.ctx).is_empty());
    assert!(!services::never_set_up(&m.ctx));
}

#[test]
fn global_options() {
    let m = mock();
    let bl = builds::list(&m.ctx);
    let wl = bl.iter().find(|b| b.name == "Proton-Wineland Latest" && b.location == "steam").unwrap();
    let other = bl.iter().find(|b| b.name != wl.name && b.location != "system").unwrap();
    // only Wineland's scripts read this one
    fs::write(wl.dir.join("extra.py"), "x = os.environ.get(\"PROTON_TEST_OPT\")\n").unwrap();
    assert!(builds::understands(&wl.dir, "PROTON_TEST_OPT", false));
    assert!(!builds::understands(&other.dir, "PROTON_TEST_OPT", false));

    let mut s = Settings::load(&m.ctx);
    s.global_options.insert("PROTON_TEST_OPT".into(), proton_manager_lib::ctx::GlobalOption { value: "1".into(), any: false });
    s.global_options.insert("DXVK_TEST_ANY".into(), proton_manager_lib::ctx::GlobalOption { value: "2".into(), any: true });
    // a hand-made file on the other build is kept, as that build's own defaults
    fs::write(other.dir.join("user_settings.py"), "user_settings = {\n    \"MY_OWN\": \"x\",\n}\n").unwrap();
    s.save(&m.ctx).unwrap();
    builds::reapply_defaults(&m.ctx, &s);

    let wl_vars = builds::user_settings(&wl.dir).unwrap();
    assert_eq!(wl_vars.get("PROTON_TEST_OPT").map(String::as_str), Some("1"));
    assert_eq!(wl_vars.get("DXVK_TEST_ANY").map(String::as_str), Some("2"));
    let other_vars = builds::user_settings(&other.dir).unwrap();
    assert!(!other_vars.contains_key("PROTON_TEST_OPT"), "a build that doesn't read it doesn't get it");
    assert_eq!(other_vars.get("DXVK_TEST_ANY").map(String::as_str), Some("2"));
    assert_eq!(other_vars.get("MY_OWN").map(String::as_str), Some("x"), "hand-made value kept");
    assert!(Settings::load(&m.ctx).build_defaults.contains_key(&other.name), "and saved, so updates keep it");

    // a build's own default wins over the global value
    let mut s = Settings::load(&m.ctx);
    s.build_defaults.insert(wl.name.clone(), [("DXVK_TEST_ANY".to_string(), "9".to_string())].into());
    builds::reapply_defaults(&m.ctx, &s);
    assert_eq!(builds::user_settings(&wl.dir).unwrap().get("DXVK_TEST_ANY").map(String::as_str), Some("9"));

    // turned off everywhere: files only Proton Manager wrote go away
    s.global_options.clear();
    s.build_defaults.clear();
    builds::reapply_defaults(&m.ctx, &s);
    assert!(!wl.dir.join("user_settings.py").exists());
    assert!(!other.dir.join("user_settings.py").exists());
}

#[test]
fn heroic_default_proton() {
    let m = mock();
    let cfg = m.ctx.heroic.join("config.json");
    fs::write(&cfg, r#"{"defaultSettings": {"wineVersion": {"bin": "/usr/bin/wine", "name": "Wine", "type": "wine"}, "showMangohud": true}, "version": "v0"}"#)
        .unwrap();
    assert_eq!(heroic::default_tool(&m.ctx), None);
    let (name, dir) = heroic::tools(&m.ctx).into_iter().next().unwrap();
    heroic::set_default_tool(&m.ctx, &(name.clone(), dir.clone())).unwrap();
    assert_eq!(heroic::default_tool(&m.ctx), Some(dir));
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(&cfg).unwrap()).unwrap();
    assert_eq!(v["defaultSettings"]["wineVersion"]["name"], name);
    assert_eq!(v["defaultSettings"]["showMangohud"], true, "the rest is kept");
    assert_eq!(v["version"], "v0");
}

#[test]
fn proton_config_ini() {
    let m = mock();
    let bl = builds::list(&m.ctx);
    let wl = bl.iter().find(|b| b.name == "Proton-Wineland Latest" && b.location == "steam").unwrap();
    // Wineland reads ~/.config/proton/config.ini first thing (before PROTON_RADV picks the driver)
    fs::write(wl.dir.join("proton_config.py"), "").unwrap();
    fs::write(wl.dir.join("extra.py"), "x = os.environ.get(\"PROTON_RADV\")\n").unwrap();
    let ini = builds::proton_ini_path(&m.ctx);

    // none on, no file: nothing written
    let s = Settings::load(&m.ctx);
    builds::reapply_defaults(&m.ctx, &s);
    assert!(!ini.exists());

    // on: a new file with just [global]
    let mut s = Settings::load(&m.ctx);
    s.global_options.insert("PROTON_RADV".into(), proton_manager_lib::ctx::GlobalOption { value: "1".into(), any: false });
    s.save(&m.ctx).unwrap();
    builds::reapply_defaults(&m.ctx, &s);
    assert_eq!(fs::read_to_string(&ini).unwrap(), "[global]\nPROTON_RADV = 1\n");

    // off: the file was only ours, so it goes
    let mut s = Settings::load(&m.ctx);
    s.global_options.clear();
    s.save(&m.ctx).unwrap();
    builds::reapply_defaults(&m.ctx, &s);
    assert!(!ini.exists());

    // a file of the user's: their values and sections are kept, ours added into [global]
    fs::write(&ini, "# mine\n[global]\nDXVK_HUD = fps\n\n[steam:123]\nPROTON_LOG = 1\n").unwrap();
    let mut s = Settings::load(&m.ctx);
    s.global_options.insert("PROTON_RADV".into(), proton_manager_lib::ctx::GlobalOption { value: "1".into(), any: false });
    s.global_options.insert("DXVK_TEST_ANY".into(), proton_manager_lib::ctx::GlobalOption { value: "2".into(), any: true });
    s.save(&m.ctx).unwrap();
    builds::reapply_defaults(&m.ctx, &s);
    let text = fs::read_to_string(&ini).unwrap();
    assert_eq!(text, "# mine\n[global]\nDXVK_HUD = fps\nDXVK_TEST_ANY = 2\nPROTON_RADV = 1\n\n[steam:123]\nPROTON_LOG = 1\n");
    let g = builds::proton_ini_global(&text);
    assert_eq!(g.get("PROTON_RADV").map(String::as_str), Some("1"));
    assert!(!g.contains_key("PROTON_LOG"), "a game's section isn't [global]");

    // a value the user changed there is theirs: turning the option off leaves it
    fs::write(&ini, text.replace("DXVK_TEST_ANY = 2", "DXVK_TEST_ANY = 5")).unwrap();
    let mut s = Settings::load(&m.ctx);
    s.global_options.clear();
    s.save(&m.ctx).unwrap();
    builds::reapply_defaults(&m.ctx, &s);
    assert_eq!(fs::read_to_string(&ini).unwrap(), "# mine\n[global]\nDXVK_HUD = fps\nDXVK_TEST_ANY = 5\n\n[steam:123]\nPROTON_LOG = 1\n");
    assert!(Settings::load(&m.ctx).proton_ini.is_empty());
}
