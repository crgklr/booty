#!/bin/sh
# Make a .booty file from build/app or build/app-test: build-update.sh <signing key> [version | --test]
set -eu
key=$1
if [ "${2:-}" = --test ]; then
  app=build/app-test version=test file=build/Test.booty
else
  app=build/app version=${2:-$(cat build/app/VERSION)}
  file=build/Booty-$version.booty
fi
work=$(mktemp -d)
cp -r $app "$work/app"
echo "$version" >"$work/app/VERSION"
mksquashfs "$work/app" "$work/app.squashfs" -noappend -no-xattrs -all-root -comp zstd -Xcompression-level 19 -quiet -no-progress
# The version is in the signed comment, so it cannot be changed without the key either.
minisign -S -s "$key" -m "$work/app.squashfs" -t "$version" >/dev/null
tar -C "$work" -cf "$file" app.squashfs app.squashfs.minisig
ls -l "$file"
