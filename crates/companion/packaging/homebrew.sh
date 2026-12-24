#!/bin/bash
# Points Homebrew at a new version: packaging/homebrew.sh <version> <Booty.dmg>. It pushes to github.com/crgklr/homebrew-booty with
# the key in HOMEBREW_TAP_KEY. With FOLDER set, it only writes the file in there.
set -euo pipefail
version=$1
sha=$(sha256sum "$2" | cut -d' ' -f1)
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT

if [ -z "${FOLDER:-}" ]; then
  (umask 077; printf '%s\n' "${HOMEBREW_TAP_KEY:?}" >"$work/key")
  export GIT_SSH_COMMAND="ssh -i $work/key -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new"
  git clone --quiet --depth 1 git@github.com:crgklr/homebrew-booty.git "$work/tap"
fi
tap=${FOLDER:-$work/tap}
mkdir -p "$tap/Casks"
cat >"$tap/Casks/booty.rb" <<EOF
# Written by Booty's release. What is changed here by hand is replaced by the next version.
cask "booty" do
  version "$version"
  sha256 "$sha"

  url "https://github.com/crgklr/booty/releases/download/v#{version}/Booty.dmg"
  name "Booty"
  desc "Put arcade games on an SD card for the Booty netboot system"
  homepage "https://github.com/crgklr/booty"

  livecheck do
    url :url
    strategy :github_latest
  end

  auto_updates true

  app "Booty.app"

  zap trash: "~/Library/Caches/booty"

  caveats <<~CAVEATS
    Booty isn't signed by Apple yet. The first time you open it (and after
    each update), macOS says it couldn't verify it: click Done, open System
    Settings → Privacy & Security, and click Open Anyway next to Booty.
  CAVEATS
end
EOF
[ -z "${FOLDER:-}" ] || exit 0

cd "$tap"
git add -A
if git diff --cached --quiet; then
  echo "Homebrew has Booty $version already"
  exit 0
fi
git -c user.name="Booty release" -c user.email="github-actions[bot]@users.noreply.github.com" commit --quiet -m "Booty $version"
git push --quiet origin HEAD
echo "Homebrew has Booty $version now"
