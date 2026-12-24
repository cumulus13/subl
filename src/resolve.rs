//! Turn file arguments (names, globs, regexes) into real paths.

use anyhow::{Result, bail};
use globset::GlobBuilder;
use regex::{Regex, RegexBuilder};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

use crate::ui;

const EXCLUDES: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "target",
    "node_modules",
    "__pycache__",
    ".venv",
    "venv",
];
const LIMIT: usize = 1000;

#[derive(Debug, Clone)]
pub struct Options {
    pub regex: bool,
    pub first: bool,
    pub all: bool,
    pub new: bool,
    pub hidden: bool,
    pub no_exclude: bool,
    pub exclude: Vec<String>,
    pub depth: usize,
}

enum Matcher {
    /// Exact file name or trailing path, ignoring case.
    Name(String),
    Glob(globset::GlobMatcher),
    Regex(Regex),
}

/// Split a `:line[:column]` suffix off an argument.
pub fn split_position(arg: &str) -> (&str, &str) {
    let mut cut = arg.len();
    for _ in 0..2 {
        match arg[..cut].rfind(':') {
            Some(p)
                if p > 0 && p + 1 < cut && arg[p + 1..cut].bytes().all(|b| b.is_ascii_digit()) =>
            {
                cut = p
            }
            _ => break,
        }
    }
    arg.split_at(cut)
}

fn has_meta(s: &str) -> bool {
    s.contains(['*', '?', '[', '{'])
}

/// Split a glob into its literal directory prefix and the pattern below it.
fn split_root(pattern: &str) -> (PathBuf, String) {
    let parts: Vec<Component> = Path::new(pattern).components().collect();
    let literal = parts
        .iter()
        .take(parts.len().saturating_sub(1))
        .take_while(|c| !has_meta(&c.as_os_str().to_string_lossy()))
        .count();
    let root: PathBuf = parts[..literal].iter().collect();
    let rest: Vec<_> = parts[literal..]
        .iter()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let rest = rest.join("/");
    if root.as_os_str().is_empty() {
        (".".into(), rest)
    } else if root.is_dir() {
        (root, rest)
    } else {
        (".".into(), pattern.replace('\\', "/"))
    }
}

fn walk(
    root: &Path,
    opts: &Options,
    mut keep: impl FnMut(&str, &str, bool) -> bool,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let entries = WalkDir::new(root)
        .max_depth(opts.depth)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            if opts.exclude.iter().any(|x| x == name.as_ref()) {
                return false;
            }
            if !opts.no_exclude && e.file_type().is_dir() && EXCLUDES.contains(&name.as_ref()) {
                return false;
            }
            opts.hidden || !name.starts_with('.')
        });
    for entry in entries.filter_map(Result::ok).filter(|e| e.depth() > 0) {
        let rel = entry.path().strip_prefix(root).unwrap_or(entry.path());
        let rel = rel.to_string_lossy().replace('\\', "/");
        let name = entry.file_name().to_string_lossy();
        if keep(&name, &rel, entry.file_type().is_dir()) {
            out.push(
                entry
                    .path()
                    .strip_prefix(".")
                    .unwrap_or(entry.path())
                    .to_path_buf(),
            );
            if out.len() >= LIMIT {
                ui::warn(format!("stopped after {LIMIT} matches; narrow the pattern"));
                break;
            }
        }
    }
    out
}

fn search(matcher: &Matcher, root: &Path, opts: &Options) -> Vec<PathBuf> {
    walk(root, opts, |name, rel, is_dir| match matcher {
        Matcher::Name(n) => {
            let rel = rel.to_lowercase();
            rel == *n || rel.ends_with(&format!("/{n}"))
        }
        _ if is_dir => false,
        Matcher::Glob(g) => g.is_match(rel),
        Matcher::Regex(r) => r.is_match(name) || r.is_match(rel),
    })
}

