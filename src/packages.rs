//! Package Control integration and the command palette.

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};
use walkdir::WalkDir;

use crate::config::{read, settings_path, write};
use crate::paths::Sublime;
use crate::{jsonc, ui};

const PC: &str = "Package Control";

#[derive(Subcommand, Debug)]
pub enum PkgCmd {
    /// Install packages (Sublime Text must be running)
    Install {
        #[arg(required = true)]
        names: Vec<String>,
        /// Seconds to wait for confirmation (0 = do not wait)
        #[arg(long, default_value_t = 60)]
        timeout: u64,
    },
    /// Remove packages (archives are moved to a backup directory)
    Remove {
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// List installed packages
    List,
    /// Disable packages
    Disable {
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Re-enable packages
    Enable {
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Install Package Control itself
    Bootstrap,
}

#[derive(Subcommand, Debug)]
pub enum PaletteCmd {
    /// Open the Command Palette (Ctrl+Shift+P), optionally pre-filled
    Open { text: Vec<String> },
    /// List palette entries in the terminal
    List { filter: Option<String> },
    /// Run a palette entry by its exact caption
    Run { caption: Vec<String> },
}

fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        bail!("invalid package name: '{name}'");
    }
    Ok(())
}

fn installed(data: &Path, name: &str) -> bool {
    data.join("Installed Packages")
        .join(format!("{name}.sublime-package"))
        .is_file()
        || data.join("Packages").join(name).is_dir()
}

fn list(data: &Path) -> BTreeSet<String> {
    let entries = |d: PathBuf| fs::read_dir(d).into_iter().flatten().filter_map(Result::ok);
    let mut out: BTreeSet<String> = entries(data.join("Installed Packages"))
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.strip_suffix(".sublime-package").map(String::from)
        })
        .collect();
    out.extend(
        entries(data.join("Packages"))
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n != "User"),
    );
    out
}

/// Add or remove names in a string array setting.
fn edit_list(path: &Path, key: &str, names: &[String], add: bool) -> Result<()> {
    let text = read(path)?;
    let current =
        jsonc::parse(&text).with_context(|| format!("invalid JSON in {}", path.display()))?;
    let mut list: Vec<String> = current[key]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let before = list.clone();
    if add {
        for n in names {
            if !list.contains(n) {
                list.push(n.clone());
            }
        }
    } else {
        list.retain(|x| !names.contains(x));
    }
    if list != before {
        write(path, &jsonc::set_key(&text, key, &json!(list))?)?;
    }
    Ok(())
}

pub fn run(st: &Sublime, cmd: PkgCmd) -> Result<()> {
    let data = st.data_dir()?;
    match cmd {
        PkgCmd::Bootstrap => {
            if installed(&data, PC) {
                ui::ok("Package Control is already installed");
            } else {
                st.run_command("install_package_control", None)?;
                ui::ok("requested Package Control installation (Sublime Text must be running)");
            }
        }
        PkgCmd::Install { names, timeout } => {
            names.iter().try_for_each(|n| check_name(n))?;
            if !installed(&data, PC) {
                bail!("Package Control is missing; run `subl pkg bootstrap` first");
            }
            st.run_command(
                "advanced_install_package",
                Some(&json!({"packages": names.join(",")})),
            )?;
            // --command returns immediately, so watch the disk for the result.
            let deadline = Instant::now() + Duration::from_secs(timeout);
            let mut pending = names;
            while timeout > 0 && !pending.is_empty() {
                pending.retain(|n| {
                    let done = installed(&data, n);
                    if done {
                        ui::ok(format!("installed {n}"));
                    }
                    !done
                });
                if Instant::now() >= deadline {
                    break;
                }
                sleep(Duration::from_millis(500));
            }
            if timeout > 0 && !pending.is_empty() {
                bail!(
                    "not confirmed after {timeout}s: {}. Is Sublime Text running and the name exact? Check its console",
                    pending.join(", ")
                );
            }
        }
        PkgCmd::Remove { names } => {
            names.iter().try_for_each(|n| check_name(n))?;
            if let Some(n) = names.iter().find(|n| !installed(&data, n)) {
                bail!("not installed: {n}");
            }
            edit_list(&settings_path(st, PC)?, "installed_packages", &names, false)?;
            let backup = data.join("Backup").join("subl");
            fs::create_dir_all(&backup)?;
            for n in &names {
                let file = format!("{n}.sublime-package");
                let archive = data.join("Installed Packages").join(&file);
                if archive.is_file() {
                    fs::rename(&archive, backup.join(&file))?;
                }
                let dir = data.join("Packages").join(n);
                if dir.is_dir() {
                    fs::rename(&dir, backup.join(n)).with_context(|| {
                        format!("cannot move {} (old backup present?)", dir.display())
                    })?;
                }
                ui::ok(format!("removed {n} (backup: {})", backup.display()));
            }
        }
        PkgCmd::List => {
            let off = jsonc::parse(&read(&settings_path(st, "Preferences")?)?)?;
            for n in list(&data) {
                let disabled = off["ignored_packages"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|v| v == n.as_str()));
                let tag = if disabled {
                    ui::paint(ui::YELLOW, "  (disabled)")
                } else {
                    String::new()
                };
                anstream::println!("{n}{tag}");
            }
        }
        PkgCmd::Disable { names } => {
            edit_list(
                &settings_path(st, "Preferences")?,
                "ignored_packages",
                &names,
                true,
            )?;
            ui::ok(format!("disabled {}", names.join(", ")));
        }
        PkgCmd::Enable { names } => {
            edit_list(
                &settings_path(st, "Preferences")?,
                "ignored_packages",
                &names,
                false,
            )?;
            ui::ok(format!("enabled {}", names.join(", ")));
        }
    }
    Ok(())
}

