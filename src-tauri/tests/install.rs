//! Installing, updating in place and removing builds, on the fake home (no network).

mod common;
use common::{mock, proton};
use proton_manager_lib::installer::{self, Meta};
use proton_manager_lib::{builds, games, services};
use std::fs;
use std::path::{Path, PathBuf};

/// A .tar.gz of a fake build, laid out like the real ones (one top folder).
fn archive(dir: &Path, top: &str) -> PathBuf {
    let src = tempfile::tempdir().unwrap();
    proton(src.path(), top, top, top, false);
    fs::write(src.path().join(top).join("version"), format!("1797100000 {top}\n")).unwrap();
    let out = dir.join(format!("{top}.tar.gz"));
    let f = fs::File::create(&out).unwrap();
    let gz = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
    let mut tb = tar::Builder::new(gz);
    tb.append_dir_all(top, src.path().join(top)).unwrap();
    tb.into_inner().unwrap().finish().unwrap();
    out
}

#[test]
fn update_latest_in_place() {
    let m = mock();
    let work = tempfile::tempdir().unwrap();
    let ar = archive(work.path(), "GE-Proton11-19");

    // download step: hashing while saving, then checking against a published checksum
    let saved = work.path().join("dl.tar.gz");
    let h = installer::save_stream(fs::File::open(&ar).unwrap(), &saved, 0, &mut |_| {}).unwrap();
    installer::verify(&h, &format!("{}  GE-Proton11-19.tar.gz\n", h.sha512)).unwrap();
    assert!(installer::verify(&h, &format!("{}  x", "0".repeat(128))).is_err());

    let target = m.home.join(".local/share/Steam/compatibilitytools.d/Proton-GE Latest");
    fs::write(target.join("user_settings.py"), "user_settings = {\n    \"HAND\": \"made\",\n}\n").unwrap();
    let tmp = work.path().join("unpacked");
    let unpacked = installer::unpack(&saved, &tmp, &mut |_| {}).unwrap();
    assert!(unpacked.ends_with("GE-Proton11-19"));
    let meta = Meta { source: "ge".into(), tag: "GE-Proton11-19".into(), variant: "x86_64".into(), latest: true, installed_at: 1 };
    installer::put_in_place(&unpacked, &target, true, &meta).unwrap();

    assert_eq!(builds::version(&target), "GE-Proton11-19");
    let vdf = fs::read_to_string(target.join("compatibilitytool.vdf")).unwrap();
    assert!(vdf.contains("\"Proton-GE Latest\" //") && vdf.contains("\"display_name\" \"Proton-GE Latest\""), "Steam name kept: {vdf}");
    assert!(fs::read_to_string(target.join("user_settings.py")).unwrap().contains("HAND"), "hand-made defaults kept");
    let id = installer::identify(&target);
    assert_eq!((id.source.as_deref(), id.latest, id.tag.as_str()), (Some("ge"), true, "GE-Proton11-19"));
    assert!(target.join("proton").is_file());
    let leftovers: Vec<_> = fs::read_dir(target.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".pm-")).collect();
    assert!(leftovers.is_empty());

    // games set to it still find it, and their prefixes now need an update
    let gs = games::all(&m.ctx);
    let cod = gs.iter().find(|g| g.id == "1938090").unwrap();
    assert_eq!(cod.tool_label, "Proton-GE Latest");
    assert_eq!(cod.proton_dir, target.to_string_lossy());
}

#[test]
fn identify_builds_from_other_tools() {
    let m = mock();
    let st = m.home.join(".local/share/Steam/compatibilitytools.d");
    let wl = installer::identify(&st.join("Proton-Wineland Latest"));
    assert_eq!((wl.source.as_deref(), wl.latest), (Some("wineland"), true));
    let h = installer::identify(&m.home.join(".config/heroic/tools/proton/GE-Proton-latest"));
    assert_eq!((h.source.as_deref(), h.latest), (Some("ge"), true));
    let pinned = proton(&st, "cachyos-11.0-20261015-slr", "proton-cachyos", "x", false);
    fs::write(pinned.join("version"), "1792530497 cachyos-11.0-20261015-slr\n").unwrap();
    let p = installer::identify(&pinned);
    assert_eq!((p.source.as_deref(), p.latest), (Some("cachyos"), false));
}

