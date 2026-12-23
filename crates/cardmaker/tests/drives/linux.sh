#!/bin/sh
# Drives for tests/drives.rs inside the test computer that linux-vm.sh starts: its pretended USB readers are
# unplugged and plugged in again. Refuses to run anywhere else.
#   linux.sh own | size FOLDER | check DRIVE | attach NAME | detach NAME | deny | allow
set -eu
grep -q booty.test=1 /proc/cmdline || { echo "only inside the test computer" >&2; exit 1; }
usb() {
  for d in /sys/bus/usb/devices/*; do
    [ "$(cat "$d/serial" 2>/dev/null)" = "$1" ] && echo "$d" && return
  done
  return 1
}
# The slot or the soldered-in storage: which comes first differs from start to start.
mmc() {
  for d in /sys/block/mmcblk?; do
    [ "$(cat "$d/device/type")" = "$1" ] && echo "/dev/${d##*/}" && return
  done
  return 1
}
rule() { echo "$1" | sudo tee /etc/polkit-1/rules.d/10-deny.rules >/dev/null && sleep 2; }
case $1 in
  own) for d in vda vdb sda; do echo /dev/$d; done; mmc MMC ;;
  attach)
    # Always in, as the pretended slot cannot be emptied.
    [ "$2" != slot ] || { mmc SD; exit 0; }
    d=$(usb "$2")
    echo 1 | sudo tee "$d/authorized" >/dev/null
    for _ in $(seq 100); do
      block=$(find "$d/" -path '*/block/sd*' -prune | head -1)
      [ -n "$block" ] && [ -e "/run/udev/data/b$(cat "$block/dev")" ] && echo "/dev/${block##*/}" && exit 0
      sleep 0.1
    done
    exit 1
    ;;
  # Nothing has opened it yet.
  check) sudo fsck.exfat -n "${2}2" ;;
  size) df -B1 --output=size "$2" | tail -1 ;;
  detach) echo 0 | sudo tee "$(usb "$2")/authorized" >/dev/null ;;
  deny) rule 'polkit.addRule(function(a) { if (a.id.indexOf("org.freedesktop.udisks2.open-device") == 0) return "no"; });' ;;
  allow) rule '' ;;
esac
