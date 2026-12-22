#!/bin/sh
# Make build/Booty-<version>.booty from build/app: build-update.sh <signing key> [version]
set -eu
key=$1
version=${2:-$(cat build/app/VERSION)}
work=$(mktemp -d)
cp -r build/app "$work/app"
echo "$version" >"$work/app/VERSION"
mksquashfs "$work/app" "$work/app.squashfs" -noappend -no-xattrs -all-root -comp zstd -Xcompression-level 19 -quiet -no-progress
# The version is in the signed comment, so it cannot be changed without the key either.
minisign -S -s "$key" -m "$work/app.squashfs" -t "$version" >/dev/null
tar -C "$work" -cf "build/Booty-$version.booty" app.squashfs app.squashfs.minisig
ls -l "build/Booty-$version.booty"
