//! Installing, updating and removing Proton builds, straight from each project's releases
//! (no ProtonPlus / ProtonUp-Qt). Builds go to Steam's compatibilitytools.d, which Heroic reads too.

use crate::ctx::{Ctx, read_lossy, subdirs, write_atomic};
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) const UA: &str = "proton-manager (+https://github.com/Virmin8/ProtonManager)";

pub struct Variant {
    pub id: &'static str,
    pub label: &'static str,
    /// Asset name candidates; {tag} is the release tag.
    pub assets: &'static [&'static str],
}

pub struct Source {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// GitHub owner/repo.
    pub repo: &'static str,
    pub variants: &'static [Variant],
    /// Folder (and Steam name) of its auto-updated build.
    pub latest_name: &'static str,
    /// Other folder names of auto-updated builds (as other tools named them).
    pub latest_aliases: &'static [&'static str],
    /// The start of its version string / tag, to recognise builds installed by other tools.
    pub version_prefix: &'static str,
    /// Skip releases whose tag contains any of these.
    pub exclude: &'static [&'static str],
}

const X86: &str = "x86_64";

pub static SOURCES: &[Source] = &[
    Source {
        id: "ge",
        title: "GE-Proton",
        description: "GloriousEggroll's community build with game fixes and media playback patches.",
        repo: "GloriousEggroll/proton-ge-custom",
        variants: &[Variant { id: X86, label: "x86-64", assets: &["{tag}-x86_64.tar.gz", "{tag}.tar.gz"] }],
        latest_name: "Proton-GE Latest",
        latest_aliases: &["GE-Proton-latest", "GE-Proton Latest"],
        version_prefix: "GE-Proton",
        exclude: &[],
    },
    Source {
        id: "cachyos",
        title: "Proton-CachyOS",
        description: "CachyOS's build with performance patches and experimental features.",
        repo: "CachyOS/proton-cachyos",
        variants: &[
            Variant { id: X86, label: "x86-64", assets: &["proton-{tag}-x86_64.tar.xz"] },
            Variant { id: "x86_64_v3", label: "x86-64-v3 (newer CPUs)", assets: &["proton-{tag}-x86_64_v3.tar.xz"] },
        ],
        latest_name: "Proton-CachyOS Latest",
        latest_aliases: &["Proton-CachyOS-latest"],
        version_prefix: "cachyos-",
        exclude: &[],
    },
    Source {
        id: "wineland",
        title: "Proton-Wineland",
        description: "CachyOS-based build with native Wayland by default and windowing and graphics fixes.",
        repo: "nanomatters/proton-salkim",
        variants: &[
            Variant { id: X86, label: "x86-64", assets: &["proton-{tag}-x86_64.tar.xz"] },
            Variant { id: "x86_64_v3", label: "x86-64-v3 (newer CPUs)", assets: &["proton-{tag}-x86_64_v3.tar.xz"] },
            Variant { id: "x86_64_wow64", label: "WoW64", assets: &["proton-{tag}-x86_64_wow64.tar.xz", "proton-{tag}-x86_64-wow64.tar.xz"] },
        ],
        latest_name: "Proton-Wineland Latest",
        latest_aliases: &[],
        version_prefix: "wineland-",
        exclude: &["beta"],
    },
    Source {
        id: "dwproton",
        title: "DW-Proton",
        description: "Dawn Winery's build with fixes for anime games and their launchers.",
        repo: "dawn-winery/dwproton-mirror",
        variants: &[Variant { id: X86, label: "x86-64", assets: &["{tag}-x86_64.tar.xz"] }],
        latest_name: "DW-Proton Latest",
        latest_aliases: &[],
        version_prefix: "dwproton-",
        exclude: &[],
    },
    Source {
        id: "em",
        title: "Proton-EM",
        description: "Build with HDR and Wayland work and extra game fixes.",
        repo: "BananaWorks07/Proton",
        variants: &[Variant { id: X86, label: "x86-64", assets: &["proton-{tag}.tar.xz"] }],
        latest_name: "Proton-EM Latest",
        latest_aliases: &[],
        version_prefix: "EM-",
        exclude: &[],
    },
    Source {
        id: "rtsp",
        title: "Proton-RTSP",
        description: "GE-based build with RTSP video streaming support (VRChat and similar).",
        repo: "SpookySkeletons/proton-rtsp",
        variants: &[Variant { id: X86, label: "x86-64", assets: &["{tag}.tar.gz"] }],
        latest_name: "Proton-RTSP Latest",
        latest_aliases: &[],
        version_prefix: "proton-rtsp-",
        exclude: &[],
    },
    Source {
        id: "sarek",
        title: "Proton-Sarek",
        description: "Build for older GPUs without full Vulkan 1.3 (DXVK-Sarek), with an async variant.",
        repo: "pythonlover02/Proton-Sarek",
        variants: &[
            Variant { id: X86, label: "Standard", assets: &["{tag}.tar.gz"] },
            Variant { id: "async", label: "Async", assets: &["{tag}-async.tar.gz"] },
        ],
        latest_name: "Proton-Sarek Latest",
        latest_aliases: &[],
        version_prefix: "Proton-Sarek",
        exclude: &[],
    },
];