#[test]
fn uninstall() {
    let m = mock();
    let heroic_ge = m.home.join(".config/heroic/tools/proton/GE-Proton-latest");
    installer::uninstall(&m.ctx, &heroic_ge).unwrap();
    assert!(!heroic_ge.exists());
    assert!(!builds::list(&m.ctx).iter().any(|b| b.dir == heroic_ge));

    let elsewhere = tempfile::tempdir().unwrap();
    let sys = proton(elsewhere.path(), "proton-cachyos-slr", "x", "x", false);
    assert!(installer::uninstall(&m.ctx, &sys).is_err(), "system builds are never removed");
    let not_proton = m.home.join(".local/share/Steam/compatibilitytools.d/junk");
    fs::create_dir_all(&not_proton).unwrap();
    assert!(installer::uninstall(&m.ctx, &not_proton).is_err());
    assert!(not_proton.exists());
}

#[test]
fn path_unit_watches_builds() {
    let m = mock();
    let unit = services::path_unit(&m.ctx);
    assert!(unit.contains("PathChanged=%h/.local/share/Steam/compatibilitytools.d/Proton-GE Latest/files/share/wine/wine.inf"));
    assert!(unit.contains("PathChanged=%h/.config/heroic/tools/proton/Proton-Wineland Latest/files/share/wine/wine.inf"));
    assert!(unit.contains("PathModified=%h/.config/heroic/GamesConfig/btVajtMbrXjkChq6XCcP1P.json"));
    assert!(unit.contains("Unit=proton-manager-sync.service"));
    assert!(!unit.contains(&m.home.to_string_lossy().into_owned()));
}

/// Each launcher gets its own copy; a release marked broken is never picked, and a Latest build
/// already on one is rolled back to the newest good release.
#[test]
fn per_launcher_copies_and_broken_releases() {
    let m = mock();
    let steam_ge = m.home.join(".local/share/Steam/compatibilitytools.d/Proton-GE Latest");
    let heroic_ge = m.home.join(".config/heroic/tools/proton/Proton-GE Latest");
    let meta = Meta { source: "ge".into(), tag: "GE-Proton11-18".into(), variant: "x86_64".into(), latest: true, installed_at: 1 };
    fs::write(steam_ge.join(".proton-manager.json"), serde_json::to_string(&meta).unwrap()).unwrap();

    // give Heroic its own copy of Steam's build
    if heroic_ge.exists() {
        installer::uninstall(&m.ctx, &heroic_ge).unwrap();
    }
    let made = installer::add_to_launcher(&m.ctx, &steam_ge, "heroic").unwrap();
    assert_eq!(made, heroic_ge);
    assert!(heroic_ge.join("proton").is_file());
    assert_eq!(installer::identify(&heroic_ge).tag, "GE-Proton11-18");
    assert!(installer::add_to_launcher(&m.ctx, &steam_ge, "heroic").is_err(), "won't overwrite an existing copy");
    let names: Vec<_> = proton_manager_lib::launchers::all(&m.ctx).iter().map(|l| l.id).collect();
    assert!(names.contains(&"steam") && names.contains(&"heroic"));

    // releases as GitHub lists them, newest first; 11-18 is marked broken by its maker
    let rel = |tag: &str, name: &str| {
        serde_json::json!({ "tag_name": tag, "name": name, "prerelease": false, "html_url": "",
            "assets": [{ "name": format!("{tag}-x86_64.tar.gz"), "browser_download_url": "https://x", "size": 1 }] })
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let cache = serde_json::json!({ "fetched": now, "releases": [
        rel("GE-Proton11-18", "Released - bugged, do not use."),
        rel("GE-Proton11-17", "GE-Proton11-17 Released"),
        rel("GE-Proton11-16", "Fixes broken audio in some games"),
    ]});
    let dir = m.home.join(".cache/proton-manager/releases");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("ge.json"), cache.to_string()).unwrap();
    // the other sources the mock home has builds of: no releases, so updates() never asks GitHub (CI gets 403s)
    for s in ["cachyos", "wineland", "dwproton", "em", "rtsp", "sarek"] {
        fs::write(dir.join(format!("{s}.json")), serde_json::json!({ "fetched": now, "releases": [] }).to_string()).unwrap();
    }

    let rels = installer::releases(&m.ctx, installer::source("ge").unwrap(), false).unwrap();
    assert!(rels[0].bad() && !rels[1].bad() && !rels[2].bad(), "only the release its maker marked is bad");
    assert_eq!(installer::newest(&rels).unwrap().tag_name, "GE-Proton11-17");

    let (ups, errs) = installer::updates(&m.ctx, false);
    assert!(errs.is_empty(), "{errs:?}");
    for d in [&steam_ge, &heroic_ge] {
        let u = ups.iter().find(|u| &u.dir == d).unwrap_or_else(|| panic!("no update for {}", d.display()));
        assert_eq!((u.newest.as_str(), u.rollback), ("GE-Proton11-17", true));
    }

    // a good release newer than the newest good one isn't "updated" backwards
    let good = Meta { tag: "GE-Proton11-17".into(), ..meta };
    fs::write(heroic_ge.join(".proton-manager.json"), serde_json::to_string(&good).unwrap()).unwrap();
    let (ups, _) = installer::updates(&m.ctx, false);
    assert!(!ups.iter().any(|u| u.dir == heroic_ge));

    // a game stopped working on 11-17 after last running properly on 11-16: 11-17 is set aside and
    // both copies go back; a release that's not a newer one isn't set aside
    assert_eq!(installer::set_aside(&m.ctx, &heroic_ge, "GE-Proton11-16").unwrap(), "GE-Proton11-16");
    let s = proton_manager_lib::ctx::Settings::load(&m.ctx);
    assert_eq!(s.skipped, vec!["ge:GE-Proton11-17".to_string()]);
    fs::write(steam_ge.join(".proton-manager.json"), serde_json::to_string(&good).unwrap()).unwrap();
    let (ups, _) = installer::updates(&m.ctx, false);
    for d in [&steam_ge, &heroic_ge] {
        let u = ups.iter().find(|u| &u.dir == d).unwrap_or_else(|| panic!("no rollback for {}", d.display()));
        assert_eq!((u.newest.as_str(), u.rollback), ("GE-Proton11-16", true));
    }
    // nothing older left to go back to
    fs::write(heroic_ge.join(".proton-manager.json"), serde_json::to_string(&Meta { tag: "GE-Proton11-16".into(), ..good.clone() }).unwrap()).unwrap();
    assert!(installer::set_aside(&m.ctx, &heroic_ge, "").is_err());
}

