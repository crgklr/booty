#!/bin/bash
# Drives for tests/drives.rs on a Mac: disk images, never anything else.
#   mac.sh own | attach NAME | detach NAME | deny | allow
# With BOOTY_ASK=1 the drives belong to root, so opening one goes through authopen as it does for a real SD card.
set -euo pipefail
home=${BOOTY_DISKS:?a folder for the disk images}
if [ -n "${BOOTY_ASK:-}" ]; then as=sudo; else as=; fi
rule() {
  [ -n "$as" ] || exit 3
  for n in $(seq 2 20); do
    sudo security authorizationdb write "sys.openfile.readwrite./dev/rdisk$n" "$1" >/dev/null 2>&1
  done
}
case $1 in
  own) diskutil list physical | grep -o '^/dev/disk[0-9]*' ;;
  attach)
    file=$home/$2.img
    [ "$2" != slot ] || exit 3
    case $2 in locked) only=-readonly ;; *) only= ;; esac
    case $2 in small) size=64 ;; *) size=14000 ;; esac
    [ -f "$file" ] || mkfile -n ${size}m "$file"
    $as hdiutil attach -nomount $only -imagekey diskimage-class=CRawDiskImage "$file" | awk 'NR==1 {print $1}'
    ;;
  detach)
    # None is there any more after an eject.
    disk=$($as hdiutil info | awk -v file="$home/$2.img" '/^image-path/ {ours = index($0, file)} ours && /^\/dev\/disk[0-9]+[ \t]/ {print $1; exit}')
    [ -z "$disk" ] || $as hdiutil detach -force "$disk" >/dev/null
    ;;
  deny) rule deny ;;
  allow) rule allow ;;
esac
