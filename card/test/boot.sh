# A first start and a second one, in QEMU. See qemu.sh for how that differs from a real Pi.
. test/common.sh
. test/qemu.sh
boot_files
new_card
remote_login
game="Pokémon and other long names, as some games have them - Ünder the Sea (USA, Rev A).bin"
head -c 2000000 /dev/urandom >"$games/Games/$game"
fill_games $card
log=$work/boot1.log
pi_on $log
if until_says $log 'stand-in door ready' 900; then ok "the first start reaches the door"; else fail "no door"; tail -40 $log; pi_off; finish; fi
until_says $log 'Server listening' 300 && ok "ssh-keys.txt opens remote login" || fail "no remote login"

grep -a -o 'CHECK [Fa].*' $log | sort -u | sed 's/^/        /'
grep -aq 'CHECK FAILED' $log && fail "the stand-ins could not do something, or could do too much" || ok "$(grep -ac 'CHECK ok' $log) permission checks"
[ "$(pi "sha256sum '/games/Games/$game'" | cut -d' ' -f1)" = "$(sha256sum "$games/Games/$game" | cut -d' ' -f1)" ] && ok "the Pi's kernel reads a game copied on a computer" || fail "game differs"
pi 'cat /run/booty/card.json; findmnt -no SOURCE,FSTYPE,OPTIONS / /data /games; for m in / /data /games; do findmnt -no TARGET,SOURCE,FSTYPE,OPTIONS $m; done; df -h /data /games; busybox ip addr | grep "inet\|state"; busybox ip route; busybox netstat -lntu; free -m; grep mmc /proc/partitions' | sed 's/^/        /'
[ "$(pi "grep -cE '^ *[0-9]+ (drm|input|video4linux|media|dma_heap|i2c|alsa)\$' /proc/devices")" = 7 ] && ok "every kind of device the door may use is known" || fail "some kinds of device are unknown: $(pi 'cat /proc/devices')"
pi 'systemctl --failed --no-legend' >/tmp/failed
[ -s /tmp/failed ] && { fail "services failed"; cat /tmp/failed; } || ok "no service failed"
pi 'touch /etc/x /games/x' 2>/dev/null && fail "the system or BOOTY can be written" || ok "system and BOOTY are read-only"
pi 'ps -eo user,comm | grep booty' | sed 's/^/        /'
pi 'for i in booty-door booty-cabinetd; do systemctl kill -s KILL $i; done; sleep 20; systemctl is-active booty-door booty-cabinetd; systemctl show -P NRestarts booty-door booty-cabinetd' | tr '\n' ' ' | grep -q 'active active 1 *1' && ok "both programs come back when killed" || fail "restart"
pi 'runuser -u booty-cabinet -- touch /run/booty-door/power-off' 2>/dev/null && fail "the cabinet service can turn the Pi off" || ok "only the door can turn the Pi off"
# A door that is frozen, then one that cannot draw for minutes on end, as when the screen is unplugged.
door_restarts() { pi 'systemctl show -P NRestarts booty-door'; }
cabinet=$(pi 'systemctl show -P MainPID -P NRestarts booty-cabinetd')
before=$(door_restarts)
pi 'systemctl kill -s STOP booty-door'
sleep 40
[ "$(door_restarts)" = "$before" ] && ok "a frozen door is given time" || fail "a frozen door was started again too soon"
sleep 45
[ "$(door_restarts)" = $((before + 1)) ] && ok "then it is started again" || fail "a frozen door stays"
pi 'touch /run/booty/cannot-draw'
sleep 400
silent=$(door_restarts)
[ "$silent" -ge $((before + 6)) ] && ok "a door that cannot draw is started again each time ($((silent - before - 1)) times)" || fail "it was given up after $silent"
pi 'rm /run/booty/cannot-draw'
sleep 70
silent=$(door_restarts)
sleep 130
[ "$(door_restarts)" = "$silent" ] && [ "$(pi 'systemctl is-active booty-door')" = active ] && ok "and stays once it can draw" || fail "it does not come back"
[ "$(pi 'systemctl show -P MainPID -P NRestarts booty-cabinetd')" = "$cabinet" ] && ok "the cabinet service never noticed" || fail "the cabinet service was started again too"
pi 'systemctl show -p Restart -p StartLimitIntervalUSec booty-door; journalctl -b | grep -i "booty-door.*watchdog"' | head -4 | cut -c1-150 | sed 's/^/        /'
pi 'cat /sys/class/watchdog/watchdog0/{identity,state,timeout}; systemctl show -p WatchdogDevice -p RuntimeWatchdogUSec' | sed 's/^/        /'
pi 'systemd-analyze time; systemd-analyze blame | head -12; systemd-analyze critical-chain booty-door.service --no-pager' | sed 's/^/        /'
pi 'systemctl list-units --type=service --state=running,exited --no-legend --plain | cut -d" " -f1' | tr '\n' ' ' | sed 's/^/        /'; echo
pi 'ls /sys/class/tty/tty1; cat /sys/class/tty/console/active; ls -l /dev/tty0 /dev/tty1' | sed 's/^/        /'
until_says $log 'Finished booty-logs' 300
pi 'touch /run/booty/press-shut-down'
until_says $log 'Turn the Pi off, as the door asked' 60 && for _ in $(seq 60); do kill -0 $pi_pid 2>/dev/null || break; sleep 1; done
kill -0 $pi_pid 2>/dev/null && fail "Shut Down does not turn the Pi off" || ok "Shut Down turns the Pi off"
pi_off

take_data
check "after Shut Down /data needs only its journal replayed" sh -c "e2fsck -p $work/data.ext4; [ \$? -le 1 ]"
[ "$(data_file /owner.db)" = stand-in ] && ok "the door's file is on the card" || fail "owner.db"
[ -n "$(data_file /system/logs/start-000001.txt)" ] && ok "a copy of the log is on the card" || fail "no log kept"
only_log_changed $card && ok "nothing on BOOTY changed but the log" || fail "the Pi changed BOOTY"
split_shared $card $work/shared.part
check "it is sound" fsck.exfat -n $work/shared.part
grep -aq '^======== start-000001.txt' $work/shared.part && grep -aq 'Turn the Pi off, as the door asked' $work/shared.part && ok "its log has the first start, up to Shut Down" || fail "Booty log.txt"
rm $work/shared.part

# The second start is a test, and from a USB card reader.
printf 'BOOTY_FPS=1\r\nBOOTY_DEV_SCREEN=page:114\r\nLD_PRELOAD=/games/x.so\r\nBOOTY_DATA=/games\r\nBOOTY_VIDEO=a b\r\n' >$games/Test.txt
fill_games $card
log=$work/boot2.log
socket=usb pi_on $log
until_says $log 'stand-in door ready' 900 && ok "the second start reaches the door" || fail "second start"
grep -a -o 'test settings:.*' $log | head -1 | sed 's/^/        /'
grep -aqF 'test settings: [("BOOTY_DATA", "/data"), ("BOOTY_DEV_SCREEN", "page:114"), ("BOOTY_FPS", "1")]' $log && ok "Test.txt sets what it may and nothing else" || fail "Test.txt"
until_says $log 'test-measure.*% of one core' 200 && ok "a test is measured" || fail "nothing is measured"
grep -a 'test-measure' $log | cut -c1-180 | sed 's/^/        /'
grep -a -o '{"games.*}' $log | head -1 | sed 's/^/        /'
pi_off
finish
