//! ProtonDB ratings for the library: how well each game runs on Proton, as players report it.
//! Steam games have their app id; other games are matched to a Steam app by exact title. Results
//! are cached for a few days in ~/.cache/proton-manager/protondb-3.json. A lookup that fails
//! (offline, a server error) isn't cached, so it's tried again next time.

use crate::ctx::{Ctx, write_atomic};
use crate::installer::{UA, agent};
use crate::library::title_variants;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

/// How long a rating (or "not on ProtonDB") is trusted before asking again.
const FRESH: u64 = 3 * 24 * 3600;
/// Ratings not looked at again for this long (games since removed or renamed) are dropped.
const FORGET: u64 = 30 * 24 * 3600;

/// One game to rate: its key in the library, its title, and its Steam app id when known.
#[derive(Debug, Clone, Deserialize)]
pub struct Ask {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub appid: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rating {
    /// platinum, gold, silver, bronze, borked or pending; "" when the game isn't on ProtonDB.
    pub tier: String,
    /// Where recent reports put it.
    pub trending: String,
    pub total: u64,
    pub confidence: String,
    /// The Steam app the rating is for, and its name on Steam when it was found by title.
    pub appid: String,
    pub name: String,
    /// Unix seconds.
    pub checked: u64,
}

fn cache_file(ctx: &Ctx) -> PathBuf {
    ctx.home.join(".cache/proton-manager/protondb-3.json")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// A title reduced to lowercase letters and digits, for comparing ("Black Myth: Wukong™" and
/// "Black Myth - Wukong" match).
pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// A title as lowercase words run together, roman numerals as digits: "CRISIS CORE –FINAL FANTASY
/// VII– REUNION" and "Crisis Core - Final Fantasy 7 Reunion" are the same.
pub fn canon(s: &str) -> String {
    const ROMAN: [(&str, &str); 9] = [("ii", "2"), ("iii", "3"), ("iv", "4"), ("v", "5"), ("vi", "6"), ("vii", "7"), ("viii", "8"), ("ix", "9"), ("x", "10")];
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let l = w.to_lowercase();
            ROMAN.iter().find(|(r, _)| *r == l).map(|(_, d)| d.to_string()).unwrap_or(l)
        })
        .collect()
}

/// A store title without an edition on the end ("Control Ultimate Edition" is "Control").
pub fn base_title(n: &str) -> String {
    const EDITIONS: [&str; 12] = [
        "ultimateedition",
        "definitiveedition",
        "completeedition",
        "deluxeedition",
        "gameoftheyearedition",
        "gotyedition",
        "goty",
        "enhancededition",
        "anniversaryedition",
        "directorscut",
        "intergrade",
        "edition",
    ];
    let n = canon(n);
    EDITIONS.iter().find_map(|e| n.strip_suffix(e).filter(|b| b.len() > 2)).map(str::to_string).unwrap_or(n)
}

/// Pick the Steam app for a title from store search results (id, name): the same title in any of
/// its usual spellings, editions aside; failing that, one whose title starts with the whole of
/// ours, if ours is long enough not to be a guess ("Crisis Core - Final Fantasy 7" is "… Reunion").
pub fn pick_app<'a>(name: &str, found: &'a [(u64, String)]) -> Option<&'a (u64, String)> {
    let wanted: Vec<String> = title_variants(name).iter().map(|v| base_title(v)).collect();
    if let Some(hit) = found.iter().find(|(_, n)| wanted.contains(&base_title(n))) {
        return Some(hit);
    }
    let full = canon(name);
    (full.len() >= 12).then(|| found.iter().find(|(_, n)| canon(n).starts_with(&full))).flatten()
}

