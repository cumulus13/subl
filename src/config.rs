//! Read and write Sublime settings files.

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

use crate::keys::{self, KeysCmd};
use crate::paths::Sublime;
use crate::{jsonc, ui};

#[derive(Subcommand, Debug)]
pub enum ConfigCmd {
    /// Set a setting. VALUE is JSON; anything else is stored as a string
    Set {
        key: String,
        #[arg(allow_hyphen_values = true)]
        value: String,
        /// Store VALUE as a string even if it looks like JSON
        #[arg(long)]
        string: bool,
    },
    /// Print a setting (user value, else Sublime's default)
    Get { key: String },
    /// Remove a user setting, restoring the default
    Unset { key: String },
    /// Print the settings file path
    Path,
    /// Show settings in color
    Show {
        /// Include Sublime's defaults
        #[arg(short, long)]
        all: bool,
        /// Only keys containing this text
        filter: Option<String>,
    },
    /// Manage keyboard shortcuts
    #[command(subcommand)]
    Keys(KeysCmd),
}

pub fn read(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// Validate, back up and replace the file.
pub fn write(path: &Path, content: &str) -> Result<()> {
    jsonc::parse(content).context("refusing to write invalid JSON")?;
    // Write through symlinks (dotfile setups).
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let name = path
        .file_name()
        .context("invalid path")?
        .to_string_lossy()
        .into_owned();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    if path.exists() {
        fs::copy(&path, path.with_file_name(format!("{name}.bak")))?;
    }
    let tmp = path.with_file_name(format!("{name}.tmp{}", std::process::id()));
    fs::write(&tmp, content)?;
    fs::rename(&tmp, &path).with_context(|| format!("cannot replace {}", path.display()))
}

pub fn settings_path(st: &Sublime, file: &str) -> Result<PathBuf> {
    if file.contains(['/', '\\']) {
        bail!("--file takes a file name, not a path");
    }
    let name = if file.ends_with(".sublime-settings") {
        file.to_string()
    } else {
        format!("{file}.sublime-settings")
    };
    Ok(st.user_dir()?.join(name))
}

fn load_object(text: &str, origin: &str) -> Result<serde_json::Map<String, Value>> {
    match jsonc::parse(text).with_context(|| format!("invalid JSON in {origin}"))? {
        Value::Object(o) => Ok(o),
        Value::Null => Ok(Default::default()),
        _ => bail!("{origin} is not a JSON object"),
    }
}

fn defaults(st: &Sublime, path: &Path) -> serde_json::Map<String, Value> {
    path.file_name()
        .and_then(|n| st.default_resource(&n.to_string_lossy()))
        .and_then(|t| load_object(&t, "defaults").ok())
        .unwrap_or_default()
}

pub fn run(st: &Sublime, file: &str, cmd: ConfigCmd) -> Result<()> {
    if let ConfigCmd::Keys(k) = cmd {
        return keys::run(st, k);
    }
    let path = settings_path(st, file)?;
    let text = read(&path)?;
    let origin = path.display().to_string();
    match cmd {
        ConfigCmd::Set { key, value, string } => {
            let value = match serde_json::from_str(&value) {
                Ok(v) if !string => v,
                _ => Value::String(value),
            };
            load_object(&text, &origin)?;
            write(&path, &jsonc::set_key(&text, &key, &value)?)?;
            ui::ok(format!("{key} = {}", serde_json::to_string(&value)?));
        }
        ConfigCmd::Get { key } => {
            let user = load_object(&text, &origin)?;
            let value = user
                .get(&key)
                .cloned()
                .or_else(|| defaults(st, &path).remove(&key))
                .with_context(|| format!("'{key}' is not set and has no known default"))?;
            println!("{}", serde_json::to_string_pretty(&value)?);
        }
        ConfigCmd::Unset { key } => {
            load_object(&text, &origin)?;
            let new = jsonc::unset_key(&text, &key)?
                .with_context(|| format!("'{key}' is not set in {origin}"))?;
            write(&path, &new)?;
            ui::ok(format!("removed {key}"));
        }
        ConfigCmd::Path => println!("{origin}"),
        ConfigCmd::Show { all, filter } => {
            let user = load_object(&text, &origin)?;
            let mut merged = if all {
                defaults(st, &path)
            } else {
                Default::default()
            };
            if all && merged.is_empty() {
                ui::warn("no defaults found for this file in Default.sublime-package");
            }
            merged.extend(user.clone());
            anstream::println!("{}", ui::paint(ui::DIM, &origin));
            let needle = filter.unwrap_or_default().to_lowercase();
            for (k, v) in merged
                .iter()
                .filter(|(k, _)| k.to_lowercase().contains(&needle))
            {
                let tag = if all && !user.contains_key(k) {
                    ui::paint(ui::DIM, "  (default)")
                } else {
                    String::new()
                };
                anstream::println!("{}: {}{tag}", ui::paint(ui::CYAN, k), ui::json(v));
            }
        }
        ConfigCmd::Keys(_) => unreachable!("handled above"),
    }
    Ok(())
}