/// Caption -> (command, args), from packed, unpacked and default packages.
fn entries(st: &Sublime) -> Result<BTreeMap<String, (String, Option<Value>)>> {
    let data = st.data_dir()?;
    let mut texts = Vec::new();
    texts.extend(st.default_resource("Default.sublime-commands"));
    if let Ok(dir) = fs::read_dir(data.join("Installed Packages")) {
        for e in dir.filter_map(Result::ok) {
            let Ok(file) = fs::File::open(e.path()) else {
                continue;
            };
            let Ok(mut zip) = zip::ZipArchive::new(file) else {
                continue;
            };
            let names: Vec<String> = zip
                .file_names()
                .filter(|n| n.ends_with(".sublime-commands"))
                .map(String::from)
                .collect();
            for n in names {
                let mut s = String::new();
                if let Ok(mut f) = zip.by_name(&n)
                    && std::io::Read::read_to_string(&mut f, &mut s).is_ok()
                {
                    texts.push(s);
                }
            }
        }
    }
    for e in WalkDir::new(data.join("Packages"))
        .max_depth(3)
        .into_iter()
        .filter_map(Result::ok)
    {
        if e.path()
            .extension()
            .is_some_and(|x| x == "sublime-commands")
        {
            texts.extend(fs::read_to_string(e.path()));
        }
    }
    let mut out = BTreeMap::new();
    for t in texts {
        let Ok(Value::Array(items)) = jsonc::parse(&t) else {
            continue;
        };
        for i in items {
            if let (Some(cap), Some(cmd)) = (i["caption"].as_str(), i["command"].as_str()) {
                out.insert(cap.to_string(), (cmd.to_string(), i.get("args").cloned()));
            }
        }
    }
    Ok(out)
}

pub fn palette(st: &Sublime, cmd: PaletteCmd) -> Result<()> {
    match cmd {
        PaletteCmd::Open { text } => {
            let mut args = json!({"overlay": "command_palette"});
            if !text.is_empty() {
                args["text"] = json!(text.join(" "));
            }
            st.run_command("show_overlay", Some(&args))?;
        }
        PaletteCmd::List { filter } => {
            let needle = filter.unwrap_or_default().to_lowercase();
            for (cap, (command, _)) in entries(st)? {
                if cap.to_lowercase().contains(&needle) || command.contains(&needle) {
                    anstream::println!(
                        "{}  {}",
                        ui::paint(ui::CYAN, cap),
                        ui::paint(ui::DIM, command)
                    );
                }
            }
        }
        PaletteCmd::Run { caption } => {
            let wanted = caption.join(" ");
            let (_, (command, args)) = entries(st)?
                .into_iter()
                .find(|(c, _)| c.eq_ignore_ascii_case(&wanted))
                .with_context(|| format!("no palette entry '{wanted}'; try `subl palette list`"))?;
            st.run_command(&command, args.as_ref())?;
        }
    }
    Ok(())
}
