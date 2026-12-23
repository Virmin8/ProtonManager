//! Taking a game out of the library, and what it can delete with it.

use super::*;

/// What removing a game could also delete, for the remove dialog.
#[derive(Debug, Clone, Serialize)]
pub struct RemovalInfo {
    /// Its prefix is there (a folder with drive_c).
    pub prefix_exists: bool,
    /// Who else uses that prefix ("Heroic: Hades"): then it can't be deleted with the game.
    pub prefix_users: Vec<String>,
    /// The game itself is installed inside its prefix, so deleting the prefix deletes the game.
    pub game_inside: bool,
    pub backups: usize,
    /// Bytes.
    pub backups_size: u64,
    /// The game's own folder, offered for deleting ("" when it can't be: see files_blocked).
    pub files_dir: String,
    /// Bytes.
    pub files_size: u64,
    /// Why its folder can't be deleted from here ("" when it can, or there is none to delete).
    pub files_blocked: String,
    /// Its shader caches, bytes (0: none).
    pub shaders_size: u64,
}

/// Other games (here, or in another launcher) whose prefix is this one, or lies inside it.
fn prefix_users(ctx: &Ctx, lib: &Library, id: &str, prefix: &Path) -> Vec<String> {
    let inside = |p: &str| !p.is_empty() && canon(Path::new(p)).starts_with(prefix);
    let mut users: Vec<String> =
        lib.games.iter().filter(|o| o.id != id && (inside(&o.prefix) || inside(&o.dir) || inside(&o.exe))).map(|o| o.name.clone()).collect();
    // Launchers' games: a prefix kept where it was on import is still theirs as well.
    for c in all_candidates(ctx, lib) {
        if inside(&c.prefix) {
            users.push(format!("{}: {}", launcher_name(&c.launcher), c.name));
        }
    }
    if ctx.installed("heroic") {
        for h in heroic::games(ctx) {
            let p = h.prefix.to_string_lossy();
            if inside(&p) && !users.iter().any(|u| u == &format!("Heroic: {}", h.name)) {
                users.push(format!("Heroic: {}", h.name));
            }
        }
    }
    users.sort();
    users.dedup();
    users
}

pub fn removal_info(ctx: &Ctx, id: &str) -> Result<RemovalInfo> {
    let lib = Library::load(ctx);
    let g = lib.get(id).ok_or_else(|| anyhow!("{id} is not in the library"))?;
    let prefix = canon(Path::new(&g.prefix));
    let exists = !g.prefix.is_empty() && has_prefix(&prefix);
    let bs = backups(ctx, id);
    let files = deletable_files(ctx, &lib, g, &prefix);
    Ok(RemovalInfo {
        prefix_exists: exists,
        prefix_users: if exists { prefix_users(ctx, &lib, id, &prefix) } else { vec![] },
        game_inside: exists && [&g.exe, &g.dir].iter().any(|p| !p.is_empty() && canon(Path::new(p)).starts_with(&prefix)),
        backups: bs.len(),
        backups_size: bs.iter().map(|b| b.size).sum(),
        files_dir: files.as_ref().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
        files_size: files.as_ref().map(|d| crate::storage::size(d)).unwrap_or(0),
        // nothing to say when the folder is the prefix's (deleting the prefix deletes it) or is gone
        files_blocked: match &files {
            Err(e) if !g.dir.is_empty() && Path::new(&g.dir).is_dir() && !(exists && canon(Path::new(&g.dir)).starts_with(&prefix)) => format!("{e:#}"),
            _ => String::new(),
        },
        shaders_size: shader_paths(ctx, id).iter().map(|p| crate::storage::size(p)).sum(),
    })
}