pub fn source(id: &str) -> Result<&'static Source> {
    SOURCES.iter().find(|s| s.id == id).ok_or_else(|| anyhow!("unknown Proton source {id}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<Asset>,
    #[serde(default)]
    pub body: Option<String>,
}

impl Release {
    /// The archive for a variant (None when this release doesn't have it).
    pub fn archive(&self, src: &Source, variant: &str) -> Option<&Asset> {
        let v = src.variants.iter().find(|v| v.id == variant)?;
        v.assets.iter().map(|t| t.replace("{tag}", &self.tag_name)).find_map(|n| self.assets.iter().find(|a| a.name == n))
    }

    /// The checksum file published next to an archive, if any.
    pub fn checksum_for(&self, archive: &str) -> Option<&Asset> {
        let stem = archive.trim_end_matches(".tar.gz").trim_end_matches(".tar.xz").trim_end_matches(".tgz");
        [format!("{archive}.sha512sum"), format!("{stem}.sha512sum"), format!("{archive}.sha256sum"), format!("{stem}.sha256sum")]
            .into_iter()
            .find_map(|n| self.assets.iter().find(|a| a.name == n))
    }

    /// The maker marked it as broken (e.g. GE-Proton11-18: "Released - bugged, do not use."),
    /// judged from its title and the first line of its notes. Such releases are never picked as newest.
    pub fn bad(&self) -> bool {
        let title = self.name.as_deref().unwrap_or("");
        let first = self.body.as_deref().unwrap_or("").lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        static BAD: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)\b(bugged|do not use|don'?t use|revoked|retracted|withdrawn|pulled)\b").unwrap());
        BAD.is_match(title) || BAD.is_match(first)
    }

    pub fn usable(&self, src: &Source) -> bool {
        !src.exclude.iter().any(|x| self.tag_name.to_lowercase().contains(x))
            && self.archive(src, X86).or_else(|| src.variants.iter().find_map(|v| self.archive(src, v.id))).is_some()
    }
}

#[derive(Serialize, Deserialize)]
struct Cached {
    fetched: u64,
    releases: Vec<Release>,
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub(crate) fn cache_dir(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".cache/proton-manager")
}

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(20))).timeout_recv_response(Some(Duration::from_secs(60))).build().into()
}

/// A source's releases, newest first; cached for 20 minutes (GitHub allows 60 requests an hour).
pub fn releases(ctx: &Ctx, src: &Source, force: bool) -> Result<Vec<Release>> {
    let cache = cache_dir(ctx).join("releases").join(format!("{}.json", src.id));
    let cached: Option<Cached> = read_lossy(&cache).and_then(|t| serde_json::from_str(&t).ok());
    if let Some(c) = &cached
        && !force
        && now().saturating_sub(c.fetched) < 20 * 60
    {
        return Ok(c.releases.clone());
    }
    let url = format!("https://api.github.com/repos/{}/releases?per_page=40", src.repo);
    let fetched: Result<Vec<Release>> = (|| {
        let mut resp = agent()
            .get(&url)
            .header("User-Agent", UA)
            .header("Accept", "application/vnd.github+json")
            .call()
            .with_context(|| format!("asking GitHub for {} releases", src.title))?;
        Ok(resp.body_mut().read_json::<Vec<Release>>()?)
    })();
    match fetched {
        Ok(list) => {
            let list: Vec<Release> = list.into_iter().filter(|r| r.usable(src)).collect();
            let _ = write_atomic(&cache, serde_json::to_string(&Cached { fetched: now(), releases: list.clone() })?.as_bytes());
            Ok(list)
        }
        // offline or rate-limited: fall back to what we had
        Err(e) => cached.map(|c| c.releases).ok_or(e),
    }
}

// --- what's installed -------------------------------------------------------------------------

