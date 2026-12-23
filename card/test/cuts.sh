# The plug pulled during starts, at many moments, on one card that is never reset between them. Then a normal start.
# BOOTY must be sound every time, and the last start must be complete. With an old card (FAT32) and a new one (exFAT).
. test/common.sh
. test/qemu.sh
boot_files
head -c 2000000 /dev/urandom >"$games/Games/A game.bin"
# BOOTY as it must be after any cut.
sound() {
  split_shared $card $work/shared.part
  if [ $kind = old ]; then
    fsck.vfat -n $work/shared.part && shared mtype $card "::Games/A game.bin" | cmp - "$games/Games/A game.bin"
  else
    fsck.exfat -n $work/shared.part && only_log_changed $card
  fi >/tmp/fsck 2>&1
}
for kind in old new; do
  if [ $kind = old ]; then
    old_card $card 34359738368
    shared mcopy $card "$games/Games/A game.bin" ::Games
    cuts=${CUTS:-6}
  else
    new_card
    fill_games $card
    cuts=${CUTS:-12}
  fi
  for cut in $(seq "$cuts"); do
    log=$work/cut.log
    pi_on $log
    case $((cut % 3)) in
      # Aim at the seconds in which the card is being prepared, then at those in which the log is written
      1) until_says $log 'Check and open the card' 600 && sleep "$((RANDOM % 6)).$((RANDOM % 10))" ;;
      2) until_says $log 'Starting booty-logs' 900 && sleep "$((RANDOM % 5)).$((RANDOM % 10))" ;;
      0) until_says $log 'BOOTY: ' 600 && sleep "$((RANDOM % 25)).$((RANDOM % 10))" ;;
    esac
    pi_off
    sound || { fail "$kind BOOTY after cut $cut"; cat /tmp/fsck; }
    take_data
    e2fsck -p $work/data.ext4 >/tmp/e2 2>&1
    [ $? -le 1 ] || { fail "/data after cut $cut"; cat /tmp/e2; }
    echo "        cut $cut: BOOTY $(($(number_at $card 474) / 2048)) MiB, last line: $(tail -n 1 $log | tr -cd "[:print:]" | cut -c1-90)"
  done
  log=$work/after-cuts.log
  pi_on $log
  until_says $log 'stand-in door ready' 900 && ok "$kind: $cuts cuts, then a complete start" || fail "$kind: no start after the cuts"
  grep -a -o '{"games.*}' $log | head -1 | sed 's/^/        /'
  grep -a -q '{"games":"ok","data":"ok"' $log && ok "$kind: both sections are fine" || fail "$kind: sections"
  pi_off
done

# Pulled out of a computer in the middle of copying: a real Linux writes to BOOTY until its power goes, and the next
# start repairs it. From a USB card reader, see README.md.
socket=usb
remote_login
pulls=${PULLS:-4}
want=$(sha256sum <"$games/Games/A game.bin")
pi_on $log
for pull in $(seq "$pulls"); do
  part=$(pi 'findmnt -no SOURCE /games')
  pi "systemctl stop booty-door booty-cabinetd; umount /games && mount -t exfat -o iocharset=utf8 $part /games" || fail "BOOTY cannot be opened for writing"
  pi "nohup sh -c 'for n in 1 2 3 4 5 6 7 8 9; do cp \"/games/Games/A game.bin\" \"/games/Games/copy $pull \$n é.bin\"; rm -f \"/games/Games/copy \$(($pull - 1)) \$n é.bin\"; done; sync' >/dev/null 2>&1 &"
  sleep "$((RANDOM % 8)).$((RANDOM % 10))"
  pi_off
  split_shared $card $work/shared.part
  marked=$($shared_tool grow $card | sed -n 's/^state=//p')
  fsck.exfat -n $work/shared.part >/tmp/fsck 2>&1 && faults=none || faults=some
  pi_on $log
  until_says $log 'stand-in door ready' 900 && grep -aq '{"games":"ok","data":"ok"' $log || fail "start after pull $pull"
  [ "$(pi 'sha256sum <"/games/Games/A game.bin"')" = "$want" ] || fail "the game after pull $pull"
  [ "$($shared_tool grow $card | sed -n 's/^state=//p')" = clean ] || fail "still marked after pull $pull"
  split_shared $card $work/shared.part
  fsck.exfat -n $work/shared.part >/tmp/fsck 2>&1 || { fail "BOOTY is not sound after pull $pull"; cat /tmp/fsck; }
  echo "        pull $pull: it was $marked, faults: $faults; $(grep -ac 'fsck.exfat\|exfatprogs' $log) lines of the checker"
done
[ $bad = 0 ] && ok "pulled out while copying, $pulls times: repaired, and the game that was there is as it was"
pi_off
rm -f $work/shared.part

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
