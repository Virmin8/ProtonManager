//! What a Proton build's upscaler updaters install, so the Games list can say what a game's DLSS,
//! FSR and XeSS would be upgraded to. Two kinds:
//! - Wineland: one switch (PROTON_UPSCALER_UPGRADE=1) for everything your GPU can use, from
//!   catalogs bundled with the build (upscalers/releases/*.json).
//! - GE and CachyOS: a switch per part (PROTON_DLSS_UPGRADE, PROTON_FSR4_UPGRADE…), each taking
//!   the newest version in a manifest they download (cached in ~/.cache/protonfixes).

use crate::ctx::{Ctx, read_lossy};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Catalog {
    /// "all" (Wineland's single switch) or "each" (a switch per part).
    pub kind: String,
    /// Versions it installs, by part: dlss, dlss_rr, dlss_fg, xess, xess_fg, ffx_dx12 (FSR 3.1's
    /// single DLL), ffx_upscaler, ffx_fg, ffx_rr (FSR Ray Regeneration), fsr4 (AMD's FSR 4
    /// driver component).
    pub parts: BTreeMap<String, String>,
}

fn json(p: &Path) -> Option<Value> {
    serde_json::from_str(&read_lossy(p)?).ok()
}

/// Wineland's bundled catalogs.
fn wineland(dir: &Path) -> Option<Catalog> {
    let rel = dir.join("upscalers/releases");
    if !rel.join("fsr.json").is_file() {
        return None;
    }
    let mut parts = BTreeMap::new();
    let mut file = |cat: &str, dll: &str, part: &str| {
        if let Some(v) = json(&rel.join(format!("{cat}.json"))).and_then(|j| j["files"][dll]["file_version"].as_str().map(String::from)) {
            parts.insert(part.to_string(), v);
        }
    };
    file("dlss", "nvngx_dlss.dll", "dlss");
    file("dlss", "nvngx_dlssd.dll", "dlss_rr");
    file("dlss", "nvngx_dlssg.dll", "dlss_fg");
    file("xess", "libxess.dll", "xess");
    file("xess", "libxess_fg.dll", "xess_fg");
    file("ffx", "amd_fidelityfx_dx12.dll", "ffx_dx12");
    file("ffx", "amd_fidelityfx_upscaler_dx12.dll", "ffx_upscaler");
    file("ffx", "amd_fidelityfx_framegeneration_dx12.dll", "ffx_fg");
    file("ffx", "amd_fidelityfx_denoiser_dx12.dll", "ffx_rr");
    if let Some(j) = json(&rel.join("fsr.json"))
        && let Some(d) = j["default"].as_str()
    {
        parts.insert("fsr4".into(), format!("Adrenalin {d}"));
    }
    Some(Catalog { kind: "all".into(), parts })
}

/// GE / CachyOS: the newest non-development version of each part in the cached manifest.
fn per_part(ctx: &Ctx, dir: &Path) -> Option<Catalog> {
    if !dir.join("protonfixes/upscalers.py").is_file() {
        return None;
    }
    let mut parts = BTreeMap::new();
    if let Some(m) = json(&ctx.home.join(".cache/protonfixes/upscalers/manifest.json")) {
        let newest = |k: &str| {
            m[k].as_array()?.iter().filter(|e| e["is_dev_file"].as_bool() != Some(true)).filter_map(|e| e["version"].as_str()).next_back().map(String::from)
        };
        for (k, part) in [
            ("dlss", "dlss"),
            ("dlss_d", "dlss_rr"),
            ("dlss_g", "dlss_fg"),
            ("xess", "xess"),
            ("xess_fg", "xess_fg"),
            ("fsr_40_up_dx12", "ffx_upscaler"),
            ("fsr_40_fg_dx12", "ffx_fg"),
            ("fsr_40_drv", "fsr4"),
        ] {
            if let Some(v) = newest(k) {
                parts.insert(part.to_string(), v);
            }
        }
    }
    // PROTON_FFX3_UPGRADE=1 means this version, not the newest
    let script = read_lossy(&dir.join("protonfixes/upscalers.py")).unwrap_or_default();
    static FFX3: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r#"PROTON_FFX3_UPGRADE',\s*'([0-9.]+)'"#).unwrap());
    let ffx3 = FFX3.captures(&script).map(|c| c[1].to_string());
    if let Some(v) = ffx3 {
        parts.insert("ffx_dx12".into(), v);
    }
    Some(Catalog { kind: "each".into(), parts })
}

pub fn catalog(ctx: &Ctx, dir: &Path) -> Option<Catalog> {
    wineland(dir).or_else(|| per_part(ctx, dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reads_wineland_catalogs() {
        let t = tempfile::tempdir().unwrap();
        let rel = t.path().join("upscalers/releases");
        fs::create_dir_all(&rel).unwrap();
        fs::write(rel.join("fsr.json"), r#"{"default":"26.10.2"}"#).unwrap();
        fs::write(rel.join("dlss.json"), r#"{"files":{"nvngx_dlss.dll":{"file_version":"310.9.16.0"},"nvngx_dlssd.dll":{"file_version":"310.9.16.0"}}}"#)
            .unwrap();
        fs::write(rel.join("ffx.json"), r#"{"files":{"amd_fidelityfx_denoiser_dx12.dll":{"file_version":"1.2.1.4555"}}}"#).unwrap();
        let c = catalog(&Ctx::for_home(t.path()), t.path()).unwrap();
        assert_eq!(c.kind, "all");
        assert_eq!(c.parts["fsr4"], "Adrenalin 26.10.2");
        assert_eq!(c.parts["dlss_rr"], "310.9.16.0");
        assert_eq!(c.parts["ffx_rr"], "1.2.1.4555");
        assert!(!c.parts.contains_key("xess"));
    }

    #[test]
    fn reads_per_part_manifest() {
        let home = tempfile::tempdir().unwrap();
        let build = tempfile::tempdir().unwrap();
        fs::create_dir_all(build.path().join("protonfixes")).unwrap();
        fs::write(build.path().join("protonfixes/upscalers.py"), "v = get_version(env, 'PROTON_FFX3_UPGRADE', '1.0.1.41314')\n").unwrap();
        let m = home.path().join(".cache/protonfixes/upscalers");
        fs::create_dir_all(&m).unwrap();
        fs::write(
            m.join("manifest.json"),
            r#"{"dlss":[{"version":"310.2.1.0"},{"version":"310.9.16.0"},{"version":"311.0.0.0","is_dev_file":true}],"fsr_40_drv":[{"version":"4.1.1"}]}"#,
        )
        .unwrap();
        let c = catalog(&Ctx::for_home(home.path()), build.path()).unwrap();
        assert_eq!(c.kind, "each");
        assert_eq!(c.parts["dlss"], "310.9.16.0");
        assert_eq!(c.parts["fsr4"], "4.1.1");
        assert_eq!(c.parts["ffx_dx12"], "1.0.1.41314");
        assert!(catalog(&Ctx::for_home(home.path()), home.path()).is_none());
    }
}
