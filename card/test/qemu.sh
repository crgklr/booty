# Starting the image in QEMU's Raspberry Pi 3B. Sourced by the tests that do.
#
# What this is: the real kernel, start code, system, services and sections, on emulated Pi 3 processors with an
# emulated card. What it is not: QEMU has no Pi firmware, so bootcode.bin, start.elf and config.txt are not
# used (the kernel, start code and command line are handed over directly, taken from the image); there is no
# graphics processor, HDMI or video decoder; the network is a USB adapter; and timing means nothing. Its watchdog
# has no timer: arming it restarts the machine at once, so here, and only here, it is left alone.
card=$work/pi.img
pi_pid=
new_card() { card $card 34359738368; } # QEMU wants a power of two: 32 GiB
boot_files() {
  dd if=$image of=$work/boot.fat bs=1M skip=$BOOT_START_MIB count=$BOOT_MIB conv=sparse status=none
  for file in kernel8.img initramfs8 cmdline.txt bcm2710-rpi-3-b.dtb overlays/disable-bt.dtbo; do
    mcopy -n -o -i $work/boot.fat "::$file" $work/
  done
  # As config.txt asks the firmware to. It also gives the serial port to the console, where the tests listen.
  fdtoverlay -i $work/bcm2710-rpi-3-b.dtb -o $work/pi.dtb $work/disable-bt.dtbo
}
# In the card slot, or in a USB card reader.
card_in() {
  case $1 in
    sd) echo "-drive file=$card,if=sd,format=raw,cache=writethrough" ;;
    usb) echo "-drive file=$card,if=none,id=card,format=raw,cache=writethrough -device usb-storage,drive=card" ;;
  esac
}
# pi_on <log> [more for the kernel command line]
pi_on() {
  : >"$1"
  qemu-system-aarch64 -M raspi3b -m 1G -smp 4 -nographic -no-reboot -monitor none \
    -kernel $work/kernel8.img -initrd $work/initramfs8 -dtb $work/pi.dtb \
    -append "$(cat $work/cmdline.txt) console=ttyAMA0,115200 systemd.watchdog_sec=0 systemd.journald.forward_to_console=1 systemd.journald.max_level_console=info ${2:-}" \
    $(card_in "${socket:-sd}") \
    -device usb-net,netdev=wire -device usb-tablet \
    -netdev user,id=wire,net=192.168.1.0/24,host=192.168.1.1,restrict=on,hostfwd=tcp:127.0.0.1:2222-192.168.1.250:22 \
    -serial stdio </dev/null >"$1" 2>&1 &
  pi_pid=$!
}
# The plug is pulled: nothing is told, nothing is flushed.
pi_off() { kill -9 $pi_pid 2>/dev/null; wait $pi_pid 2>/dev/null; }
# until_says <log> <text> <seconds>
until_says() {
  local left=$3
  touch "$1"
  until grep -aq "$2" "$1"; do
    left=$((left - 1))
    [ $left -gt 0 ] && kill -0 $pi_pid 2>/dev/null || return 1
    sleep 1
  done
}
take_data() { dd if=$card of=$work/data.ext4 bs=1M skip=$DATA_START_MIB count=$DATA_MIB conv=sparse status=none; }
data_file() { debugfs -R "cat $1" $work/data.ext4 2>/dev/null; }
# Lets the tests log in to the card, as a developer would.
remote_login() {
  ssh-keygen -q -t ed25519 -N '' -f $work/key <<<y >/dev/null 2>&1
  mcopy -o -i "$card@@$((BOOT_START_MIB * 1048576))" $work/key.pub ::ssh-keys.txt
}
# Runs a command there, as soon as login is open.
pi() {
  until on_pi true || ! kill -0 $pi_pid 2>/dev/null; do sleep 3; done
  on_pi "$@"
}
on_pi() { ssh -q -i $work/key -p 2222 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=60 root@127.0.0.1 "$@"; }
