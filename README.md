# openrun

Two small commands for the Linux terminal:

- **`open`** opens files, folders, URLs and programs in the background, like
  double-clicking them. Your terminal stays free.
- **`run`** runs them in the current terminal, so you see the output. It works as a
  smarter `./`.

Both use your xdg-open settings, and your own rules come first.

## Install

### Arch Linux

```sh
make pkg                     # build a pacman package from this checkout and install it
sudo pacman -R openrun       # remove it again
```

`make pkg` packs the committed state (`HEAD`), builds it with the `PKGBUILD` in
`target/pkg` and installs it with `makepkg -si`, so pacman owns the files in `/usr`.
The package version includes the commit (for example `0.1.0.r4.g1a2b3c4`), so running
`make pkg` again after new commits is an update. Uncommitted changes are not included.
Extra flags go to makepkg: `make pkg MAKEPKG_FLAGS=--nocheck`.

### Other systems

```sh
sudo make install PREFIX=/usr/local # system-wide
make install                        # only for your user, into ~/.local
```

`~/.local/bin` is the standard place for a user's own programs, so no root is needed.
Some shells (fish, for example) don't add it to `PATH` by default; `make install` warns
if it is missing. `make uninstall` (with the same `PREFIX`) removes it.

Each way installs `openrun`, the `open` and `run` commands, and shell completions for
fish, bash and zsh.

For zsh, add `~/.local/share/zsh/site-functions` to your `fpath` (user install only).
The zsh completions are untested.

fish has its own `open` function. The install adds a function that replaces it, so
`open` uses openrun.

## open

```sh
open                         # current folder in the file manager
open ~/Downloads             # a folder
open notes.txt               # a file, with its default app
open https://example.org     # a URL, in the default browser
open firefox --private-window
open setup.exe               # uses the app you set for .exe (e.g. wine)
open main.rs:42              # opens the file at line 42 in your editor
open gh:eppic/openrun        # an alias from the config
```

Everything after the target goes to the program unchanged.

| Flag | |
|---|---|
| `-a`, `--app APP` | Open with this app (a command or a desktop entry) |
| `-n`, `--dry-run` | Show what would start and why |
| `-r`, `--reveal` | Show the file selected in the file manager |
| `-t`, `--tab` | Run in a new terminal tab (experimental) |
| `-w`, `--window` | Run in a new terminal window (experimental) |
| `-m`, `--multi` | Every argument is its own target: `open -m "app --x" b.pdf` |
| `-` | Read targets from stdin: `fd -e pdf \| open -` |
| `-d`, `--default TYPE CMD` | Set the command for a type |
| `-u`, `--unset TYPE` | Remove it again |
| `-l`, `--list` | List your rules and the terminal in use |

If a program fails right after starting, `open` tells you. Use `run` to see its output.

## run

```sh
run build.sh --release       # like ./build.sh --release
run myprogram                # ./myprogram if it exists, otherwise from PATH
run script.py                # uses the #! line (or a run rule)
run game.exe                 # uses the command you set for .exe
run some/folder              # starts a shell in that folder (exit to return)
run some/folder make         # runs make inside that folder
```

`run` has `-a`, `-n`, `-d`, `-u` and `-l` too. Called with no target, it only prints a
warning.

## Rules

Set rules from the command line:

```sh
open -d .exe wine            # by extension
open -d 'image/*' loupe      # by mime type
open -d https: firefox       # by URL scheme
run -d .py python3           # rules for run
open -u .exe                 # remove a rule
```

They are saved in `~/.config/openrun/config.toml`, sorted by type. Your comments are
kept.

`openrun init` writes a commented example config. It only does this when there is no
config or the config is empty. `openrun init --force` replaces it and keeps a `.bak` copy.

A rule's command can use `{}` for the file or URL. Without `{}`, the file is added at
the end. Special values:

- `@terminal`: run the file itself in a new terminal window
- `@terminal CMD`: run CMD in a new terminal window
- `@exec`: run the file itself
- `@xdg`: use the xdg-open default

### Order

`open` uses:
1. your `[open.*]` rules
2. built-in handling of programs (no extension, `.AppImage`) and `.desktop` files
3. xdg-open's default app

`run` uses:
1. your `[run.*]` rules
2. programs and scripts
3. your `[open.*]` rules
4. xdg-open's default app

## Aliases

```toml
[alias]
yt = "https://www.youtube.com/results?search_query={}"
gh = "https://github.com/{raw}"
man = "@terminal man {}"
```

`open yt: lofi hip hop` searches YouTube. In URLs, `{}` is encoded (spaces, `&`, `#`,
umlauts …) and `{raw}` is inserted unchanged. Other aliases are commands. The text is
passed as one argument, without a shell.

Your shell handles `&`, `;`, `|` and `#` before openrun sees them. Use quotes:
`open "yt:rock & roll"`.

## Line numbers

`open file:42` and `open file:42:7` jump to the line in editors openrun knows (VS Code,
vim/neovim, nano, micro, helix, emacs, zed, sublime, kate, gedit …). Add others in the
config:

```toml
[editors.my-editor]
line = ["--goto", "{file}:{line}:{col}"]
```

## Terminals and tabs (experimental)

`open -w` runs the command in a new terminal window. `open -t` uses a new tab when the
terminal supports it, and a new window when it doesn't. Programs that need a terminal
(like `htop`) and `@terminal` rules also get a window. The window stays open until you
press Enter (`hold = false` turns this off).

openrun uses the terminal you are typing in. If there is none (for example when it is
started from a launcher), it uses `$OPENRUN_TERMINAL`, `terminal` in `[settings]`,
`$TERMINAL`, `xdg-terminal-exec`, or the first known terminal that is installed.
`$OPENRUN_TERMINAL` also overrides detection.

| Terminal | Tabs |
|---|---|
| kitty | yes (needs `allow_remote_control yes`) |
| wezterm | yes |
| ghostty | yes |
| konsole | yes |
| gnome-terminal | yes |
| ptyxis | yes |
| xfce4-terminal | yes |
| tilix | yes (as a session) |
| starch-console | yes (`--new-tab`, may change) |
| kgx, blackbox-terminal, cosmic-term, foot, alacritty | no, a window opens |

Each terminal is a small template, and you can change it or add your own:

```toml
[terminals.my-terminal]
detect = ["my-terminal"]                       # process names
window = ["my-terminal", "-e", "{cmd}"]
tab = ["my-terminal", "--new-tab", "-e", "{cmd}"]
```

`{cmd}` is the command with its arguments, `{cmd_str}` the same as one quoted string,
`{cwd}` the working directory.

## When a target is not found

openrun opens [fzf](https://github.com/junegunn/fzf) to pick a file, if it is installed.
Otherwise it suggests similar names. Turn this off with `fuzzy = false` in
`[settings]`.

## Completions

The install sets them up. To load them by hand:

```sh
openrun completions fish | source          # fish
source <(openrun completions bash)         # bash
source <(openrun completions zsh)          # zsh (untested)
```

They complete flags, files, programs, aliases, apps for `-a`, and types for `-d`. After a
program name they hand over to that program's own completions (`run git sta<Tab>`).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
