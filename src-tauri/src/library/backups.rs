//! Prefix backups: one compressed tar per backup, made, restored and kept on a schedule.

use super::*;

//
// A backup is a whole prefix in one compressed tar. Ones you make go beside the prefixes, in
// <prefix folder>/.backups/<game>/. Scheduled ones (and Back up all) go to the backup location
// you pick, else <prefix folder>/.backups/@scheduled/, one folder per game, keeping the newest few.

/// Games whose prefix is in use right now: being backed up or restored, or its game starting.
static PREFIX_BUSY: std::sync::LazyLock<std::sync::Mutex<HashSet<String>>> = std::sync::LazyLock::new(Default::default);

/// Holds a game's prefix for one backup, restore or start, so they can't overlap; let go when dropped.
pub struct Busy(String);

impl Busy {
    pub fn claim(id: &str) -> Result<Busy> {
        if !PREFIX_BUSY.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string()) {
            bail!("its prefix is busy being backed up or restored");
        }
        Ok(Busy(id.to_string()))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        PREFIX_BUSY.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

/// Held while backups are made, restored or deleted with their prefix, across processes (the
/// scheduled run is a process of its own): one at a time. Let go when dropped.
pub struct BackupLock(#[allow(dead_code)] fs::File);

impl BackupLock {
    pub fn take(ctx: &Ctx) -> Result<BackupLock> {
        use std::os::fd::AsRawFd;
        let dir = ctx.state_dir();
        fs::create_dir_all(&dir)?;
        let f = fs::File::options().create(true).truncate(false).write(true).open(dir.join("backups.lock"))?;
        // A program started at the moment the lock is let go holds a copy of it until it starts
        // running (fork, then exec), so a lock just released can look taken for an instant: tried
        // for a second before giving up. A real backup run takes far longer.
        for _ in 0..20 {
            // SAFETY: flock on a descriptor we own; released when the file is closed.
            if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                return Ok(BackupLock(f));
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        bail!("another backup is in progress. Try again when it finishes")
    }
}

/// A backup of a game's prefix.
#[derive(Debug, Clone, Serialize)]
pub struct Backup {
    pub file: String,
    /// Bytes.
    pub size: u64,
    /// When it was started (Unix seconds).
    pub made: u64,
    /// Made by the schedule or Back up all (kept in the backup location, the newest few).
    pub scheduled: bool,
    /// Offered for a game being added: the game it's a backup of, and how it was matched to it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub game: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// The game's settings when it was made (backups made before Proton Manager kept them have none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<BackupSettings>,
}

/// A game's settings, kept beside each backup of its prefix (`<backup>.settings.json`, and its cover
/// as `<backup>.cover.<ext>`), so a restore can put them back as well.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSettings {
    pub env: Vec<(String, String)>,
    pub mangohud: bool,
    pub gamemode: bool,
    pub args: String,
    pub proton: String,
    /// The cover's file name beside the backup ("" when it had none).
    pub cover: String,
}

pub(super) fn settings_file(archive: &Path) -> PathBuf {
    PathBuf::from(format!("{}.settings.json", archive.display()))
}

fn cover_files(archive: &Path) -> Vec<PathBuf> {
    ["png", "jpg", "webp"].iter().map(|e| PathBuf::from(format!("{}.cover.{e}", archive.display()))).collect()
}

/// Keep the game's settings and cover beside a backup just made.
fn save_backup_settings(archive: &Path, g: &LibGame) {
    let mut s =
        BackupSettings { env: g.env.clone(), mangohud: g.mangohud, gamemode: g.gamemode, args: g.args.clone(), proton: g.proton.clone(), cover: String::new() };
    if !g.cover.is_empty()
        && let Ok(bytes) = fs::read(&g.cover)
        && let Some(ext) = image_ext(&bytes)
    {
        let file = PathBuf::from(format!("{}.cover.{ext}", archive.display()));
        if write_atomic(&file, &bytes).is_ok() {
            s.cover = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        }
    }
    if let Ok(text) = serde_json::to_vec_pretty(&s) {
        let _ = write_atomic(&settings_file(archive), &text);
    }
}

/// The settings kept beside a backup, if any.
pub fn backup_settings_of(archive: &Path) -> Option<BackupSettings> {
    serde_json::from_str(&read_lossy(&settings_file(archive))?).ok()
}

/// Delete a backup with the settings and cover kept beside it.
pub(super) fn remove_backup(archive: &Path) -> std::io::Result<()> {
    fs::remove_file(archive)?;
    let _ = fs::remove_file(settings_file(archive));
    for c in cover_files(archive) {
        let _ = fs::remove_file(c);
    }
    Ok(())
}

/// Put back the settings kept beside a backup: launch options, MangoHud and GameMode, arguments, its
/// Proton (when that build is still there) and its cover. Returns whether the backup had any.
/// `adding`: for a game being added, whose Proton and arguments were just chosen in the dialog
/// (its Proton is kept, and its arguments unless left empty).
pub fn restore_game_settings(ctx: &Ctx, id: &str, file: &str, adding: bool) -> Result<bool> {
    let f = backup_archive(file)?;
    let Some(s) = backup_settings_of(&f) else { return Ok(false) };
    let cover = (!s.cover.is_empty() && !s.cover.contains('/')).then(|| fs::read(f.with_file_name(&s.cover)).ok()).flatten();
    {
        let _w = write_lock();
        let mut lib = Library::load(ctx);
        let g = lib.get_mut(id).ok_or_else(|| anyhow!("{id} is not in the library"))?;
        g.env = s.env;
        g.mangohud = s.mangohud;
        g.gamemode = s.gamemode;
        if !adding || g.args.trim().is_empty() {
            g.args = s.args;
        }
        if !adding && !s.proton.is_empty() && Path::new(&s.proton).join("proton").is_file() {
            g.proton = s.proton;
        }
        lib.save(ctx)?;
    }
    if let Some(bytes) = cover {
        put_cover(ctx, id, &bytes, false)?;
    }
    Ok(true)
}

/// Which game a folder of backups is of, kept beside them (game.json), so a game added again
/// later is matched to them by its program, folder or Steam app, and not only its name.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupOf {
    pub name: String,
    pub exe: String,
    pub dir: String,
    pub steam_appid: String,
    pub steam_name: String,
}

pub(super) const BACKUP_OF: &str = "game.json";

/// Note beside a game's backups which game they're of (where it has backups).
pub(super) fn note_backup_of(ctx: &Ctx, prefs: &Prefs, g: &LibGame) {
    let of = BackupOf { name: g.name.clone(), exe: g.exe.clone(), dir: g.dir.clone(), steam_appid: g.steam_appid.clone(), steam_name: g.steam_name.clone() };
    let Ok(text) = serde_json::to_vec_pretty(&of) else { return };
    for d in [backup_dir(ctx, prefs, &g.id), scheduled_root(ctx, prefs).join(safe_id(&g.id))] {
        if d.is_dir() && read_lossy(&d.join(BACKUP_OF)).is_none_or(|t| t.as_bytes() != text.as_slice()) {
            let _ = write_atomic(&d.join(BACKUP_OF), &text);
        }
    }
}

pub fn safe_id(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

/// Where the backups you make of a game go: a hidden folder beside the prefixes (same drive, usually).
pub fn backup_dir(ctx: &Ctx, prefs: &Prefs, id: &str) -> PathBuf {
    prefix_root(ctx, prefs).join(".backups").join(safe_id(id))
}

/// Both folders a game's backups go in (made by hand, scheduled).
pub fn backup_dirs(ctx: &Ctx, prefs: &Prefs, id: &str) -> [PathBuf; 2] {
    [backup_dir(ctx, prefs, id), scheduled_root(ctx, prefs).join(safe_id(id))]
}

/// Where scheduled backups go: a folder in your backup location, else beside the prefixes.
pub fn scheduled_root(ctx: &Ctx, prefs: &Prefs) -> PathBuf {
    let loc = prefs.backup_location.trim();
    if loc.is_empty() { prefix_root(ctx, prefs).join(".backups/@scheduled") } else { Path::new(loc).join("Proton Manager backups") }
}

fn backup_info(p: &Path, scheduled: bool) -> Option<Backup> {
    let name = p.file_name()?.to_str()?;
    if name.starts_with('.') || !(name.ends_with(".tar.zst") || name.ends_with(".tar.gz")) {
        return None;
    }
    let m = fs::metadata(p).ok().filter(|m| m.is_file())?;
    let made = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some(Backup {
        file: p.to_string_lossy().into_owned(),
        size: m.len(),
        made,
        scheduled,
        game: String::new(),
        why: String::new(),
        settings: backup_settings_of(p),
    })
}

pub(super) fn list_backups(dir: &Path, scheduled: bool) -> Vec<Backup> {
    let mut out: Vec<Backup> = fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()).filter_map(|e| backup_info(&e.path(), scheduled)).collect();
    out.sort_by(|a, b| b.made.cmp(&a.made).then_with(|| b.file.cmp(&a.file)));
    out
}

/// A game's prefix backups (yours and scheduled ones), newest first.
pub fn backups(ctx: &Ctx, id: &str) -> Vec<Backup> {
    let lib = Library::load(ctx);
    let mut out = list_backups(&backup_dir(ctx, &lib.prefs, id), false);
    out.extend(list_backups(&scheduled_root(ctx, &lib.prefs).join(safe_id(id)), true));
    out.sort_by(|a, b| b.made.cmp(&a.made).then_with(|| b.file.cmp(&a.file)));
    out
}

pub(super) fn has_prefix(p: &Path) -> bool {
    p.join("drive_c").is_dir() || p.join("pfx/drive_c").is_dir()
}

/// The last line tar wrote to say what went wrong.
fn tar_error(out: &std::process::Output) -> String {
    let e = String::from_utf8_lossy(&out.stderr);
    e.lines().rev().find(|l| !l.trim().is_empty()).map(|l| l.trim().to_string()).unwrap_or_else(|| format!("tar ended with {}", out.status))
}

/// Has anything in this folder changed since then? Stops at the first change found; links aren't followed.
fn changed_since(dir: &Path, t: u64) -> bool {
    let newer = |m: &fs::Metadata| m.modified().ok().and_then(|x| x.duration_since(std::time::UNIX_EPOCH).ok()).is_none_or(|d| d.as_secs() >= t);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if newer(&m) {
                return true;
            }
            if m.is_dir() {
                stack.push(e.path());
            }
        }
    }
    false
}