/// Resolve one argument into zero or more arguments for Sublime.
pub fn resolve(arg: &str, opts: &Options) -> Result<Vec<String>> {
    if arg == "-" || opts.new {
        return Ok(vec![arg.into()]);
    }
    let (body, position) = split_position(arg);
    let with_pos = |p: &Path| format!("{}{position}", p.display());
    let (body, forced_regex) = match body.strip_prefix("re:") {
        Some(r) => (r, true),
        None => (body, opts.regex),
    };
    if !forced_regex && Path::new(body).exists() {
        return Ok(vec![arg.into()]);
    }

    let mut root = PathBuf::from(".");
    let is_pattern = forced_regex || has_meta(body);
    let matcher = if forced_regex {
        Matcher::Regex(RegexBuilder::new(body).case_insensitive(true).build()?)
    } else if has_meta(body) {
        let (r, rest) = split_root(body);
        root = r;
        let glob = GlobBuilder::new(&format!("**/{rest}"))
            .literal_separator(true)
            .case_insensitive(true)
            .build()?;
        Matcher::Glob(glob.compile_matcher())
    } else {
        Matcher::Name(body.replace('\\', "/").to_lowercase())
    };

    let mut found = search(&matcher, &root, opts);
    let interactive = io::stdin().is_terminal() && io::stderr().is_terminal();
    let mut partial = false;
    if found.is_empty() && !is_pattern {
        // Partial matches are only suggestions, so only offer them to a human.
        if interactive && !body.contains(['/', '\\']) {
            let needle = body.to_lowercase();
            found = walk(&root, opts, |name, _, dir| {
                !dir && name.to_lowercase().contains(&needle)
            });
            partial = !found.is_empty();
        }
        if !partial {
            return Ok(vec![arg.into()]); // let Sublime create it
        }
    }

    match found.len() {
        0 => bail!("no file matches '{body}'"),
        1 if !partial => {
            anstream::eprintln!("{} {}", ui::paint(ui::DIM, "found:"), found[0].display());
            Ok(vec![with_pos(&found[0])])
        }
        _ if opts.all && !partial => Ok(found.iter().map(|p| with_pos(p)).collect()),
        _ if opts.first => Ok(vec![with_pos(&found[0])]),
        _ if interactive => {
            let creatable = (!is_pattern).then_some(arg);
            pick(body, &found, creatable, &mut io::stdin().lock()).map(|sel| match sel {
                Selection::New => vec![arg.into()],
                Selection::Files(f) => f.iter().map(|p| with_pos(p)).collect(),
            })
        }
        n => {
            for p in &found {
                eprintln!("  {}", p.display());
            }
            bail!("'{body}' matches {n} files; use --first or --all")
        }
    }
}

enum Selection {
    New,
    Files(Vec<PathBuf>),
}

/// Parse "1,3-5" into zero-based indexes.
fn parse_selection(input: &str, len: usize) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    for part in input.split([',', ' ']).filter(|s| !s.is_empty()) {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let (a, b): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
        if a == 0 || b > len || a > b {
            return None;
        }
        out.extend(a - 1..b);
    }
    (!out.is_empty()).then_some(out)
}

fn pick(
    query: &str,
    all: &[PathBuf],
    creatable: Option<&str>,
    input: &mut impl BufRead,
) -> Result<Selection> {
    let mut shown: Vec<&PathBuf> = all.iter().collect();
    loop {
        anstream::eprintln!("{}", ui::paint(ui::CYAN, format!("Matches for '{query}':")));
        for (i, p) in shown.iter().enumerate() {
            anstream::eprintln!(
                "  {} {}",
                ui::paint(ui::YELLOW, format!("{:>3})", i + 1)),
                p.display()
            );
        }
        let new = if creatable.is_some() {
            ", n=new file"
        } else {
            ""
        };
        anstream::eprint!("Select (1,3-5, a=all{new}, q=quit, text=filter): ");
        io::stderr().flush()?;
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            bail!("selection cancelled");
        }
        match line.trim() {
            "q" => bail!("selection cancelled"),
            "a" => return Ok(Selection::Files(shown.into_iter().cloned().collect())),
            "n" if creatable.is_some() => return Ok(Selection::New),
            "" => shown = all.iter().collect(),
            s => {
                if let Some(sel) = parse_selection(s, shown.len()) {
                    return Ok(Selection::Files(
                        sel.iter().map(|&i| shown[i].clone()).collect(),
                    ));
                }
                let needle = s.to_lowercase();
                let filtered: Vec<&PathBuf> = shown
                    .iter()
                    .copied()
                    .filter(|p| p.to_string_lossy().to_lowercase().contains(&needle))
                    .collect();
                if filtered.is_empty() {
                    ui::warn(format!("nothing matches '{s}'"));
                } else {
                    shown = filtered;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions() {
        assert_eq!(split_position("a.rs:3:4"), ("a.rs", ":3:4"));
        assert_eq!(split_position("C:\\x\\a.rs:3"), ("C:\\x\\a.rs", ":3"));
        assert_eq!(split_position("a:b"), ("a:b", ""));
    }

    #[test]
    fn selections() {
        assert_eq!(parse_selection("1,3-4", 4), Some(vec![0, 2, 3]));
        assert_eq!(parse_selection("5", 4), None);
        assert_eq!(parse_selection("0", 4), None);
        assert_eq!(parse_selection("main", 4), None);
    }
}
