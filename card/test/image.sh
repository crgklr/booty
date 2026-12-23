# The image's structure and files, without starting it.
. test/common.sh
sfdisk -d $image 2>/dev/null | sed 's/^/        /'
check "the partition table has PI-SYSTEM and BOOTY only" sh -c "sfdisk -d $image 2>/dev/null | grep -c start= | grep -qx 2"
[ "$(number_at $image 440)" = $((0x$CARD_SIGNATURE)) ] && ok "Booty's signature" || fail "signature"

dd if=$image of=$work/boot.fat bs=1M skip=$BOOT_START_MIB count=$BOOT_MIB conv=sparse status=none
check "PI-SYSTEM is sound" fsck.vfat -n $work/boot.fat
boot() { mtype -i $work/boot.fat "::$1"; }
for file in bootcode.bin start.elf fixup.dat start4.elf fixup4.dat kernel8.img initramfs8 config.txt cmdline.txt screen.txt \
  bcm2710-rpi-3-b.dtb bcm2710-rpi-3-b-plus.dtb bcm2711-rpi-4-b.dtb bcm2712-rpi-5-b.dtb bcm2712d0-rpi-5-b.dtb \
  overlays/vc4-kms-v3d.dtbo overlays/vc4-kms-v3d-pi5.dtbo overlays/disable-wifi.dtbo overlays/disable-bt.dtbo overlays/overlay_map.dtb; do
  boot "$file" >/tmp/file 2>/dev/null && [ -s /tmp/file ] && ok "$file ($(stat -c %s /tmp/file))" || fail "$file is missing"
done
[ "$(boot cmdline.txt | wc -l)" = 1 ] && ok "one kernel command line" || fail "cmdline.txt"
boot config.txt | awk 'length > 98 {exit 1}' && ok "config.txt lines fit" || fail "a config.txt line is over 98 characters"

dd if=$image of=$work/data.ext4 bs=1M skip=$DATA_START_MIB count=$DATA_MIB conv=sparse status=none
check "/data is sound" e2fsck -fn $work/data.ext4

split_shared $image $work/shared.fat
check "BOOTY is sound" fsck.exfat -n $work/shared.fat
[ "$(blkid -p -o value -s LABEL $work/shared.fat)" = "BOOTY GAMES" ] && ok "it is named BOOTY GAMES" || fail "the games drive has another name"
blkid -p $work/boot.fat $work/shared.fat $work/data.ext4 | sed 's/^/        /'
$shared_tool grow $image | sort | tr '\n' ' ' | grep -q '^exfat=true grown=false .*state=clean' && ok "the Pi finds nothing to do" || fail "the Pi would change it"

rm -rf /tmp/tree
check "the system opens" unsquashfs -q -n -no-xattrs -d /tmp/tree -o $((SYSTEM_START_MIB * 1048576)) $image
tree=/tmp/tree
awk -F: '$2 !~ /^[*!]/ {exit 1}' $tree/etc/shadow && ok "no account has a password" || fail "an account has a password"
awk -F: '$7 !~ /nologin|false|sync/ && $1 != "root" {print; exit 1}' $tree/etc/passwd && ok "no account but root has a shell" || fail "an account has a shell"
[ "$(grep '^i2c:' $tree/etc/group | cut -d: -f4)" = booty-door ] && ok "only the door may set the brightness" || fail "group i2c: $(grep '^i2c:' $tree/etc/group)"
[ -x $tree/usr/bin/vcgencmd ] && [ -x $tree/usr/bin/top ] && ok "vcgencmd and top are there for tests" || fail "vcgencmd or top is missing"
ls $tree/etc/ssh/ssh_host_* >/dev/null 2>&1 && fail "login keys are in the image" || ok "no login keys in the image"
[ ! -e $tree/usr/sbin/NetworkManager ] && [ ! -e $tree/usr/sbin/wpa_supplicant ] && [ ! -e $tree/usr/lib/firmware/brcm ] && ok "no Wi-Fi" || fail "Wi-Fi parts are present"
find $tree/etc/systemd/system -name '*.wants' | grep -q . && fail "something starts that booty.target does not name" || ok "only booty.target says what starts"
check "the service files are right" systemd-analyze verify --root=$tree --man=no --recursive-errors=no booty.target booty-door.service booty-cabinetd.service booty-power-off.path booty-test.service

# Every library the two programs ask for is in the system
for program in $tree/opt/booty/bin/*; do
  missing=$(aarch64-linux-gnu-objdump -p "$program" | awk '/NEEDED/{print $2}' | while read -r library; do
    [ -e "$tree/usr/lib/aarch64-linux-gnu/$library" ] || [ -e "$tree/usr/lib/$library" ] || echo "$library"
  done)
  [ -z "$missing" ] && ok "$(basename "$program") has its libraries" || fail "$(basename "$program") needs $missing"
done
finish
