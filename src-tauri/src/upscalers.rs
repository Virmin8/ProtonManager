//! Which upscalers a game ships (DLSS, FSR, XeSS), found from the DLLs in its folder, with their
//! versions from the DLLs' version resources. FSR 2 is often built into the game's own executable:
//! found by the names of its shader passes and functions. FSR 1 leaves no such trace, so "not
//! found" isn't "none".

use crate::ctx::Ctx;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    /// DLSS Super Resolution (nvngx_dlss.dll) version.
    pub dlss: Option<String>,
    /// DLSS Frame Generation (nvngx_dlssg.dll).
    pub dlss_fg: bool,
    pub dlss_fg_version: Option<String>,
    /// DLSS Ray Reconstruction (nvngx_dlssd.dll).
    pub dlss_rr: bool,
    pub dlss_rr_version: Option<String>,
    /// AMD FSR Ray Regeneration (amd_fidelityfx_denoiser_dx12.dll) version.
    pub fsr_rr: Option<String>,
    pub fsr: Option<Fsr>,
    /// FSR frame generation.
    pub fsr_fg: bool,
    /// Its own DLL's version (FidelityFX SDK 1.1.4+ / 2), when it has one.
    pub fsr_fg_version: Option<String>,
    /// FSR 3.0 frame interpolation (ffx_frameinterpolation), too old to upgrade.
    pub fsr_fg_legacy: bool,
    /// XeSS (libxess.dll) version.
    pub xess: Option<String>,
    /// XeSS Frame Generation (libxess_fg.dll).
    pub xess_fg: bool,
    pub xess_fg_version: Option<String>,
    /// OptiScaler's own files are in the game folder (installed by hand).
    pub optiscaler_files: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fsr {
    /// "FSR 3.1", "FSR 3.0", "FSR 2"…
    pub label: String,
    pub version: Option<String>,
    /// The DLL it was found in (an updater swaps it by name). Empty: built into the executable.
    #[serde(default)]
    pub file: String,
    /// FSR 4 is there, or the FSR 4 upgrade (PROTON_FSR4_UPGRADE, or Wineland's upscaler upgrade)
    /// can put it there: only FSR 3.1 and newer on DirectX 12 ship as a DLL it can swap.
    pub upgradable: bool,
    /// Higher is newer, to pick the best when a game has several.
    #[serde(skip)]
    pub rank: u8,
}

/// FSR files by name: (label, upgradable, rank).
fn fsr_kind(name: &str) -> Option<(&'static str, bool, u8)> {
    Some(match name {
        "amd_fidelityfx_upscaler_dx12.dll" => ("FSR 3.1", true, 6),
        "amd_fidelityfx_dx12.dll" => ("FSR 3.1", true, 5),
        "amd_fidelityfx_vk.dll" => ("FSR 3.1 Vulkan", false, 4),
        "ffx_fsr3upscaler_x64.dll" | "ffx_fsr3_x64.dll" => ("FSR 3.0", false, 3),
        n if n.starts_with("ffx_fsr2_api") => ("FSR 2", false, 2),
        _ => return None,
    })
}

/// The file version in a Windows DLL's version resource, as "a.b.c.d".
pub fn file_version(path: &Path) -> Option<String> {
    let data = fs::read(path).ok()?;
    version_in(&data)
}

