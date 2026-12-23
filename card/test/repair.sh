# FAT32 BOOTY after it was pulled out of a computer too early, repaired with the commands card-start uses. For exFAT see
# programs/card/tests/repair.rs and cuts.sh.
. test/common.sh
card=$work/card.img part=$work/shared.fat
head -c 30000000 /dev/urandom >$work/game.bin
fresh() {
  old_card $card 31900000000
  $shared_tool grow $card >/dev/null
  shared mcopy $card $work/game.bin ::Games/kept.bin
  shared mcopy $card $work/game.bin ::Games/hurt.bin
}
put_byte() { printf "\\$(printf %03o "$2")" | dd of=$card bs=1 seek="$1" conv=notrunc status=none; }
repair() {
  split_shared $card $part
  fsck.vfat -a $part >/tmp/fsck 2>&1
  local result=$?
  join_shared $card $part
  $shared_tool clean $card
  return $result
}
kept() { shared mtype $card ::Games/kept.bin 2>/dev/null | cmp -s - $work/game.bin; }
state() { $shared_tool grow $card | sed -n 's/^state=//p'; }
table_at=$((shared_at + 8192 * 512))

fresh
[ "$(state)" = clean ] && ok "a properly ejected card is clean" || fail "a clean card is called $(state)"
put_byte $((shared_at + 65)) 1
[ "$(state)" = dirty ] && repair; [ $? -le 1 ] && [ "$(state)" = clean ] && kept && ok "pulled out of Linux: checked, marked clean" || fail "Linux mark"

fresh
put_byte $((table_at + 7)) 7
[ "$(state)" = dirty ] && repair; [ $? -le 1 ] && [ "$(state)" = clean ] && kept && ok "pulled out of Windows or a Mac: checked, marked clean" || fail "Windows mark"

fresh # a half-copied file: space taken, no name
shared mattrib $card +a ::Games/hurt.bin
first=$(shared mshowfat $card ::Games/hurt.bin | grep -o '<[0-9]*' | head -1 | tr -d '<')
dd if=/dev/zero of=$card bs=4 seek=$(((table_at / 4) + first + 100)) count=1 conv=notrunc status=none
put_byte $((shared_at + 65)) 1
repair; [ $? -le 1 ] && kept && ok "a file cut short is repaired and the others are untouched" || fail "cut short"
sed 's/^/        /' /tmp/fsck | head -6

fresh # the first copy of the file table lost
dd if=/dev/urandom of=$card bs=1M count=1 seek=$((table_at / 1048576)) conv=notrunc status=none
repair
code=$?
kept && ok "first file table ruined: every file is still there (check said $code)" || fail "ruined file table loses files (check said $code)"

fresh # the start of the section gone
dd if=/dev/zero of=$card bs=1M count=8 seek=$SHARED_START_MIB conv=notrunc status=none
[ "$(state)" = other ] && ok "a wiped section is recognized as not BOOTY" || fail "wiped section is $(state)"
rm -f $card $part $work/game.bin
finish
