#!/bin/bash
# Build the read-only system: Raspberry Pi OS's own packages, then our files.
set -euo pipefail
. ./layout.env
root=/tmp/system

if [ -z "${BOOTY_PRIVATE:-}" ]; then
  # An arm64 emulator registered for this box alone; the computer's own list is not touched.
  exec env BOOTY_PRIVATE=1 unshare -m "$0" "$@"
fi
mount -t binfmt_misc none /proc/sys/fs/binfmt_misc
printf '%s' ':qemu-aarch64:M::\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x02\x00\xb7\x00:\xff\xff\xff\xff\xff\xff\xff\x00\xff\xff\xff\xff\xff\xff\xff\xff\xfe\xff\xff\xff:/usr/bin/qemu-aarch64-static:OCF' \
  >/proc/sys/fs/binfmt_misc/register

wanted=$(cat system/packages image/build-base.sh | sha256sum | cut -c1-16)
if [ "$(cat build/base.id 2>/dev/null)" != "$wanted" ]; then
  image/build-base.sh
  echo "$wanted" >build/base.id
fi

mkdir /tmp/system
tar -xpf build/base.tar -C $root --exclude='./dev/*'
dpkg-query --admindir=$root/var/lib/dpkg -W -f '${Package} ${Version}\n' >build/packages.txt

# What the Pi's firmware needs, for the PI-SYSTEM drive
kernel=$(basename $root/lib/modules/*-rpi-v8)
rm -rf build/boot
mkdir -p build/boot/overlays
cp $root/boot/vmlinuz-"$kernel" build/boot/kernel8.img
cp $root/usr/lib/raspi-firmware/{bootcode.bin,start.elf,start4.elf,fixup.dat,fixup4.dat,LICENCE.broadcom} build/boot/
cp $root/usr/lib/linux-image-"$kernel"/broadcom/bcm27{10,11,12}*.dtb build/boot/
cp $root/usr/lib/linux-image-"$kernel"/overlays/* build/boot/overlays/

# The start code: two programs and one module
start=$(mktemp -d)
mkdir -p "$start"/{bin,proc,sys,dev,root}
cp system/start/init "$start/init"
cp $root/usr/bin/busybox "$start/bin/"
cp build/tools/booty-card "$start/bin/"
module=$(find $root/lib/modules/"$kernel" -name 'squashfs.ko*')
[ -z "$(modinfo -F depends "$module")" ] || { echo "squashfs needs other modules now" >&2; exit 1; }
xz -dc "$module" >"$start/squashfs.ko" 2>/dev/null || cp "$module" "$start/squashfs.ko"
(cd "$start" && find . | LC_ALL=C sort | cpio -o -H newc --reproducible -R 0:0 --quiet | zstd -19 -q) >build/boot/initramfs8

# Our own files
cp -r --no-preserve=ownership system/files/. $root/
install -m 0755 build/tools/booty-card $root/usr/lib/booty/
install -m 0644 build/update.pub $root/usr/lib/booty/
mkdir -p $root/{data,games,opt/booty}
cp -r --no-preserve=ownership build/app/. $root/opt/booty/
chroot $root systemd-sysusers
sed -i 's/^root:[^:]*:/root:*:/' $root/etc/shadow

# The same number on every card is fine: it is never on a network with another.
echo b0071e5db0071e5db0071e5db0071e5d >$root/etc/machine-id
: >$root/etc/resolv.conf

units=$root/etc/systemd/system
rm -rf /tmp/system/etc/systemd/system/*.wants
ln -sf booty.target "$units/default.target"
for unit in getty@.service autovt@.service serial-getty@.service console-getty.service systemd-logind.service \
  systemd-networkd-wait-online.service systemd-timesyncd.service systemd-random-seed.service \
  systemd-remount-fs.service systemd-update-utmp.service ctrl-alt-del.target \
  ssh.service ssh.socket sshd-keygen.service e2scrub_reap.service e2scrub_all.timer fstrim.timer dpkg-db-backup.timer \
  systemd-ask-password-wall.path systemd-ask-password-console.path systemd-networkd-persistent-storage.service \
  systemd-pcrphase.service systemd-pcrphase-sysinit.service systemd-tpm2-setup.service systemd-tpm2-setup-early.service \
  systemd-hibernate-clear.service dbus.service dbus.socket systemd-rfkill.service systemd-rfkill.socket; do
  ln -sf /dev/null "$units/$unit"
done

# Looking through every video plugin takes seconds on a Pi, so it is done here once. At each start the door
# gets a copy and GStreamer only looks again at the ones that depend on the hardware it finds.
chroot $root env GST_REGISTRY=/usr/lib/booty/gstreamer.registry gst-inspect-1.0 >/dev/null 2>&1
[ -s $root/usr/lib/booty/gstreamer.registry ]
chmod 0644 $root/usr/lib/booty/gstreamer.registry
chroot $root ldconfig

# The first picture as the screen's memory holds it, for screens of 16 and of 32 bits.
cp image/first-picture.png $root/tmp/
for kind in 16:RGB16 32:BGRx; do
  chroot $root gst-launch-1.0 -q filesrc location=/tmp/first-picture.png ! pngdec ! videoconvert dither=none ! \
    "video/x-raw,format=${kind#*:}" ! filesink location="/usr/lib/booty/first-picture.${kind%:*}"
  [ "$(stat -c %s "$root/usr/lib/booty/first-picture.${kind%:*}")" = $((1280 * 800 * ${kind%:*} / 8)) ]
done

# Nothing here is used again: PI-SYSTEM has the kernel, and packages are never installed on the Pi.
rm -rf /tmp/system/boot/* /tmp/system/usr/lib/raspi-firmware /tmp/system/usr/lib/linux-image-* \
  /tmp/system/*.core /tmp/system/var/{cache,lib/apt,log,tmp}/* /tmp/system/tmp/* /tmp/system/run/* /tmp/system/etc/ssh/ssh_host_*
touch $root/usr/lib/clock-epoch

rm -f build/system.squashfs
mksquashfs $root build/system.squashfs -noappend -no-xattrs -comp zstd -Xcompression-level 19 -b 128K -processors 2 -mem 512M -quiet -no-progress
size=$(stat -c %s build/system.squashfs)
echo "system: $((size / 1048576)) MiB, of $SYSTEM_MIB"
[ "$size" -le $((SYSTEM_MIB * 1048576)) ]
