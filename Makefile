PREFIX  ?= $(HOME)/.local
BINDIR  ?= $(PREFIX)/bin
BIN     := ogit
TARGET  := target/release/$(BIN)

# Les hooks ogit sont-ils installés ? (core.hooksPath global pointe vers .../ogit/hooks)
HOOKS_INSTALLED = git config --global --get core.hooksPath 2>/dev/null | grep -q 'ogit/hooks$$'

.PHONY: all build install uninstall test clean check-path

all: build

build:
	cargo build --release

install: build
	install -Dm755 $(TARGET) $(BINDIR)/$(BIN)
	@echo "✓ $(BIN) installé dans $(BINDIR)/$(BIN)"
	@# Les hooks contiennent le chemin absolu du binaire : on les régénère s'ils sont installés.
	@if $(HOOKS_INSTALLED); then \
		$(BINDIR)/$(BIN) hooks install >/dev/null && echo "✓ Hooks git mis à jour vers $(BINDIR)/$(BIN)"; \
	fi
	@$(MAKE) --no-print-directory check-path

uninstall:
	@if $(HOOKS_INSTALLED) && [ -x $(BINDIR)/$(BIN) ]; then $(BINDIR)/$(BIN) hooks uninstall; fi
	rm -f $(BINDIR)/$(BIN)
	@echo "✓ $(BIN) désinstallé (config et tokens conservés : ~/.config/ogit, trousseau)"

check-path:
	@case ":$$PATH:" in \
		*":$(BINDIR):"*) ;; \
		*) echo "⚠ $(BINDIR) n'est pas dans ton PATH : ajoute 'export PATH=\"$(BINDIR):\$$PATH\"' à ton ~/.zshrc" ;; \
	esac

test:
	cargo test

clean:
	cargo clean
