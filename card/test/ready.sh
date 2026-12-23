#!/bin/bash
# Is there an image to test, and is it the right one? ready.sh <parts to be tested>. Says one line if not.
set -uo pipefail
. ./layout.env
image=build/booty.img
if [ ! -f $image ]; then
  packed=$(ls -t build/booty-*.img.xz 2>/dev/null | head -1)
  [ -n "$packed" ] || { echo "There is no image to test. Make one first: ./card.sh image --stand-ins"; exit 1; }
  echo "unpacking $packed"
  xz -dc "$packed" >$image.part && mv $image.part $image || { rm -f $image.part; echo "$packed cannot be unpacked"; exit 1; }
fi
case " $* " in *" boot "* | *" old "* | *" cuts "* | *" update "*) ;; *) exit 0 ;; esac
unsquashfs -cat -o $((SYSTEM_START_MIB * 1048576)) $image opt/booty/bin/booty-door 2>/dev/null | grep -a 'stand-in door ready' >/dev/null ||
  { echo "This image has the real programs, and boot, old, cuts and update need the stand-ins: ./card.sh image --stand-ins. For this one: ./card.sh test programs image grow repair"; exit 1; }
