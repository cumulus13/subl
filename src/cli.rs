use anyhow::{Result, bail};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use clap_color_help::default_styles;
use clap_version_flag::colorful_version;
use std::process::Command;

use crate::config::{self, ConfigCmd};
use crate::gen_project::{self, GenArgs};
use crate::packages::{self, PaletteCmd, PkgCmd};
use crate::paths::Sublime;
use crate::resolve::{self, Options};
use crate::ui;

#[derive(Parser, Debug)]
#[command(
    name = "subl",
    about = "Smart Sublime Text (ST3/ST4) command line",
    disable_version_flag = true,
    styles = default_styles(),
    after_help = "FILE may be a path, name, glob ('src/*ma*.rs') or regex (re:^ma.*\\.rs$), with :line[:col].\n\
                  A file named like a subcommand: subl -- config   or   subl ./config"
)]
struct Cli {
    #[command(flatten)]
    open: OpenArgs,
    /// Sublime Text major version to target
    #[arg(long, global = true, value_parser = clap::value_parser!(u8).range(3..=4))]
    st: Option<u8>,
    /// Color output
    #[arg(long, global = true, value_enum, default_value_t = Color::Auto)]
    color: Color,
    /// Show version information
    #[arg(short = 'V', long)]
    version: bool,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Color {
    Auto,
    Always,
    Never,
}

#[derive(clap::Args, Debug, Default)]
struct OpenArgs {
    /// Files, folders, patterns, or - for stdin
    files: Vec<String>,

    /// Load the given project (name or pattern allowed)
    #[arg(long)]
    project: Option<String>,
    /// Run a Sublime command, e.g. 'show_overlay {"overlay":"goto"}'
    #[arg(long)]
    command: Option<String>,
    /// Open a new window
    #[arg(short, long)]
    new_window: bool,
    /// Only open a new window if the application is already open
    #[arg(long)]
    launch_or_new_window: bool,
    /// Add folders to the current window
    #[arg(short, long)]
    add: bool,
    /// Wait for the files to be closed
    #[arg(short, long)]
    wait: bool,
    /// Don't activate the application
    #[arg(short, long)]
    background: bool,
    /// Keep the application activated after closing the file (platform dependent)
    #[arg(short, long)]
    stay: bool,
    /// Launch in a clean sandboxed environment
    #[arg(long)]
    safe_mode: bool,
    /// Sublime's own --help
    #[arg(long)]
    subl_help: bool,
    /// Sublime's own --version
    #[arg(long)]
    subl_version: bool,
    /// Pass any other argument to Sublime (repeatable)
    #[arg(short = 'X', long = "pass", allow_hyphen_values = true)]
    pass: Vec<String>,