/// Written into every build Proton Manager installs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meta {
    pub source: String,
    pub tag: String,
    pub variant: String,
    pub latest: bool,
    pub installed_at: u64,
}

const META: &str = ".proton-manager.json";

#[derive(Debug, Clone, Serialize)]
pub struct Installed {
    pub source: Option<String>,
    /// Auto-updated in place ("... Latest").
    pub latest: bool,
    /// Variant id; "" when unknown (a build another tool installed, from a family with several variants).
    pub variant: String,
    pub tag: String,
    /// For families with several variants: the variant's name, or "variant unknown".
    pub variant_label: Option<String>,
}

/// A variant's display name, for families that have more than one.
pub fn variant_label(source: Option<&str>, variant: &str) -> Option<String> {
    let s = SOURCES.iter().find(|s| Some(s.id) == source)?;
    if s.variants.len() < 2 {
        return None;
    }
    Some(s.variants.iter().find(|v| v.id == variant).map(|v| v.label.to_string()).unwrap_or_else(|| "variant unknown".into()))
}

/// The variant of a build without our metadata: certain only when its family has just one.
fn guess_variant(source: Option<&str>) -> String {
    match SOURCES.iter().find(|s| Some(s.id) == source) {
        Some(s) if s.variants.len() == 1 => s.variants[0].id.into(),
        _ => String::new(),
    }
}

fn installed(source: Option<String>, latest: bool, variant: String, tag: String) -> Installed {
    let variant_label = variant_label(source.as_deref(), &variant);
    Installed { source, latest, variant, tag, variant_label }
}

/// What a build folder is: from our metadata, else guessed from its name and version file.
pub fn identify(dir: &Path) -> Installed {
    if let Some(m) = read_lossy(&dir.join(META)).and_then(|t| serde_json::from_str::<Meta>(&t).ok()) {
        return installed(Some(m.source), m.latest, m.variant, m.tag);
    }
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tag = crate::builds::version(dir);
    for s in SOURCES {
        if name == s.latest_name || s.latest_aliases.contains(&name.as_str()) {
            return installed(Some(s.id.into()), true, guess_variant(Some(s.id)), tag);
        }
    }
    let source = SOURCES.iter().find(|s| tag.starts_with(s.version_prefix)).map(|s| s.id.to_string());
    let variant = guess_variant(source.as_deref());
    installed(source, false, variant, tag)
}

/// Newest release that isn't a pre-release or marked broken.
pub fn newest(rels: &[Release]) -> Option<&Release> {
    rels.iter().find(|r| !r.prerelease && !r.bad())
}

/// Is any process (a running game, Steam's runtime) using files from this folder?
pub fn in_use(dir: &Path) -> bool {
    // A program running from inside the folder (wine, wineserver) or the proton script run from it.
    // Only whole arguments that are paths inside it count, so a command that merely names the
    // folder (like "proton-manager --uninstall DIR", or a shell around it) doesn't.
    let inside = format!("{}/", dir.to_string_lossy().trim_end_matches('/'));
    let me = std::process::id().to_string();
    let Ok(rd) = fs::read_dir("/proc") else { return false };
    for e in rd.flatten() {
        let pid = e.file_name().to_string_lossy().into_owned();
        if !pid.chars().all(|c| c.is_ascii_digit()) || pid == me {
            continue;
        }
        let p = e.path();
        if let Ok(exe) = fs::read_link(p.join("exe"))
            && exe.starts_with(dir)
        {
            return true;
        }
        if let Ok(cmd) = fs::read(p.join("cmdline"))
            && cmd.split(|b| *b == 0).any(|a| String::from_utf8_lossy(a).starts_with(&inside))
        {
            return true;
        }
    }
    false
}

// --- download, verify, unpack -----------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    /// download | verify | extract | finish
    pub phase: String,
    pub done: u64,
    pub total: u64,
}

pub struct Hashes {
    pub sha256: String,
    pub sha512: String,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Copy a stream to a file, hashing it and reporting progress.
pub fn save_stream(mut r: impl Read, to: &Path, total: u64, progress: &mut dyn FnMut(Progress)) -> Result<Hashes> {
    if let Some(d) = to.parent() {
        fs::create_dir_all(d)?;
    }
    let mut f = File::create(to).with_context(|| format!("creating {}", to.display()))?;
    let (mut h256, mut h512) = (Sha256::new(), Sha512::new());
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    let mut last = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n])?;
        h256.update(&buf[..n]);
        h512.update(&buf[..n]);
        done += n as u64;
        if done - last >= 4 << 20 {
            last = done;
            progress(Progress { phase: "download".into(), done, total });
        }
    }
    f.sync_all()?;
    progress(Progress { phase: "download".into(), done, total: total.max(done) });
    Ok(Hashes { sha256: hex(&h256.finalize()), sha512: hex(&h512.finalize()) })
}

