#!/usr/bin/env bash
# Install sonyctl-app for the current user:
#   1. cargo install the GUI binary to ~/.cargo/bin/sonyctl-app
#   2. drop the .desktop file into ~/.local/share/applications/
#   3. refresh the desktop database so GNOME's Activities search finds it
#
# Reversible with packaging/uninstall.sh.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APPS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"

echo "→ cargo install sonyctl-app from $REPO_ROOT"
cargo install --path "$REPO_ROOT/crates/sonyctl-app" --locked

echo "→ install desktop entry to $APPS_DIR"
mkdir -p "$APPS_DIR"
install -m 0644 "$REPO_ROOT/packaging/sonyctl-app.desktop" \
    "$APPS_DIR/sonyctl-app.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
    echo "→ update-desktop-database"
    update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
fi

echo
echo "Installed. Press Super and search for 'sonyctl' or 'sony' to launch."
