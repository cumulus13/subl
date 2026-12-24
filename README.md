# subl

A smart command line for Sublime Text 3 and 4, written in Rust. It wraps Sublime's own `subl`
helper and adds recursive file search, settings and shortcut editing, package management,
Command Palette access and a project generator.

## Install

```sh
cargo install subl
```

This program is also called `subl`. It skips itself when looking for Sublime's helper, but its
directory (`~/.cargo/bin`) must come **before** Sublime's directory in `PATH`. On Windows the
system `PATH` is searched before the user `PATH`, so check with `where subl`.
Run `subl doctor` to see what was detected.

## Open files

```sh
subl main.rs                 # exists: open it. Otherwise search recursively
subl 'src/*ma*.rs'           # glob
subl 're:^test_.*\.py$'      # regex (or --regex)
subl lib.rs:40:5             # line and column
subl --all '*.toml'          # open every match
subl --first mod.rs          # no prompt
subl --new notes.txt         # never search
subl -n -w file              # Sublime's own flags
git diff | subl -            # stdin
subl -X --flag file          # pass any other flag through
subl --print main.rs         # show the command without running it
```

Several matches open a picker: `1,3-5`, `a` (all), `n` (new file), `q`, or text to filter.
Without a terminal, several matches are an error unless `--first` or `--all` is given.
Hidden entries, `.git`, `target`, `node_modules` and virtualenvs are skipped
(`--hidden`, `--no-exclude`, `--exclude NAME`, `--depth N`).
Quote patterns so your shell does not expand them.

## Projects

```sh
subl gen                     # .sublime-project, .sublime-workspace, .gitignore
subl gen -p ../app -n app --force --open
subl gen --dry-run -i '*.log'
```

## Settings

```sh
subl config set font_size 12
subl config set rulers '[80, 100]'
subl config get theme
subl config unset font_size
subl config show --all font
subl config path
subl config -f Python set tab_size 4     # any .sublime-settings file
```

## Shortcuts

```sh
subl config keys set ctrl+alt+p show_overlay --args '{"overlay":"command_palette"}'
subl config keys set 'ctrl+k, ctrl+t' title_case
subl config keys get ctrl+shift+p
subl config keys unset ctrl+alt+p
subl config keys show --all
subl config keys path
```

Edits keep your comments. The previous file is saved as `*.bak`.

## Packages

Package Control's `advanced_install_package` command does the installing, so Sublime Text must be running.

```sh
subl pkg bootstrap
subl pkg install LSP,LSP-pyright     # or: subl pkg install LSP LSP-pyright
subl pkg list
subl pkg disable Vintage
subl pkg enable Vintage
subl pkg remove SomePackage          # moved to <data>/Backup/subl
```

## Command Palette

```sh
subl palette open                    # Ctrl+Shift+P
subl palette open "install"          # pre-filled
subl palette list wrap
subl palette run "Word Wrap: Toggle"
subl run show_overlay '{"overlay":"goto"}'
```

`palette run` uses only captions that have one; entries created at runtime by plugins are not listed.
Window commands need a running Sublime Text.

## Environment

| Variable        | Meaning                              |
|-----------------|--------------------------------------|
| `SUBL_BIN`      | Full path of Sublime's `subl`        |
| `SUBL_DATA_DIR` | Data directory (contains `Packages`) |
| `NO_COLOR`      | Disable colors                       |

`--st 3` or `--st 4` picks a version. `subl completions powershell` prints shell completions.

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)