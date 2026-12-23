# One of the first cards, with BOOTY as FAT32: the Pi still stretches it and fills its Logs folder. In QEMU, from a USB
# card reader, because QEMU's card slot now and then loses a write to BOOTY when it is busy. See README.md.
. test/common.sh
. test/qemu.sh
socket=usb
boot_files
old_card $card 34359738368
head -c 2000000 /dev/urandom >$work/game.bin
shared mcopy $card $work/game.bin "::Games/A game.bin"
log=$work/old.log
pi_on $log
until_says $log 'stand-in door ready' 900 && grep -aq '{"games":"ok","data":"ok"' $log && ok "it starts" || fail "no start"
until_says $log 'Finished booty-logs' 300 || fail "no log kept"
pi_off
[ "$(number_at $card 474)" = $((67108864 - shared_start)) ] && ok "BOOTY fills the card" || fail "BOOTY did not grow"
shared mmd $card ::Logs
pi_on $log
until_says $log 'stand-in door ready' 900 && grep -aq '"logs":true' $log && ok "the second start copies the logs" || fail "second start"
pi_off
shared mdir $card ::Logs 2>/dev/null | grep -q '000001' && ok "the first start's log is in the Logs folder" || fail "Logs folder is empty"
shared mtype $card "::Games/A game.bin" | cmp -s - $work/game.bin && ok "the game is as it was" || fail "game differs"
split_shared $card $work/shared.fat
check "it is sound" fsck.vfat -n $work/shared.fat
rm -f $card $work/shared.fat
finish
