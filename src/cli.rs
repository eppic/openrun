//! Command line definitions for `open`, `run` and `openrun`.

use clap::{Args, Parser, Subcommand, ValueEnum};

const OPEN_EXAMPLES: &str = "\
Examples:
  open                          open the current folder in the file manager
  open ~/.config/openrun        open a folder
  open notes.txt                open a file with its default app
  open https://example.org      open a URL in the default browser
  open firefox --private-window start a program in the background
  open setup.exe                use the app set for .exe files (e.g. wine)
  open main.rs:42               open a file at line 42 in its editor
  open gh:eppic/openrun         use an alias from the config
  open -m \"app --x\" a.pdf       open several targets at once
  fd -e pdf | open -            open every line read from stdin
  open -d .exe wine             always open .exe files with wine
  open -t htop                  run in a new terminal tab (experimental)

Everything after the target is passed to the program unchanged.
Config: ~/.config/openrun/config.toml (write an example with `openrun init`)";

const RUN_EXAMPLES: &str = "\
Examples:
  run build.sh --release        run a script here, like ./build.sh --release
  run myprogram                 ./myprogram if it exists, else from PATH
  run script.py                 run with its #! interpreter (or a run rule)
  run game.exe                  use the command set for .exe files (e.g. wine)
  run some/folder               start a shell in that folder (exit to return)
  run some/folder make          run a command in that folder
  run -d .py python3            always run .py files with python3

Everything after the target is passed to the program unchanged.
Config: ~/.config/openrun/config.toml (write an example with `openrun init`)";

/// Options shared by `open` and `run`.
#[derive(Args, Debug, Default)]
pub struct Common {
    /// Use this app: a command (e.g. gimp) or a desktop entry (e.g. org.gnome.Loupe)
    #[arg(short = 'a', long, value_name = "APP")]
    pub app: Option<String>,

    /// Show what would be started and why, without starting it
    #[arg(short = 'n', long)]
    pub dry_run: bool,

    /// Set the command for a type: .ext, type/subtype (image/*) or scheme: (https:)
    #[arg(short = 'd', long = "default", num_args = 2, value_names = ["TYPE", "COMMAND"], allow_hyphen_values = true)]
    pub set_default: Option<Vec<String>>,

    /// Remove the command set for a type
    #[arg(short = 'u', long, value_name = "TYPE")]
    pub unset: Option<String>,

    /// List the rules from the config and the terminal in use
    #[arg(short = 'l', long)]
    pub list: bool,
}

#[derive(Parser, Debug)]
#[command(
    name = "open",
    version,
    about = "Open files, folders, URLs and programs in the background",
    after_help = OPEN_EXAMPLES
)]
pub struct OpenCli {
    #[command(flatten)]
    pub common: Common,

    /// Show a file selected in the file manager
    #[arg(short = 'r', long)]
    pub reveal: bool,

    /// Run in a new tab of the terminal (experimental; falls back to a window)
    #[arg(short = 't', long, conflicts_with = "window")]
    pub tab: bool,

    /// Run in a new terminal window (experimental)
    #[arg(short = 'w', long)]
    pub window: bool,

    /// Treat every argument as its own target ("prog --flag" works too)
    #[arg(short = 'm', long)]
    pub multi: bool,

    /// What to open, followed by arguments for the program. Use - to read targets from stdin
    #[arg(
        value_name = "TARGET",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    pub target: Vec<String>,
}

#[derive(Parser, Debug)]
#[command(
    name = "run",
    version,
    about = "Run programs, scripts and files in this terminal (a smarter ./)",
    after_help = RUN_EXAMPLES
)]
pub struct RunCli {
    #[command(flatten)]
    pub common: Common,

    /// What to run, followed by arguments for the program
    #[arg(
        value_name = "TARGET",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    pub target: Vec<String>,
}

#[derive(Parser, Debug)]
#[command(
    name = "openrun",
    version,
    about = "open and run: a better xdg-open and ./ for the terminal"
)]
pub struct OpenrunCli {
    #[command(subcommand)]
    pub command: OpenrunCommand,
}

#[derive(Subcommand, Debug)]
pub enum OpenrunCommand {
    /// Same as the `open` command (see `open --help`)
    #[command(disable_help_flag = true)]
    Open {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Same as the `run` command (see `run --help`)
    #[command(disable_help_flag = true)]
    Run {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Write a commented example config (only if there is none yet)
    Init {
        /// Replace an existing config (a .bak copy is kept)
        #[arg(long)]
        force: bool,
    },
    /// Print a shell completion script
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
    /// Used by the completion scripts
    #[command(name = "__complete", hide = true)]
    Complete {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        words: Vec<String>,
    },
}

#[derive(ValueEnum, Clone, Copy, Debug)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
    /// fish function that replaces fish's built-in `open`
    FishOpen,
}