/// Every shader cache of a game of Proton Manager's that exists: Proton Manager's cache folder for
/// it, then the caches listed in its Shader cache section (in its prefix, or beside its program).
fn shader_paths(ctx: &Ctx, id: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![shader_cache_dir(ctx, id)];
    if let Some(g) = crate::games::all(ctx).into_iter().find(|g| g.src == "pm" && g.id == id) {
        for c in crate::shadercache::list(ctx, &g) {
            for p in c.paths.iter().map(PathBuf::from) {
                if !v.iter().any(|q| p.starts_with(q)) {
                    v.push(p);
                }
            }
        }
    }
    v.retain(|p| fs::symlink_metadata(p).is_ok());
    v
}

/// The game's own folder, when it is safe to delete: it holds the game's program, nothing of
/// another game's, and is not a folder of yours that holds more (your home, Games, a whole drive,
/// a Steam library).
fn deletable_files(ctx: &Ctx, lib: &Library, g: &LibGame, prefix: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    if g.dir.is_empty() {
        bail!("its folder is not known");
    }
    let dir = canon(Path::new(&g.dir));
    if !dir.is_dir() {
        bail!("{} is not there", dir.display());
    }
    if !g.prefix.is_empty() && dir.starts_with(prefix) {
        bail!("it is installed inside its prefix. Delete the prefix instead");
    }
    if !g.prefix.is_empty() && has_prefix(prefix) && prefix.starts_with(&dir) {
        bail!("its prefix is inside the game folder ({})", dir.display());
    }
    let home = canon(&ctx.home);
    let root = canon(&prefix_root(ctx, &lib.prefs));
    let mine = ["Games", "Downloads", "Desktop", "Documents", "Applications", "Music", "Pictures", "Videos"].iter().any(|d| dir == home.join(d));
    if !dir.is_absolute() || dir.components().count() < 4 || home.starts_with(&dir) || root.starts_with(&dir) || mine {
        bail!("{} holds more than this game", dir.display());
    }
    if dir.starts_with(canon(&ctx.steam)) || dir.components().any(|c| c.as_os_str() == "steamapps") {
        bail!("{} is in a Steam library: uninstall it in Steam", dir.display());
    }
    if let (Ok(a), Some(Ok(b))) = (fs::metadata(&dir), dir.parent().map(fs::metadata))
        && a.dev() != b.dev()
    {
        bail!("{} is a whole drive", dir.display());
    }
    if g.exe.is_empty() || !canon(Path::new(&g.exe)).starts_with(&dir) {
        bail!("the game's executable is not in {}", dir.display());
    }
    let users = prefix_users(ctx, lib, &g.id, &dir);
    if !users.is_empty() {
        bail!("{} is also used by {}", dir.display(), users.join(", "));
    }
    Ok(dir)
}

/// A prefix folder that is safe to delete: a real prefix, not a folder of yours that holds one
/// (your home, the prefix folder, Steam's).
fn deletable_prefix(ctx: &Ctx, lib: &Library, prefix: &Path) -> Result<()> {
    let home = canon(&ctx.home);
    let root = canon(&prefix_root(ctx, &lib.prefs));
    if !prefix.is_absolute() || prefix.components().count() < 3 || !has_prefix(prefix) {
        bail!("{} does not appear to be a prefix", prefix.display());
    }
    if home.starts_with(prefix) || root.starts_with(prefix) || prefix.starts_with(canon(&ctx.steam)) {
        bail!("{} holds more than this game's prefix", prefix.display());
    }
    Ok(())
}

/// Delete a folder: moved out of sight first, so a half-deleted prefix is never left in its place.
fn delete_dir(p: &Path) -> Result<()> {
    let (Some(parent), Some(name)) = (p.parent(), p.file_name()) else { bail!("{} cannot be deleted", p.display()) };
    let gone = parent.join(format!(".{}.deleting-{}", name.to_string_lossy(), std::process::id()));
    fs::rename(p, &gone).with_context(|| format!("deleting {}", p.display()))?;
    // never follows links (a prefix's z: drive links to /)
    fs::remove_dir_all(&gone).with_context(|| format!("deleting {}", p.display()))
}