/// Check a download against a published checksum file's text ("<hex>  <name>").
pub fn verify(h: &Hashes, checksum_text: &str) -> Result<()> {
    let want = checksum_text.split_whitespace().next().unwrap_or("").to_lowercase();
    let got = match want.len() {
        64 => &h.sha256,
        128 => &h.sha512,
        _ => bail!("the published checksum is in an unrecognised format"),
    };
    if *got != want {
        bail!("the download does not match its published checksum (it may be corrupted); nothing was installed");
    }
    Ok(())
}

fn download(url: &str, to: &Path, size: u64, progress: &mut dyn FnMut(Progress)) -> Result<Hashes> {
    let resp = agent()
        .get(url)
        .header("User-Agent", UA)
        .config()
        .timeout_recv_body(Some(Duration::from_secs(3600)))
        .build()
        .call()
        .with_context(|| format!("downloading {url}"))?;
    let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(size);
    let reader = resp.into_body().into_with_config().limit(u64::MAX).reader();
    save_stream(reader, to, total, progress)
}

fn fetch_text(url: &str) -> Result<String> {
    Ok(agent().get(url).header("User-Agent", UA).call()?.body_mut().read_to_string()?)
}

/// Unpack a .tar.gz / .tar.xz into `into` (created). Returns the folder holding the `proton` script.
pub fn unpack(archive: &Path, into: &Path, progress: &mut dyn FnMut(Progress)) -> Result<PathBuf> {
    fs::create_dir_all(into)?;
    let total = fs::metadata(archive)?.len();
    progress(Progress { phase: "extract".into(), done: 0, total });
    let f = BufReader::new(File::open(archive)?);
    let name = archive.to_string_lossy();
    let dec: Box<dyn Read> = if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Box::new(flate2::read::GzDecoder::new(f))
    } else if name.ends_with(".tar.xz") {
        Box::new(xz2::read::XzDecoder::new_multi_decoder(f))
    } else {
        bail!("don't know how to unpack {}", archive.display());
    };
    let mut ar = tar::Archive::new(dec);
    ar.set_preserve_permissions(true);
    ar.set_preserve_mtime(true);
    ar.set_overwrite(true);
    // unpack() refuses entries that would land outside `into`.
    ar.unpack(into).with_context(|| format!("unpacking {}", archive.display()))?;
    progress(Progress { phase: "extract".into(), done: total, total });
    if into.join("proton").is_file() {
        return Ok(into.to_path_buf());
    }
    subdirs(into).into_iter().find(|d| d.join("proton").is_file()).ok_or_else(|| anyhow!("the archive does not contain a Proton build"))
}

fn steam_vdf(name: &str) -> String {
    format!(
        "\"compatibilitytools\"\n{{\n  \"compat_tools\"\n  {{\n    \"{name}\" // Internal name of this tool\n    {{\n      \"install_path\" \".\"\n      \"display_name\" \"{name}\"\n      \"from_oslist\"  \"windows\"\n      \"to_oslist\"    \"linux\"\n    }}\n  }}\n}}\n"
    )
}

/// Move a freshly unpacked build into place as `target`, replacing any old one there.
pub fn put_in_place(new: &Path, target: &Path, latest: bool, meta: &Meta) -> Result<()> {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if latest {
        // Steam refers to a build by this name, so it must stay the same across updates.
        fs::write(new.join("compatibilitytool.vdf"), steam_vdf(&name))?;
    }
    fs::write(new.join(META), serde_json::to_string_pretty(meta)?)?;
    if target.exists() {
        if in_use(target) {
            bail!("{name} is in use by a running game; try again after it closes");
        }
        // keep a user_settings.py made by hand
        let us = target.join("user_settings.py");
        if us.exists() && !new.join("user_settings.py").exists() {
            let _ = fs::copy(&us, new.join("user_settings.py"));
        }
        let old = target.with_file_name(format!(".pm-old-{name}-{}", now()));
        fs::rename(target, &old).with_context(|| format!("moving the old {name} aside"))?;
        if let Err(e) = fs::rename(new, target) {
            let _ = fs::rename(&old, target);
            return Err(e).context(format!("putting the new {name} in place"));
        }
        let _ = fs::remove_dir_all(&old);
    } else {
        fs::rename(new, target).with_context(|| format!("putting {name} in place"))?;
    }
    Ok(())
}

