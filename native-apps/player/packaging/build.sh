#!/usr/bin/env bash
set -euo pipefail
output=$(realpath -m "${1:?output deb path}")
cd "$(dirname "$0")/.."
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
mkdir -p "$(dirname "$output")"
desktop-file-validate packaging/org.alpha.Player.desktop
install -Dm644 packaging/control "$stage/DEBIAN/control"
install -Dm755 packaging/alpha-player "$stage/usr/bin/alpha-player"
install -Dm644 player.py playback.py library.py mpris.py ../alpha-native/design.py -t "$stage/usr/lib/alpha-player"
install -Dm644 packaging/org.alpha.Player.desktop "$stage/usr/share/applications/org.alpha.Player.desktop"
install -Dm644 ../COPYRIGHT "$stage/usr/share/doc/alpha-player/copyright"
find "$stage" -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group --build "$stage" "$output"
