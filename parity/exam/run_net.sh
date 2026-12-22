#!/bin/sh
# Ask the netdimm port every question in these runs and judge it: run_net.sh 1 2 ...   (after building adapter)
cd "$(dirname "$0")"
py="../../.cache/exam/py3.14/bin/python -W ignore"
bad=0
for n in "$@"; do
  d=../../.cache/exam/runs/$n
  nice $py port_net.py fit "$d/questions.jsonl" "$d/answers.jsonl" || exit 2
  for k in "" -fit; do nice adapter/target/release/exam-adapter "$d/questions$k.jsonl" > "$d/port$k.jsonl" || exit 2; done
  nice $py port_net.py judge "$d" || bad=1
done
exit $bad
