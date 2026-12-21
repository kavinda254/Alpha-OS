#!/usr/bin/env bash
set -euo pipefail
output=$(realpath -m "${1:?output deb path}")
cd "$(dirname "$0")/.."
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
mkdir -p "$(dirname "$output")"
desktop-file-validate packaging/org.alpha.Notes.desktop
install -Dm644 packaging/control "$stage/DEBIAN/control"
install -Dm755 packaging/alpha-notes "$stage/usr/bin/alpha-notes"
install -Dm644 notes.py documents.py markdown_preview.py ../alpha-native/design.py -t "$stage/usr/lib/alpha-notes"
install -Dm644 packaging/org.alpha.Notes.desktop "$stage/usr/share/applications/org.alpha.Notes.desktop"
install -Dm644 ../COPYRIGHT "$stage/usr/share/doc/alpha-notes/copyright"
find "$stage" -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group --build "$stage" "$output"
