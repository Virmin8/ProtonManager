//! Adding a game you already have, and finding backups that match it.

use super::*;

/// A game to add by hand.
#[derive(Debug, Clone, Deserialize)]
pub struct NewGame {
    pub name: String,
    /// The game's program.
    pub exe: String,
    #[serde(default)]
    pub args: String,
    /// Proton build folder ("" for your default).
    #[serde(default)]
    pub proton: String,
    /// A prefix folder to use ("" for a new one in your prefix folder).
    #[serde(default)]
    pub prefix: String,
    /// A backup to make its new prefix from ("" for none): one left by a game of this name
    /// removed earlier, or a file of yours.
    #[serde(default)]
    pub restore: String,
    /// With a backup: also bring back the settings and cover kept beside it.
    #[serde(default)]
    pub restore_settings: bool,
}

/// Backups to offer for a game being added: those of games removed earlier that it matches, by
/// program, folder, Steam game or name, best match first.
pub fn backups_for_new(ctx: &Ctx, name: &str, exe: &str) -> Vec<Backup> {
    backups_matching(ctx, name, exe, &crate::protondb::steam_app)
}

/// How a game being added matches the game a folder of backups is of, best first: 5 the same
/// program, 4 a program in its folder, 3 a program of the same file name (moved or installed
/// again elsewhere), 2 the same Steam game, 1 the same name (editions, case and II/2 aside; its
/// folder's or program's name count too, so a game Steam doesn't have is still found), 0 none.
fn backup_match(of: &BackupOf, name: &str, exe: &str, steam: &mut dyn FnMut() -> Option<String>) -> (u8, &'static str) {
    use crate::protondb::{base_title, canon as words};
    let exe = exe.trim();
    let (new_exe, old_exe) = (Path::new(exe), Path::new(&of.exe));
    if !exe.is_empty() && !of.exe.is_empty() && canon(new_exe) == canon(old_exe) {
        return (5, "the same program");
    }
    if !exe.is_empty() && !of.dir.is_empty() && canon(new_exe).starts_with(canon(Path::new(&of.dir))) {
        return (4, "a program in the same game folder");
    }
    // A file or folder name that says which game it is (not "Game.exe", "Launcher.exe" or "bin").
    let telling = |n: &str| {
        let w = words(n);
        const GENERIC: &[&str] = &[
            "game", "launcher", "start", "play", "main", "app", "client", "setup", "bin", "binaries", "win64", "win32", "x64", "x86", "shipping", "release",
            "retail",
        ];
        (w.len() >= 4 && !GENERIC.contains(&w.as_str())).then_some(w)
    };
    let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if let (Some(a), Some(b)) = (telling(&stem(new_exe)), telling(&stem(old_exe)))
        && a == b
        && new_exe.extension().map(|x| x.to_ascii_lowercase()) == old_exe.extension().map(|x| x.to_ascii_lowercase())
    {
        return (3, "the program's file name");
    }
    let title = |n: &str| base_title(&words(n));
    let folder = Path::new(&of.dir).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let new_names: Vec<String> = [name.to_string(), stem(new_exe)].iter().filter(|n| telling(n).is_some()).map(|n| title(n)).collect();
    let old_names = [(&of.name, "the name"), (&of.steam_name, "the Steam name"), (&folder, "the game folder's name"), (&stem(old_exe), "the program's name")];
    if let Some((_, why)) = old_names.iter().find(|(n, _)| telling(n).is_some() && new_names.contains(&title(n))) {
        return (1, why);
    }
    if !of.steam_appid.is_empty() && of.steam_appid != "-" && !name.trim().is_empty() && steam().is_some_and(|a| a == of.steam_appid) {
        return (2, "the Steam game");
    }
    (0, "")
}

