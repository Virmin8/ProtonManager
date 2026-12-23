//! Minimal text-VDF (Valve KeyValues) reader that keeps byte positions, so a value can be changed
//! in place without rewriting the rest of Steam's file (which holds things we must never touch).

use anyhow::{Result, anyhow, bail};

#[derive(Debug, Clone)]
pub struct Entry {
    pub key: String,
    /// Byte offset of the start of the line the key is on.
    pub line_start: usize,
    pub value: Val,
    /// Byte offset just past the value (past the closing brace for a block).
    pub end: usize,
}

#[derive(Debug, Clone)]
pub enum Val {
    /// A string value; start..end covers the text between the quotes.
    Str { text: String, start: usize, end: usize },
    /// A block; open is the offset of '{', close the offset of the matching '}'.
    Block { entries: Vec<Entry>, open: usize, close: usize },
}

impl Entry {
    pub fn str(&self) -> Option<&str> {
        match &self.value {
            Val::Str { text, .. } => Some(text),
            _ => None,
        }
    }
    pub fn children(&self) -> &[Entry] {
        match &self.value {
            Val::Block { entries, .. } => entries,
            _ => &[],
        }
    }
    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.children().iter().find(|e| e.key.eq_ignore_ascii_case(key))
    }
}

struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
}

enum Tok {
    Str(String, usize, usize),
    Open(usize),
    Close(usize),
    Eof,
}

impl<'a> Lexer<'a> {
    fn skip(&mut self) {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"//") {
                while self.i < self.s.len() && self.s[self.i] != b'\n' {
                    self.i += 1;
                }
                continue;
            }
            break;
        }
    }

    fn next(&mut self) -> Result<Tok> {
        self.skip();
        if self.i >= self.s.len() {
            return Ok(Tok::Eof);
        }
        let c = self.s[self.i];
        match c {
            b'{' => {
                self.i += 1;
                Ok(Tok::Open(self.i - 1))
            }
            b'}' => {
                self.i += 1;
                Ok(Tok::Close(self.i - 1))
            }
            b'"' => {
                let start = self.i + 1;
                let mut j = start;
                let mut out = Vec::new();
                while j < self.s.len() && self.s[j] != b'"' {
                    if self.s[j] == b'\\' && j + 1 < self.s.len() {
                        match self.s[j + 1] {
                            b'"' => out.push(b'"'),
                            b'\\' => out.push(b'\\'),
                            b'n' => out.push(b'\n'),
                            b't' => out.push(b'\t'),
                            other => {
                                out.push(b'\\');
                                out.push(other)
                            }
                        }
                        j += 2;
                        continue;
                    }
                    out.push(self.s[j]);
                    j += 1;
                }
                if j >= self.s.len() {
                    bail!("unterminated string at byte {}", self.i);
                }
                self.i = j + 1;
                Ok(Tok::Str(String::from_utf8_lossy(&out).into_owned(), start, j))
            }
            _ => {
                // unquoted token
                let start = self.i;
                while self.i < self.s.len() && !self.s[self.i].is_ascii_whitespace() && !b"{}\"".contains(&self.s[self.i]) {
                    self.i += 1;
                }
                Ok(Tok::Str(String::from_utf8_lossy(&self.s[start..self.i]).into_owned(), start, self.i))
            }
        }
    }
}

fn line_start(s: &[u8], at: usize) -> usize {
    let mut i = at;
    while i > 0 && s[i - 1] != b'\n' {
        i -= 1;
    }
    i
}

fn parse_entries(lx: &mut Lexer, closing: bool) -> Result<(Vec<Entry>, usize)> {
    let mut out = Vec::new();
    loop {
        match lx.next()? {
            Tok::Eof => {
                if closing {
                    bail!("unexpected end of file");
                }
                return Ok((out, lx.s.len()));
            }
            Tok::Close(at) => {
                if !closing {
                    bail!("unexpected '}}' at byte {at}");
                }
                return Ok((out, at));
            }
            Tok::Open(at) => bail!("unexpected '{{' at byte {at}"),
            Tok::Str(key, kstart, _) => {
                let ls = line_start(lx.s, kstart.saturating_sub(1));
                match lx.next()? {
                    Tok::Str(text, start, end) => {
                        // a conditional like [$WIN32] may follow; skip it
                        out.push(Entry { key, line_start: ls, value: Val::Str { text, start, end }, end: end + 1 });
                    }
                    Tok::Open(open) => {
                        let (entries, close) = parse_entries(lx, true)?;
                        out.push(Entry { key, line_start: ls, value: Val::Block { entries, open, close }, end: close + 1 });
                    }
                    _ => bail!("key {key:?} has no value"),
                }
            }
        }
    }
}

pub fn parse(text: &str) -> Result<Vec<Entry>> {
    let mut lx = Lexer { s: text.as_bytes(), i: 0 };
    Ok(parse_entries(&mut lx, false)?.0)
}

/// Find an entry by a path of keys (case-insensitive), starting from the top level.
pub fn find<'a>(top: &'a [Entry], path: &[&str]) -> Option<&'a Entry> {
    let first = path.first()?;
    let mut cur = top.iter().find(|e| e.key.eq_ignore_ascii_case(first))?;
    for k in &path[1..] {
        cur = cur.get(k)?;
    }
    Some(cur)
}

