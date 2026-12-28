//! Command-line mode: what the background services run, and checks from a terminal.

use super::*;

const HELP: &str = "Proton Manager

  proton-manager                 open the app
  proton-manager --list          list games and Proton builds (changes nothing)
  proton-manager --options DIR   list the variables a build reads (changes nothing)
  proton-manager --describe KEY  describe an option, from release notes or build scripts
  proton-manager --import HOW    import games from other launchers (HOW: keep, move, copy or fresh)
  proton-manager --upscalers     list each game's DLSS, FSR and XeSS files (rescans; changes nothing)
  proton-manager --dry-run       show which prefixes need updating
  proton-manager --sync [--settle N]
                                 update outdated prefixes (run by the background service)
  proton-manager --check-updates show which Latest builds have updates (changes nothing)
  proton-manager --update-builds [--force]
                                 update Latest builds, then their prefixes
  proton-manager --install SOURCE [TAG|latest] [--variant V] [--pinned] [--for steam,heroic]
                                 install a build for every launcher found, or the ones given
                                 (sources: {SOURCES})
  proton-manager --uninstall DIR remove a build folder
  proton-manager --scheduled-backup
                                 back up every game's prefix to the backup location (run by the
                                 backup timer; does nothing while backups are off)
  proton-manager --setup         set up the background services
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
    moved::settings(&ctx);
    if has("--help") || has("-h") {
        print!("{}", HELP.replace("{SOURCES}", &installer::SOURCES.iter().map(|s| s.id).collect::<Vec<_>>().join(" ")));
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
        let rest = builds::unlisted(Path::new(&dir));
        if !rest.is_empty() {
            println!("\nIn the compiled Wine files, not shown in the app (most are internal):");
            for k in rest {
                println!("  {k}");
            }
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
        return Some(match services::setup(&ctx) {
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
