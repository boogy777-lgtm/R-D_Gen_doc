#!/usr/bin/env bash
# Unpack the official v2.6.7 binaries only inside the disposable test location.
set -euo pipefail
mkdir -p "$1"
cd "$1"
fetch() {
  curl -fsSL --retry 3 "$1" -o "$2"
  echo "$3  $2" | sha256sum --check -
}
fetch https://github.com/anomalyco/opencode/releases/download/v2.6.7/opencode-desktop-linux-amd64.deb desktop.deb f328f3c9c6653a03705f5e2eb962e98198183f3320816abe133cd9c8b94b0d0e
dpkg-deb -x desktop.deb app
# Both hashes are pinned by the Desktop executable. No runtime download is required.
wrapper=6105ec8794f4f1d6c1646642d737b054f9a3b420ad5b4ca73c4c6e343fa4ef6d
cef=ee19d19d4f5c6d23def5fd7f10172f4717e8cbbd84196ebdc5eaba1ddf1af5b1
grep -aq "sha256:$wrapper" app/usr/bin/opencode
grep -aq "sha256:$cef" app/usr/bin/opencode
fetch https://opencode.ai/files/bin/latest-158.0.7-76-51009928819-1/OpenCode-Browser-Engine-Wrapper-158.0.7.76-linux-x64.tar.zst wrapper.tar.zst "$wrapper"
fetch https://opencode.ai/files/bin/latest-158.0.7-66-50001692036-1/OpenCode-Browser-CEF-158.0.7-linux-x64.tar.zst cef.tar.zst "$cef"
mkdir -p engine
tar --zstd -xf wrapper.tar.zst -C engine
tar --zstd -xf cef.tar.zst -C engine
echo "sha256:$wrapper" > engine/trust
