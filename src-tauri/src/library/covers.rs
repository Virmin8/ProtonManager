//! Cover art: Steam's, SteamGridDB's, Heroic's or your own, saved with the game.

use super::*;

/// One piece of box art to choose from: a web address or a file on this computer.
#[derive(Debug, Clone, Serialize)]
pub struct CoverOption {
    pub label: String,
    pub src: String,
    /// A smaller copy to show while choosing ("" to show src itself).
    pub preview: String,
}

const SGDB: &str = "https://www.steamgriddb.com/api/v2";

fn sgdb_key_file(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".config/proton-manager/steamgriddb.key")
}

/// Your own SteamGridDB API key, if you've given one.
pub fn sgdb_key(ctx: &Ctx) -> Option<String> {
    fs::read_to_string(sgdb_key_file(ctx)).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
}

fn sgdb_get(key: &str, path: &str) -> Result<Value> {
    use crate::installer::{UA, agent};
    match agent().get(&format!("{SGDB}{path}")).header("Authorization", &format!("Bearer {key}")).header("User-Agent", UA).call() {
        Ok(mut r) => Ok(r.body_mut().read_json()?),
        Err(ureq::Error::StatusCode(401 | 403)) => bail!("SteamGridDB rejected the API key"),
        Err(e) => Err(anyhow!(e).context("asking SteamGridDB")),
    }
}

/// Keep your SteamGridDB key (checked with SteamGridDB first) where only you can read it; an
/// empty key forgets it.
pub fn set_sgdb_key(ctx: &Ctx, key: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let file = sgdb_key_file(ctx);
    let key = key.trim();
    if key.is_empty() {
        let _ = fs::remove_file(&file);
        return Ok(());
    }
    if key.len() > 100 || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
        bail!("This does not appear to be a valid SteamGridDB API key");
    }
    sgdb_get(key, "/search/autocomplete/control")?;
    fs::create_dir_all(file.parent().unwrap())?;
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&file)?;
    f.set_permissions(fs::Permissions::from_mode(0o600))?;
    f.write_all(key.as_bytes())?;
    Ok(())
}

/// Covers from SteamGridDB's own catalogue, with your key: the best match's covers first, then a
/// few from close matches.
fn sgdb_covers(key: &str, appid: Option<&str>, titles: &[String]) -> Vec<CoverOption> {
    let mut out = Vec::new();
    // With its Steam app, SteamGridDB knows exactly which game it is.
    if let Some(a) = appid
        && let Ok(v) = sgdb_get(key, &format!("/grids/steam/{a}?dimensions=600x900,342x482,660x930&types=static&nsfw=false&humor=false&epilepsy=false"))
    {
        out.extend(grid_options(&v, titles.first().map(String::as_str).unwrap_or(""), 24));
    }
    let mut games: Vec<(u64, String)> = Vec::new();
    for (i, t) in titles.iter().enumerate() {
        let Ok(v) = sgdb_get(key, &format!("/search/autocomplete/{}", enc(t))) else { continue };
        for g in v["data"].as_array().into_iter().flatten().take(if i == 0 { 2 } else { 1 }) {
            if let (Some(id), Some(name)) = (g["id"].as_u64(), g["name"].as_str())
                && !games.iter().any(|(x, _)| *x == id)
            {
                games.push((id, name.to_string()));
            }
        }
    }
    let skip_first = !out.is_empty();
    for (n, (id, name)) in games.iter().take(3).enumerate() {
        let Ok(v) = sgdb_get(key, &format!("/grids/game/{id}?dimensions=600x900,342x482,660x930&types=static&nsfw=false&humor=false&epilepsy=false")) else {
            continue;
        };
        out.extend(grid_options(&v, name, if n == 0 && !skip_first { 18 } else { 6 }));
    }
    out
}

