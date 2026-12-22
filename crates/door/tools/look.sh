#!/bin/bash
# Pictures and recordings of the door, taken inside the build box on a screen nobody sees.
#
#   ./dev.sh crates/door/tools/look.sh picture <name> <seconds to wait> [VARIABLE=value ...]
#   ./dev.sh crates/door/tools/look.sh film <name> <seconds> <xdotool script file or -> [VARIABLE=value ...]
#
# Results go to shots/, which is not in git because they contain game art. Build with --profile look --features dev first.
set -euo pipefail
kind=$1 name=$2
door=${DOOR:-target/look/booty-door}
mkdir -p shots
# Without GLX the door draws through EGL, as it does on the Pi, so clips take the same road too.
Xvfb :9 -screen 0 1280x800x24 -nolisten tcp -extension GLX >/dev/null 2>&1 &
screen=$!
export DISPLAY=:9 RUST_LOG=${RUST_LOG:-warn,booty_door=info}
until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep 0.05; done
xdotool mousemove 1279 799

# CABINET="--speed 30000000 ..." puts the real cabinet service and its pretend cabinet behind the door. A film's script
# can type to it: echo off >/tmp/cabinet-in. Build it with: cargo build --profile look -p booty-cabinetd --example pretend_cabinet
if [ -n "${CABINET:-}" ]; then
    export BOOTY_SOCKET=/tmp/booty-pretend/cabinet.sock
    mkfifo /tmp/cabinet-in
    target/look/examples/pretend_cabinet $CABINET <>/tmp/cabinet-in >"shots/$name.cabinet.log" 2>&1 & cabinet=$!
fi

finish() { rm -rf /tmp/cabinet-in /tmp/booty-pretend; kill "${cabinet:-}" 2>/dev/null || true; kill "${app:-}" 2>/dev/null || true; wait "${app:-}" 2>/dev/null || true; kill "$screen" 2>/dev/null || true; wait "$screen" 2>/dev/null || true; }
trap finish EXIT

case $kind in
picture)
    wait=$3; shift 3
    env "$@" "$door" 2>"shots/$name.log" & app=$!
    sleep "$wait"
    kill -0 "$app" || { cat "shots/$name.log"; exit 1; }
    import -window root "shots/$name.png"
    ;;
film)
    seconds=$3 script=$4; shift 4
    env "$@" "$door" 2>"shots/$name.log" & app=$!
    [ "$script" = - ] || { sleep "${LEAD:-2}"; }
    ffmpeg -v error -y -f x11grab -framerate "${RATE:-60}" -draw_mouse 0 -video_size 1280x800 -i :9 -t "$seconds" \
        -c:v libx264 -preset ultrafast -crf 16 -pix_fmt yuv420p "shots/$name.mp4" & film=$!
    sleep 0.3
    [ "$script" = - ] || bash "$script"
    wait "$film"
    kill -0 "$app" || { cat "shots/$name.log"; exit 1; }
    ;;
esac
grep -E "WARN|ERROR|panic" "shots/$name.log" || true
