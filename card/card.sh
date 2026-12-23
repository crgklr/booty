#!/bin/sh
# Build and test Booty's SD card. Needs podman and nothing else: no root, no real card, no real disk.
#
#   ./card.sh image              the image, with the real programs from this checkout
#   ./card.sh image --stand-ins  the same, with small stand-ins for the two programs
#   ./card.sh update [version]   a .booty file that updates a card already in use
#   ./card.sh update --test      Test.booty, the development build, for a test on the Pi
#   ./card.sh art [media folder] card/build/Art, to copy onto the BOOTY GAMES drive
#   ./card.sh test               everything that can be tested here; `test boot` and so on for one part
#   ./card.sh clean              remove everything it made, except the signing key
#
# Results are in card/build. BOOTY_CATALOG names another catalog than catalog/booty.db, BOOTY_UPDATE_KEY the signing key.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
project=$(dirname "$here")
build=$here/build
box=booty-card-build
catalog=${BOOTY_CATALOG:-$project/catalog/booty.db}
key=${BOOTY_UPDATE_KEY:-$here/keys/booty-update.key}

# Run a script in the build box. The box sees this checkout and none of the computer's disks.
inside() {
  extra=$1
  shift
  # shellcheck disable=SC2086
  nice podman run --rm --init --cpus 2 --memory 2g --security-opt label=disable $extra \
    -e CARGO_BUILD_JOBS=2 -e CARGO_TARGET_DIR=/project/card/build/target \
    -v booty-card-cargo:/cache -v "$project":/project -w /project/card "$box" "$@"
}
# Installing arm64 packages needs mounts and an arm64 emulator, both private to the box.
mounts="--cap-add SYS_ADMIN --security-opt unmask=ALL --security-opt seccomp=unconfined"

make_key() {
  [ ! -f "$key" ] || return 0
  echo "No signing key at $key: making one. Keep it safe: only it can sign updates for this image."
  mkdir -p "$(dirname "$key")"
  inside "-v $(dirname "$key"):/keys" minisign -G -W -s "/keys/$(basename "$key")" -p "/keys/$(basename "$key" .key).pub" >/dev/null
}

programs() {
  if [ "${1:-}" = --stand-ins ]; then
    inside "" image/build-programs.sh --stand-ins
  else
    # The project's own rule (dev.sh): at most two builds at once on this computer.
    slot=${XDG_RUNTIME_DIR:-/tmp}/booty-build n=1
    until exec 9>"$slot-$n" && flock -n 9; do n=$((3 - n)) && sleep 1; done
    [ -f "$catalog" ] || { echo "no catalog at $catalog" >&2; exit 1; }
    inside "-v $(dirname "$catalog"):/catalog:ro" image/build-programs.sh "/catalog/$(basename "$catalog")" "$@"
    exec 9>&-
  fi
}

mkdir -p "$build"
case ${1:-} in
  image | update | test) podman image exists "$box" || nice podman build --cpu-quota 200000 --memory 2g -t "$box" "$here/container" ;;
esac
case ${1:-} in
  image)
    make_key
    cp "$(dirname "$key")/$(basename "$key" .key).pub" "$build/update.pub"
    programs "${2:-}"
    inside "$mounts" image/build-system.sh
    inside "" image/build-image.sh
    ;;
  update)
    make_key
    if [ "${2:-}" = --test ]; then programs --test; elif [ ! -d "$build/app" ]; then programs; fi
    inside "-v $(dirname "$key"):/keys:ro" image/build-update.sh "/keys/$(basename "$key")" "${2:-}"
    ;;
  art)
    BOOTY_CATALOG=$catalog nice "$here/art.py" "${2:-$HOME/Code/booty-next/media}" "$build/Art"
    ;;
  test)
    shift
    inside "" test/run.sh "$@"
    ;;
  clean)
    rm -rf "${build:?}"
    podman volume rm -f booty-card-cargo
    podman image rm -f "$box"
    ;;
  *) sed -n '2,12s/^# \{0,1\}//p' "$0" && exit 2 ;;
esac