    /// Treat every FILE as a regular expression
    #[arg(short, long, help_heading = "Search")]
    regex: bool,
    /// Take the first match without asking
    #[arg(long, help_heading = "Search", conflicts_with = "all")]
    first: bool,
    /// Open all matches without asking
    #[arg(long, help_heading = "Search")]
    all: bool,
    /// Never search; pass names through as new files
    #[arg(long, help_heading = "Search")]
    new: bool,
    /// Search hidden files and directories
    #[arg(long, help_heading = "Search")]
    hidden: bool,
    /// Also search target, node_modules, .git and similar
    #[arg(long, help_heading = "Search")]
    no_exclude: bool,
    /// Skip files or directories with this name (repeatable)
    #[arg(long, help_heading = "Search")]
    exclude: Vec<String>,
    /// Maximum search depth
    #[arg(long, default_value_t = 12, help_heading = "Search")]
    depth: usize,
    /// Print the command that would run
    #[arg(long, help_heading = "Search")]
    print: bool,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Open files (same as giving them without a subcommand)
    Open(OpenArgs),
    /// Generate .sublime-project, .sublime-workspace and .gitignore
    Gen(GenArgs),
    /// Settings and shortcuts
    Config {
        /// Settings file in Packages/User
        #[arg(short, long, default_value = "Preferences", global = true)]
        file: String,
        #[command(subcommand)]
        cmd: ConfigCmd,
    },
    /// Manage packages through Package Control
    #[command(subcommand)]
    Pkg(PkgCmd),
    /// Command Palette (Ctrl+Shift+P)
    #[command(subcommand)]
    Palette(PaletteCmd),
    /// Run any Sublime command
    Run {
        name: String,
        /// Arguments as a JSON object
        args: Option<String>,
    },
    /// Show what was detected
    Doctor,
    /// Print shell completions
    Completions { shell: clap_complete::Shell },
}

fn open(st: &Sublime, a: OpenArgs) -> Result<u8> {
    let opts = Options {
        regex: a.regex,
        first: a.first,
        all: a.all,
        new: a.new,
        hidden: a.hidden,
        no_exclude: a.no_exclude,
        exclude: a.exclude,
        depth: a.depth,
    };
    let mut args: Vec<String> = Vec::new();
    for (on, flag) in [
        (a.new_window, "--new-window"),
        (a.launch_or_new_window, "--launch-or-new-window"),
        (a.add, "--add"),
        (a.wait, "--wait"),
        (a.background, "--background"),
        (a.stay, "--stay"),
        (a.safe_mode, "--safe-mode"),
        (a.subl_help, "--help"),
        (a.subl_version, "--version"),
    ] {
        if on {
            args.push(flag.into());
        }
    }
    if let Some(p) = a.project {
        let found = resolve::resolve(
            &p,
            &Options {
                all: false,
                new: false,
                ..opts.clone()
            },
        )?;
        if found.len() != 1 {
            bail!("--project needs exactly one file");
        }
        args.extend(["--project".into(), found[0].clone()]);
    }
    if let Some(c) = a.command {
        args.extend(["--command".into(), c]);
    }
    args.extend(a.pass);

    let mut files = Vec::new();
    for f in &a.files {
        files.extend(resolve::resolve(f, &opts)?);
    }
    if files.iter().any(|f| f.len() > 1 && f.starts_with('-')) {
        args.push("--".into());
    }
    args.extend(files);

    if a.print {
        let shown: Vec<String> = args.iter().map(|x| format!("{x:?}")).collect();
        println!("{} {}", st.binary()?.display(), shown.join(" "));
        return Ok(0);
    }
    // stdio is inherited, so `subl -` and `subl - >out` work.
    let status = Command::new(st.binary()?).args(&args).status()?;
    Ok(status.code().map_or(1, |c| c.clamp(0, 255) as u8))
}

fn doctor(st: &Sublime) -> Result<()> {
    match st.binary() {
        Ok(bin) => {
            ui::ok(format!("subl: {}", bin.display()));
            let out = Command::new(&bin).arg("--version").output()?;
            ui::ok(format!(
                "version: {}",
                String::from_utf8_lossy(&out.stdout).trim()
            ));
        }
        Err(e) => ui::warn(e),
    }
    let data = st.data_dir()?;
    let state = if data.is_dir() {
        ""
    } else {
        " (does not exist)"
    };
    ui::ok(format!("data dir: {}{state}", data.display()));
    let pc = data.join("Installed Packages/Package Control.sublime-package");
    ui::ok(format!(
        "Package Control: {}",
        if pc.is_file() {
            "installed"
        } else {
            "not found"
        }
    ));
    Ok(())
}

pub fn run() -> Result<u8> {
    let cli = Cli::parse();
    match cli.color {
        Color::Always => anstream::ColorChoice::Always.write_global(),
        Color::Never => anstream::ColorChoice::Never.write_global(),
        Color::Auto => {}
    }
    if cli.version {
        colorful_version!().print_and_exit();
    }
    let st = Sublime { st: cli.st };
    let Some(cmd) = cli.cmd else {
        return open(&st, cli.open);
    };
    let o = &cli.open;
    if !o.files.is_empty()
        || o.new_window
        || o.wait
        || o.add
        || o.background
        || o.project.is_some()
        || o.command.is_some()
    {
        bail!(
            "open options cannot precede a subcommand; to open a file with that name use `subl -- NAME`"
        );
    }
    match cmd {
        Cmd::Open(a) => return open(&st, a),
        Cmd::Gen(a) => gen_project::run(&st, a)?,
        Cmd::Config { file, cmd } => config::run(&st, &file, cmd)?,
        Cmd::Pkg(c) => packages::run(&st, c)?,
        Cmd::Palette(c) => packages::palette(&st, c)?,
        Cmd::Run { name, args } => {
            let args = args.map(|a| serde_json::from_str(&a)).transpose()?;
            st.run_command(&name, args.as_ref())?;
        }
        Cmd::Doctor => doctor(&st)?,
        Cmd::Completions { shell } => {
            clap_complete::generate(shell, &mut Cli::command(), "subl", &mut std::io::stdout());
        }
    }
    Ok(0)
}