/// Set to stop backing up: the backup under way is ended and no more are started.
static CANCEL_BACKUPS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The tar of each backup under way.
static BACKUP_TARS: std::sync::LazyLock<std::sync::Mutex<HashSet<u32>>> = std::sync::LazyLock::new(Default::default);

/// Stop the backups under way in this process (what they'd written is deleted).
pub fn cancel_backups() {
    CANCEL_BACKUPS.store(true, std::sync::atomic::Ordering::SeqCst);
    for pid in BACKUP_TARS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        // SAFETY: a signal to a child of ours that is still registered, so not yet reaped.
        unsafe { libc::kill(*pid as i32, libc::SIGTERM) };
    }
}

fn backups_cancelled() -> bool {
    CANCEL_BACKUPS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Back up a game's prefix (everything in it, a game installed inside included) into `dir`, as one
/// compressed file: zstd when it's installed (it is on Arch), else gzip. The game must be closed.
/// With `only_if_changed`, a prefix unchanged since the newest backup in `dir` is left (None).
fn backup_into(ctx: &Ctx, id: &str, dir: &Path, only_if_changed: bool) -> Result<Option<Backup>> {
    let lib = Library::load(ctx);
    let g = lib.get(id).ok_or_else(|| anyhow!("{id} is not in the library"))?;
    let prefix = canon(Path::new(&g.prefix));
    if g.prefix.is_empty() || !has_prefix(&prefix) {
        bail!("{} has no prefix yet. It is created on first launch", g.name);
    }
    // Claimed first: a game starting holds the claim until it's running, so it's seen below.
    let _busy = Busy::claim(id)?;
    if is_running(id) {
        bail!("{} is running. Close it first", g.name);
    }
    let scheduled = dir != backup_dir(ctx, &lib.prefs, id);
    if only_if_changed
        && let Some(last) = list_backups(dir, scheduled).first()
        && !changed_since(&prefix, last.made)
    {
        note_backup_of(ctx, &lib.prefs, g);
        return Ok(None);
    }
    fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    if canon(dir).starts_with(&prefix) {
        bail!("the backup folder {} is inside the prefix itself", dir.display());
    }
    note_backup_of(ctx, &lib.prefs, g);
    let (prog, ext) = if which("zstd").is_some() { ("zstd -T0", "tar.zst") } else { ("gzip", "tar.gz") };
    let started = now();
    let stamp = crate::ctx::local_stamp(started);
    let file = (1..).map(|n| dir.join(if n == 1 { format!("{stamp}.{ext}") } else { format!("{stamp} ({n}).{ext}") })).find(|p| !p.exists()).unwrap();
    let part = dir.join(format!(".{}.part", file.file_name().unwrap().to_string_lossy()));
    let child = crate::program::command("tar")
        .arg("-I")
        .arg(prog)
        .arg("-cf")
        .arg(&part)
        .arg("-C")
        .arg(&prefix)
        .arg(".")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let out = child.and_then(|c| {
        let pid = c.id();
        BACKUP_TARS.lock().unwrap_or_else(|e| e.into_inner()).insert(pid);
        // Asked to stop just before this tar was registered.
        if backups_cancelled() {
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }
        let o = c.wait_with_output();
        BACKUP_TARS.lock().unwrap_or_else(|e| e.into_inner()).remove(&pid);
        o
    });
    match out {
        Ok(o) if o.status.success() => {}
        other => {
            let _ = fs::remove_file(&part);
            if backups_cancelled() {
                bail!("backing up {} was cancelled", g.name);
            }
            match other {
                Ok(o) => bail!("backing up {} failed: {}", g.name, tar_error(&o)),
                Err(e) => bail!("could not run tar: {e}"),
            }
        }
    }
    // Dated when it started: a file changed while it ran counts as changed since.
    if let Ok(f) = fs::File::options().write(true).open(&part) {
        let _ = f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(started));
    }
    fs::rename(&part, &file)?;
    save_backup_settings(&file, g);
    Ok(Some(backup_info(&file, scheduled).ok_or_else(|| anyhow!("the backup {} went missing", file.display()))?))
}

