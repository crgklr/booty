#!/bin/sh
# Copy the port to .cache/exam/port, unchanged, and add windows onto its private parts at the end of two files.
# prepare.sh [SOURCE]   SOURCE is a crate folder; without it, crates/netdimm of this checkout.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
top=$(cd "$here/../../.." && pwd)
from=${1:-$top/crates/netdimm}
to=$top/.cache/exam/port
rm -rf "$to"
mkdir -p "$to"
cp -r "$from/src" "$to/src"
cp "$from/Cargo.toml" "$to/Cargo.toml"
for f in netdimm message; do cat "$here/opened/$f.rs" >> "$to/src/$f.rs"; done
