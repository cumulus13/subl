//! Sublime's JSON dialect (comments, trailing commas), with edits that keep
//! the user's comments and layout intact.

use anyhow::{Result, bail};
use serde_json::Value;

/// Position of one object member or array item inside the source text.
#[derive(Debug, Clone)]
pub struct Span {
    pub key: Option<String>,
    pub start: usize,
    pub value: usize,
    pub end: usize,
}

/// Skip whitespace and comments.
fn skip_trivia(b: &[u8], mut i: usize) -> usize {
    loop {
        match (b.get(i), b.get(i + 1)) {
            (Some(c), _) if c.is_ascii_whitespace() => i += 1,
            (Some(b'/'), Some(b'/')) => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            (Some(b'/'), Some(b'*')) => {
                i += 2;
                while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                    i += 1;
                }
                i = (i + 2).min(b.len());
            }
            _ => return i,
        }
    }
}

/// End (exclusive) of the string starting at `i`.
fn skip_string(b: &[u8], mut i: usize) -> Result<usize> {
    i += 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Ok(i + 1),
            _ => i += 1,
        }
    }
    bail!("unterminated string")
}

fn skip_value(b: &[u8], mut i: usize) -> Result<usize> {
    match b.get(i) {
        Some(b'"') => skip_string(b, i),
        Some(b'{' | b'[') => {
            let mut depth = 0usize;
            while i < b.len() {
                match b[i] {
                    b'"' => {
                        i = skip_string(b, i)?;
                        continue;
                    }
                    b'/' if matches!(b.get(i + 1), Some(b'/' | b'*')) => {
                        i = skip_trivia(b, i);
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Ok(i + 1);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            bail!("unbalanced brackets")
        }
        Some(_) => {
            while i < b.len() && !b",}]/ \t\r\n".contains(&b[i]) {
                i += 1;
            }
            Ok(i)
        }
        None => bail!("unexpected end of file"),
    }
}

/// Convert to strict JSON: drop comments and trailing commas.
pub fn strip(src: &str) -> Result<String> {
    let b = src.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            let end = skip_string(b, i)?.min(b.len());
            out.extend_from_slice(&b[i..end]);
            i = end;
        } else if b[i] == b'/' && matches!(b.get(i + 1), Some(b'/' | b'*')) {
            i = skip_trivia(b, i);
            out.push(b' ');
        } else if b[i] == b',' && matches!(b.get(skip_trivia(b, i + 1)), Some(b'}' | b']')) {
            i += 1;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Ok(String::from_utf8(out)?)
}

pub fn parse(src: &str) -> Result<Value> {
    let clean = strip(src.trim_start_matches('\u{feff}'))?;
    if clean.trim().is_empty() {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_str(&clean)?)
}

/// Members of the root object, or items of the root array, plus the offset of
/// the closing bracket.
pub fn spans(src: &str, open: u8) -> Result<(Vec<Span>, usize)> {
    let b = src.as_bytes();
    let bom = if src.starts_with('\u{feff}') { 3 } else { 0 };
    let mut i = skip_trivia(b, bom);
    if b.get(i) != Some(&open) {
        bail!("expected the file to start with '{}'", open as char);
    }
    let close = if open == b'{' { b'}' } else { b']' };
    let mut out = Vec::new();
    i += 1;
    loop {
        i = skip_trivia(b, i);
        match b.get(i) {
            Some(c) if *c == close => return Ok((out, i)),
            Some(b',') => {
                i += 1;
                continue;
            }
            None => bail!("missing closing '{}'", close as char),
            _ => {}
        }
        let start = i;
        let mut key = None;
        if open == b'{' {
            let key_end = skip_value(b, i)?;
            key = Some(serde_json::from_str::<String>(&src[i..key_end])?);
            i = skip_trivia(b, key_end);
            if b.get(i) != Some(&b':') {
                bail!("expected ':' after key");
            }
            i = skip_trivia(b, i + 1);
        }
        let end = skip_value(b, i)?;
        out.push(Span {
            key,
            start,
            value: i,
            end,
        });
        i = end;
    }
}

/// Append `text` as a new last element before the closing bracket.
fn append(src: &str, items: &[Span], close: usize, text: &str) -> String {
    let mut out = src.to_string();
    let mut close = close;
    if let Some(last) = items.last() {
        let next = skip_trivia(src.as_bytes(), last.end);
        if src.as_bytes().get(next) != Some(&b',') {
            out.insert(last.end, ',');
            close += 1;
        }
    }
    let eol = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let lead = if out[..close].ends_with('\n') {
        ""
    } else {
        eol
    };
    out.insert_str(close, &format!("{lead}\t{text},{eol}"));
    out
}

fn remove(src: &str, span: &Span) -> String {
    let b = src.as_bytes();
    let mut end = span.end;
    let next = skip_trivia(b, end);
    if b.get(next) == Some(&b',') {
        end = next + 1;
    }
    let mut start = span.start;
    let line = src[..start].rfind('\n').map_or(0, |p| p + 1);
    if src[line..start].trim().is_empty() {
        start = line;
        let rest = &src[end..];
        let blank = rest.len() - rest.trim_start_matches([' ', '\t', '\r']).len();
        if rest[blank..].starts_with('\n') {
            end += blank + 1;
        }
    }
    format!("{}{}", &src[..start], &src[end..])
}

pub fn set_key(src: &str, key: &str, value: &Value) -> Result<String> {
    let src = if src.trim().is_empty() { "{\n}\n" } else { src };
    let (items, close) = spans(src, b'{')?;
    let rendered = serde_json::to_string(value)?;
    // Sublime uses the last duplicate, so edit that one.
    if let Some(s) = items.iter().rev().find(|s| s.key.as_deref() == Some(key)) {
        return Ok(format!("{}{rendered}{}", &src[..s.value], &src[s.end..]));
    }
    let member = format!("{}: {rendered}", serde_json::to_string(key)?);
    Ok(append(src, &items, close, &member))
}

pub fn unset_key(src: &str, key: &str) -> Result<Option<String>> {
    let mut out = src.to_string();
    let mut found = false;
    loop {
        let (items, _) = spans(&out, b'{')?;
        match items.iter().find(|s| s.key.as_deref() == Some(key)) {
            Some(s) => out = remove(&out, s),
            None => return Ok(found.then_some(out)),
        }
        found = true;
    }
}

pub fn push_item(src: &str, value: &Value) -> Result<String> {
    let src = if src.trim().is_empty() { "[\n]\n" } else { src };
    let (items, close) = spans(src, b'[')?;
    Ok(append(src, &items, close, &serde_json::to_string(value)?))
}

/// Remove every root array item for which `matches` returns true.
pub fn remove_items(src: &str, matches: impl Fn(&Value) -> bool) -> Result<(String, usize)> {
    let mut out = src.to_string();
    let mut count = 0;
    loop {
        let (items, _) = spans(&out, b'[')?;
        let hit = items
            .iter()
            .find(|s| parse(&out[s.start..s.end]).is_ok_and(|v| matches(&v)));
        match hit {
            Some(s) => out = remove(&out, s),
            None => return Ok((out, count)),
        }
        count += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SRC: &str = "// head\n{\n\t\"a\": 1, // keep\n\t\"s\": \"x//y,}\"\n\t/* tail */\n}\n";

    #[test]
    fn set_keeps_comments_and_strings() {
        let out = set_key(SRC, "a", &json!(2)).unwrap();
        assert!(out.contains("// head") && out.contains("\"a\": 2, // keep"));
        let out = set_key(&out, "new", &json!(true)).unwrap();
        let v = parse(&out).unwrap();
        assert_eq!((&v["new"], &v["s"]), (&json!(true), &json!("x//y,}")));
        assert!(out.contains("/* tail */"));
    }

    #[test]
    fn unset_and_empty_input() {
        let out = unset_key(SRC, "a").unwrap().unwrap();
        assert!(parse(&out).unwrap().get("a").is_none());
        assert!(unset_key(SRC, "zz").unwrap().is_none());
        assert_eq!(
            parse(&set_key("", "k", &json!(1)).unwrap()).unwrap()["k"],
            1
        );
    }

    #[test]
    fn array_edits() {
        let s = push_item("", &json!({"n": 1})).unwrap();
        let s = push_item(&s, &json!({"n": 2})).unwrap();
        let (s, n) = remove_items(&s, |v| v["n"] == 1).unwrap();
        assert_eq!((n, parse(&s).unwrap()), (1, json!([{"n": 2}])));
    }
}