/// Back up a game's prefix now, beside the prefixes.
pub fn backup_prefix(ctx: &Ctx, id: &str) -> Result<Backup> {
    let _lock = BackupLock::take(ctx)?;
    CANCEL_BACKUPS.store(false, std::sync::atomic::Ordering::SeqCst);
    let lib = Library::load(ctx);
    backup_into(ctx, id, &backup_dir(ctx, &lib.prefs, id), false)?.ok_or_else(|| anyhow!("nothing was backed up"))
}

/// What backing up every game did.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupRun {
    /// When it ran (Unix seconds).
    pub at: u64,
    pub made: usize,
    /// Bytes written.
    pub size: u64,
    /// Games left as they were since their last backup.
    pub unchanged: usize,
    /// Games not backed up, and why.
    pub skipped: Vec<String>,
    pub failed: Vec<String>,
    pub cancelled: bool,
    /// Why nothing could be done at all (the backup location isn't there…).
    pub error: String,
}

fn last_run_file(ctx: &Ctx) -> PathBuf {
    ctx.state_dir().join("backup-run.json")
}

/// The last scheduled run (or Back up all).
pub fn last_backup_run(ctx: &Ctx) -> Option<BackupRun> {
    serde_json::from_str(&read_lossy(&last_run_file(ctx))?).ok()
}

