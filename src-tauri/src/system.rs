//! What this PC has, for recommending Proton options that suit it.

use serde::Serialize;
use std::path::Path;

#[derive(Serialize, Default, Clone)]
pub struct System {
    /// GPU makers found, from PCI vendor ids: "amd", "nvidia", "intel".
    pub gpus: Vec<String>,
    /// The desktop session runs on Wayland.
    pub wayland: bool,
    /// The kernel offers /dev/ntsync, which Proton 10+ uses for faster syncing.
    pub ntsync: bool,
    /// Graphics IP major version of the newest AMD GPU (11 = RDNA 3, 12 = RDNA 4), when known.
    pub amd_gfx: Option<u32>,
}

pub fn vendor(id: &str) -> Option<&'static str> {
    match id.trim().to_ascii_lowercase().as_str() {
        "0x1002" => Some("amd"),
        "0x10de" => Some("nvidia"),
        "0x8086" => Some("intel"),
        _ => None,
    }
}

pub fn detect() -> System {
    let mut gpus = Vec::new();
    let mut amd_gfx: Option<u32> = None;
    if let Ok(rd) = std::fs::read_dir("/sys/class/drm") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // card0, card1… (not card1-DP-1, which are its outputs)
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            if let Some(v) = std::fs::read_to_string(e.path().join("device/vendor")).ok().as_deref().and_then(vendor) {
                if v == "amd" {
                    // amdgpu lists the graphics block's version under ip_discovery
                    let gc = std::fs::read_to_string(e.path().join("device/ip_discovery/die/0/GC/0/major"));
                    if let Some(m) = gc.ok().and_then(|t| t.trim().parse::<u32>().ok()) {
                        amd_gfx = Some(amd_gfx.map_or(m, |o| o.max(m)));
                    }
                }
                if !gpus.iter().any(|g| g == v) {
                    gpus.push(v.to_string());
                }
            }
        }
    }
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").map(|s| s == "wayland").unwrap_or(false);
    System { gpus, wayland, ntsync: Path::new("/dev/ntsync").exists(), amd_gfx }
}

#[cfg(test)]
mod tests {
    #[test]
    fn vendors() {
        assert_eq!(super::vendor("0x1002\n"), Some("amd"));
        assert_eq!(super::vendor("0x10DE"), Some("nvidia"));
        assert_eq!(super::vendor("0x1234"), None);
    }
}
