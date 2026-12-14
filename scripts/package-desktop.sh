#!/usr/bin/env bash
# Package a native release build on its target OS.
set -euo pipefail
cd "$(dirname "$0")/.."
out="$PWD/target/packages"
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
bin=target/release/collaborative-board-desktop
case "$(uname -s)" in
  Linux)
    install -m 755 "$bin" "$stage/collaboration-board"
    tar -czf "$out/collaboration-board-linux-$(uname -m).tar.gz" -C "$stage" collaboration-board
    ;;
  Darwin)
    app="$stage/Collaboration Board.app"
    mkdir -p "$app/Contents/MacOS"
    install -m 755 "$bin" "$app/Contents/MacOS/collaboration-board"
    plist="$app/Contents/Info.plist"
    plutil -create xml1 "$plist"
    plutil -insert CFBundleIdentifier -string org.panta-rhei-labs.collaboration-board "$plist"
    plutil -insert CFBundleName -string 'Collaboration Board' "$plist"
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
