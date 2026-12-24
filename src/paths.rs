//! Locating the real Sublime Text helper and its data directory.

use anyhow::{Context, Result, bail};
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Default)]
pub struct Sublime {
    /// Requested major version (3 or 4).
    pub st: Option<u8>,
}

fn home() -> Option<PathBuf> {
    env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

impl Sublime {
    /// The real `subl`. This program has the same name, so it must skip itself.
    pub fn binary(&self) -> Result<PathBuf> {
        if let Some(p) = env::var_os("SUBL_BIN") {
            let p = PathBuf::from(p);
            if !p.is_file() {
                bail!("SUBL_BIN does not point to a file: {}", p.display());
            }
            if env::current_exe().is_ok_and(|me| same_file(&me, &p)) {
                bail!("SUBL_BIN points to this program; point it at Sublime's subl");
            }
            return Ok(p);
        }
        let exe = if cfg!(windows) { "subl.exe" } else { "subl" };
        let me = env::current_exe().ok();
        let mut dirs: Vec<PathBuf> = Vec::new();

        let majors: &[&str] = match self.st {
            Some(3) => &["Sublime Text 3"],
            Some(_) => &["Sublime Text"],
            None => &["Sublime Text", "Sublime Text 3"],
        };
        if cfg!(windows) {
            for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
                if let Some(root) = env::var_os(var) {
                    dirs.extend(majors.iter().map(|m| Path::new(&root).join(m)));
                }
            }
        } else if cfg!(target_os = "macos") {
            for m in majors {
                let app = format!("/Applications/{m}.app/Contents/SharedSupport/bin");
                if let Some(h) = home() {
                    dirs.push(h.join(app.trim_start_matches('/')));
                }
                dirs.push(app.into());
            }
        } else {
            dirs.push("/opt/sublime_text".into());
        }
        // PATH comes last when a version was requested, first otherwise.
        let path: Vec<PathBuf> = env::var_os("PATH")
            .map(|p| env::split_paths(&p).collect())
            .unwrap_or_default();
        if self.st.is_none() {
            dirs.splice(0..0, path);
        } else {
            dirs.extend(path);
        }

        dirs.into_iter()
            .map(|d| d.join(exe))
            .find(|c| c.is_file() && !me.as_ref().is_some_and(|m| same_file(m, c)))
            .context("Sublime Text's subl was not found; set SUBL_BIN to its full path")
    }

    pub fn command(&self) -> Result<Command> {
        Ok(Command::new(self.binary()?))
    }

    /// `subl --command 'name {json}'`
    pub fn run_command(&self, name: &str, args: Option<&serde_json::Value>) -> Result<()> {
        let line = match args {
            Some(a) => format!("{name} {a}"),
            None => name.to_string(),
        };
        let status = self.command()?.arg("--command").arg(&line).status()?;
        if !status.success() {
            bail!("subl --command '{line}' exited with {status}");
        }
        Ok(())
    }

    /// Directory containing Packages/, Installed Packages/ and so on.
    pub fn data_dir(&self) -> Result<PathBuf> {
        if let Some(p) = env::var_os("SUBL_DATA_DIR") {
            return Ok(p.into());
        }
        // Portable installs keep Data/ next to the executable.
        if let Ok(bin) = self.binary()
            && let Some(d) = bin.parent().map(|p| p.join("Data"))
            && d.join("Packages").is_dir()
        {
            return Ok(d);
        }
        let home = home().context("cannot determine the home directory")?;
        let (base, new, old) = if cfg!(windows) {
            let base = env::var_os("APPDATA")
                .map(PathBuf::from)
                .context("APPDATA is not set")?;
            (base, "Sublime Text", "Sublime Text 3")
        } else if cfg!(target_os = "macos") {
            (
                home.join("Library/Application Support"),
                "Sublime Text",
                "Sublime Text 3",
            )
        } else {
            (home.join(".config"), "sublime-text", "sublime-text-3")
        };
        Ok(match self.st {
            Some(3) => base.join(old),
            Some(_) => base.join(new),
            // ST4 upgraded from ST3 may still use the old directory.
            None if !base.join(new).is_dir() && base.join(old).is_dir() => base.join(old),
            None => base.join(new),
        })
    }

    pub fn user_dir(&self) -> Result<PathBuf> {
        Ok(self.data_dir()?.join("Packages").join("User"))
    }

    /// Read a file from the shipped `Default.sublime-package`.
    pub fn default_resource(&self, name: &str) -> Option<String> {
        let bin = self.binary().ok()?.canonicalize().ok()?;
        let dir = bin.parent()?;
        // macOS: Contents/SharedSupport/bin/subl -> Contents/MacOS/Packages
        [dir.join("Packages"), dir.join("../../MacOS/Packages")]
            .iter()
            .find_map(|p| read_zip(&p.join("Default.sublime-package"), name))
    }
}

pub fn read_zip(archive: &Path, name: &str) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive).ok()?).ok()?;
    let mut entry = zip.by_name(name).ok()?;
    let mut out = String::new();
    std::io::Read::read_to_string(&mut entry, &mut out).ok()?;
    Some(out)
}
