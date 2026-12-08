#!/usr/bin/env bash
# Install for the current user: macOS app bundle + CLI, or Linux desktop app.
# Reversible with packaging/uninstall.sh.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
case "$(uname -s)" in
    Darwin)
        APP_DIR="$HOME/Applications/sonyctl.app"
        INSTALL_ROOT="${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}"
        echo "→ build sonyctl CLI and native macOS app"
        cargo install --path "$REPO_ROOT/crates/sonyctl-cli" --locked --root "$INSTALL_ROOT"
        cargo install --path "$REPO_ROOT/crates/sonyctl-app" --locked --root "$INSTALL_ROOT"
        mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
        install -m 0755 "$INSTALL_ROOT/bin/sonyctl-app" "$APP_DIR/Contents/MacOS/sonyctl-app"
        install -m 0644 "$REPO_ROOT/packaging/macos/Info.plist" "$APP_DIR/Contents/Info.plist"
        install -m 0644 "$REPO_ROOT/packaging/macos/AppIcon.icns" "$APP_DIR/Contents/Resources/AppIcon.icns"
        codesign --force --sign - "$APP_DIR"
        echo "Installed to $APP_DIR. Open it from Finder to start the menu bar app."
        ;;
    Linux)
        APPS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
        ICON_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
        echo "→ cargo install sonyctl-app from $REPO_ROOT"
        cargo install --path "$REPO_ROOT/crates/sonyctl-app" --locked
        mkdir -p "$APPS_DIR" "$ICON_DIR"
        install -m 0644 "$REPO_ROOT/packaging/icon.svg" "$ICON_DIR/sonyctl.svg"
        install -m 0644 "$REPO_ROOT/packaging/sonyctl-app.desktop" "$APPS_DIR/sonyctl-app.desktop"
        if command -v update-desktop-database >/dev/null 2>&1; then
            update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
        fi
        echo "Installed. Search for 'sonyctl' in your application launcher."
        ;;
    *) echo "Unsupported operating system: $(uname -s)" >&2; exit 1 ;;
esac
