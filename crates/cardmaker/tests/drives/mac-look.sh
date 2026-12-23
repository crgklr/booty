#!/bin/bash
# What macOS does with a drive the app made: mac-look.sh /dev/diskN SECONDS BLOCKS
# BLOCKS of 12 KiB are the file table. Apple's msdos reads it all that way before it opens the drive.
set -uo pipefail
disk=$1
games=${disk}s2
raw=/dev/r${games#/dev/}
timed() {
  local start=$(perl -MTime::HiRes=time -e 'printf "%.2f", time')
  "$@" 2>&1 | tail -3 | sed 's/^/    /'
  echo "LOOK   [$(perl -MTime::HiRes=time -e "printf '%.1f', time-$start") s] $*"
}
mount | grep "$disk"
diskutil unmount "$games" >/dev/null 2>&1
timed sudo dd if="$raw" of=/dev/null bs=12k count="$3"
timed sudo dd if="$raw" of=/dev/null bs=4m count=$(($3 * 12 / 4096 + 1))
timed diskutil mount "$games"
timed diskutil unmount "$games"
timed diskutil unmount "${disk}s1"
timed diskutil mount "$games"
log show --last "$2s" --style compact --predicate 'process CONTAINS[c] "msdos" OR process == "diskarbitrationd"' 2>/dev/null |
  grep -E "activate|mounted disk|unable|Failed" | cut -c1-200 | tail -40
