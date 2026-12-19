#!/usr/bin/env bash
# Package a native release build on its target OS.
set -euo pipefail
cd "$(dirname "$0")/.."
out="$PWD/target/packages"
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
bin=target/release/collaborative-board-desktop
assets=apps/desktop/assets
case "$(uname -s)" in
  Linux)
    install -m 755 "$bin" "$stage/collaboration-board"
    install -m 644 "$assets"/collaboration-board.{desktop,png} "$stage/"
    tar -czf "$out/collaboration-board-linux-$(uname -m).tar.gz" -C "$stage" collaboration-board{,.desktop,.png}
    ;;
  Darwin)
    app="$stage/Collaboration Board.app"
    icons="$stage/Board.iconset"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$icons"
    for size in 16 32 128 256 512; do
      sips -Z "$size" "$assets/collaboration-board.png" --out "$icons/icon_${size}x${size}.png"
      sips -Z "$((2 * size))" "$assets/collaboration-board.png" --out "$icons/icon_${size}x${size}@2x.png"
    done
    iconutil -c icns "$icons" -o "$app/Contents/Resources/Board.icns"
    install -m 755 "$bin" "$app/Contents/MacOS/collaboration-board"
    plist="$app/Contents/Info.plist"
    plutil -create xml1 "$plist"
    plutil -insert CFBundleIdentifier -string org.panta-rhei-labs.collaboration-board "$plist"
    plutil -insert CFBundleName -string 'Collaboration Board' "$plist"
    plutil -insert CFBundleIconFile -string Board.icns "$plist"
    plutil -insert CFBundleExecutable -string collaboration-board "$plist"
    plutil -insert CFBundlePackageType -string APPL "$plist"
    plutil -lint "$plist"
    ditto -c -k --keepParent "$app" "$out/collaboration-board-macos-$(uname -m).zip"
    ;;
  MINGW*|MSYS*)
    cp "$bin.exe" "$stage/Collaboration Board.exe"
    (cd "$stage" && 7z a -tzip "$out/collaboration-board-windows-x86_64.zip" 'Collaboration Board.exe')
    ;;
  *) echo "Unsupported platform" >&2; exit 1 ;;
esac
