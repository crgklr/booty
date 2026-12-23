# FAT32 BOOTY filling cards of every size, from image files. The power-cut cases for each single write are in
# programs/card/tests/power.rs; here the program itself is killed at random moments.
. test/common.sh
card=$work/card.img
for size in 15600000000 31900000000 63800000000 127900000000 255800000000 512000000000 1000000000000; do
  old_card $card $size
  shared mcopy $card /project/card/layout.env ::Games/before.txt # a game added before the first start
  $shared_tool grow $card >/tmp/out || fail "growing"
  sectors=$(sed -n 's/^sectors=//p' /tmp/out)
  again=$($shared_tool grow $card | sed -n 's/^grown=//p')
  split_shared $card $work/shared.fat
  if /usr/bin/env -i PATH=$PATH bash -c "TIMEFORMAT=%R; time prlimit --as=400000000 fsck.vfat -n $work/shared.fat" >/tmp/fsck 2>/tmp/time &&
    [ "$again" = false ] && shared mtype $card ::Games/before.txt | cmp -s - layout.env; then
    ok "$((size / 1000000000)) GB card: BOOTY is $((sectors / 1953125)) GB, sound, game kept (full check in under 400 MB of memory, $(cat /tmp/time) s here)"
  else
    fail "$((size / 1000000000)) GB card"; cat /tmp/fsck
  fi
done

old_card $card 7900000000
$shared_tool grow $card | grep -qx grown=false && ok "an 8 GB card is too small and is left alone" || fail "8 GB card"

old=$work/old.img
old_card $old 63800000000
cp --sparse=always $old $card
broken=0 midway=0
for try in $(seq 200); do
  # Back to an unwritten card: the three places growing writes to.
  dd if=$old of=$card bs=1M count=1 conv=notrunc status=none
  dd if=$old of=$card bs=1M count=1 skip=$SHARED_START_MIB seek=$SHARED_START_MIB conv=notrunc status=none
  $shared_tool grow $card >/dev/null &
  sleep "0.00$((RANDOM % 10))$((RANDOM % 10))"
  kill -9 $! 2>/dev/null
  wait $! 2>/dev/null
  table=$(number_at $card 474) itself=$(number_at $card $((shared_at + 32)))
  first=$(number_at $old 474)
  [ "$table" != "$first" ] && [ "$itself" = "$first" ] && midway=$((midway + 1))
  [ "$itself" -le "$table" ] || broken=1
  shared mdir $card ::Games >/dev/null || broken=1
  $shared_tool grow $card >/dev/null || broken=1
  [ "$(number_at $card 474)" = "$(number_at $card $((shared_at + 32)))" ] || broken=1
done
[ $broken = 0 ] && ok "killed 200 times at random ($midway of them between the two sizes), usable and finished each time" || fail "killing it"

# It must refuse a real disk. A device that is no disk stands in for one: this box has none.
[[ "$($shared_tool grow /dev/null 2>&1)" = *"nothing was touched"* ]] && ok "a device is refused outside Booty's Pi" || fail "a device was not refused"
rm -f $card $old $work/shared.fat
finish
