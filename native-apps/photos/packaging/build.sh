#!/usr/bin/env bash
set -euo pipefail
output=$(realpath -m "${1:?output deb path}")
cd "$(dirname "$0")/.."
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
mkdir -p "$(dirname "$output")"
desktop-file-validate packaging/org.alpha.Photos.desktop
install -Dm644 packaging/control "$stage/DEBIAN/control"
install -Dm755 packaging/alpha-photos "$stage/usr/bin/alpha-photos"
install -Dm644 photos.py photo_image.py ../alpha-native/{design,settings_backend}.py -t "$stage/usr/lib/alpha-photos"
install -Dm644 packaging/org.alpha.Photos.desktop "$stage/usr/share/applications/org.alpha.Photos.desktop"
install -Dm644 ../COPYRIGHT "$stage/usr/share/doc/alpha-photos/copyright"
find "$stage" -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group --build "$stage" "$output"