/// A build another tool installed has an unknown variant; once you pick a default variant for its
/// family, its Latest build is reinstalled with that variant (same release).
#[test]
fn default_variant_switches_latest() {
    let m = mock();
    let st = m.home.join(".local/share/Steam/compatibilitytools.d");
    let cachy = st.join("Proton-CachyOS Latest");
    if !cachy.exists() {
        proton(&st, "Proton-CachyOS Latest", "Proton-CachyOS Latest", "Proton-CachyOS Latest", false);
    }
    let _ = fs::remove_file(cachy.join(".proton-manager.json"));
    fs::write(cachy.join("version"), "1797191455 cachyos-11.0-20261203-slr\n").unwrap();
    let id = installer::identify(&cachy);
    assert_eq!((id.source.as_deref(), id.variant.as_str(), id.variant_label.as_deref()), (Some("cachyos"), "", Some("variant unknown")));

    let tag = "cachyos-11.0-20261203-slr";
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let asset = |n: String| serde_json::json!({ "name": n, "browser_download_url": "https://x", "size": 1 });
    let cache = serde_json::json!({ "fetched": now, "releases": [{ "tag_name": tag, "name": tag, "prerelease": false, "html_url": "",
        "assets": [asset(format!("proton-{tag}-x86_64.tar.xz")), asset(format!("proton-{tag}-x86_64_v3.tar.xz"))] }]});
    let dir = m.home.join(".cache/proton-manager/releases");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("cachyos.json"), cache.to_string()).unwrap();

    // no default: an unknown variant on the newest release is left alone
    let (ups, _) = installer::updates(&m.ctx, false);
    assert!(!ups.iter().any(|u| u.dir == cachy));

    // default x86-64-v3: reinstalled with it, same release
    let mut s = proton_manager_lib::ctx::Settings::load(&m.ctx);
    s.variants.insert("cachyos".into(), "x86_64_v3".into());
    s.save(&m.ctx).unwrap();
    let (ups, _) = installer::updates(&m.ctx, false);
    let u = ups.iter().find(|u| u.dir == cachy).expect("switch to the default variant");
    assert_eq!((u.newest.as_str(), u.variant.as_str(), u.variant_change, u.rollback), (tag, "x86_64_v3", true, false));

    // once it has that variant, nothing more to do
    let meta = Meta { source: "cachyos".into(), tag: tag.into(), variant: "x86_64_v3".into(), latest: true, installed_at: 1 };
    fs::write(cachy.join(".proton-manager.json"), serde_json::to_string(&meta).unwrap()).unwrap();
    let (ups, _) = installer::updates(&m.ctx, false);
    assert!(!ups.iter().any(|u| u.dir == cachy));
    assert_eq!(installer::identify(&cachy).variant_label.as_deref(), Some("x86-64-v3 (newer CPUs)"));
}
