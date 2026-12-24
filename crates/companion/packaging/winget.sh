#!/bin/bash
# Writes what winget has to know about a new version: packaging/winget.sh <version> <Booty-Setup.exe> <folder>.
# A copy of the folder goes to github.com/microsoft/winget-pkgs, under manifests/c/crgklr/Booty/<version>.
set -euo pipefail
version=$1
sha=$(sha256sum "$2" | cut -c1-64 | tr a-f A-F)
mkdir -p "$3"
cd "$3"

every() {
  echo "# yaml-language-server: \$schema=https://aka.ms/winget-manifest.$1.1.28.0.schema.json"
  echo "PackageIdentifier: crgklr.Booty"
  echo "PackageVersion: $version"
}

{ every version; cat <<EOF; } >crgklr.Booty.yaml
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.28.0
EOF

{ every installer; cat <<EOF; } >crgklr.Booty.installer.yaml
MinimumOSVersion: 10.0.0.0
InstallerType: inno
Scope: user
UpgradeBehavior: install
ProductCode: '{7C1E6B52-3D0A-4E0B-9C57-B00755DCA2D1}_is1'
Installers:
- Architecture: x64
  InstallerUrl: https://github.com/crgklr/booty/releases/download/v$version/Booty-Setup.exe
  InstallerSha256: $sha
ManifestType: installer
ManifestVersion: 1.28.0
EOF

{ every defaultLocale; cat <<EOF; } >crgklr.Booty.locale.en-US.yaml
PackageLocale: en-US
Publisher: crgklr
PublisherUrl: https://github.com/crgklr
PublisherSupportUrl: https://github.com/crgklr/booty/issues
PackageName: Booty
PackageUrl: https://github.com/crgklr/booty
License: GPL-3.0-only
LicenseUrl: https://github.com/crgklr/booty/blob/main/LICENSE
ShortDescription: Gets an SD card ready for Booty, a touchscreen game picker for a Sega NAOMI arcade cabinet.
Tags:
- arcade
- naomi
- netboot
- raspberry-pi
- sd-card
ReleaseNotesUrl: https://github.com/crgklr/booty/releases/tag/v$version
ManifestType: defaultLocale
ManifestVersion: 1.28.0
EOF
