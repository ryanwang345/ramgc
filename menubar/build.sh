#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
BUILD_DIR="$SCRIPT_DIR/build"
APP_DIR="$BUILD_DIR/VitalsMenu.app"
MACOS_DIR="$APP_DIR/Contents/MacOS"
RES_DIR="$APP_DIR/Contents/Resources"

echo "[1/4] Ensuring release vitals binary..."
if [[ ! -x "$REPO_ROOT/target/release/vitals" ]]; then
  (cd "$REPO_ROOT" && cargo build --release --offline)
fi

echo "[2/4] Assembling app bundle structure..."
rm -rf "$APP_DIR"
mkdir -p "$MACOS_DIR" "$RES_DIR"
cp "$SCRIPT_DIR/Info.plist" "$APP_DIR/Contents/Info.plist"
if [[ -f "$SCRIPT_DIR/AppIcon.icns" ]]; then
  cp "$SCRIPT_DIR/AppIcon.icns" "$RES_DIR/AppIcon.icns"
fi
cp "$REPO_ROOT/target/release/vitals" "$MACOS_DIR/vitals"
chmod +x "$MACOS_DIR/vitals"

echo "[3/4] Compiling native SwiftUI menu bar shell..."
ARCH="$(uname -m)"
swiftc \
  -O \
  -swift-version 5 \
  -target "${ARCH}-apple-macosx14.0" \
  -parse-as-library \
  -framework SwiftUI \
  -framework AppKit \
  "$SCRIPT_DIR/Sources/"*.swift \
  -o "$MACOS_DIR/VitalsMenu"

echo "[4/4] Ad-hoc signing VitalsMenu.app..."
codesign --force --deep --sign - "$APP_DIR"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$APP_DIR" >/dev/null 2>&1 || true
mdimport "$APP_DIR" >/dev/null 2>&1 || true

echo "Built self-contained app bundle: $APP_DIR"
du -sh "$APP_DIR"
