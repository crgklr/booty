#!/bin/sh
# Run a command in the build box: ./dev.sh cargo test -p booty-rom
# The project is at /app; the catalog, media and original ROMs are read-only.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=${BOOTY_ROOT:-$HOME/Code/booty-next}
# At most two builds at once on this laptop, however many people are working.
slot=${XDG_RUNTIME_DIR:-/tmp}/booty-build
while :; do
  for n in 1 2; do
    exec 9>"$slot-$n"
    if flock -n 9; then break 2; fi
  done
  sleep 1
done
podman run --rm -i --init --security-opt label=disable --memory "${BOOTY_MEMORY:-3g}" --cpus "${BOOTY_CPUS:-5}" \
  -e CARGO_BUILD_JOBS="${BOOTY_JOBS:-4}" -e BOOTY_TEST_ROMS=/roms -e BOOTY_CATALOG=/data/booty.db -e BOOTY_MEDIA=/media \
  -v booty-cargo:/cache -v "$here":/app -v "$root/data":/data:ro -v "$root/media":/media:ro -v "$HOME/Code/booty/roms":/roms:ro \
  -w /app booty-dev "$@"
