//! Steam launch options: `KEY=VAL ... wrapper args %command% game args`.

use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LaunchOptions {
    pub env: Vec<(String, String)>,
    /// Tokens between the variables and %command% (wrappers like gamemoderun, mangohud, gamescope ... --).
    pub wrappers: Vec<String>,
    /// Everything after %command%, kept verbatim. Without %command% Steam appends the whole string to the
    /// game's command line, so then it all lands here and `env` / `wrappers` are empty.
    pub args: String,
    pub has_command: bool,
}

/// Split on whitespace, keeping quoted parts together; quotes stay in the token.
fn tokens(s: &str) -> Vec<(usize, usize)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let start = i;
        let mut quote: Option<u8> = None;
        while i < b.len() {
            let c = b[i];
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None if c == b'"' || c == b'\'' => quote = Some(c),
                None if c.is_ascii_whitespace() => break,
                None => {}
            }
            i += 1;
        }
        out.push((start, i));
    }
    out
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

fn is_env_token(t: &str) -> Option<(String, String)> {
    let eq = t.find('=')?;
    let key = &t[..eq];
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || key.chars().next()?.is_ascii_digit() {
        return None;
    }
    Some((key.to_string(), unquote(&t[eq + 1..])))
}

pub fn parse(s: &str) -> LaunchOptions {
    let toks = tokens(s);
    let Some(cmd) = toks.iter().position(|&(a, b)| &s[a..b] == "%command%") else {
        return LaunchOptions { args: s.trim().to_string(), ..Default::default() };
    };
    let mut lo = LaunchOptions { has_command: true, ..Default::default() };
    let mut i = 0;
    while i < cmd {
        let (a, b) = toks[i];
        match is_env_token(&s[a..b]) {
            Some(kv) if lo.wrappers.is_empty() => lo.env.push(kv),
            _ => lo.wrappers.push(s[a..b].to_string()),
        }
        i += 1;
    }
    lo.args = s[toks[cmd].1..].trim().to_string();
    lo
}

fn quote_val(v: &str) -> String {
    if v.is_empty() || v.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'' || c == ';' || c == '&' || c == '|') {
        format!("\"{}\"", v.replace('"', "\\\""))
    } else {
        v.to_string()
    }
}

pub fn compose(lo: &LaunchOptions) -> String {
    if lo.env.is_empty() && lo.wrappers.is_empty() {
        return lo.args.clone();
    }
    let mut parts: Vec<String> = lo.env.iter().map(|(k, v)| format!("{k}={}", quote_val(v))).collect();
    parts.extend(lo.wrappers.iter().cloned());
    parts.push("%command%".into());
    if !lo.args.is_empty() {
        parts.push(lo.args.clone());
    }
    parts.join(" ")
}

impl LaunchOptions {
    /// After an edit with env vars or wrappers, the string needs %command% (old bare args move after it).
    pub fn ensure_command(&mut self) {
        if !self.has_command && (!self.env.is_empty() || !self.wrappers.is_empty()) {
            self.has_command = true;
        }
    }
    pub fn set_env(&mut self, key: &str, val: &str) {
        match self.env.iter_mut().find(|(k, _)| k == key) {
            Some(kv) => kv.1 = val.to_string(),
            None => self.env.push((key.to_string(), val.to_string())),
        }
        self.ensure_command();
    }
    pub fn remove_env(&mut self, key: &str) {
        self.env.retain(|(k, _)| k != key);
    }
    pub fn has_wrapper(&self, name: &str) -> bool {
        self.wrappers.iter().any(|w| w.rsplit('/').next() == Some(name))
    }
    /// Turn a simple wrapper (gamemoderun, mangohud) on or off. Added at the front of the wrapper list.
    pub fn set_wrapper(&mut self, name: &str, on: bool) {
        if on {
            if !self.has_wrapper(name) {
                self.wrappers.insert(0, name.to_string());
                self.ensure_command();
            }
        } else {
            self.wrappers.retain(|w| w.rsplit('/').next() != Some(name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain() {
        let lo = parse("PROTON_UPSCALER_UPGRADE=1 %command%");
        assert_eq!(lo.env, vec![("PROTON_UPSCALER_UPGRADE".into(), "1".into())]);
        assert!(lo.wrappers.is_empty() && lo.args.is_empty() && lo.has_command);
        assert_eq!(compose(&lo), "PROTON_UPSCALER_UPGRADE=1 %command%");
    }

    #[test]
    fn wrappers_and_args() {
        let lo = parse("A=1 B=\"x y\" gamemoderun mangohud %command% -dx12 -skipintro");
        assert_eq!(lo.env, vec![("A".into(), "1".into()), ("B".into(), "x y".into())]);
        assert_eq!(lo.wrappers, vec!["gamemoderun", "mangohud"]);
        assert_eq!(lo.args, "-dx12 -skipintro");
        assert_eq!(compose(&lo), "A=1 B=\"x y\" gamemoderun mangohud %command% -dx12 -skipintro");
    }

    #[test]
    fn env_after_wrapper_stays_wrapper_arg() {
        let lo = parse("gamescope -W 2560 -- env X=1 %command%");
        assert!(lo.env.is_empty());
        assert_eq!(lo.wrappers.join(" "), "gamescope -W 2560 -- env X=1");
    }

    #[test]
    fn bare_args() {
        let mut lo = parse("-novid -high");
        assert_eq!(lo.args, "-novid -high");
        assert_eq!(compose(&lo), "-novid -high");
        lo.set_env("DXVK_HUD", "fps");
        assert_eq!(compose(&lo), "DXVK_HUD=fps %command% -novid -high");
    }

    #[test]
    fn edits() {
        let mut lo = parse("gamemoderun %command%");
        lo.set_env("MANGOHUD", "1");
        lo.set_wrapper("gamemoderun", false);
        assert_eq!(compose(&lo), "MANGOHUD=1 %command%");
        lo.remove_env("MANGOHUD");
        assert_eq!(compose(&lo), "");
        lo.set_wrapper("gamemoderun", true);
        assert_eq!(compose(&lo), "gamemoderun %command%");
        assert_eq!(compose(&parse("")), "");
    }
}
