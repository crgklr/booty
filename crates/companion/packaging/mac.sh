#!/bin/bash
# Builds Booty for both kinds of Mac and packs it: packaging/mac.sh <folder for Booty.dmg>. Runs on a Mac.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$here/../../..
mkdir -p "$1"
out=$(cd "$1" && pwd)
# The oldest macOS there is for Apple's own chips.
export MACOSX_DEPLOYMENT_TARGET=11.0

cd "$root"
for chip in aarch64 x86_64; do
  cargo build --locked --release -p booty-companion --target "$chip-apple-darwin"
done

work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
app=$work/disk/Booty.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create target/{aarch64,x86_64}-apple-darwin/release/booty-companion -output "$app/Contents/MacOS/booty-companion"
version=$(cargo pkgid -p booty-companion | sed 's/.*[#@]//')
sed -e "s/VERSION/$version/" -e "s/SYSTEM/$MACOSX_DEPLOYMENT_TARGET/" "$here/Info.plist" >"$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
cp "$here/booty.icns" "$app/Contents/Resources/"
cp LICENSE "$app/Contents/Resources/LICENSE.txt"
cp crates/ui/assets/fonts/OFL.txt "$app/Contents/Resources/"
# No one's name is on it. Without any signature at all a Mac with Apple's own chip refuses to run it.
codesign --force --sign - "$app"
codesign --verify --strict --verbose "$app"
ln -s /Applications "$work/disk/Applications"
# Its own guess at the size can be too small. What stays empty is packed to nothing.
size=$(($(du -sm "$work/disk" | cut -f1) + 64))
hdiutil create -volname Booty -srcfolder "$work/disk" -size "${size}m" -format UDZO -ov "$out/Booty.dmg"
