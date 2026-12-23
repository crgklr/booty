#!/bin/bash
# Builds Booty for Linux and packs it: packaging/linux.sh <folder for the AppImage> <appimagetool> <AppImage runtime>.
# The result runs on systems as old as the one it is built on, and newer. Fonts and graphics come from the system.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$here/../../..
mkdir -p "$1"
out=$(cd "$1" && pwd)
tool=$(realpath "$2") runtime=$(realpath "$3")

cd "$root"
cargo build --locked --release -p booty-companion

work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
app=$work/Booty.AppDir
install -D "${CARGO_TARGET_DIR:-target}/release/booty-companion" "$app/usr/bin/booty-companion"
install -Dm644 -t "$app/usr/share/licenses/booty" LICENSE crates/ui/assets/fonts/OFL.txt
install -Dm644 -t "$app" "$here/booty.desktop" "$here/booty.png"
ln -s booty.png "$app/.DirIcon"
ln -s usr/bin/booty-companion "$app/AppRun"
# A build machine may not let it mount itself.
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream --runtime-file "$runtime" "$app" "$out/Booty-x86_64.AppImage"
