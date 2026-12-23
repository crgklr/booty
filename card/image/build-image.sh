#!/bin/sh
# Put the sections together into build/booty.img, and compress it for Raspberry Pi Imager.
# Only ever writes to that file.
set -eu
. ./layout.env
image=build/booty.img
version=$(cat build/app/VERSION)
sectors() { echo $(($1 * 2048)); }
put() { dd if="$1" of=$image bs=1M seek="$2" conv=notrunc,sparse status=none; }

rm -f build/booty.img build/*.part build/booty-*.img.xz*
{
  echo "label: dos"
  echo "label-id: 0x$CARD_SIGNATURE"
  echo "unit: sectors"
  echo "start=$(sectors $BOOT_START_MIB), size=$(sectors $BOOT_MIB), type=c, bootable"
  echo "start=$(sectors $SHARED_START_MIB), size=$(sectors $((SHARED_FIRST_END_MIB - SHARED_START_MIB))), type=c"
} >build/table.part
# sfdisk needs the file as long as the table says; it is cut back to what holds something at the end.
truncate -s ${SHARED_FIRST_END_MIB}M $image
sfdisk --quiet $image <build/table.part

echo "boot=booty booty.card=$CARD_SIGNATURE" \
  "booty.system=$(sectors $SYSTEM_START_MIB)+$(sectors $SYSTEM_MIB) booty.data=$(sectors $DATA_START_MIB)+$(sectors $DATA_MIB)" \
  "console=tty3 quiet loglevel=1 logo.nologo vt.global_cursor_default=0 consoleblank=0 net.ifnames=0 panic=10" >build/boot/cmdline.txt
truncate -s ${BOOT_MIB}M build/boot.part
mkfs.vfat -F 32 -s 2 -n PI-SYSTEM -i B0071E5C -h "$(sectors $BOOT_START_MIB)" build/boot.part >/dev/null
export MTOOLS_SKIP_CHECK=1
mcopy -s -i build/boot.part build/boot/* image/boot/* ::
put build/boot.part $BOOT_START_MIB

put build/system.squashfs $SYSTEM_START_MIB

# Its tables are written in full now, so the Pi does not do it later.
truncate -s ${DATA_MIB}M build/data.part
mkfs.ext4 -q -L booty-data -m 0 -E lazy_itable_init=0,lazy_journal_init=0 build/data.part
put build/data.part $DATA_START_MIB

image/make-shared.sh build/shared.part "$(sectors $((SHARED_FIRST_END_MIB - SHARED_START_MIB)))" "$SHARED_MAX_CLUSTERS" "$(sectors $SHARED_START_MIB)"
mmd -i build/shared.part ::Games ::Art
mcopy -i build/shared.part image/shared/* ::
# Asks a Mac not to fill the card with its search index and logs.
: >build/empty.part
mmd -i build/shared.part ::.fseventsd
mcopy -i build/shared.part build/empty.part ::.metadata_never_index
mcopy -i build/shared.part build/empty.part ::.fseventsd/no_log
# For the companion app, which offers an update only when it has a newer one.
mcopy -i build/shared.part build/app/VERSION ::.booty-version
mattrib -i build/shared.part +h ::.metadata_never_index ::.fseventsd ::.booty-version
# The image ends just after the file table and the few clusters used. The rest is empty and not written.
used=$(((8192 + 2 * ((SHARED_MAX_CLUSTERS + 2 + 127) / 128) + 64 * 64) * 512))
truncate -s $used build/shared.part
truncate -s $((SHARED_START_MIB * 1048576)) $image
put build/shared.part $SHARED_START_MIB
truncate -s $((SHARED_START_MIB * 1048576 + used)) $image
rm -f build/*.part

xz -T2 -6 -k -c --memlimit-compress=1GiB $image >"build/booty-$version.img.xz"
(cd build && sha256sum "booty-$version.img.xz" | tee "booty-$version.img.xz.sha256")
echo "image: $(($(stat -c %s $image) / 1048576)) MiB, $(($(stat -c %s "build/booty-$version.img.xz") / 1048576)) MiB compressed"
