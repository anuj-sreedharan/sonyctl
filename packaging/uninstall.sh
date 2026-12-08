#!/usr/bin/env bash
# Reverse of install.sh; leaves Bluetooth pairing and permissions alone.
set -euo pipefail

case "$(uname -s)" in
    Darwin)
        APP_DIR="$HOME/Applications/sonyctl.app"
        rm -f "$APP_DIR/Contents/MacOS/sonyctl-app" "$APP_DIR/Contents/Info.plist"
        rm -f "$APP_DIR/Contents/_CodeSignature/CodeResources" "$APP_DIR/Contents/Resources/AppIcon.icns"
        rmdir "$APP_DIR/Contents/Resources" "$APP_DIR/Contents/_CodeSignature" "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents" "$APP_DIR" 2>/dev/null || true
        cargo uninstall sonyctl-cli --root "${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}" || true
        ;;
    Linux)
        APPS_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
        rm -f "$APPS_DIR/sonyctl-app.desktop"
        rm -f "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/sonyctl.svg"
        if command -v update-desktop-database >/dev/null 2>&1; then
            update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
        fi
        ;;
    *) echo "Unsupported operating system: $(uname -s)" >&2; exit 1 ;;
esac
cargo uninstall sonyctl-app --root "${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}" || true
echo "Uninstalled."
