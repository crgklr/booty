#!/bin/bash
# What macOS did with a drive the app made: mac-look.sh /dev/diskN SECONDS
set -uo pipefail
disk=$1
games=${disk}s2
timed() {
  local start=$SECONDS
  "$@" 2>&1 | tail -12 | sed 's/^/    /'
  echo "  [$((SECONDS - start)) s] $*"
}
mount | grep "$disk"
ps -axo pid,stat,etime,time,rss,command | grep -iE "msdos|fskit|/mds|mdworker|diskarb|storagekit" | grep -v grep | cut -c1-150
pid=$(pgrep -f "fskit.msdos" | tail -1)
[ -z "$pid" ] || sudo sample "$pid" 2 2>/dev/null | sed -n '/Call graph/,/Total number/p' | head -60
timed sudo fsck_msdos -n "$games"
timed diskutil info "$games"
timed diskutil mount "$games"
mount | grep "$disk"
ls -lt ~/Library/Logs/DiagnosticReports /Library/Logs/DiagnosticReports | head -12
log show --last "$2s" --style compact --predicate \
  'process == "diskarbitrationd" OR process CONTAINS[c] "msdos" OR process == "fskitd" OR process == "storagekitd" OR (process == "kernel" AND (eventMessage CONTAINS[c] "msdos" OR eventMessage CONTAINS[c] "lifs"))' 2>/dev/null |
  grep -v "checkIn" | cut -c1-230 | tail -160
