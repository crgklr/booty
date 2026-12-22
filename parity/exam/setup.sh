#!/bin/sh
# Recreate everything the exam needs, offline: ./setup.sh [scratch folder]
# The original tools come from preserved/, unmodified. Nothing is downloaded: pycryptodome and
# typing_extensions are taken from uv's local cache, and the script stops if they are not there.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=${1:-${EXAM_WORK:-$here/../../.cache/exam}}
keep=$here/../../preserved/netboot
mkdir -p "$work"; work=$(cd "$work" && pwd)
[ -d "$work/src" ] || git clone -q "$keep/netboot-7283a49.bundle" "$work/src"
[ "$(git -C "$work/src" rev-parse --short=7 HEAD)" = 7283a49 ]
[ -z "$(git -C "$work/src" status --porcelain --untracked-files=no)" ]
[ -d "$work/arcadeutils-0.1.11" ] || tar xzf "$keep/arcadeutils-0.1.11.tar.gz" -C "$work"
for v in ${EXAM_PYTHONS:-3.14}; do
  [ -x "$work/py$v/bin/python" ] || uv venv -q --offline --python "$v" "$work/py$v"
  uv pip install -q --offline -p "$work/py$v/bin/python" "${EXAM_DES:-pycryptodome}" typing_extensions
done
echo "ready: $work"
