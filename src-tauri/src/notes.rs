//! Descriptions for options the app has none written for, found automatically: the bullet in a
//! build's release notes that mentions it (newest release first), else the comment beside it in
//! the build's own scripts. So an option a new build adds explains itself.

use crate::ctx::{Ctx, read_lossy};
use crate::installer::{self, Release};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Note {
    pub text: String,
    /// Where it came from, e.g. "GE-Proton11-19 release notes".
    pub from: String,
}

#[derive(Deserialize)]
struct Cached {
    releases: Vec<Release>,
}

/// Markdown down to plain text: links to their text, no emphasis or code marks.
fn plain(s: &str) -> String {
    static LINK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"!?\[([^\]]*)\]\([^)]*\)").unwrap());
    let s = LINK.replace_all(s, "$1");
    let s = s.replace(['`', '*'], "").replace("__", "");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(s: String) -> String {
    if s.chars().count() <= 600 {
        return s;
    }
    let cut: String = s.chars().take(600).collect();
    match cut.rfind(". ") {
        Some(i) if i > 200 => cut[..=i].to_string(),
        _ => format!("{cut}…"),
    }
}

/// At least a short sentence besides the key itself.
fn enough(text: &str, key: &str) -> bool {
    text.split_whitespace().filter(|w| !w.contains(key)).count() >= 6
}

fn bullet(l: &str) -> bool {
    let t = l.trim_start();
    t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("+ ")
        || t.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn mentions(line: &str, key: &str) -> bool {
    line.match_indices(key).any(|(i, _)| {
        let before = line[..i].chars().last();
        let after = line[i + key.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') && !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The list item or paragraph of release notes that mentions the key.
pub fn from_notes(body: &str, key: &str) -> Option<String> {
    let lines: Vec<&str> = body.lines().collect();
    let at = lines.iter().position(|l| mentions(l, key))?;
    let mut start = at;
    while start > 0 && !bullet(lines[start]) && !lines[start - 1].trim().is_empty() && !lines[start - 1].trim_start().starts_with('#') {
        start -= 1;
    }
    let mut end = at + 1;
    while end < lines.len() && !lines[end].trim().is_empty() && !bullet(lines[end]) && !lines[end].trim_start().starts_with('#') {
        end += 1;
    }
    let text = lines[start..end].iter().map(|l| l.trim().trim_start_matches(['-', '*', '+', '>']).trim()).collect::<Vec<_>>().join(" ");
    let text = plain(&text);
    enough(&text, key).then(|| clip(text))
}

/// The comment in a script that mentions the key, from the sentence naming it.
pub fn from_comment(script: &str, key: &str) -> Option<String> {
    let lines: Vec<&str> = script.lines().collect();
    let is_comment = |l: &str| l.trim_start().starts_with('#');
    let at = lines.iter().position(|l| is_comment(l) && mentions(l, key))?;
    let (mut start, mut end) = (at, at + 1);
    while start > 0 && is_comment(lines[start - 1]) {
        start -= 1;
    }
    while end < lines.len() && is_comment(lines[end]) {
        end += 1;
    }
    let block = plain(&lines[start..end].iter().map(|l| l.trim_start().trim_start_matches('#').trim()).collect::<Vec<_>>().join(" "));
    let i = block.find(key)?;
    let from = block[..i].rfind(". ").map(|j| j + 2).unwrap_or(0);
    let text = block[from..].to_string();
    enough(&text, key).then(|| clip(text))
}

/// Notes for these keys from the release lists already downloaded and the builds' scripts.
pub fn describe(ctx: &Ctx, dirs: &[&Path], keys: &[String]) -> BTreeMap<String, Note> {
    let mut rels: Vec<Release> = std::fs::read_dir(installer::cache_dir(ctx).join("releases"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| read_lossy(&e.path()))
        .filter_map(|t| serde_json::from_str::<Cached>(&t).ok())
        .flat_map(|c| c.releases)
        .collect();
    rels.sort_by(|a, b| b.published_at.cmp(&a.published_at));
    let scripts: Vec<String> = dirs.iter().flat_map(|d| crate::builds::script_files(d)).filter_map(|p| read_lossy(&p)).collect();
    let mut out = BTreeMap::new();
    for k in keys {
        let note = rels
            .iter()
            .find_map(|r| from_notes(r.body.as_deref()?, k).map(|t| Note { text: t, from: format!("{} release notes", r.tag_name) }))
            .or_else(|| scripts.iter().find_map(|s| from_comment(s, k)).map(|t| Note { text: t, from: "a comment in the build's script".into() }));
        if let Some(n) = note {
            out.insert(k.clone(), n);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_bullet() {
        let body = "## Steam Overlay\n- Wine-Wayland, OpenGL: the overlay is drawn into the game.\n  `PROTON_WAYLAND_GL_OVERLAY_WINDOW=1` goes back to the [overlay window](https://x).\n- Other thing PROTON_WAYLAND_GL_OVERLAY_WINDOWS\n";
        assert_eq!(
            from_notes(body, "PROTON_WAYLAND_GL_OVERLAY_WINDOW").unwrap(),
            "Wine-Wayland, OpenGL: the overlay is drawn into the game. PROTON_WAYLAND_GL_OVERLAY_WINDOW=1 goes back to the overlay window."
        );
        assert!(from_notes(body, "PROTON_WAYLAND_GL_OVERLAY").is_none());
    }

    #[test]
    fn finds_the_comment() {
        let s = "x = 1\n    # Steam's hook calls the next library. PROTON_FOO=1 goes back to\n    # the old window.\n    y = 2\n";
        assert_eq!(from_comment(s, "PROTON_FOO").unwrap(), "PROTON_FOO=1 goes back to the old window.");
    }
}
