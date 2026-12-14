//! Where each launcher looks for Proton builds. Every launcher gets its own copy of a build
//! (Heroic, for one, only tells builds apart by folder name and prefers its own folder).

use crate::ctx::{which, Ctx};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct Launcher {
    /// Matches `Build::location`: "steam" | "heroic".
    pub id: &'static str,
    /// Folder its Proton builds live in.
    pub dir: PathBuf,
    /// Apps that read this folder, e.g. ["Steam", "Lutris", "Faugus"].
    pub apps: Vec<String>,
}

fn has(ctx: &Ctx, bin: &str, data: &str) -> bool {
    which(bin).is_some() || ctx.home.join(data).is_dir()
}

/// Launchers found on this PC. Lutris and Faugus Launcher run Proton through umu from Steam's
/// compatibilitytools.d, so they share Steam's copy.
pub fn all(ctx: &Ctx) -> Vec<Launcher> {
    let mut out = Vec::new();
    let mut steam_apps = Vec::new();
    if ctx.steam.is_dir() {
        steam_apps.push("Steam".to_string());
    }
    if has(ctx, "lutris", ".local/share/lutris") {
        steam_apps.push("Lutris".into());
    }
    if has(ctx, "faugus-launcher", ".config/faugus-launcher") {
        steam_apps.push("Faugus".into());
    }
    if !steam_apps.is_empty() {
        out.push(Launcher { id: "steam", dir: ctx.steam.join("compatibilitytools.d"), apps: steam_apps });
    }
    if ctx.heroic.is_dir() {
        out.push(Launcher { id: "heroic", dir: ctx.heroic.join("tools/proton"), apps: vec!["Heroic".into()] });
    }
    out
}

pub fn dir_for(ctx: &Ctx, id: &str) -> Option<PathBuf> {
    match id {
        "steam" => Some(ctx.steam.join("compatibilitytools.d")),
        "heroic" => Some(ctx.heroic.join("tools/proton")),
        _ => None,
    }
}
