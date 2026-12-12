#!/bin/bash
# ScreenC4.app をビルドして build/ に作成します。
#   ./scripts/build-app.sh [出力先ディレクトリ]
set -euo pipefail
cd "$(dirname "$0")/.."

OUT="${1:-build}"
cargo build --release --locked
BIN="target/release/screenc4"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"

APP="$OUT/ScreenC4.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/ScreenC4"
cp Resources/Info.plist "$APP/Contents/Info.plist"
/usr/bin/plutil -replace CFBundleShortVersionString -string "$VERSION" "$APP/Contents/Info.plist"
cp Resources/AppIcon.icns "$APP/Contents/Resources/"

# アドホック署名（画面収録の権限をアプリ単位で保持するため）
codesign --force --sign - --identifier app.screenc4.ScreenC4 "$APP"
echo "✅ Built $APP ($VERSION)"
