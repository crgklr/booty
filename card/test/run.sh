#!/bin/bash
# Test the card inside the build box: run.sh [programs|image|grow|repair|boot|old|cuts|update]...
# Only image files are used. The box cannot see a real disk.
set -uo pipefail
cd /project/card
[ $# -gt 0 ] || set -- programs image grow repair boot old cuts update
case "$*" in programs) ;; *) bash test/ready.sh "$@" || exit 1 ;; esac
failed=0
for part in "$@"; do
  echo "== $part"
  if bash "test/$part.sh"; then echo "== $part: passed"; else echo "== $part: FAILED"; failed=1; fi
done
exit $failed
