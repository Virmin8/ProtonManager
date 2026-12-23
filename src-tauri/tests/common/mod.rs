//! A fake home mirroring this PC's Steam + Heroic layout (Steam libraries, config.vdf, launch options,
//! Proton builds including an unpatched Wineland, Heroic sideload games, and a fake `proton` that stamps
//! `.update-timestamp` like a real prefix update).

#![allow(dead_code)]

use proton_manager_lib::ctx::{Ctx, Settings};
use serde_json::json;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const WINELAND_LINE: &str = r#"            steamdir = os.environ.get("STEAM_COMPAT_CLIENT_INSTALL_PATH", "")"#;

/// "waitforexitandrun wineboot -u" stamps the prefix like a real update; appid 1938090 always fails.
/// Lines after `exit 0` never run: they're the text the default scan and the Wineland patch look for.
const FAKE_PROTON: &str = r#"#!/bin/bash
here="$(dirname "$(readlink -f "$0")")"
inf="$here/files/share/wine/wine.inf"
compat="$STEAM_COMPAT_DATA_PATH"
pfx="$compat"; [ -d "$compat/pfx" ] && pfx="$compat/pfx"
sleep "${FAKE_PROTON_DELAY:-0.05}"
if [ "$(basename "$compat")" = 1938090 ]; then echo 'wine: fake failure' >&2; exit 1; fi
stat -c %Y "$inf" > "$pfx/.update-timestamp"
exit 0
os.environ.setdefault("PROTON_ENABLE_WAYLAND", "1")
os.environ.setdefault("DXVK_LOG_LEVEL", "none")
"#;

pub struct Mock {
    _dir: tempfile::TempDir,
    pub home: PathBuf,
    pub ctx: Ctx,
}

