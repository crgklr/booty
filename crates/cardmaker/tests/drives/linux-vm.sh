#!/bin/sh
# Runs tests/drives.rs in a computer of its own (QEMU) that sees none of this one's disks: only files in target/vm.
#   linux-vm.sh [the real booty-*.img.xz, to make an SD card of as well]
set -eu
image=${1:+$(realpath "$1")}
here=$(cd "$(dirname "$0")" && pwd)
cd "$here/../../../.."
mkdir -p target/vm/test

program=$(BOOTY_CPUS=2 BOOTY_JOBS=2 BOOTY_MEMORY=2g ./dev.sh env CARGO_TARGET_DIR=/app/target/drives CARGO_PROFILE_DEV_OPT_LEVEL=1 \
  cargo test -p booty-cardmaker --test drives --no-run --message-format=json |
  sed -n 's|.*"executable":"/app/\([^"]*/drives-[^"]*\)".*|\1|p')
cp "$program" target/vm/test/drives
cp "$here/linux.sh" target/vm/test/
if [ -n "$image" ]; then cp "$image" target/vm/test/booty.img.xz; fi
cd target/vm

if [ ! -f system.img ] || [ "$here/Containerfile" -nt system.img ] || [ "$here/booty-test.service" -nt system.img ]; then
  podman build -q -t booty-cardmaker-vm "$here"
  podman run --rm booty-cardmaker-vm sh -c 'cat /boot/vmlinuz-*' >kernel
  podman run --rm booty-cardmaker-vm sh -c 'cat /boot/initrd.img-*' >initrd
  box=$(podman create booty-cardmaker-vm)
  podman export "$box" >system.tar
  podman rm "$box" >/dev/null
  truncate -s 0 system.img && truncate -s 3G system.img
  # Its own mkfs can read a tar file; not every one can.
  podman run --rm --security-opt label=disable -v "$PWD":/vm booty-cardmaker-vm mkfs.ext4 -q -F -d /vm/system.tar /vm/system.img
  truncate -s 0 system.tar
fi
truncate -s 0 test.img large.img big.img other.img small.img locked.img slot.img inside.img emmc.img
truncate -s 700M test.img
mkfs.ext4 -q -F -d test test.img
truncate -s 60000M large.img
truncate -s 14000M big.img other.img locked.img
truncate -s 16G slot.img emmc.img
truncate -s 64M small.img inside.img

file() { echo "id=$1,file=$1.img,format=raw,cache=unsafe,discard=unmap,detect-zeroes=unmap"; }
set -- -device qemu-xhci,id=usb
for name in big other small large; do
  set -- "$@" -drive "if=none,$(file $name)" -device "usb-storage,bus=usb.0,drive=$name,serial=$name,removable=on"
done
set -- "$@" -drive "if=none,readonly=on,$(file locked)" -device "usb-storage,bus=usb.0,drive=locked,serial=locked,removable=on" \
  -device sdhci-pci,id=slot -drive "if=none,$(file slot)" -device sd-card,drive=slot \
  -device sdhci-pci,id=board -drive "if=none,$(file emmc)" -device emmc,drive=emmc
timeout 1500 nice qemu-system-x86_64 -enable-kvm -cpu host -smp 2 -m 1536 -nographic -no-reboot -nic none \
  -kernel kernel -initrd initrd -append "root=/dev/vda rw console=ttyS0 quiet booty.test=1 systemd.mask=serial-getty@ttyS0.service" \
  -drive "if=virtio,$(file system)" -drive "if=virtio,$(file test)" \
  -device ahci,id=sata -drive "if=none,$(file inside)" -device ide-hd,bus=sata.0,drive=inside \
  "$@" </dev/null | tee log
grep -q 'BOOTY TEST EXIT 0' log

# Then the Pi's own program looks at what was made. It must find nothing to do.
cd ../..
for disk in big large; do
  ./dev.sh cargo run -q --manifest-path card/programs/Cargo.toml --target-dir target/programs -p booty-card -- \
    grow "target/vm/$disk.img" | tee target/vm/pi.txt
  tr '\n' ' ' <target/vm/pi.txt | grep -q 'grown=false exfat=true state=clean'
done
