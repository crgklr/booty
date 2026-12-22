#!/bin/sh
# Ask the rom port every question in these runs and judge it: run_rom.sh 1 2 ...   (after building adapter-rom)
cd "$(dirname "$0")"
py="../../.cache/exam/py3.14/bin/python -W ignore"
bad=0
for n in "$@"; do
  d=../../.cache/exam/runs/$n
  nice $py port_rom.py fit "$d/questions.jsonl" "$d/answers.jsonl" || exit 2
  nice adapter-rom/target/release/exam-adapter-rom "$d/questions.jsonl" > "$d/port-rom.jsonl" || exit 2
  nice adapter-rom/target/release/exam-adapter-rom "$d/rom-questions-fit.jsonl" > "$d/port-rom-fit.jsonl" || exit 2
  nice $py port_rom.py judge "$d" || bad=1
done
exit $bad
