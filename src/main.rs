//! subl: a smart wrapper around the Sublime Text command line helper.
//! Author: Hadi Cahyadi <cumulus13@gmail.com>

mod cli;
mod config;
mod gen_project;
mod jsonc;
mod keys;
mod packages;
mod paths;
mod resolve;
mod ui;

use std::process::ExitCode;

fn main() -> ExitCode {
    match cli::run() {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            anstream::eprintln!("{} {e:#}", ui::paint(ui::RED, "error:"));
            ExitCode::FAILURE
        }
    }
}
