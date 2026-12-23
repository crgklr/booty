#!/bin/sh
# BOOTY as FAT32, as the first SD cards have it, as a file: old-shared.sh <file> <sectors at first> <most clusters> <start sector>
#
# It is formatted at its largest size, so its file table fits the largest card, and then told it is smaller.
# The file ends where the owner's files would begin: everything after that is empty and needs no writing.
set -eu
out=$1 first=$2 clusters=$3 start=$4
[ ! -e "$out" ] || { echo "$out already exists" >&2; exit 1; }
reserved=8192 # 4 MiB, so the files start on a card's own block boundaries
table=$(((clusters + 2 + 127) / 128))
truncate -s $(((reserved + 2 * table + clusters * 64) * 512)) "$out"
mkfs.vfat -F 32 -S 512 -s 64 -R $reserved -f 2 -h "$start" -n "BOOTY GAMES" -i B0071E5D "$out" >/dev/null
number() { printf "$(printf '\\%03o\\%03o\\%03o\\%03o' $(($1 & 255)) $(($1 >> 8 & 255)) $(($1 >> 16 & 255)) $(($1 >> 24 & 255)))"; }
at() { dd of="$out" bs=1 seek="$1" conv=notrunc status=none; }
for copy in 0 6; do
  number "$first" | at $((copy * 512 + 32))
  number 4294967295 | at $(((copy + 1) * 512 + 488))
done