fn version_in(data: &[u8]) -> Option<String> {
    let key: Vec<u8> = "VS_VERSION_INFO".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
    // The resource section is near the end of the file.
    let pos = data.windows(key.len()).rposition(|w| w == key.as_slice())?;
    let tail = &data[pos..(pos + 160).min(data.len())];
    let sig = tail.windows(4).position(|w| w == [0xBD, 0x04, 0xEF, 0xFE])?;
    let at = |o: usize| tail.get(sig + o..sig + o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (ms, ls) = (at(8)?, at(12)?);
    Some(format!("{}.{}.{}.{}", ms >> 16, ms & 0xffff, ls >> 16, ls & 0xffff))
}

/// Compare dotted versions numerically.
fn newer(a: &str, b: &str) -> bool {
    let p = |s: &str| s.split('.').map(|x| x.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    p(a) > p(b)
}

fn keep_newest(slot: &mut Option<String>, v: Option<String>) {
    match (&slot, v) {
        (None, Some(v)) => *slot = Some(v),
        (Some(old), Some(v)) if newer(&v, old) => *slot = Some(v),
        (None, None) => *slot = Some(String::new()),
        _ => {}
    }
}

/// Smaller programs are launchers, crash reporters and the like, not the game.
const GAME_EXE_MIN: u64 = 5 << 20;

/// Is FSR 2 compiled into this program? Its SDK's shader pass ("ffx_fsr2_rcas_pass") and function
/// ("ffxFsr2ContextCreate") names stay in it. A bare "FSR2" turns up in unrelated data, so it
/// doesn't count.
fn has_fsr2_inside(path: &Path) -> bool {
    fsr2_in(|| fs::File::open(path), 1 << 20)
}

fn fsr2_in<R: Read>(open: impl FnOnce() -> std::io::Result<R>, chunk: usize) -> bool {
    const OVERLAP: usize = 16; // longer than any of the names
    let Ok(re) = regex::bytes::Regex::new("ffx_fsr2_|ffxFsr2|FFXFSR2") else { return false };
    let Ok(mut r) = open() else { return false };
    let mut buf = vec![0u8; OVERLAP + chunk];
    let mut kept = 0;
    loop {
        let n = match r.read(&mut buf[kept..]) {
            Ok(0) => return false,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        };
        let end = kept + n;
        if re.is_match(&buf[..end]) {
            return true;
        }
        // A name can be split between two reads.
        kept = end.min(OVERLAP);
        buf.copy_within(end - kept..end, 0);
    }
}

/// Look through a game's folder (8 levels deep, without following links).
pub fn scan(dir: &Path) -> Found {
    let mut f = Found::default();
    let mut exes = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0u8)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_lowercase();
            if ft.is_dir() {
                if depth < 8 && !name.starts_with('.') && name != "__installer" && name != "_commonredist" {
                    stack.push((e.path(), depth + 1));
                }
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let path = e.path();
            match name.as_str() {
                "nvngx_dlss.dll" => keep_newest(&mut f.dlss, file_version(&path)),
                "nvngx_dlssg.dll" => {
                    f.dlss_fg = true;
                    keep_newest(&mut f.dlss_fg_version, file_version(&path));
                }
                "nvngx_dlssd.dll" => {
                    f.dlss_rr = true;
                    keep_newest(&mut f.dlss_rr_version, file_version(&path));
                }
                // Ray Regeneration came with denoiser 1.1; 1.0 is the older SDK's non-ML denoiser
                "amd_fidelityfx_denoiser_dx12.dll" => {
                    let v = file_version(&path);
                    if v.as_deref().is_none_or(|v| newer(v, "1.0.99")) {
                        keep_newest(&mut f.fsr_rr, v);
                    }
                }
                "libxess.dll" => keep_newest(&mut f.xess, file_version(&path)),
                "libxess_fg.dll" => {
                    f.xess_fg = true;
                    keep_newest(&mut f.xess_fg_version, file_version(&path));
                }
                "amd_fidelityfx_framegeneration_dx12.dll" => {
                    f.fsr_fg = true;
                    keep_newest(&mut f.fsr_fg_version, file_version(&path));
                }
                "ffx_frameinterpolation_x64.dll" => {
                    f.fsr_fg = true;
                    f.fsr_fg_legacy = true;
                }
                "optiscaler.ini" | "optiscaler.log" => f.optiscaler_files = true,
                n if n.ends_with(".exe") => {
                    if e.metadata().map(|m| m.len() >= GAME_EXE_MIN).unwrap_or(false) {
                        exes.push(path);
                    }
                }
                n => {
                    if let Some((label, upgradable, rank)) = fsr_kind(n)
                        && f.fsr.as_ref().map(|x| rank > x.rank).unwrap_or(true)
                    {
                        let version = file_version(&path);
                        // FidelityFX SDK 2 (upscaler DLL 4.x) has FSR 4 itself.
                        let four = n == "amd_fidelityfx_upscaler_dx12.dll"
                            && version.as_deref().and_then(|v| v.split('.').next()?.parse::<u32>().ok()).map(|m| m >= 4).unwrap_or(false);
                        f.fsr = Some(Fsr { label: if four { "FSR 4".into() } else { label.into() }, version, file: n.to_string(), upgradable, rank });
                    }
                }
            }
        }
    }
    // Reading whole programs is slow: only when no file told.
    if f.fsr.is_none() && exes.iter().any(|p| has_fsr2_inside(p)) {
        f.fsr = Some(Fsr { label: "FSR 2".into(), version: None, file: String::new(), upgradable: false, rank: 1 });
    }
    f
}

#[derive(Serialize, Deserialize)]
struct Cached {
    scanned: i64,
    found: Found,
}

fn cache_path(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".cache/proton-manager/upscalers-5.json")
}