/// Games in the Steam store matching a search (id, name); not soundtracks, DLC or videos. None
/// when the store couldn't be reached.
fn search(term: &str) -> Option<Vec<(u64, String)>> {
    let url = format!("https://store.steampowered.com/api/storesearch/?term={}&cc=us&l=english", enc(term));
    let body: Value = agent().get(&url).header("User-Agent", UA).call().ok()?.body_mut().read_json().ok()?;
    Some(
        body["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| i["type"] == "app")
            .filter_map(|i| Some((i["id"].as_u64()?, i["name"].as_str()?.to_string())))
            .collect(),
    )
}

/// The Steam app this title is (its id), looked up once a run; None when it isn't on Steam, or the
/// store couldn't be reached (asked again next time, then).
pub fn steam_app(name: &str) -> Option<String> {
    static FOUND: std::sync::LazyLock<std::sync::Mutex<BTreeMap<String, Option<String>>>> = std::sync::LazyLock::new(Default::default);
    let key = canon(name);
    if key.is_empty() {
        return None;
    }
    if let Some(known) = FOUND.lock().unwrap().get(&key) {
        return known.clone();
    }
    let found = find_steam(name).ok()?.map(|(id, _)| id);
    FOUND.lock().unwrap().insert(key, found.clone());
    found
}

/// Games in the Steam store matching a search (id, name); none when the store can't be reached.
pub fn steam_search(term: &str) -> Vec<(u64, String)> {
    search(term).unwrap_or_default()
}

/// The Steam app for this title (id, name), looked up in the Steam store: Ok(None) when it isn't
/// there, Err(()) when the store couldn't be reached to say.
fn find_steam(name: &str) -> Result<Option<(String, String)>, ()> {
    let mut found: Vec<(u64, String)> = Vec::new();
    let mut failed = false;
    for v in title_variants(name) {
        match search(&v) {
            Some(f) => found.extend(f),
            None => failed = true,
        }
        if let Some((id, n)) = pick_app(name, &found) {
            return Ok(Some((id.to_string(), n.clone())));
        }
    }
    if failed { Err(()) } else { Ok(None) }
}

/// ProtonDB's summary for a Steam app: Ok(None) when it has no reports (404), Err(()) when it
/// couldn't be reached.
fn summary(appid: &str) -> Result<Option<Value>, ()> {
    let url = format!("https://www.protondb.com/api/v1/reports/summaries/{appid}.json");
    match agent().get(&url).header("User-Agent", UA).call() {
        Ok(mut r) => r.body_mut().read_json().map(Some).map_err(|_| ()),
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(_) => Err(()),
    }
}

/// The rating for a game, or None when a lookup failed (so it isn't cached as unrated).
fn rate(ask: &Ask) -> Option<Rating> {
    let mut r = Rating { checked: now(), ..Default::default() };
    // "-": you said it isn't on Steam.
    if ask.appid.as_deref() == Some("-") {
        return Some(r);
    }
    let appid = match ask.appid.clone().filter(|a| !a.is_empty() && a.chars().all(|c| c.is_ascii_digit())) {
        Some(a) => Some(a),
        None => find_steam(&ask.name).ok()?.map(|(a, n)| {
            r.name = n;
            a
        }),
    };
    let Some(appid) = appid else { return Some(r) };
    if let Some(v) = summary(&appid).ok()? {
        r.tier = v["tier"].as_str().unwrap_or("").to_string();
        r.trending = v["trendingTier"].as_str().unwrap_or("").to_string();
        r.total = v["total"].as_u64().unwrap_or(0);
        r.confidence = v["confidence"].as_str().unwrap_or("").to_string();
    }
    r.appid = appid;
    Some(r)
}

/// Ratings for these games, by key: cached ones as they are, the rest (or stale ones) looked up,
/// a few at a time.
pub fn ratings(ctx: &Ctx, asks: &[Ask]) -> BTreeMap<String, Rating> {
    let file = cache_file(ctx);
    let mut cache: BTreeMap<String, Rating> = fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    // Cached by title too, so a renamed game is looked up again.
    let id = |a: &Ask| format!("{}|{}|{}", a.key, norm(&a.name), a.appid.as_deref().unwrap_or(""));
    let stale: Vec<&Ask> = asks.iter().filter(|a| cache.get(&id(a)).is_none_or(|r| now().saturating_sub(r.checked) > FRESH)).collect();
    let mut changed = false;
    for chunk in stale.chunks(6) {
        let got: Vec<(String, Rating)> = std::thread::scope(|s| {
            let hs: Vec<_> = chunk.iter().map(|a| s.spawn(move || rate(a).map(|r| (id(a), r)))).collect();
            hs.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
        });
        changed |= !got.is_empty();
        cache.extend(got);
    }
    if changed {
        let t = now();
        cache.retain(|_, r| t.saturating_sub(r.checked) <= FORGET);
        if let Some(dir) = file.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(b) = serde_json::to_vec(&cache) {
            let _ = write_atomic(&file, &b);
        }
    }
    asks.iter().filter_map(|a| cache.get(&id(a)).map(|r| (a.key.clone(), r.clone()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_compare_loosely() {
        assert_eq!(norm("Black Myth: Wukong™"), norm("Black Myth - Wukong"));
        assert_eq!(norm("Call of Duty®"), "callofduty");
        assert_ne!(norm("Control"), norm("Control Resonant"));
        assert_eq!(base_title("Control Ultimate Edition"), base_title("Control"));
        assert_eq!(base_title("FINAL FANTASY VII REMAKE INTERGRADE"), base_title("Final Fantasy VII - Remake"));
        assert_ne!(base_title("Control Resonant"), base_title("Control"));
        let found = [(1, "Black Myth: Heaven".to_string()), (1608070, "CRISIS CORE –FINAL FANTASY VII– REUNION".to_string())];
        assert_eq!(pick_app("Crisis Core - Final Fantasy 7", &found).map(|f| f.0), Some(1608070));
        assert_eq!(pick_app("Control", &[(2, "Control Resonant".to_string())]), None, "short titles need an exact match");
    }
}