/// Back up every game with a prefix into the backup location, one at a time, skipping ones
/// unchanged since their last backup there, then keep only the newest few of each.
/// `progress` hears (done, total, game). Used by the schedule and by Back up all.
pub fn backup_all(ctx: &Ctx, progress: &dyn Fn(usize, usize, &str)) -> BackupRun {
    let mut out = BackupRun { at: now(), ..Default::default() };
    let lib = Library::load(ctx);
    let loc = lib.prefs.backup_location.trim();
    if !loc.is_empty() && !Path::new(loc).is_dir() {
        // Not made here: on a drive that isn't plugged in, that would fill the disk under it.
        out.error = format!("the backup location {loc} is not available. Check that its drive is connected");
    }
    let lock = if out.error.is_empty() { BackupLock::take(ctx).map_err(|e| out.error = format!("{e:#}")).ok() } else { None };
    if lock.is_some() {
        CANCEL_BACKUPS.store(false, std::sync::atomic::Ordering::SeqCst);
        let root = scheduled_root(ctx, &lib.prefs);
        let keep = lib.prefs.backup_keep.clamp(1, 50) as usize;
        let games: Vec<&LibGame> = lib.games.iter().filter(|g| !g.prefix.is_empty() && has_prefix(Path::new(&g.prefix))).collect();
        // Games sharing a prefix (kept where another launcher has it) need it backed up only once.
        let mut seen = HashSet::new();
        for (i, g) in games.iter().enumerate() {
            if backups_cancelled() {
                out.cancelled = true;
                break;
            }
            progress(i, games.len(), &g.name);
            if !seen.insert(canon(Path::new(&g.prefix))) {
                out.skipped.push(format!("{} (shares a prefix that is already backed up)", g.name));
                continue;
            }
            if is_running(&g.id) {
                out.skipped.push(format!("{} (running)", g.name));
                continue;
            }
            let dir = root.join(safe_id(&g.id));
            match backup_into(ctx, &g.id, &dir, true) {
                Ok(Some(b)) => {
                    out.made += 1;
                    out.size += b.size;
                    for old in list_backups(&dir, true).iter().skip(keep) {
                        let _ = remove_backup(Path::new(&old.file));
                    }
                }
                Ok(None) => out.unchanged += 1,
                Err(_) if backups_cancelled() => {
                    out.cancelled = true;
                    break;
                }
                Err(e) => out.failed.push(format!("{e:#}")),
            }
        }
        progress(games.len(), games.len(), "");
    }
    drop(lock);
    if let Ok(t) = serde_json::to_vec_pretty(&out) {
        let _ = fs::create_dir_all(ctx.state_dir());
        let _ = write_atomic(&last_run_file(ctx), &t);
    }
    out
}