/// Take a game out of the library: its picture and logs go, and its prefix and backups too if
/// asked. Its own files and shader caches stay unless asked too (and except what's inside the prefix).
/// Returns what couldn't be deleted.
pub fn remove(ctx: &Ctx, id: &str, delete_prefix: bool, delete_backups: bool) -> Result<Vec<String>> {
    remove_with(ctx, id, &Delete { prefix: delete_prefix, backups: delete_backups, ..Default::default() })
}

/// What goes with a game taken out of the library.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct Delete {
    pub prefix: bool,
    pub backups: bool,
    /// Its own folder (the installed game).
    pub files: bool,
    /// Its shader caches.
    pub shaders: bool,
}

pub fn remove_with(ctx: &Ctx, id: &str, del: &Delete) -> Result<Vec<String>> {
    let (delete_prefix, delete_backups) = (del.prefix, del.backups);
    let lib = Library::load(ctx);
    let g = lib.get(id).ok_or_else(|| anyhow!("{id} is not in the library"))?.clone();
    let (mut _lock, mut _busy) = (None, None);
    let prefix = canon(Path::new(&g.prefix));
    let delete_prefix = delete_prefix && !g.prefix.is_empty() && has_prefix(&prefix);
    if delete_prefix || delete_backups || del.files || del.shaders {
        _lock = Some(BackupLock::take(ctx)?);
        _busy = Some(Busy::claim(id)?);
        if is_running(id) {
            bail!("{} is running. Close it first", g.name);
        }
    }
    // Everything is checked before anything is changed.
    if delete_prefix {
        let users = prefix_users(ctx, &lib, id, &prefix);
        if !users.is_empty() {
            bail!("{}'s prefix cannot be deleted because {} also uses it", g.name, users.join(", "));
        }
        deletable_prefix(ctx, &lib, &prefix)?;
    }
    let files = if del.files { Some(deletable_files(ctx, &lib, &g, &prefix).with_context(|| format!("{}'s folder cannot be deleted", g.name))?) } else { None };
    // found while the game is still in the library
    let shaders = if del.shaders { shader_paths(ctx, id) } else { vec![] };
    if !delete_backups {
        note_backup_of(ctx, &lib.prefs, &g);
    }
    {
        let _w = write_lock();
        let mut lib = Library::load(ctx);
        let n = lib.games.len();
        lib.games.retain(|x| x.id != id);
        if lib.games.len() == n {
            bail!("{id} is not in the library");
        }
        lib.save(ctx)?;
    }
    let mut problems = Vec::new();
    if Path::new(&g.cover).starts_with(covers_dir(ctx)) {
        let _ = fs::remove_file(&g.cover);
    }
    let logs = ctx.state_dir().join("logs");
    let _ = fs::remove_file(logs.join(format!("{id}.log")));
    let _ = fs::remove_file(logs.join(format!("{id}-install.log")));
    if delete_backups {
        for b in backups(ctx, id) {
            if let Err(e) = remove_backup(Path::new(&b.file)) {
                problems.push(format!("could not delete the backup {}: {e}", b.file));
            }
        }
        // the folders go (with the note of which game they were of) only if nothing else is in them
        for d in [backup_dir(ctx, &lib.prefs, id), scheduled_root(ctx, &lib.prefs).join(safe_id(id))] {
            if list_backups(&d, false).is_empty() {
                let _ = fs::remove_file(d.join(BACKUP_OF));
            }
            let _ = fs::remove_dir(&d);
        }
    }
    if delete_prefix && let Err(e) = delete_dir(&prefix) {
        problems.push(format!("{e:#}"));
    }
    if let Some(dir) = files
        && let Err(e) = delete_dir(&dir)
    {
        problems.push(format!("{e:#}"));
    }
    // what's left of them (those in the prefix or the game's folder may be gone with it)
    for p in shaders.iter().filter(|p| fs::symlink_metadata(p).is_ok()) {
        let r = if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) };
        if let Err(e) = r {
            problems.push(format!("could not delete the shader cache {}: {e}", p.display()));
        }
    }
    Ok(problems)
}
