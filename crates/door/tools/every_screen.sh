#!/bin/bash
# Pictures of every screen at one display size, into shots/. Build as for look.sh first, then:
#   BOOTY_MEMORY=6g ./dev.sh crates/door/tools/every_screen.sh 1024x600 20
# The second number is the first of five X displays to use.
export SIZE=$1 B=$2
one() { IFS='|' read -r name cab scr extra <<<"$1"; AT=$((B + $2)) crates/door/tools/look.sh picture "$SIZE-$name" 6 BOOTY_DEV_LIBRARY=mine BOOTY_VIDEO=none BOOTY_DEV_CABINET=$cab BOOTY_DEV_SCREEN=$scr $extra >/dev/null 2>&1 || echo "FAILED $name"; }
export -f one
n=0
while read -r l; do [ -n "$l" ] && { one "$l" $((n % 5)) & n=$((n+1)); [ $((n % 5)) = 0 ] && wait; }; done <<'L'
01home|empty|home
02homestrip|loaded:146|home:naomi
03system|empty|system:naomi
04listall|empty|list:all
05listnaomi|empty|list:naomi
06kinds|empty|kinds:naomi
07wall|empty|wall
08fav1|empty|favorites
09favs|empty|favorites|BOOTY_DEV_FAVORITES=135,146,114
10shelf|empty|shelf:all:146
11page|empty|page:146
12options|empty|options:146
13replace|loaded:146|replace:114
14loading|sending:114@64|cabinet
15loadlow|sending:114@10|cabinet
16playing|loaded:146|cabinet
17cancel|sending:114@64|cancel
18set0|empty|settings:0
19set1|empty|settings:1
20set2|empty|settings:2
21set3|empty|settings:3
22set4|empty|settings:4
23pick|empty|pick
24address|empty|address
25name|empty|name
26shutdown|empty|shutdown
27idle|empty|idle
28setup|none|setup
29lost|failed:114:connection_lost:2@64|cabinet
30reach|failed:114:cannot_reach:2+146|cabinet
31power|failed:114:needs_power_cycle:2|cabinet
32wrong|failed:114:wrong_system:1|cabinet
33other|failed:114:other:1|cabinet
34nogames|empty|home|BOOTY_DEV_LIBRARY=none
L
wait
