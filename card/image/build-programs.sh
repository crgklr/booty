#!/bin/sh
# Build Booty's programs for the Pi (64-bit ARM) into build/app, which becomes /opt/booty.
# build-programs.sh --stand-ins | <catalog>
set -eu
target=aarch64-unknown-linux-gnu
out=$CARGO_TARGET_DIR/$target/release
app=build/app

(cd programs && cargo build --release --locked --target $target -p booty-standins)
# This one also runs in the start code, where there are no libraries, so it carries its own.
(cd programs && RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --locked --target $target -p booty-card)
rm -rf build/app build/tools
mkdir -p $app/bin build/tools
cp "$out/booty-card" build/tools/
if [ "$1" = --stand-ins ]; then
  echo 0.0.1 >$app/VERSION
  : >$app/booty.db
else
  (cd .. && cargo build --release --locked --target $target -p booty-cabinetd -p booty-door)
  sed -n '/^\[workspace.package\]/,/^version/s/^version = "\(.*\)"/\1/p' ../Cargo.toml >$app/VERSION
  cp "$1" $app/booty.db
fi
cp "$out/booty-cabinetd" "$out/booty-door" $app/bin/
chmod -R a+rX $app
file $app/bin/* | sed 's/, BuildID.*//'
