#!/bin/bash
# How long macOS takes to open drives of different kinds and sizes. Only files in BOOTY_DISKS are touched.
# Their first 300 MiB, where the tables are, are really written: a hole in a file reads much faster than any drive.
set -uo pipefail
file=${BOOTY_DISKS:?}/look.img
now() { perl -MTime::HiRes=time -e 'printf "%.2f", time'; }
timed() {
  local start=$(now)
  "$@" 2>&1 | grep -iE "fail|error|bytes transferred" | sed 's/^/    /'
  echo "LOOK   [$(echo "$(now) - $start" | bc) s] $*"
}
attach() { hdiutil attach -nomount -imagekey diskimage-class=CRawDiskImage "$file" | awk 'NR==1 {print $1}'; }
for size in 64 128 256 512; do
  for kind in fat32-32k fat32-64k exfat; do
    echo "--- LOOK $kind ${size} GB"
    rm -f "$file"
    dd if=/dev/zero of="$file" bs=1m count=300 2>/dev/null
    dd if=/dev/zero of="$file" bs=1 count=0 seek="${size}000000000" 2>/dev/null
    disk=$(attach)
    case $disk in /dev/disk[0-9]*) ;; *) echo "LOOK no drive"; continue ;; esac
    raw=/dev/r${disk#/dev/}
    case $kind in
      fat32-32k) newfs_msdos -F 32 -c 64 -v LOOK "$raw" ;;
      fat32-64k) newfs_msdos -F 32 -c 128 -v LOOK "$raw" ;;
      exfat) newfs_exfat -v LOOK "$raw" ;;
    esac 2>&1 | sed 's/^/    /' | tail -12
    timed dd if="$raw" of=/dev/null bs=512 count=4000
    hdiutil detach "$disk" >/dev/null
    echo "LOOK   $(du -m "$file" | cut -f1) MiB on disk"
    disk=$(attach)
    timed diskutil mount "$disk"
    mount | grep "^$disk "
    if [ -d /Volumes/LOOK ]; then
      dd if=/dev/urandom of=/Volumes/LOOK/game.bin bs=1m count=100 2>/dev/null
      sum=$(shasum /Volumes/LOOK/game.bin | cut -d' ' -f1)
      timed diskutil unmount "$disk"
      timed diskutil mount "$disk"
      [ "$(shasum /Volumes/LOOK/game.bin | cut -d' ' -f1)" = "$sum" ] && echo "LOOK   file kept" || echo "LOOK   file LOST"
    fi
    hdiutil detach -force "$disk" >/dev/null
  done
done
rm -f "$file"
