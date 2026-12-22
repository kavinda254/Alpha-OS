#!/usr/bin/env bash
set -euo pipefail
out=$(realpath -m "${1:?output deb path}")
cd "$(dirname "$0")"
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT
install -Dm644 control "$root/DEBIAN/control"
install -Dm644 ../alpha-native/{design,files,metrics,monitor,settings,settings_backend,shortcuts,storage,store,store_backend}.py \
  ../../standard/tools/fusion.py -t "$root/usr/lib/alpha-native/"
desktop-file-validate desktop/*.desktop
install -Dm644 desktop/*.desktop -t "$root/usr/share/applications/"
install -Dm644 icons/*.svg -t "$root/usr/share/icons/hicolor/scalable/apps/"
install -Dm644 ../COPYRIGHT "$root/usr/share/doc/alpha-native-apps/copyright"
find "$root" -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group --build "$root" "$out"