pub fn w(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn set_mtime(path: &Path, t: SystemTime) {
    let f = fs::File::options().write(true).open(path).unwrap();
    f.set_modified(t).unwrap();
}

fn mtime_secs(path: &Path) -> i64 {
    fs::metadata(path).unwrap().modified().unwrap().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() as i64
}

/// A fake Proton build folder.
pub fn proton(base: &Path, dirname: &str, internal: &str, display: &str, wineland: bool) -> PathBuf {
    let d = base.join(dirname);
    let mut text = FAKE_PROTON.to_string();
    if wineland {
        text.push_str(WINELAND_LINE);
        text.push('\n');
    }
    w(&d.join("proton"), &text);
    fs::set_permissions(d.join("proton"), fs::Permissions::from_mode(0o500)).unwrap();
    let inf = d.join("files/share/wine/wine.inf");
    w(&inf, "[Version]\n");
    set_mtime(&inf, SystemTime::now() - Duration::from_secs(3600));
    w(
        &d.join("compatibilitytool.vdf"),
        &format!(
            "\"compatibilitytools\"\n{{\n  \"compat_tools\"\n  {{\n    \"{internal}\"\n    {{\n      \"install_path\" \".\"\n      \"display_name\" \"{display}\"\n      \"from_oslist\" \"windows\"\n      \"to_oslist\" \"linux\"\n    }}\n  }}\n}}\n"
        ),
    );
    w(&d.join("version"), &format!("1797000000 {}\n", display.replace(' ', "-")));
    d
}

/// Stamp a prefix as updated by `proton_dir` ("own") or by an older build ("old").
fn stamp(pfx: &Path, proton_dir: &Path, how: &str) {
    fs::create_dir_all(pfx).unwrap();
    let ts = mtime_secs(&proton_dir.join("files/share/wine/wine.inf")) - if how == "own" { 0 } else { 86400 };
    fs::write(pfx.join(".update-timestamp"), format!("{ts}\n")).unwrap();
}

pub fn build(home: &Path) {
    let steam = home.join(".local/share/Steam");
    let lib2 = home.join("media/Games/SteamLibrary");
    let heroic = home.join(".config/heroic");
    fs::create_dir_all(home.join(".steam")).unwrap();
    fs::create_dir_all(&steam).unwrap();
    symlink(&steam, home.join(".steam/root")).unwrap();

    let ctd = steam.join("compatibilitytools.d");
    proton(&ctd, "Proton-Wineland Latest", "Proton-Wineland Latest", "Proton-Wineland Latest", true);
    proton(&ctd, "Proton-GE Latest", "Proton-GE Latest", "Proton-GE Latest", false);
    proton(&ctd, "Proton-CachyOS Latest", "Proton-CachyOS Latest", "Proton-CachyOS Latest", false);
    let hp = heroic.join("tools/proton");
    proton(&hp, "Proton-Wineland Latest", "x", "x", true);
    proton(&hp, "GE-Proton-latest", "x", "x", false);
    proton(&hp, "Proton-CachyOS-latest", "x", "x", false);

    w(
        &steam.join("steamapps/libraryfolders.vdf"),
        &format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t}}\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t}}\n\t}}\n}}\n",
            steam.display(),
            lib2.display()
        ),
    );

    // (library, appid, name, own Proton mapping, prefix stamped by: own / old / none)
    type Fake<'a> = (&'a Path, &'a str, &'a str, Option<&'a str>, Option<&'a str>);
    let games: [Fake; 7] = [
        (&steam, "1070560", "Steam Linux Runtime 1.0 (scout)", None, None),
        (&lib2, "431240", "Golf With Your Friends", Some("Proton-Wineland Latest"), Some("old")),
        (&lib2, "1066890", "Hunt: Showdown 1896", Some("Proton-Wineland Latest"), Some("own")),
        (&lib2, "2406770", "Bodycam", Some("Proton-Wineland Latest"), Some("old")),
        (&lib2, "594650", "Hunt: Showdown (Legacy)", None, Some("own")),
        (&lib2, "1938090", "Call of Duty FAILME", Some("Proton-GE Latest"), Some("old")),
        (&lib2, "1867240", "New Game, never started", Some("Proton-GE Latest"), None),
    ];
    for (lib, aid, name, _, _) in &games {
        w(
            &lib.join(format!("steamapps/appmanifest_{aid}.acf")),
            &format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{aid}\"\n\t\"name\"\t\t\"{name}\"\n\t\"installdir\"\t\t\"x\"\n}}\n"),
        );
    }
    let mut mapping = vec![("0", "Proton-Wineland Latest", "75")];
    mapping.extend(games.iter().filter_map(|(_, a, _, m, _)| m.map(|m| (*a, m, "250"))));
    let entries: String = mapping
        .iter()
        .map(|(a, n, p)| format!("\t\t\t\t\t\"{a}\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"name\"\t\t\"{n}\"\n\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t\t\"priority\"\t\t\"{p}\"\n\t\t\t\t\t}}\n"))
        .collect();
    w(
        &steam.join("config/config.vdf"),
        &format!(
            "\"InstallConfigStore\"\n{{\n\t\"Software\"\n\t{{\n\t\t\"Valve\"\n\t\t{{\n\t\t\t\"Steam\"\n\t\t\t{{\n\t\t\t\t\"depots\"\n\t\t\t\t{{\n\t\t\t\t\t\"1066890\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"DecryptionKey\"\t\t\"not-a-real-key\"\n\t\t\t\t\t}}\n\t\t\t\t}}\n\t\t\t\t\"RecentDownloadRate\"\t\t\"27583358\"\n\t\t\t\t\"CompatToolMapping\"\n\t\t\t\t{{\n{entries}\t\t\t\t}}\n\t\t\t\t\"LastConfigstoreUploadTime\"\t\t\"1797000000\"\n\t\t\t}}\n\t\t}}\n\t}}\n}}\n"
        ),
    );
    for (lib, aid, _, m, how) in &games {
        let (Some(how), true) = (how, *aid != "1867240") else { continue };
        let tool = m.unwrap_or("Proton-Wineland Latest");
        stamp(&lib.join(format!("steamapps/compatdata/{aid}/pfx")), &ctd.join(tool), how);
    }

    // Heroic sideload games
    let hgames = [
        ("3TaRBEahaG8zw3UkDDmeDF", "Final Fantasy VII - Remake", "Proton-Wineland Latest", "old"),
        ("4idkwWjwLusvoeruAVfFmJ", "Stellar Blade", "Proton-Wineland Latest", "own"),
        ("btVajtMbrXjkChq6XCcP1P", "Alan Wake II", "GE-Proton-latest", "old"),
        ("vy6PjhmKAzCMYiVuDbhmfu", "Phantom Blade Zero", "Proton-CachyOS-latest", "own"),
    ];
    let mut lib: Vec<serde_json::Value> =
        hgames.iter().map(|(a, t, _, _)| json!({"runner": "sideload", "app_name": a, "title": t, "is_installed": true})).collect();
    lib.push(json!({"runner": "sideload", "app_name": "uninstalled1", "title": "Not Installed", "is_installed": false}));
    w(&heroic.join("sideload_apps/library.json"), &serde_json::to_string_pretty(&json!({"games": lib})).unwrap());
    for (a, t, tool, how) in hgames {
        let pref = home.join("Games/Heroic").join(t);
        let mut cfg = json!({
            "autoInstallDxvk": true, "showMangohud": true,
            "wineVersion": {"bin": hp.join(tool).join("proton"), "name": tool, "type": "proton"},
            "winePrefix": pref, "wineCrossoverBottle": ""
        });
        if t == "Alan Wake II" {
            cfg["enviromentOptions"] = json!([{"key": "PROTON_USE_OPTISCALER", "value": "1"}]);
            cfg["useGameMode"] = json!(true);
        }
        w(&heroic.join(format!("GamesConfig/{a}.json")), &serde_json::to_string_pretty(&json!({a: cfg, "version": "v0", "explicit": true})).unwrap());
        stamp(&pref.join("pfx"), &hp.join(tool), how);
    }
    w(&heroic.join("GamesConfig/default.json"), "{}");

    // Steam account with launch options (account 12345 = SteamID64 76561197960278073); userdata/0 is ignored
    w(
        &steam.join("config/loginusers.vdf"),
        "\"users\"\n{\n\t\"76561197960278073\"\n\t{\n\t\t\"AccountName\"\t\t\"mock\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n}\n",
    );
    fs::create_dir_all(steam.join("userdata/0")).unwrap();
    w(
        &steam.join("userdata/12345/config/localconfig.vdf"),
        "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\
         \t\t\t\t\t\"431240\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1797000000\"\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"PROTON_UPSCALER_UPGRADE=1 %command%\"\n\t\t\t\t\t}\n\
         \t\t\t\t\t\"1066890\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"gamemoderun %command% -dx12\"\n\t\t\t\t\t}\n\
         \t\t\t\t\t\"2406770\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1797000000\"\n\t\t\t\t\t}\n\
         \t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n\t\"friends\"\n\t{\n\t\t\"PersonaName\"\t\t\"mock\"\n\t}\n}\n",
    );
}

pub fn mock() -> Mock {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    build(&home);
    let mut ctx = Ctx::for_home(&home);
    ctx.sys_tools = vec![];
    ctx.check_running = false;
    ctx.check_installed = false;
    ctx.package_bin = home.join("usr/bin/proton-manager");
    ctx.network = false;
    ctx.runtime_dir = home.clone();
    let s = Settings { notify: false, hide_wineboot: false, settle: 0, ..Default::default() };
    s.save(&ctx).unwrap();
    Mock { _dir: dir, home, ctx }
}