#[derive(Debug, Clone, Deserialize)]
pub struct InstallRequest {
    pub source: String,
    pub tag: String,
    pub variant: String,
    /// Install as the auto-updated "... Latest" build instead of a fixed version.
    pub latest: bool,
    /// Launchers to install it for ("steam", "heroic"); each gets its own copy.
    /// Empty: every launcher found (or `dest`, when given).
    #[serde(default)]
    pub launchers: Vec<String>,
    /// Folder to install into instead (used for in-place updates).
    #[serde(default)]
    pub dest: Option<PathBuf>,
    /// Folder name (default: the Latest name, or the tag).
    #[serde(default)]
    pub folder: Option<String>,
}

/// The launcher folders a request goes to.
fn dests(ctx: &Ctx, req: &InstallRequest) -> Result<Vec<PathBuf>> {
    if let Some(d) = &req.dest {
        return Ok(vec![d.clone()]);
    }
    let found = crate::launchers::all(ctx);
    let want: Vec<PathBuf> = if req.launchers.is_empty() {
        found.iter().map(|l| l.dir.clone()).collect()
    } else {
        req.launchers.iter().filter_map(|id| crate::launchers::dir_for(ctx, id)).collect()
    };
    if want.is_empty() {
        bail!("no launcher to install it for");
    }
    Ok(want)
}

/// Download, check and install a release for each launcher. Returns the build folders made.
pub fn install(ctx: &Ctx, req: &InstallRequest, progress: &mut dyn FnMut(Progress)) -> Result<Vec<PathBuf>> {
    let src = source(&req.source)?;
    let rels = releases(ctx, src, false)?;
    let rel = rels.iter().find(|r| r.tag_name == req.tag).ok_or_else(|| anyhow!("{} has no release {}", src.title, req.tag))?;
    let asset = rel.archive(src, &req.variant).ok_or_else(|| anyhow!("{} {} has no {} download", src.title, rel.tag_name, req.variant))?;
    let folder = req.folder.clone().unwrap_or_else(|| if req.latest { src.latest_name.to_string() } else { rel.tag_name.clone() });
    if folder.is_empty() || folder.contains('/') || folder.starts_with('.') {
        bail!("bad folder name {folder:?}");
    }
    let dests = dests(ctx, req)?;
    let first = &dests[0];
    fs::create_dir_all(first)?;
    // Named per process: the app and the hourly updater may fetch the same release at once.
    let dl = cache_dir(ctx).join("downloads").join(format!("{}-{}", std::process::id(), asset.name));
    let tmp = first.join(format!(".pm-tmp-{}-{}", std::process::id(), now()));
    let meta = Meta { source: src.id.into(), tag: rel.tag_name.clone(), variant: req.variant.clone(), latest: req.latest, installed_at: now() };
    let result = (|| -> Result<PathBuf> {
        let hashes = download(&asset.browser_download_url, &dl, asset.size, progress)?;
        if let Some(sum) = rel.checksum_for(&asset.name) {
            progress(Progress { phase: "verify".into(), done: 0, total: 1 });
            verify(&hashes, &fetch_text(&sum.browser_download_url)?)?;
        }
        let unpacked = unpack(&dl, &tmp, progress)?;
        progress(Progress { phase: "finish".into(), done: 0, total: 1 });
        let target = first.join(&folder);
        put_in_place(&unpacked, &target, req.latest, &meta)?;
        Ok(target)
    })();
    let _ = fs::remove_file(&dl);
    let _ = fs::remove_dir_all(&tmp);
    let made = result?;
    let mut out = vec![made.clone()];
    let mut errors = Vec::new();
    for (i, d) in dests.iter().enumerate().skip(1) {
        progress(Progress { phase: "copy".into(), done: i as u64, total: dests.len() as u64 });
        match copy_into(&made, &d.join(&folder), req.latest, &meta) {
            Ok(()) => out.push(d.join(&folder)),
            Err(e) => errors.push(format!("{}: {e:#}", d.display())),
        }
    }
    if !errors.is_empty() {
        bail!("installed in {}, but not in {}", made.display(), errors.join("; "));
    }
    Ok(out)
}

