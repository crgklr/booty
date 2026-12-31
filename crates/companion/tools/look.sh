#!/bin/sh
# Pictures of every screen, made in the build box on a display nobody sees: ./dev.sh crates/companion/tools/look.sh [name...]
# They go to shots/companion. With SIZE=900x600 (or any other) the window has that size,
# in pixels of the screen: at 125%, SIZE=1125x750 WINIT_X11_SCALE_FACTOR=1.25.
set -eu
size=${SIZE:-1200x760}
out=${OUT:-shots/companion/$size}
mkdir -p "$out"
cargo build -q -p booty-companion --features dev
export BOOTY_DEV_STAGE="${STAGE:-1000}" BOOTY_DEV_PACE="${PACE:-20}" LIBGL_ALWAYS_SOFTWARE=1

# Without -noreset the pointer goes back to the middle, over the windows, whenever none of them is open.
Xvfb :9 -screen 0 2400x1600x24 -nolisten tcp -noreset >/dev/null 2>&1 &
screen=$!
trap 'kill $screen' EXIT
export DISPLAY=:9
until xdotool getdisplaygeometry >/dev/null 2>&1; do sleep 0.05; done
xdotool mousemove 2399 1599

# look NAME [VARIABLE=VALUE ...] SCRIPT: runs the script and takes a picture at its end. Four at a time.
turn=0 running=
look() {
    name=$1; shift
    if [ -n "$names" ] && ! echo " $names " | grep -q " $name "; then return 0; fi
    settings="BOOTY_DEV_FOLDER=/tmp/booty-dev-$name"
    while [ $# -gt 1 ]; do settings="$settings $1"; shift; done
    # shellcheck disable=SC2086 # the settings are several words
    env $settings BOOTY_DEV="size $(echo "$size" | tr x ' '); wait 200; $1; shot $out/$name.png; quit" \
        timeout 60 target/debug/booty-companion 2>&1 | grep -v "xdg desktop settings\|opens at" | sed "s/^/$name: /" &
    running="$running $!"
    turn=$((turn + 1))
    if [ $((turn % 4)) -eq 0 ]; then finish; fi
}
finish() { for job in $running; do wait "$job" || true; done; running=; }
names=$*
card="SanDisk Ultra"

look 1-put-in "wait 700"
look 1-goes-in "booty 64 15 $card; wait 100"
look 2-one "insert 64 $card; wait 1800"
look 2-three "insert 64 $card; insert 32 Kingston Canvas; booty 128 12 Samsung EVO; booty 16 3 Old One; wait 2500; point 1"
look 3-erase "insert 64 $card; wait 1500; pick 0; wait 900"
look 3-erase-booty "booty 64 15 $card; wait 3000; over; wait 900"
look 4-getting BOOTY_DEV_STAGE=12000 "insert 64 $card; wait 1500; pick 0; go; wait 6500"
look 4-asking BOOTY_DEV_STAGE=1500 "insert 64 $card; wait 1500; pick 0; go; wait 4000"
look 4-writing BOOTY_DEV_STAGE=6000 "insert 64 $card; wait 1500; pick 0; go; wait 22600"
look 4-checking BOOTY_DEV_STAGE=5000 "insert 64 $card; wait 1500; pick 0; go; wait 22500"
look 4-no-good "insert 64 $card; fail CheckingCard 0.3 BadCard; wait 1500; pick 0; go; wait 7000"
look 4-not-finished "insert 64 $card; wait 1500; pick 0; go; wait 4600; stop; wait 1500"
look 4-offline "insert 64 $card; fail Downloading 0.5 Offline; wait 1500; pick 0; go; wait 2000"
look 4-permission "insert 64 $card; fail Asking 0 NotAllowed; wait 1500; pick 0; go; wait 4000"
look 4-locked "insert 64 $card; fail Asking 0 Locked; wait 1500; pick 0; go; wait 4000"
look 4-offline-before BOOTY_DEV_OFFLINE=1 "insert 64 $card; wait 1500; pick 0; go; wait 2000"
look 4-old-app BOOTY_DEV_OLD_APP=1 "insert 64 $card; wait 1500; pick 0; wait 900"
look 4-no-image BOOTY_DEV_NO_IMAGE=1 "insert 64 $card; wait 1500; pick 0; wait 900"
look 5-no-games "booty 64 0 $card; wait 2500"
look 5-seven "booty 64 7 $card; known me; wait 6000"
look 5-hover "booty 64 5 $card; known me; wait 5000; hover 3; wait 900"
look 5-copying BOOTY_DEV_PACE=120 "booty 64 3 $card; known me; wait 2500; drop /a.bin /b.bin /c.bin; wait 7000"
look 5-copied "booty 64 3 $card; known me; wait 2500; drop /a.bin /b.bin; wait 5000"
look 5-open "booty 64 8 $card; known me; wait 6000; step 1; step 1; wait 900"
look 5-pick "booty 64 8 $card; known me; wait 6000; step 1; step 1; mark 1; wait 900"
look 5-pick-more "booty 64 8 $card; known me; wait 6000; mark 1; mark 4; mark 5; step 1; step 1; step 1; wait 900"
look 5-pick-long "booty 64 8 $card; known me; wait 6000; mark 7; wait 900"
look 5-falling BOOTY_DEV_PACE=400 "booty 64 8 $card; wait 7500; mark 1; mark 4; wait 400; remove; wait 130"
look 5-removing BOOTY_DEV_PACE=400 "booty 64 8 $card; wait 7500; mark 1; mark 4; wait 400; remove; wait 2300"
look 5-removed "booty 64 8 $card; known me; wait 6000; mark 1; mark 4; wait 400; remove; wait 2500"
look 5-art BOOTY_DEV_PACE=60 "booty 64 8 $card; known me; wait 3500"
look 6-sign-in-needed "booty 64 8 $card; wait 4500"
look 6-open-and-notice "booty 64 8 $card; wait 4500; step 1; wait 900"
look 6-tomorrow "booty 64 8 $card; known quota; wait 6000"
look 6-offline "booty 64 8 $card; known offline; wait 3000"
look 6-full "booty 64 3 $card; known me; wait 3000; drop /a-big.bin /b-big.bin /c-big.bin /d.bin; wait 4000"
look 6-full-pick "booty 64 3 $card; known me; wait 3000; drop /a-big.bin /b-big.bin /c-big.bin /d.bin; wait 4000; mark 0; wait 900"
look 6-stuck "booty 64 3 $card; known me; wait 3000; drop /unknown-stuck.bin; wait 5000; mark 3; wait 300; remove; wait 1500"
look 6-no-art BOOTY_DEV_NO_SITE=1 "booty 64 8 $card; wait 4500"
look 6-left-out "booty 64 3 $card; known me; wait 3000; drop /holiday-text.txt /mvsc2-there.bin /old-7z.7z /new.bin; wait 5000; left; wait 900"
look 6-left-out-key "booty 64 3 $card; known me; wait 3000; drop /holiday-text.txt /new.bin; wait 5000"
look 6-pulled BOOTY_DEV_PACE=100 "booty 64 3 $card; known me; wait 3000; drop /a.bin /b.bin; wait 2000; pull; wait 2200"
look 7-sign-in "booty 64 8 $card; wait 4500; notice; wait 900"
look 7-wrong "booty 64 8 $card; wait 4500; notice; wait 500; login wrong; wait 900"
look 8-old-app BOOTY_DEV_OLD_APP=1 "booty 64 5 $card; known me; wait 5000"
look 8-update "booty 64 5 $card; version 0.1.0; known me; wait 5000"
look 8-updating BOOTY_DEV_STAGE=3000 "booty 64 5 $card; version 0.1.0; known me; wait 5000; update; wait 5500"
look 9-hold-on BOOTY_DEV_PACE=3000 "booty 64 2 $card; known me; wait 8000; eject; wait 700"
look 9-in-the-pi "booty 64 5 $card; known me; wait 5000; eject; wait 1500"
look 10-settings "booty 64 5 $card; known me; wait 5000; settings; wait 1200"
look 10-report HOME=/tmp/booty-report-home "booty 64 5 $card; known me; wait 5000; settings; wait 900; report; wait 1500"
look 10-no-card "wait 900; settings; wait 1200"
look 10-new-app BOOTY_DEV_NEW_APP=0.4.0 "booty 64 5 $card; version 0.2.0; known me; wait 5000; settings; wait 1200"
look 10-new-booty "booty 64 5 $card; version 0.1.0; known me; wait 5000; settings; wait 1200"
look 10-both BOOTY_DEV_NEW_APP=0.4.0 "booty 64 5 $card; version 0.1.0; known me; wait 5000; settings; wait 1200"
look 10-getting BOOTY_DEV_NEW_APP=0.4.0 "booty 64 5 $card; version 0.1.0; known me; wait 5000; settings; wait 1200; renew; wait 1700"
look 10-failed BOOTY_DEV_NEW_APP=0.4.0 BOOTY_DEV_APP_FAILS=1 "booty 64 5 $card; version 0.1.0; known me; wait 5000; settings; wait 1200; renew; wait 6000"
look 10-from-site BOOTY_DEV_NEW_APP=0.4.0 BOOTY_DEV_NO_RENEW=1 "booty 64 5 $card; version 0.1.0; known me; wait 5000; settings; wait 1200"
look 5-news BOOTY_DEV_NEW_APP=0.4.0 "booty 64 5 $card; version 0.2.0; known me; wait 5000"
finish
