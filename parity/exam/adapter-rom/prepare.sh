#!/bin/sh
# Copy the port to .cache/exam/port-rom, unchanged, and add windows onto its private parts at the end of two files.
# prepare.sh [SOURCE]   SOURCE is a crate folder; without it, crates/rom of this checkout.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
top=$(cd "$here/../../.." && pwd)
from=${1:-$top/crates/rom}
to=$top/.cache/exam/port-rom
rm -rf "$to"
mkdir -p "$to"
cp -r "$from/src" "$from/assets" "$from/Cargo.toml" "$to/"
cat "$here/opened/generic_patch.rs" >> "$to/src/generic_patch.rs"
cat "$here/opened/model.rs" >> "$to/src/settings/model.rs"