pub fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Indentation (leading tabs/spaces) of the line holding `at`.
fn indent_at(text: &str, at: usize) -> String {
    let ls = line_start(text.as_bytes(), at);
    text[ls..].chars().take_while(|c| *c == '\t' || *c == ' ').collect()
}

/// Set a string value at `path`, creating missing blocks/keys under the deepest existing one.
/// Returns the new text.
pub fn set_str(text: &str, path: &[&str], value: &str) -> Result<String> {
    let top = parse(text)?;
    // deepest existing prefix
    let mut depth = 0;
    let mut cur: Option<&Entry> = None;
    for (i, part) in path.iter().enumerate() {
        let next = match cur {
            None => top.iter().find(|e| e.key.eq_ignore_ascii_case(part)),
            Some(e) => e.get(part),
        };
        match next {
            Some(n) => {
                cur = Some(n);
                depth = i + 1;
            }
            None => break,
        }
    }
    if depth == path.len() {
        let e = cur.unwrap();
        return match &e.value {
            Val::Str { start, end, .. } => Ok(format!("{}{}{}", &text[..*start], escape(value), &text[*end..])),
            Val::Block { .. } => Err(anyhow!("{} is a block, not a value", path.join("/"))),
        };
    }
    let parent = cur.ok_or_else(|| anyhow!("{} not found", path[0]))?;
    let (close, parent_indent) = match &parent.value {
        Val::Block { close, .. } => (*close, indent_at(text, parent.line_start)),
        Val::Str { .. } => bail!("{} is a value, not a block", path[..depth].join("/")),
    };
    // build the missing tail
    let mut ind = format!("{parent_indent}\t");
    let rest = &path[depth..];
    let mut add = String::new();
    for (i, k) in rest.iter().enumerate() {
        if i == rest.len() - 1 {
            add.push_str(&format!("{ind}\"{}\"\t\t\"{}\"\n", escape(k), escape(value)));
        } else {
            add.push_str(&format!("{ind}\"{}\"\n{ind}{{\n", escape(k)));
            ind.push('\t');
        }
    }
    for _ in 0..rest.len() - 1 {
        ind.pop();
        add.push_str(&format!("{ind}}}\n"));
    }
    let insert_at = line_start(text.as_bytes(), close);
    Ok(format!("{}{}{}", &text[..insert_at], add, &text[insert_at..]))
}

/// Remove the entry at `path` (a value or a whole block) with its line(s). No-op when absent.
pub fn remove(text: &str, path: &[&str]) -> Result<String> {
    let top = parse(text)?;
    let Some(e) = find(&top, path) else { return Ok(text.to_string()) };
    let mut end = e.end;
    let b = text.as_bytes();
    while end < b.len() && (b[end] == b' ' || b[end] == b'\t') {
        end += 1;
    }
    if end < b.len() && b[end] == b'\n' {
        end += 1;
    }
    Ok(format!("{}{}", &text[..e.line_start], &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: &str =
        "\"Root\"\n{\n\t\"apps\"\n\t{\n\t\t\"10\"\n\t\t{\n\t\t\t\"LaunchOptions\"\t\t\"A=\\\"x y\\\" %command%\"\n\t\t}\n\t}\n\t\"other\"\t\t\"keep\"\n}\n";

    #[test]
    fn reads_and_unescapes() {
        let top = parse(T).unwrap();
        assert_eq!(find(&top, &["root", "apps", "10", "launchoptions"]).unwrap().str(), Some("A=\"x y\" %command%"));
    }

    #[test]
    fn replaces_in_place() {
        let t = set_str(T, &["Root", "apps", "10", "LaunchOptions"], "B=1 %command%").unwrap();
        assert!(t.contains("\"LaunchOptions\"\t\t\"B=1 %command%\""));
        assert!(t.contains("\"other\"\t\t\"keep\""));
    }

    #[test]
    fn creates_missing() {
        let t = set_str(T, &["Root", "apps", "20", "LaunchOptions"], "C=1 %command%").unwrap();
        let top = parse(&t).unwrap();
        assert_eq!(find(&top, &["Root", "apps", "20", "LaunchOptions"]).unwrap().str(), Some("C=1 %command%"));
        assert_eq!(find(&top, &["Root", "apps", "10", "LaunchOptions"]).unwrap().str(), Some("A=\"x y\" %command%"));
        assert!(t.contains("\t\t\"20\"\n\t\t{\n\t\t\t\"LaunchOptions\"\t\t\"C=1 %command%\"\n\t\t}\n"));
    }

    #[test]
    fn removes() {
        let t = remove(T, &["Root", "apps", "10", "LaunchOptions"]).unwrap();
        assert!(!t.contains("LaunchOptions"));
        assert!(parse(&t).is_ok());
        let t = remove(T, &["Root", "apps", "10"]).unwrap();
        assert_eq!(t, "\"Root\"\n{\n\t\"apps\"\n\t{\n\t}\n\t\"other\"\t\t\"keep\"\n}\n");
    }
}
