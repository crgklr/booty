# The plug pulled during the very first start, at many moments, on one card that is never reset between
# them. Then a normal start. BOOTY must be sound every time, and the last start must be complete.
. test/common.sh
. test/qemu.sh
boot_files
new_card
head -c 2000000 /dev/urandom >$work/game.bin
shared mcopy $card $work/game.bin "::Games/A game.bin"
cuts=${CUTS:-12}
for cut in $(seq "$cuts"); do
  log=$work/cut.log
  pi_on $log
  if [ $((cut % 2)) = 1 ]; then
    # Aim at the seconds in which the card is being prepared
    until_says $log 'Check and open the card' 600
    sleep "$((RANDOM % 6)).$((RANDOM % 10))"
  else
    until_says $log 'BOOTY: ' 600
    sleep "$((RANDOM % 25)).$((RANDOM % 10))"
  fi
  pi_off
  split_shared $card $work/shared.fat
  fsck.vfat -n $work/shared.fat >/tmp/fsck 2>&1 && shared mtype $card "::Games/A game.bin" | cmp -s - $work/game.bin || { fail "BOOTY after cut $cut"; cat /tmp/fsck; }
  take_data
  e2fsck -p $work/data.ext4 >/tmp/e2 2>&1
  [ $? -le 1 ] || { fail "/data after cut $cut"; cat /tmp/e2; }
  echo "        cut $cut: BOOTY $(($(number_at $card 474) / 2048)) MiB, last line: $(tail -n 1 $log | tr -cd "[:print:]" | cut -c1-90)"
done
log=$work/after-cuts.log
pi_on $log
until_says $log 'stand-in door ready' 900 && ok "$cuts cuts, then a complete start" || fail "no start after the cuts"
grep -a -o '{"games.*}' $log | head -1 | sed 's/^/        /'
grep -a -q '{"games":"ok","data":"ok"' $log && ok "both sections are fine" || fail "sections"
pi_off

# A card whose shared section is destroyed must still start Booty, and say so.
dd if=/dev/zero of=$card bs=1M count=8 seek=$SHARED_START_MIB conv=notrunc status=none
pi_on $log
until_says $log 'stand-in door ready' 900 && grep -a -q '{"games":"unreadable","data":"ok"' $log && ok "BOOTY destroyed: Booty starts and says unreadable" || fail "destroyed BOOTY"
pi_off
# And one whose /data is destroyed.
dd if=/dev/zero of=$card bs=1M count=$DATA_MIB seek=$DATA_START_MIB conv=notrunc status=none
pi_on $log
until_says $log 'stand-in door ready' 900 && grep -a -q '"data":"temporary"' $log && ok "/data destroyed: Booty starts and says temporary" || fail "destroyed /data"
pi_off
rm -f $card
finish