fn mtime(p: &Path) -> i64 {
    fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Upscalers of each game folder, scanning only folders not seen since `changed` (the Steam
/// manifest's time, which moves on every update) or in the last 3 days, or all with `force`.
/// `games`: (key, folder, changed).
pub fn for_games(ctx: &Ctx, games: &[(String, PathBuf, i64)], force: bool) -> BTreeMap<String, Found> {
    let path = cache_path(ctx);
    let mut cache: BTreeMap<String, Cached> = fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let now = crate::installer::now() as i64;
    let mut out = BTreeMap::new();
    let mut dirty = false;
    for (key, dir, changed) in games {
        if dir.as_os_str().is_empty() || !dir.is_dir() {
            continue;
        }
        let k = dir.to_string_lossy().into_owned();
        let stale = match cache.get(&k) {
            Some(c) => force || c.scanned < *changed || c.scanned < mtime(dir) || now - c.scanned > 3 * 86400,
            None => true,
        };
        if stale {
            cache.insert(k.clone(), Cached { scanned: now, found: scan(dir) });
            dirty = true;
        }
        out.insert(key.clone(), cache[&k].found.clone());
    }
    if dirty {
        // Folders not scanned for a month are gone or no longer asked about: dropped.
        cache.retain(|_, c| now - c.scanned <= 30 * 86400);
        let _ = path.parent().map(fs::create_dir_all);
        if let Ok(t) = serde_json::to_string(&cache) {
            let _ = crate::ctx::write_atomic(&path, t.as_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_dll(ms: u32, ls: u32) -> Vec<u8> {
        let mut d = vec![0u8; 300];
        d.extend("VS_VERSION_INFO".encode_utf16().flat_map(|c| c.to_le_bytes()));
        d.extend([0, 0, 0, 0]); // padding
        d.extend([0xBD, 0x04, 0xEF, 0xFE, 0, 0, 1, 0]);
        d.extend(ms.to_le_bytes());
        d.extend(ls.to_le_bytes());
        d.extend([0u8; 40]);
        d
    }

    #[test]
    fn reads_versions() {
        assert_eq!(version_in(&fake_dll((310 << 16) | 2, 1 << 16)).as_deref(), Some("310.2.1.0"));
        assert_eq!(version_in(b"no resource here"), None);
        assert!(newer("310.2.1.0", "3.7.20.0"));
        assert!(!newer("1.3.0", "1.3.0"));
    }

    #[test]
    fn finds_fsr2_inside_the_game() {
        let t = tempfile::tempdir().unwrap();
        let exe = |name: &str, text: &[u8], len: usize| {
            let mut d = vec![0u8; len];
            let at = len / 2;
            d[at..at + text.len()].copy_from_slice(text);
            fs::write(t.path().join(name), d).unwrap();
        };
        let big = GAME_EXE_MIN as usize;
        exe("Game.exe", b"xFSR2x", big);
        exe("launcher.exe", b"ffx_fsr2_rcas_pass", 4096);
        assert_eq!(scan(t.path()).fsr, None, "a chance FSR2, or a small program, is not enough");
        exe("Game.exe", b"ffx_fsr2_rcas_pass", big);
        let fsr = scan(t.path()).fsr.unwrap();
        assert_eq!((fsr.label.as_str(), fsr.file.as_str(), fsr.upgradable), ("FSR 2", "", false));
        fs::write(t.path().join("amd_fidelityfx_dx12.dll"), b"x").unwrap();
        assert_eq!(scan(t.path()).fsr.unwrap().label, "FSR 3.1", "a DLL wins");
    }

    #[test]
    fn finds_fsr2_split_between_reads() {
        for chunk in 1..40 {
            let data = [vec![b'.'; 37], b"ffxFsr2ContextCreate".to_vec()].concat();
            assert!(fsr2_in(|| Ok(data.as_slice()), chunk), "chunk {chunk}");
            assert!(!fsr2_in(|| Ok(&data[..43]), chunk), "chunk {chunk}");
        }
    }

    #[test]
    fn finds_upscalers() {
        let t = tempfile::tempdir().unwrap();
        let bin = t.path().join("Game/Binaries/Win64");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("nvngx_dlss.dll"), fake_dll((3 << 16) | 7, 20 << 16)).unwrap();
        fs::write(bin.join("NVNGX_DLSSG.dll"), b"x").unwrap();
        fs::write(bin.join("ffx_fsr2_api_x64.dll"), b"x").unwrap();
        fs::write(bin.join("amd_fidelityfx_dx12.dll"), fake_dll(1 << 16, 0)).unwrap();
        let t2 = tempfile::tempdir().unwrap();
        let sdk2 = t2.path().join("Other");
        fs::create_dir_all(&sdk2).unwrap();
        fs::write(sdk2.join("amd_fidelityfx_upscaler_dx12.dll"), fake_dll((4 << 16) | 1, 0)).unwrap();
        assert_eq!(scan(&sdk2).fsr.unwrap().label, "FSR 4");
        let f = scan(t.path());
        assert_eq!(f.dlss.as_deref(), Some("3.7.20.0"));
        assert!(f.dlss_fg && !f.dlss_rr);
        let fsr = f.fsr.unwrap();
        assert_eq!((fsr.label.as_str(), fsr.upgradable), ("FSR 3.1", true), "the newest FSR wins");
        assert_eq!(f.xess, None);
    }
}