fn grid_options(v: &Value, name: &str, max: usize) -> Vec<CoverOption> {
    let mut out = Vec::new();
    for g in v["data"].as_array().into_iter().flatten().take(max) {
        if let Some(url) = g["url"].as_str().filter(|u| u.starts_with("https://")) {
            let style = g["style"].as_str().unwrap_or("");
            out.push(CoverOption {
                label: if style.is_empty() || style == "alternate" { format!("SteamGridDB: {name}") } else { format!("SteamGridDB: {name} ({style})") },
                src: url.to_string(),
                preview: g["thumb"].as_str().filter(|u| u.starts_with("https://")).unwrap_or("").to_string(),
            });
        }
    }
    out
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Other ways a title is written: "Alan Wake II" as "Alan Wake 2", "Black Myth - Wukong" as
/// "Black Myth: Wukong".
pub fn title_variants(title: &str) -> Vec<String> {
    const ROMAN: [(&str, &str); 9] = [("II", "2"), ("III", "3"), ("IV", "4"), ("V", "5"), ("VI", "6"), ("VII", "7"), ("VIII", "8"), ("IX", "9"), ("X", "10")];
    let mut out = vec![title.trim().to_string()];
    let digits = title.split_whitespace().map(|w| ROMAN.iter().find(|(r, _)| *r == w).map(|(_, n)| *n).unwrap_or(w)).collect::<Vec<_>>().join(" ");
    let colon = title.replace(" - ", ": ");
    for v in [digits, colon.clone(), colon.split(':').next().unwrap_or("").trim().to_string()] {
        if !v.is_empty() && v.len() > 2 && !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// Box art to choose from for a library game: what Heroic already has for it, SteamGridDB (the
/// lookup service Bottles runs, as Heroic uses, no account needed) and matching games in the Steam
/// store. Nothing is downloaded until one is picked.
pub fn cover_options(ctx: &Ctx, g: &LibGame) -> Vec<CoverOption> {
    use crate::installer::{UA, agent};
    let mut out: Vec<CoverOption> = Vec::new();
    if let Some(o) = g.from.as_ref().filter(|o| o.launcher == "heroic") {
        for (key, label) in [("art_square", "Heroic: box art"), ("art_cover", "Heroic: banner")] {
            if let Some(p) = heroic::art(ctx, &[key]).remove(&o.id) {
                out.push(CoverOption { label: label.into(), src: p.to_string_lossy().into_owned(), preview: String::new() });
            }
        }
    }
    let appid = Some(g.steam_appid.as_str()).filter(|a| !a.is_empty() && a.chars().all(|c| c.is_ascii_digit()));
    // Steam's name for it first: it's the one SteamGridDB knows best.
    let mut titles = Vec::new();
    for t in std::iter::once(g.steam_name.clone()).filter(|n| !n.is_empty()).chain(title_variants(&g.name)) {
        if !titles.contains(&t) {
            titles.push(t);
        }
    }
    if let Some(a) = appid {
        out.push(CoverOption {
            label: format!("Steam: {}", if g.steam_name.is_empty() { &g.name } else { &g.steam_name }),
            src: format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{a}/library_600x900_2x.jpg"),
            preview: String::new(),
        });
    }
    let key = sgdb_key(ctx);
    let (own, grids, store) = std::thread::scope(|s| {
        let own = s.spawn(|| key.as_deref().map(|k| sgdb_covers(k, appid, &titles)).unwrap_or_default());
        let grids: Vec<_> = titles
            .iter()
            .map(|t| {
                s.spawn(move || {
                    let body = agent()
                        .get(&format!("https://steamgrid.usebottles.com/api/search/{}", enc(t)))
                        .header("User-Agent", UA)
                        .call()
                        .ok()?
                        .body_mut()
                        .read_to_string()
                        .ok()?;
                    let url = body.trim().trim_matches('"').to_string();
                    url.starts_with("https://").then(|| (t.clone(), url))
                })
            })
            .collect();
        // Steam's search misses some spellings ("Black Myth - Wukong"), so try each one.
        let store: Vec<_> = titles
            .iter()
            .map(|t| {
                s.spawn(move || -> Option<Value> {
                    let url = format!("https://store.steampowered.com/api/storesearch/?term={}&cc=us&l=english", enc(t));
                    agent().get(&url).header("User-Agent", UA).call().ok()?.body_mut().read_json().ok()
                })
            })
            .collect();
        (
            own.join().unwrap_or_default(),
            grids.into_iter().filter_map(|h| h.join().ok().flatten()).collect::<Vec<_>>(),
            store.into_iter().filter_map(|h| h.join().ok().flatten()).collect::<Vec<_>>(),
        )
    });
    out.extend(own);
    for (t, url) in grids {
        out.push(CoverOption { label: format!("SteamGridDB: {t}"), src: url, preview: String::new() });
    }
    const NOT_GAMES: [&str; 8] = ["soundtrack", "benchmark", "demo", "playtest", "artbook", "art book", "dedicated server", "wallpaper"];
    let items = store.iter().flat_map(|v| v["items"].as_array().cloned().unwrap_or_default()).filter(|i| i["type"] == "app");
    let mut steam = 0;
    for item in items {
        let (Some(id), Some(name)) = (item["id"].as_u64(), item["name"].as_str()) else { continue };
        let lower = name.to_lowercase();
        if steam == 6 || NOT_GAMES.iter().any(|w| lower.contains(w)) {
            continue;
        }
        let src = format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{id}/library_600x900_2x.jpg");
        if !out.iter().any(|o| o.src == src) {
            out.push(CoverOption { label: format!("Steam: {name}"), src, preview: String::new() });
            steam += 1;
        }
    }
    let mut seen = HashSet::new();
    out.retain(|o| seen.insert(o.src.clone()));
    out
}

/// What kind of picture these bytes are, by their first bytes.
pub(super) fn image_ext(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("jpg"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        _ => None,
    }
}

/// Use this box art for a library game: a web address is downloaded, a file is copied. Either way
/// it's kept in ~/.local/share/proton-manager/covers; returns the saved file.
pub fn set_cover(ctx: &Ctx, id: &str, src: &str) -> Result<PathBuf> {
    if Library::load(ctx).get(id).is_none() {
        bail!("{id} is not in the library");
    }
    put_cover(ctx, id, &cover_bytes(src)?, false)?.ok_or_else(|| anyhow!("{id} has a cover already"))
}

/// A game without a cover, once matched to a Steam app, gets Steam's box art. Returns whether it did
/// (not when it has a cover by then, or Steam has none for it).
pub fn steam_cover_if_none(ctx: &Ctx, id: &str) -> Result<bool> {
    let lib = Library::load(ctx);
    let Some(g) = lib.get(id).filter(|g| g.cover.is_empty()) else { return Ok(false) };
    if g.steam_appid.is_empty() || !g.steam_appid.chars().all(|c| c.is_ascii_digit()) {
        return Ok(false);
    }
    let url = format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{}/library_600x900_2x.jpg", g.steam_appid);
    Ok(put_cover(ctx, id, &cover_bytes(&url)?, true)?.is_some())
}

/// A picture's bytes, from the web (https) or a file, at most 20 MB.
fn cover_bytes(src: &str) -> Result<Vec<u8>> {
    use crate::installer::{UA, agent};
    Ok(if src.starts_with("https://") {
        agent().get(src).header("User-Agent", UA).call().context("downloading the cover")?.body_mut().with_config().limit(20 << 20).read_to_vec()?
    } else {
        let p = Path::new(src);
        if fs::metadata(p).map(|m| m.len() > 20 << 20).unwrap_or(true) {
            bail!("{src} is not an image under 20 MB");
        }
        fs::read(p)?
    })
}

/// Save a picture as a game's cover (only if it has none, when asked): the file, or None if skipped.
pub(super) fn put_cover(ctx: &Ctx, id: &str, bytes: &[u8], only_if_none: bool) -> Result<Option<PathBuf>> {
    let ext = image_ext(bytes).ok_or_else(|| anyhow!("the file is not a PNG, JPEG or WebP image"))?;
    let dir = ctx.home.join(".local/share/proton-manager/covers");
    fs::create_dir_all(&dir)?;
    let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    // A new name each time, so the app doesn't show the old picture from its cache.
    let file = dir.join(format!("{safe}-{}.{ext}", now()));
    write_atomic(&file, bytes)?;
    // Only now, with the picture saved, is the library changed (the download may have taken a while).
    let _w = write_lock();
    let mut lib = Library::load(ctx);
    let Some(g) = lib.get_mut(id) else {
        let _ = fs::remove_file(&file);
        bail!("{id} was removed from the library");
    };
    if only_if_none && !g.cover.is_empty() {
        let _ = fs::remove_file(&file);
        return Ok(None);
    }
    let old = std::mem::replace(&mut g.cover, file.to_string_lossy().into_owned());
    lib.save(ctx)?;
    let old = Path::new(&old);
    if old.starts_with(&dir) && old != file {
        let _ = fs::remove_file(old);
    }
    Ok(Some(file))
}
