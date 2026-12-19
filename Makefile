# Installs for the current user by default (~/.local).
# System-wide: sudo make install PREFIX=/usr
PREFIX ?= $(HOME)/.local
DESTDIR ?=
BINDIR ?= $(PREFIX)/bin
DATADIR ?= $(PREFIX)/share
FISH_COMPLETIONS ?= $(DATADIR)/fish/vendor_completions.d
FISH_FUNCTIONS ?= $(DATADIR)/fish/vendor_functions.d
BASH_COMPLETIONS ?= $(DATADIR)/bash-completion/completions
ZSH_COMPLETIONS ?= $(DATADIR)/zsh/site-functions

BIN := target/release/openrun

.PHONY: all build test install install-files check-path uninstall clean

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

clean:
	cargo clean