/// Backups of games no longer in the library that match one being added, best match first.
pub(super) fn backups_matching(ctx: &Ctx, name: &str, exe: &str, steam_app: &dyn Fn(&str) -> Option<String>) -> Vec<Backup> {
    let lib = Library::load(ctx);
    let in_lib: HashSet<String> = lib.games.iter().map(|g| safe_id(&g.id)).collect();
    // the Steam store is asked at most once, and only if a backup is of a Steam game
    let mut steam_cache: Option<Option<String>> = None;
    let mut steam = || steam_cache.get_or_insert_with(|| steam_app(name.trim())).clone();
    let mut found: Vec<(u8, Backup)> = Vec::new();
    for (root, scheduled) in [(prefix_root(ctx, &lib.prefs).join(".backups"), false), (scheduled_root(ctx, &lib.prefs), true)] {
        for e in fs::read_dir(&root).into_iter().flatten().flatten() {
            let id = e.file_name().to_string_lossy().into_owned();
            if id.starts_with('@') || id.starts_with('.') || in_lib.contains(&id) || !e.path().is_dir() {
                continue;
            }
            // backups from before game.json: the folder's name is the game's id, from its name
            let of = read_lossy(&e.path().join(BACKUP_OF))
                .and_then(|t| serde_json::from_str::<BackupOf>(&t).ok())
                .unwrap_or_else(|| BackupOf { name: id.replace('-', " "), ..Default::default() });
            let (score, why) = backup_match(&of, name, exe, &mut steam);
            if score == 0 {
                continue;
            }
            for mut b in list_backups(&e.path(), scheduled) {
                b.game = of.name.clone();
                b.why = why.into();
                found.push((score, b));
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.made.cmp(&a.1.made)).then_with(|| b.1.file.cmp(&a.1.file)));
    found.into_iter().map(|(_, b)| b).collect()
}

/// Put a game in the library. Returns it, and whether its prefix still has to be created.
pub fn add(ctx: &Ctx, n: &NewGame) -> Result<(LibGame, bool)> {
    let name = n.name.trim();
    if name.is_empty() {
        bail!("give the game a name");
    }
    if !Path::new(&n.exe).is_file() {
        bail!("{} is not a file", n.exe);
    }
    let _w = write_lock();
    let mut lib = Library::load(ctx);
    let id = id_for(name, &lib);
    // A backup to restore goes into a new prefix.
    if !n.restore.is_empty() {
        if !n.prefix.trim().is_empty() {
            bail!("backups can only be restored to a new prefix");
        }
        backup_archive(&n.restore)?;
    }
    let taken: HashSet<PathBuf> = lib.games.iter().map(|g| canon(Path::new(&g.prefix))).collect();
    let prefix = if n.prefix.trim().is_empty() {
        unique_dir(&prefix_root(ctx, &lib.prefs), name, &taken)
    } else {
        let p = PathBuf::from(n.prefix.trim());
        if taken.contains(&canon(&p)) {
            let other = lib.games.iter().find(|g| canon(Path::new(&g.prefix)) == canon(&p)).map(|g| g.name.clone()).unwrap_or_default();
            bail!("{other} already uses that prefix. Each game needs its own");
        }
        p
    };
    fs::create_dir_all(&prefix).with_context(|| format!("creating {}", prefix.display()))?;
    // (a prefix about to be restored isn't set up from scratch)
    let fresh = n.restore.is_empty() && !prefix.join("drive_c").is_dir() && !prefix.join("pfx/drive_c").is_dir();
    let proton = if n.proton.is_empty() { default_proton(ctx, &lib.prefs) } else { prefer_steam(ctx, &n.proton) };
    if proton.is_empty() || !Path::new(&proton).join("proton").is_file() {
        bail!("no Proton build is installed. Install one on the Install page");
    }
    let exe_dir = Path::new(&n.exe).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let g = LibGame {
        id,
        name: name.to_string(),
        exe: n.exe.clone(),
        args: n.args.clone(),
        dir: exe_dir,
        prefix: prefix.to_string_lossy().into_owned(),
        proton,
        added: now(),
        ..Default::default()
    };
    lib.games.push(g.clone());
    lib.prefs.setup_done = true;
    lib.save(ctx)?;
    Ok((g, fresh))
}
