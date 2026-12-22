# A new Booty arriving on the card: a good one, a forged one, one that crashes. In QEMU.
. test/common.sh
. test/qemu.sh
[ -f keys/booty-update.key ] || { fail "this image's signing key is not here"; finish; }
# In a USB card reader: these starts write a lot, and QEMU's card slot breaks down under that. See README.md.
socket=usb
boot_files
new_card
remote_login
updates=/tmp/updates
app=/tmp/app
rm -rf /tmp/app
unsquashfs -q -n -no-xattrs -d /tmp/whole -o $((SYSTEM_START_MIB * 1048576)) $image opt/booty >/dev/null && mv /tmp/whole/opt/booty $app
mkdir -p $updates
make() { # make <version> [crash | silent]
  local tree
  tree=$(mktemp -d)
  cp -r "$app" "$tree/app"
  echo "$1" >"$tree/app/VERSION"
  case ${2:-} in
    crash) printf '#!/bin/sh\necho crashing\nexit 1\n' >"$tree/app/bin/booty-cabinetd" ;;
    silent) printf '#!/bin/sh\necho silent door\nexec sleep 1000000\n' >"$tree/app/bin/booty-door" ;;
  esac
  mksquashfs "$tree/app" "$tree/app.squashfs" -noappend -all-root -quiet -no-progress >/dev/null
  minisign -S -s keys/booty-update.key -m "$tree/app.squashfs" -t "$1" >/dev/null
  tar -C "$tree" -cf "$updates/$1.booty" app.squashfs app.squashfs.minisig
}
make test
mv $updates/test.booty $updates/Test.booty
make 1.0.0
make 1.1.0 crash
cp $updates/1.0.0.booty $updates/forged.booty
printf x | dd of=$updates/forged.booty bs=1 seek=300000 conv=notrunc status=none
log=$work/update.log
start_with() { # start_with <update file> <text to wait for>
  shared mdel $card '::*.booty' 2>/dev/null
  shared mcopy $card "$updates/$1" ::
  pi_on $log
  until_says $log "$2" 1200
}
start_with forged.booty 'stand-in door ready' && grep -aq 'forged.booty is not a whole, genuine' $log && grep -aq 'running Booty 0.0.1' $log &&
  ok "a damaged or forged update is refused and Booty starts" || fail "forged"
pi_off
start_with 1.0.0.booty 'Booty 1.0.0 runs: keeping it' && ok "a good update runs and is kept" || fail "good update"
sleep 5
pi_off
start_with Test.booty 'stand-in door ready' && grep -aq 'running the test version' $log && ok "a test version runs while it is on the card" || fail "test version"
pi_off
start_with 1.1.0.booty 'Booty 1.1.0 does not run' && grep -aq 'Going back to 1.0.0' $log && ok "one that crashes is found out" || fail "crashing update"
wait $pi_pid # it restarts by itself, which ends QEMU here
pi_on $log
until_says $log 'stand-in door ready' 900 && grep -aq 'running Booty 1.0.0' $log && ok "and the last good one is back, with 1.1.0 not tried again" || fail "going back"
pi_off

# A door that never draws. Without a screen that is not its fault, however often; with one it is.
make 1.1.5 silent
for try in 1 2 3 4; do
  start_with 1.1.5.booty 'Booty 1.1.5 could not be tried without a screen' || fail "start $try without a screen"
  sleep 3
  pi_off
done
pi_on $log
until_says $log 'silent door' 900
grep -aq 'running Booty 1.1.5' $log && ok "without a screen a new one is never blamed" || fail "it was blamed without a screen"
# QEMU has no screen, so the kernel's word for one is put in its place.
pi 'mount -t tmpfs none /sys/class/drm && mkdir /sys/class/drm/card0-HDMI-A-1 && echo connected >/sys/class/drm/card0-HDMI-A-1/status && systemctl restart booty-app-check' ||
  fail "could not pretend a screen"
until_says $log 'Booty 1.1.5 does not run: its screens stop. Going back to 1.0.0' 400 && ok "with a screen, a door that never draws is found out" || fail "a silent door was not found out"
wait $pi_pid

# Three starts that never reach the end of the trial: the plug is pulled each time, or the new one hangs the Pi.
make 1.2.0
for try in 1 2 3; do
  start_with 1.2.0.booty 'running Booty 1.2.0' || fail "start $try on trial"
  sleep 3
  pi_off
done
pi_on $log
until_says $log 'running Booty' 900 && grep -aq 'running Booty 1.0.0' $log && ok "three starts that never got through: back to the last good one" || fail "three tries"
pi_off
grep -a 'Booty' $log | grep -a 'app-start' | tail -3 | cut -c1-150 | sed 's/^/        /'
rm -f $card
finish