/// Copy a build folder (`cp -a`, sharing data blocks where the filesystem can) and swap it in
/// at `target`, replacing what's there.
pub fn copy_into(from: &Path, target: &Path, latest: bool, meta: &Meta) -> Result<()> {
    let parent = target.parent().ok_or_else(|| anyhow!("bad folder"))?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".pm-tmp-{}-{}", std::process::id(), now()));
    let result = (|| -> Result<()> {
        let st = std::process::Command::new("cp").arg("-a").arg("--reflink=auto").arg(from).arg(&tmp).status().context("running cp")?;
        if !st.success() {
            bail!("copying {} failed", from.display());
        }
        // a hand-made user_settings.py belongs to the source copy; the target keeps its own
        let _ = fs::remove_file(tmp.join("user_settings.py"));
        put_in_place(&tmp, target, latest, meta)
    })();
    let _ = fs::remove_dir_all(&tmp);
    result
}

/// Give another launcher its own copy of an installed build.
pub fn add_to_launcher(ctx: &Ctx, dir: &Path, launcher: &str) -> Result<PathBuf> {
    let dest = crate::launchers::dir_for(ctx, launcher).ok_or_else(|| anyhow!("unknown launcher {launcher}"))?;
    if !dir.join("proton").is_file() {
        bail!("{} is not a Proton build", dir.display());
    }
    let name = dir.file_name().ok_or_else(|| anyhow!("bad folder"))?;
    let target = dest.join(name);
    if target.exists() {
        bail!("{} already has {}", launcher, name.to_string_lossy());
    }
    let id = identify(dir);
    let meta = Meta { source: id.source.unwrap_or_default(), tag: id.tag, variant: id.variant, latest: id.latest, installed_at: now() };
    copy_into(dir, &target, id.latest, &meta)?;
    Ok(target)
}

/// Remove a build folder (only from Steam's or Heroic's folders, never system packages).
pub fn uninstall(ctx: &Ctx, dir: &Path) -> Result<()> {
    let allowed = [ctx.steam.join("compatibilitytools.d"), ctx.heroic.join("tools/proton")];
    let parent = dir.parent().ok_or_else(|| anyhow!("bad folder"))?;
    if !allowed.iter().any(|a| a == parent) {
        bail!("Proton Manager only removes builds from Steam's or Heroic's folders; system builds come from packages");
    }
    if !dir.join("proton").is_file() {
        bail!("{} is not a Proton build", dir.display());
    }
    if in_use(dir) {
        bail!("it is in use by a running game; try again after the game closes");
    }
    // move aside first so a half-deleted build never looks installed
    let gone = parent.join(format!(".pm-del-{}-{}", dir.file_name().unwrap().to_string_lossy(), now()));
    fs::rename(dir, &gone)?;
    fs::remove_dir_all(&gone).with_context(|| format!("removing {}", gone.display()))
}

