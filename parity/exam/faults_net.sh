#!/bin/sh
# In the build box, after `faults_net.py make`: build and run every fault. Puts the true port back at the end.
set -eu
cd "$(dirname "$0")"
box=../../.cache/exam
n=0
while [ "$n" -lt "$(cat $box/faults/count)" ]; do
  adapter/prepare.sh "$PWD/$box/faults/$n"
  (cd adapter && cargo build --release --offline -q 2>/dev/null) || { echo "fault $n does not build"; exit 1; }
  for k in "" -fit; do adapter/target/release/exam-adapter $box/runs/1/questions$k.jsonl > "$box/faults/$n/port$k.jsonl"; done
  n=$((n + 1))
done
adapter/prepare.sh
(cd adapter && cargo build --release --offline -q)
