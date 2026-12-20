#!/usr/bin/env bash
set -euo pipefail
output=$(realpath -m "${1:?output deb path}")
cd "$(dirname "$0")/.."
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
mkdir -p "$(dirname "$output")"
desktop-file-validate packaging/org.alpha.Terminal.desktop
install -Dm644 packaging/control "$stage/DEBIAN/control"
install -Dm755 packaging/alpha-terminal "$stage/usr/bin/alpha-terminal"
install -Dm644 terminal.py terminal_preferences.py ../alpha-native/design.py -t "$stage/usr/lib/alpha-terminal"
install -Dm644 packaging/org.alpha.Terminal.desktop "$stage/usr/share/applications/org.alpha.Terminal.desktop"
install -Dm644 ../COPYRIGHT "$stage/usr/share/doc/alpha-terminal/copyright"
find "$stage" -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group --build "$stage" "$output"
