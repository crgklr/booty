#!/bin/sh
# In the build box, after `faults_rom.py make`: build and run every fault. Puts the true port back at the end.
set -eu
cd "$(dirname "$0")"
box=../../.cache/exam
n=${1:-0}
box_full=$PWD/$box/faults-rom
while [ "$n" -lt "$(cat $box/faults-rom/count)" ]; do
  adapter-rom/prepare.sh "$PWD/$box/faults-rom/$n"
  (cd adapter-rom && cargo build --release --offline -q 2>"$box_full/$n/build.txt") || { echo "fault $n does not build"; exit 1; }
  for k in "questions port-rom" "rom-questions-fit port-rom-fit"; do
    set -- $k
    adapter-rom/target/release/exam-adapter-rom "$box/runs/1/$1.jsonl" > "$box/faults-rom/$n/$2.jsonl" 2>/dev/null
  done
  n=$((n + 1))
done
while [ "$n" -lt "$(cat $box/faults-rom/images)" ]; do
  adapter-rom/prepare.sh "$PWD/$box/faults-rom/$n"
  (cd adapter-rom && cargo build --release --offline -q 2>"$box_full/$n/build.txt") || { echo "fault $n does not build"; exit 1; }
  BOOTY_TEST_ROMS=$box/runs/fake/roms adapter-rom/target/release/exam-adapter-rom --image $box/runs/fake/requests.jsonl > $box/faults-rom/$n/images.jsonl
  n=$((n + 1))
done
adapter-rom/prepare.sh
(cd adapter-rom && cargo build --release --offline -q)
