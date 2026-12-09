#!/bin/bash
# ScreenC4.app をビルドして build/ に作成します。
set -euo pipefail
cd "$(dirname "$0")/.."

swift build -c release
BIN="$(swift build -c release --show-bin-path)/ScreenC4"

APP="build/ScreenC4.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/ScreenC4"
cp Resources/Info.plist "$APP/Contents/Info.plist"
[ -f Resources/AppIcon.icns ] && cp Resources/AppIcon.icns "$APP/Contents/Resources/"

# アドホック署名（画面収録の権限をアプリ単位で保持するため）
codesign --force --deep --sign - "$APP"
echo "✅ Built $APP"
