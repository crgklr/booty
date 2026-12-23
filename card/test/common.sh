# Shared by the tests.
set -uo pipefail
. ./layout.env
image=build/booty.img
work=/project/card/build/test
mkdir -p $work
bad=0
ok() { echo "  ok    $*"; }
fail() { echo "  FAIL  $*"; bad=1; }
check() { # check <what> <command...>
  local what=$1
  shift
  if "$@" >/tmp/check.out 2>&1; then ok "$what"; else fail "$what"; tail -5 /tmp/check.out | sed 's/^/        /'; fi
}
finish() { exit $bad; }

# A card of this many bytes with the image written to it: the rest is holes, as if never written.
card() { # card <file> <bytes>
  rm -f "$1"
  cp --sparse=always $image "$1"
  truncate -s "$2" "$1"
}
number_at() { od -An -tu4 -j "$2" -N 4 "$1" | tr -d ' '; }
shared_tool=build/target/release/booty-card
(cd programs && cargo build -q --release --locked)
shared_start=$((SHARED_START_MIB * 2048)) shared_first=$(((SHARED_FIRST_END_MIB - SHARED_START_MIB) * 2048))

# What is on BOOTY GAMES in a test. Nothing in the box can add a file to an exFAT section, so it is made again with all
# of them each time.
games=$work/games
rm -rf $games
mkdir -p $games/Games $games/Art
fill_games() { # fill_games <card>
  $shared_tool make $work/shared.part $shared_start "$(number_at "$1" 474)" $games 1553399808 || fail "making BOOTY GAMES"
  dd if=$work/shared.part of="$1" bs=1M seek=$SHARED_START_MIB conv=notrunc status=none
  rm $work/shared.part
}
# A card like the first ones, with BOOTY as FAT32 that the Pi stretches.
old_card() { # old_card <file> <bytes>
  card "$1" "$2"
  rm -f $work/old.part
  test/old-shared.sh $work/old.part $shared_first 16777214 $shared_start
  mmd -i $work/old.part ::Games ::Art
  dd if=$work/old.part of="$1" bs=1M count=140 seek=$SHARED_START_MIB conv=notrunc status=none
  printf '\014' | dd of="$1" bs=1 seek=466 conv=notrunc status=none
  rm $work/old.part
}
shared_at=$((SHARED_START_MIB * 1048576))
export MTOOLS_SKIP_CHECK=1
# mtools on a FAT32 one.
shared() { local tool=$1 card=$2; shift 2; "$tool" -i "$card@@$shared_at" "$@"; }
# BOOTY as a file of its own, for programs that cannot start in the middle of one. The tests only ever use its
# first 300 MiB; the rest is a hole.
split_shared() { # split_shared <card> <file>
  rm -f "$2"
  local sectors
  sectors=$(number_at "$1" 474)
  truncate -s $((sectors * 512)) "$2"
  dd if="$1" of="$2" bs=1M skip=$SHARED_START_MIB count=300 conv=notrunc,sparse status=none
}
# Everything on BOOTY GAMES is as fill_games left it, but for the text in the log.
only_log_changed() { # only_log_changed <card>
  local at part
  $shared_tool make $work/expected.part $shared_start "$(number_at "$1" 474)" $games 1553399808
  at=$(grep -abo -m1 'What Booty did' $work/expected.part | cut -d: -f1)
  split_shared "$1" $work/found.part
  truncate -s "$(stat -c %s $work/found.part)" $work/expected.part
  for part in $work/expected.part $work/found.part; do
    dd if=/dev/zero of=$part bs=512 seek=$((at / 512 + 1)) count=16383 conv=notrunc status=none
  done
  cmp $work/expected.part $work/found.part
  local result=$?
  rm $work/expected.part $work/found.part
  return $result
}
join_shared() { dd if="$2" of="$1" bs=1M seek=$SHARED_START_MIB count=300 conv=notrunc status=none; }