/// One of this game's backups (and nothing else): its file, checked.
fn own_backup(ctx: &Ctx, lib: &Library, id: &str, file: &str) -> Result<PathBuf> {
    let f = fs::canonicalize(file).with_context(|| format!("{file} does not exist"))?;
    let mine = [backup_dir(ctx, &lib.prefs, id), scheduled_root(ctx, &lib.prefs).join(safe_id(id))].iter().any(|d| f.parent() == Some(canon(d).as_path()));
    if !mine || backup_info(&f, false).is_none() {
        bail!("{file} is not one of this game's backups");
    }
    Ok(f)
}

/// A backup archive to restore from: one of a game's own, or one you keep elsewhere.
pub(super) fn backup_archive(file: &str) -> Result<PathBuf> {
    let f = fs::canonicalize(file).with_context(|| format!("{file} does not exist"))?;
    let name = f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !f.is_file() || ![".tar.zst", ".tar.gz", ".tgz", ".tar.xz", ".tar"].iter().any(|e| name.ends_with(e)) {
        bail!("{file} is not a prefix backup (.tar.zst or .tar.gz)");
    }
    Ok(f)
}

/// Put a backup back: the prefix is replaced by the one in the backup. It's unpacked beside the
/// prefix first and swapped in only once that worked, so a failed restore leaves it as it was.
pub fn restore_prefix(ctx: &Ctx, id: &str, file: &str) -> Result<()> {
    let lib = Library::load(ctx);
    let g = lib.get(id).ok_or_else(|| anyhow!("{id} is not in the library"))?;
    let file = backup_archive(file)?;
    if g.prefix.is_empty() {
        bail!("{} has no prefix folder set", g.name);
    }
    let _lock = BackupLock::take(ctx)?;
    let _busy = Busy::claim(id)?;
    if is_running(id) {
        bail!("{} is running. Close it first", g.name);
    }
    let prefix = PathBuf::from(&g.prefix);
    let (Some(parent), Some(name)) = (prefix.parent(), prefix.file_name().map(|n| n.to_string_lossy().into_owned())) else {
        bail!("{} is not a prefix folder that can be replaced", prefix.display());
    };
    fs::create_dir_all(parent)?;
    let pid = std::process::id();
    let tmp = parent.join(format!(".{name}.restoring-{pid}"));
    let old = parent.join(format!(".{name}.replaced-{pid}"));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir(&tmp).with_context(|| format!("making {}", tmp.display()))?;
    // tar recognises the compression itself.
    let out =
        crate::program::command("tar").arg("-xpf").arg(&file).arg("--no-same-owner").arg("-C").arg(&tmp).stdin(Stdio::null()).stdout(Stdio::null()).output();
    let unpacked = match out {
        Ok(o) if o.status.success() => has_prefix(&tmp).then_some(()).ok_or_else(|| anyhow!("that backup has no prefix in it")),
        Ok(o) => Err(anyhow!("unpacking the backup failed: {}", tar_error(&o))),
        Err(e) => Err(anyhow!("could not run tar: {e}")),
    };
    if let Err(e) = unpacked {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let had = fs::symlink_metadata(&prefix).is_ok();
    if had && let Err(e) = fs::rename(&prefix, &old) {
        let _ = fs::remove_dir_all(&tmp);
        bail!("could not move the current prefix aside: {e}");
    }
    if let Err(e) = fs::rename(&tmp, &prefix) {
        if had {
            let _ = fs::rename(&old, &prefix);
        }
        let _ = fs::remove_dir_all(&tmp);
        bail!("could not move the restored prefix into place: {e}");
    }
    if had {
        // A symlink is removed itself, never followed.
        let _ = fs::remove_dir_all(&old).or_else(|_| fs::remove_file(&old));
    }
    Ok(())
}

pub fn delete_backup(ctx: &Ctx, id: &str, file: &str) -> Result<()> {
    let lib = Library::load(ctx);
    let f = own_backup(ctx, &lib, id, file)?;
    remove_backup(&f).with_context(|| format!("deleting {}", f.display()))
}

/// Check and save how backups are scheduled. The location, when set, must be a folder that's there
/// (a drive that's plugged in), and not inside a prefix.
pub fn set_backup_prefs(ctx: &Ctx, schedule: &str, keep: u32, location: &str) -> Result<()> {
    if !["off", "daily", "weekly", "monthly"].contains(&schedule) {
        bail!("unknown backup schedule {schedule:?}");
    }
    if !(1..=50).contains(&keep) {
        bail!("keep between 1 and 50 backups of each game");
    }
    let loc = location.trim();
    let _w = write_lock();
    let mut lib = Library::load(ctx);
    if !loc.is_empty() {
        let p = Path::new(loc);
        if !p.is_absolute() || !p.is_dir() {
            bail!("{loc} is not an existing folder");
        }
        let c = canon(p);
        if let Some(g) = lib.games.iter().find(|g| !g.prefix.is_empty() && c.starts_with(canon(Path::new(&g.prefix)))) {
            bail!("{loc} is inside {}'s prefix", g.name);
        }
    }
    lib.prefs.backup_schedule = schedule.to_string();
    lib.prefs.backup_keep = keep;
    lib.prefs.backup_location = loc.to_string();
    lib.save(ctx)
}
