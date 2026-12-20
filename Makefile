# Arch Linux: make pkg builds a pacman package from HEAD and installs it.
# Other systems: sudo make install PREFIX=/usr/local
# Only for the current user: make install (into ~/.local)
PREFIX ?= $(HOME)/.local
DESTDIR ?=
BINDIR ?= $(PREFIX)/bin
DATADIR ?= $(PREFIX)/share
FISH_COMPLETIONS ?= $(DATADIR)/fish/vendor_completions.d
FISH_FUNCTIONS ?= $(DATADIR)/fish/vendor_functions.d
BASH_COMPLETIONS ?= $(DATADIR)/bash-completion/completions
ZSH_COMPLETIONS ?= $(DATADIR)/zsh/site-functions

BIN := target/release/openrun

# Package version for make pkg: the Cargo version plus the commit, so pacman
# sees every new commit as an update (for example 0.1.0.r3.gd6a76fa).
PKGDIR := target/pkg
VERSION = $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
PKGVER = $(VERSION).r$(shell git rev-list --count HEAD).g$(shell git rev-parse --short HEAD)

.PHONY: all build test install install-files check-path uninstall pkg clean

all: build

build:
	cargo build --release --locked

test:
	cargo test --locked

install: build install-files check-path

# Installs an existing build without building (used by the PKGBUILD).
install-files:
	install -Dm755 $(BIN) $(DESTDIR)$(BINDIR)/openrun
	ln -sf openrun $(DESTDIR)$(BINDIR)/open
	ln -sf openrun $(DESTDIR)$(BINDIR)/run
	install -d $(DESTDIR)$(FISH_COMPLETIONS) $(DESTDIR)$(FISH_FUNCTIONS) \
		$(DESTDIR)$(BASH_COMPLETIONS) $(DESTDIR)$(ZSH_COMPLETIONS)
	for name in openrun open run; do \
		$(BIN) completions fish > $(DESTDIR)$(FISH_COMPLETIONS)/$$name.fish; \
	done
	$(BIN) completions fish-open > $(DESTDIR)$(FISH_FUNCTIONS)/open.fish
	$(BIN) completions bash > $(DESTDIR)$(BASH_COMPLETIONS)/openrun
	ln -sf openrun $(DESTDIR)$(BASH_COMPLETIONS)/open
	ln -sf openrun $(DESTDIR)$(BASH_COMPLETIONS)/run
	$(BIN) completions zsh > $(DESTDIR)$(ZSH_COMPLETIONS)/_openrun

# Warns if the install directory is not in PATH (for example ~/.local/bin in fish).
check-path:
	@case ":$$PATH:" in \
		*":$(BINDIR):"*|*":$(BINDIR)/:"*) ;; \
		*) echo ""; \
		   echo "warning: $(BINDIR) is not in your PATH, so open, run and openrun won't be found."; \
		   echo "  fish:     fish_add_path $(BINDIR)"; \
		   echo "  bash/zsh: add  export PATH=\"$(BINDIR):\$$PATH\"  to ~/.bashrc or ~/.zshrc"; \
		   echo "Then open a new shell." ;; \
	esac

uninstall:
	rm -f $(DESTDIR)$(BINDIR)/openrun $(DESTDIR)$(BINDIR)/open $(DESTDIR)$(BINDIR)/run
	rm -f $(DESTDIR)$(FISH_COMPLETIONS)/openrun.fish $(DESTDIR)$(FISH_COMPLETIONS)/open.fish \
		$(DESTDIR)$(FISH_COMPLETIONS)/run.fish $(DESTDIR)$(FISH_FUNCTIONS)/open.fish
	rm -f $(DESTDIR)$(BASH_COMPLETIONS)/openrun $(DESTDIR)$(BASH_COMPLETIONS)/open \
		$(DESTDIR)$(BASH_COMPLETIONS)/run
	rm -f $(DESTDIR)$(ZSH_COMPLETIONS)/_openrun

# Builds a pacman package from the committed state (HEAD) and installs it with
# makepkg -si. It builds in target/pkg, so makepkg's src/ does not clash with ours.
pkg:
	@if [ -n "$$(git status --porcelain)" ]; then \
		echo "note: uncommitted changes are not in the package, only HEAD is."; \
	fi
	rm -rf $(PKGDIR)
	mkdir -p $(PKGDIR)
	git archive --prefix=openrun-$(PKGVER)/ -o $(PKGDIR)/openrun-$(PKGVER).tar.gz HEAD
	sed 's/^pkgver=.*/pkgver=$(PKGVER)/' PKGBUILD > $(PKGDIR)/PKGBUILD
	cd $(PKGDIR) && makepkg -si $(MAKEPKG_FLAGS)

clean:
	cargo clean