/// Leftovers of interrupted installs.
pub fn clean_leftovers(ctx: &Ctx) {
    for base in [ctx.steam.join("compatibilitytools.d"), ctx.heroic.join("tools/proton")] {
        for d in subdirs(&base) {
            let n = d.file_name().unwrap().to_string_lossy().into_owned();
            if n.starts_with(".pm-tmp-") || n.starts_with(".pm-old-") || n.starts_with(".pm-del-") {
                let _ = fs::remove_dir_all(&d);
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub dir: PathBuf,
    pub source: String,
    pub current: String,
    pub newest: String,
    pub newest_name: String,
    /// The installed release is marked broken, so this goes back to the newest good one.
    pub rollback: bool,
    /// Variant to install (your default for the family, else the one it has).
    pub variant: String,
    /// Reinstalled only to switch to your default variant (or because its variant is unknown).
    pub variant_change: bool,
}

/// The variant a family's builds should have: your default, else None.
pub fn default_variant(ctx: &Ctx, source: &str) -> Option<String> {
    let s = crate::ctx::Settings::load(ctx);
    let v = s.variants.get(source)?;
    SOURCES.iter().find(|x| x.id == source)?.variants.iter().any(|x| x.id == v).then(|| v.clone())
}

/// Auto-updated builds that need reinstalling: a newer good release is out, theirs is marked broken,
/// or they aren't on your default variant for their family.
pub fn updates(ctx: &Ctx, force: bool) -> (Vec<UpdateInfo>, Vec<String>) {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    let skipped: HashSet<String> = crate::ctx::Settings::load(ctx).skipped.into_iter().collect();
    for b in crate::builds::list(ctx).into_iter().filter(|b| b.location != "system") {
        let id = identify(&b.dir);
        let (Some(sid), true) = (id.source.clone(), id.latest) else { continue };
        let Ok(src) = source(&sid) else { continue };
        let want = default_variant(ctx, &sid);
        let variant = want.clone().unwrap_or_else(|| if id.variant.is_empty() { src.variants[0].id.to_string() } else { id.variant.clone() });
        let variant_change = want.is_some_and(|w| w != id.variant);
        match releases(ctx, src, force) {
            Ok(rels) => {
                // marked broken by its maker, or set aside because a game stopped working on it
                let bad = |r: &Release| r.bad() || skipped.contains(&format!("{sid}:{}", r.tag_name));
                let Some(n) = rels.iter().find(|r| !r.prerelease && !bad(r)) else { continue };
                let current = rels.iter().find(|r| r.tag_name == id.tag);
                let current_bad = current.is_some_and(bad);
                // Never step back to an older release unless the installed one is marked broken.
                let current_newer = current.is_some() && rels.iter().position(|r| r.tag_name == id.tag) < rels.iter().position(|r| r.tag_name == n.tag_name);
                let tag_change = n.tag_name != id.tag && (current_bad || !current_newer);
                if !tag_change && !variant_change {
                    continue;
                }
                let target = if tag_change { n } else { current.unwrap_or(n) };
                if target.archive(src, &variant).is_none() {
                    continue;
                }
                out.push(UpdateInfo {
                    dir: b.dir.clone(),
                    source: sid,
                    current: id.tag,
                    newest: target.tag_name.clone(),
                    newest_name: target.name.clone().unwrap_or_default(),
                    rollback: tag_change && current_bad,
                    variant,
                    variant_change: variant_change && !tag_change,
                });
            }
            Err(e) => errors.push(format!("{}: {e:#}", src.title)),
        }
    }
    (out, errors)
}

/// When the build in `dir` was installed (its metadata, else its version file's time).
pub fn installed_at(dir: &Path) -> Option<u64> {
    if let Some(m) = read_lossy(&dir.join(META)).and_then(|t| serde_json::from_str::<Meta>(&t).ok()) {
        return Some(m.installed_at);
    }
    let m = fs::metadata(dir.join("version")).ok()?.modified().ok()?;
    m.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// A game stopped working after its auto-updated build moved to a new release: set that release
/// aside, and every release since `to` (the one the game last ran properly on) when it's known, so
/// `update_all` puts the build's copies back. Returns the release they go back to.
pub fn set_aside(ctx: &Ctx, dir: &Path, to: &str) -> Result<String> {
    let id = identify(dir);
    let (Some(sid), true) = (id.source.clone(), id.latest) else { bail!("{} is not a build that Proton Manager updates", dir.display()) };
    let src = source(&sid)?;
    let rels = releases(ctx, src, false)?;
    let Some(cur) = rels.iter().position(|r| r.tag_name == id.tag) else { bail!("{} is not one of {}'s releases", id.tag, src.title) };
    // newest first: the current release and every one after `to`
    let end = rels.iter().position(|r| r.tag_name == to).filter(|&j| j > cur).unwrap_or(cur + 1);
    let mut s = crate::ctx::Settings::load(ctx);
    for r in &rels[cur..end] {
        let k = format!("{sid}:{}", r.tag_name);
        if !s.skipped.contains(&k) {
            s.skipped.push(k);
        }
    }
    let skipped: HashSet<String> = s.skipped.iter().cloned().collect();
    let Some(back) = rels.iter().find(|r| !r.prerelease && !r.bad() && !skipped.contains(&format!("{sid}:{}", r.tag_name))) else {
        bail!("{} has no other release to go back to", src.title)
    };
    let back = back.tag_name.clone();
    s.save(ctx)?;
    Ok(back)
}

/// Update every auto-updated build in place, each launcher's copy; returns how many were updated.
/// A release is downloaded once and copied to the other launchers. Builds in use are skipped.
pub fn update_all(ctx: &Ctx, force: bool, log: &mut dyn FnMut(String)) -> usize {
    clean_leftovers(ctx);
    let (ups, errors) = updates(ctx, force);
    for e in errors {
        log(format!("could not check {e}"));
    }
    let mut n = 0;
    let mut fresh: std::collections::HashMap<(String, String, String), PathBuf> = Default::default();
    for u in ups {
        let name = u.dir.file_name().unwrap().to_string_lossy().into_owned();
        if in_use(&u.dir) {
            log(format!("skipped {name}: in use by a running game"));
            continue;
        }
        let key = (u.source.clone(), u.newest.clone(), u.variant.clone());
        let what = if u.rollback {
            "rolling back (installed release is marked broken)".to_string()
        } else if u.variant_change {
            format!("switching to the default variant {}", u.variant)
        } else {
            "updating".to_string()
        };
        log(format!("{what} {}: {} -> {}", u.dir.display(), u.current, u.newest));
        let done = if let Some(from) = fresh.get(&key).filter(|p| p.join("proton").is_file()) {
            let meta = Meta { source: u.source.clone(), tag: u.newest.clone(), variant: u.variant.clone(), latest: true, installed_at: now() };
            copy_into(from, &u.dir, true, &meta).map(|_| u.dir.clone())
        } else {
            let req = InstallRequest {
                source: u.source.clone(),
                tag: u.newest.clone(),
                variant: u.variant.clone(),
                latest: true,
                launchers: vec![],
                dest: u.dir.parent().map(Path::to_path_buf),
                folder: Some(name.clone()),
            };
            install(ctx, &req, &mut |_| {}).map(|v| v[0].clone())
        };
        match done {
            Ok(dir) => {
                n += 1;
                fresh.insert(key, dir);
                log(format!("updated {} to {}", u.dir.display(), u.newest));
            }
            Err(e) => log(format!("could not update {}: {e:#}", u.dir.display())),
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(tag: &str, assets: &[&str]) -> Release {
        Release {
            tag_name: tag.into(),
            name: None,
            body: None,
            prerelease: false,
            published_at: None,
            html_url: String::new(),
            assets: assets.iter().map(|a| Asset { name: a.to_string(), browser_download_url: format!("https://x/{a}"), size: 1 }).collect(),
        }
    }

    #[test]
    fn picks_assets() {
        let ge = source("ge").unwrap();
        let r = rel(
            "GE-Proton11-18",
            &[
                "GE-Proton11-18-aarch64.tar.gz",
                "GE-Proton11-18-x86_64.tar.gz",
                "GE-Proton11-18-x86_64.sha512sum",
                "GE-Proton11-18.tar.gz",
                "GE-Proton11-18.sha512sum",
            ],
        );
        let a = r.archive(ge, X86).unwrap();
        assert_eq!(a.name, "GE-Proton11-18-x86_64.tar.gz");
        assert_eq!(r.checksum_for(&a.name).unwrap().name, "GE-Proton11-18-x86_64.sha512sum");
        let old = rel("GE-Proton9-1", &["GE-Proton9-1.tar.gz", "GE-Proton9-1.sha512sum"]);
        assert_eq!(old.archive(ge, X86).unwrap().name, "GE-Proton9-1.tar.gz");

        let wl = source("wineland").unwrap();
        let r = rel(
            "wineland-11.0-20261211-hf1",
            &[
                "proton-wineland-11.0-20261211-hf1-x86_64.tar.xz",
                "proton-wineland-11.0-20261211-hf1-x86_64.sha512sum",
                "proton-wineland-11.0-20261211-hf1-x86_64_wow64.tar.xz",
            ],
        );
        assert_eq!(r.archive(wl, "x86_64_wow64").unwrap().name, "proton-wineland-11.0-20261211-hf1-x86_64_wow64.tar.xz");
        assert!(r.archive(wl, "x86_64_v3").is_none());
        assert!(!rel("wineland-12-beta1", &["proton-wineland-12-beta1-x86_64.tar.xz"]).usable(wl));

        let em = source("em").unwrap();
        let r = rel("EM-10.0-37-HDR", &["proton-EM-10.0-37-HDR.tar.xz", "proton-EM-10.0-37-HDR.sha256sum"]);
        assert_eq!(r.checksum_for(&r.archive(em, X86).unwrap().name).unwrap().name, "proton-EM-10.0-37-HDR.sha256sum");
        let rtsp = source("rtsp").unwrap();
        let r = rel("proton-rtsp-11.0-20260609-4", &["proton-rtsp-11.0-20260609-4.tar.gz", "proton-rtsp-11.0-20260609-4.tar.gz.sha512sum"]);
        assert_eq!(r.checksum_for(&r.archive(rtsp, X86).unwrap().name).unwrap().name, "proton-rtsp-11.0-20260609-4.tar.gz.sha512sum");
    }

    #[test]
    fn checksums() {
        let h = Hashes { sha256: "ab".repeat(32), sha512: "cd".repeat(64) };
        assert!(verify(&h, &format!("{}  file.tar.gz\n", "CD".repeat(64))).is_ok());
        assert!(verify(&h, &format!("{}  file.tar.gz", "ab".repeat(32))).is_ok());
        assert!(verify(&h, &format!("{}  file.tar.gz", "00".repeat(64))).is_err());
        assert!(verify(&h, "garbage").is_err());
    }
}
