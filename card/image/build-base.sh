#!/bin/bash
# Install the packages in system/packages into build/base.tar. Run by build-system.sh, only when that list or this
# file has changed: it takes minutes, because the arm64 install scripts run in an emulator.
set -euo pipefail
keys=/project/card/container/raspberrypi-archive-keyring.gpg
fingerprint=CF8A1AF502A2AA2D763BAE7E82B129927FA3303E

[ "$(gpg --show-keys --with-colons "$keys" 2>/dev/null | awk -F: '/^fpr/{print $10; exit}')" = $fingerprint ] ||
  { echo "Raspberry Pi's signing key is not the expected one" >&2; exit 1; }
rm -f build/base.tar
mmdebstrap --architectures=arm64 --variant=minbase --mode=root --format=tar \
  --include="$(sed 's/#.*//' system/packages | xargs | tr ' ' ,)" \
  --aptopt='APT::Install-Recommends "false"' \
  --dpkgopt='path-exclude=/usr/share/man/*' --dpkgopt='path-exclude=/usr/share/locale/*' \
  --dpkgopt='path-exclude=/usr/share/doc/*' --dpkgopt='path-include=/usr/share/doc/*/copyright' \
  --dpkgopt='path-exclude=/usr/share/info/*' --dpkgopt='path-exclude=/usr/share/lintian/*' \
  trixie build/base.tar - <<EOF
deb [arch=arm64 signed-by=/usr/share/keyrings/debian-archive-keyring.gpg] http://deb.debian.org/debian trixie main
deb [arch=arm64 signed-by=/usr/share/keyrings/debian-archive-keyring.gpg] http://deb.debian.org/debian trixie-updates main
deb [arch=arm64 signed-by=/usr/share/keyrings/debian-archive-keyring.gpg] http://security.debian.org/debian-security trixie-security main
deb [arch=arm64 signed-by=$keys] https://archive.raspberrypi.com/debian trixie main
EOF
