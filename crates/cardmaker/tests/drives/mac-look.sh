#!/bin/bash
# What macOS makes of each drive that tests/look.rs lays out in BOOTY_LOOK, and how long it takes.
set -uo pipefail
: "${BOOTY_LOOK:?}"
sw_vers
df -h "$BOOTY_LOOK"
timed() {
  local start=$(perl -MTime::HiRes=time -e 'printf "%.2f", time')
  "$@" 2>&1 | tail -6 | sed 's/^/    /'
  echo "  [$(perl -MTime::HiRes=time -e "printf '%.1f', time-$start") s] $*"
}
for file in "$BOOTY_LOOK"/*.img; do
  echo "=== $(basename "$file")"
  timed hdiutil attach -nomount -imagekey diskimage-class=CRawDiskImage "$file"
  disk=$(hdiutil info | awk -v file="$file" '/^image-path/ {ours = index($0, file)} ours && /^\/dev\/disk[0-9]+[ \t]/ {print $1; exit}')
  games=${disk}s2
  [ -e "$games" ] || games=${disk}s1
  timed sudo fsck_msdos -q "$games"
  timed sudo fsck_msdos -n "$games"
  timed diskutil mount "$games"
  mount | grep "$disk"
  place=$(mount | sed -n "s|^$games on \(.*\) (.*|\1|p")
  if [ -n "$place" ]; then
    timed df -k "$place"
    timed ls "$place"
    timed dd if=/dev/urandom of="$place/Games/new.bin" bs=1m count=20
    timed diskutil unmount "$games"
    timed diskutil mount "$games"
    timed ls -l "$place/Games"
  fi
  timed diskutil eject "$disk"
done
echo "=== log"
log show --last 15m --style compact --predicate \
  'process == "diskarbitrationd" OR process CONTAINS[c] "msdos" OR sender CONTAINS[c] "msdos" OR process == "fskitd"' 2>/dev/null | cut -c1-260 | tail -400
