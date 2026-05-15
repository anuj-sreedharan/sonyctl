#!/usr/bin/env bash
# Reverse of install.sh.
set -euo pipefail

APPS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"

echo "→ remove desktop entry"
rm -f "$APPS_DIR/sonyctl-app.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
fi

echo "→ cargo uninstall sonyctl-app"
cargo uninstall sonyctl-app || true

echo "Uninstalled."
