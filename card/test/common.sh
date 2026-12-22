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
shared_at=$((SHARED_START_MIB * 1048576))
export MTOOLS_SKIP_CHECK=1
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
join_shared() { dd if="$2" of="$1" bs=1M seek=$SHARED_START_MIB count=300 conv=notrunc status=none; }
shared_tool=build/target/release/booty-card
[ -x $shared_tool ] || (cd programs && cargo build -q --release --locked)
