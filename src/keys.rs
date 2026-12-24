//! Keyboard shortcuts in the user's platform keymap.

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use serde_json::{Map, Value, json};

use crate::config::{read, write};
use crate::paths::Sublime;
use crate::{jsonc, ui};

#[derive(Subcommand, Debug)]
pub enum KeysCmd {
    /// Bind a shortcut: keys set ctrl+alt+x COMMAND (chords: "ctrl+k, ctrl+x")
    Set {
        keys: String,
        command: String,
        /// Command arguments as a JSON object
        #[arg(long)]
        args: Option<String>,
        /// Context conditions as a JSON array
        #[arg(long)]
        context: Option<String>,
    },
    /// Show what a shortcut is bound to
    Get { keys: String },
    /// Remove user bindings for a shortcut
    Unset { keys: String },
    /// Print the user keymap path
    Path,
    /// List shortcuts in color
    Show {
        /// Include Sublime's defaults
        #[arg(short, long)]
        all: bool,
        /// Only lines containing this text
        filter: Option<String>,
    },
}

fn keymap_name() -> &'static str {
    if cfg!(windows) {
        "Default (Windows).sublime-keymap"
    } else if cfg!(target_os = "macos") {
        "Default (OSX).sublime-keymap"
    } else {
        "Default (Linux).sublime-keymap"
    }
}

/// Canonical form of one key press, so "Shift+Ctrl+P" equals "ctrl+shift+p".
fn normalize(press: &str) -> String {
    let p = press.trim().to_lowercase();
    let (mods, key) = if p == "+" {
        ("", "+")
    } else if let Some(m) = p.strip_suffix("++") {
        (m, "+")
    } else {
        p.rsplit_once('+').unwrap_or(("", p.as_str()))
    };
    let mut mods: Vec<&str> = mods.split('+').filter(|s| !s.is_empty()).collect();
    mods.sort_by_key(|m| {
        ["ctrl", "primary", "super", "alt", "shift"]
            .iter()
            .position(|x| x == m)
    });
    mods.push(key);
    mods.join("+")
}

fn chord(keys: &str) -> Vec<String> {
    let parts: Vec<&str> = if keys.trim() == "," || keys.ends_with("+,") {
        vec![keys]
    } else {
        keys.split(", ").collect()
    };
    parts.into_iter().map(normalize).collect()
}

fn binding_chord(b: &Value) -> Vec<String> {
    b["keys"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).map(normalize).collect())
        .unwrap_or_default()
}

fn bindings(text: &str) -> Result<Vec<Value>> {
    match jsonc::parse(text).context("invalid keymap JSON")? {
        Value::Array(a) => Ok(a),
        Value::Null => Ok(Vec::new()),
        _ => bail!("keymap is not a JSON array"),
    }
}

fn line(b: &Value, default: bool) -> String {
    let extra = |k: &str| match b.get(k) {
        Some(v) => format!("  {}={}", k, ui::json(v)),
        None => String::new(),
    };
    format!(
        "{}  {}{}{}{}",
        ui::paint(ui::YELLOW, format!("{:<28}", binding_chord(b).join(", "))),
        ui::paint(ui::CYAN, b["command"].as_str().unwrap_or("?")),
        extra("args"),
        extra("context"),
        if default {
            ui::paint(ui::DIM, "  (default)")
        } else {
            String::new()
        },
    )
}

pub fn run(st: &Sublime, cmd: KeysCmd) -> Result<()> {
    let path = st.user_dir()?.join(keymap_name());
    let text = read(&path)?;
    let user = || bindings(&text);
    let defaults = || {
        st.default_resource(keymap_name())
            .and_then(|t| bindings(&t).ok())
            .unwrap_or_default()
    };
    match cmd {
        KeysCmd::Set {
            keys,
            command,
            args,
            context,
        } => {
            let mut b = Map::new();
            b.insert("keys".into(), json!(chord(&keys)));
            b.insert("command".into(), json!(command));
            if let Some(a) = args {
                let a: Value = serde_json::from_str(&a).context("--args is not valid JSON")?;
                if !a.is_object() {
                    bail!("--args must be a JSON object");
                }
                b.insert("args".into(), a);
            }
            let context: Option<Value> = context
                .map(|c| serde_json::from_str(&c).context("--context is not valid JSON"))
                .transpose()?;
            if let Some(c) = &context {
                if !c.is_array() {
                    bail!("--context must be a JSON array");
                }
                b.insert("context".into(), c.clone());
            }
            user()?;
            // Replace only the binding with the same keys and context.
            let wanted = chord(&keys);
            let base = if text.trim().is_empty() {
                "[\n]\n"
            } else {
                &text
            };
            let (cleaned, replaced) = jsonc::remove_items(base, |v| {
                binding_chord(v) == wanted && v.get("context") == context.as_ref()
            })?;
            write(&path, &jsonc::push_item(&cleaned, &Value::Object(b))?)?;
            ui::ok(format!(
                "{} -> {command}{}",
                wanted.join(", "),
                if replaced > 0 { " (replaced)" } else { "" }
            ));
        }
        KeysCmd::Get { keys } => {
            let wanted = chord(&keys);
            let mut found = 0;
            for (list, default) in [(user()?, false), (defaults(), true)] {
                for b in list.iter().filter(|b| binding_chord(b) == wanted) {
                    anstream::println!("{}", line(b, default));
                    found += 1;
                }
            }
            if found == 0 {
                bail!("no binding for '{}'", wanted.join(", "));
            }
        }
        KeysCmd::Unset { keys } => {
            let wanted = chord(&keys);
            user()?;
            if text.trim().is_empty() {
                bail!("the user keymap is empty");
            }
            let (new, n) = jsonc::remove_items(&text, |v| binding_chord(v) == wanted)?;
            if n == 0 {
                bail!("no user binding for '{}'", wanted.join(", "));
            }
            write(&path, &new)?;
            ui::ok(format!("removed {n} binding(s) for {}", wanted.join(", ")));
        }
        KeysCmd::Path => println!("{}", path.display()),
        KeysCmd::Show { all, filter } => {
            let needle = filter.unwrap_or_default().to_lowercase();
            let mut lists = vec![(user()?, false)];
            if all {
                lists.push((defaults(), true));
            }
            anstream::println!("{}", ui::paint(ui::DIM, path.display()));
            for (list, default) in lists {
                for b in &list {
                    if b.to_string().to_lowercase().contains(&needle) {
                        anstream::println!("{}", line(b, default));
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes() {
        assert_eq!(normalize("Shift+Ctrl+P"), "ctrl+shift+p");
        assert_eq!(normalize("ctrl++"), "ctrl++");
        assert_eq!(chord("ctrl+k, ctrl+b"), ["ctrl+k", "ctrl+b"]);
        assert_eq!(chord("ctrl+,"), ["ctrl+,"]);
    }
}
