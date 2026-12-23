#!/bin/bash
# Drives for tests/drives.rs on a Mac: disk images, never anything else.
#   mac.sh own | size FOLDER | check DRIVE | attach NAME | detach NAME | deny | allow
# With BOOTY_ASK=1 the drives belong to root, so opening one goes through authopen as it does for a real SD card.
set -euo pipefail
home=${BOOTY_DISKS:?a folder for the disk images}
if [ -n "${BOOTY_ASK:-}" ]; then as=sudo; else as=; fi
rule() {
  [ -n "$as" ] || exit 3
  for n in $(seq 2 20); do
    echo "<plist version=\"1.0\"><dict><key>class</key><string>$1</string></dict></plist>" |
      sudo security authorizationdb write "sys.openfile.readwrite./dev/rdisk$n" >/dev/null
  done
}
case $1 in
  own) diskutil list physical | grep -o '^/dev/disk[0-9]*' ;;
  attach)
    file=$home/$2.img
    [ "$2" != slot ] || exit 3
    case $2 in locked) only=-readonly ;; *) only= ;; esac
    case $2 in small) size=64 ;; large) size=60000 ;; *) size=14000 ;; esac
    [ -f "$file" ] || mkfile -n ${size}m "$file"
    $as hdiutil attach -nomount $only -imagekey diskimage-class=CRawDiskImage "$file" | awk 'NR==1 {print $1}'
    ;;
  detach)
    # None is there any more after an eject.
    all=$($as hdiutil info)
    disk=$(echo "$all" | awk -v file="$home/$2.img" '/^image-path/ {ours = index($0, file)} ours && /^\/dev\/disk[0-9]+[ \t]/ {print $1; exit}')
    [ -n "$disk" ] || exit 0
    if ! $as hdiutil detach -force "$disk" >/dev/null 2>&1; then
      # Not while it is being written. Without the program behind it the disk is gone at once, as when pulled out.
      pid=$(echo "$all" | awk -v file="$home/$2.img" '/^image-path/ {ours = index($0, file)} ours && /^process ID/ {print $NF; exit}')
      sudo kill -9 "$pid"
      # Its name stays in /dev until the writer closes it.
      sleep 1
    fi
    ;;
  check)
    disk=${2/r/}
    diskutil unmountDisk "$disk" >/dev/null
    sudo fsck_exfat -n "${disk/disk/rdisk}s2" 2>&1
    diskutil mountDisk "$disk" >/dev/null
    ;;
  size) df -k "$2" | awk 'NR==2 {printf "%.0f\n", $2 * 1024}' ;;
  deny) rule deny ;;
  allow) rule allow ;;
esac
