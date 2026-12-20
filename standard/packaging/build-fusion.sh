#!/usr/bin/env bash
set -euo pipefail
output=$(realpath -m "${1:?output deb path}")
cd "$(dirname "$0")"
mkdir -p "$(dirname "$output")"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
desktop-file-validate alpha-standard-fusion.desktop
install -Dm755 ../tools/fusion.py "$stage/usr/bin/alpha-fusion"
install -Dm644 alpha-standard-fusion.desktop "$stage/usr/share/applications/alpha-standard-fusion.desktop"
install -Dm644 ../../native-apps/COPYRIGHT "$stage/usr/share/doc/alpha-fusion/copyright"
mkdir "$stage/DEBIAN"
cat > "$stage/DEBIAN/control" <<'CONTROL'
Package: alpha-fusion
Version: 2.0~dev13
Architecture: all
Maintainer: Kavinda Dananjaya <166293518+kavinda254@users.noreply.github.com>
Section: utils
Priority: optional
Depends: python3, python3-gi, gir1.2-gtk-3.0
Recommends: desktop-file-utils
Suggests: wine, flatpak, gdebi, libfuse2t64
Description: ALPHA OS installer review and runtime dispatcher
 Shows source, format, runtime and security information before running or
 installing local application files.
CONTROL
find "$stage" -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group --build "$stage" "$output"
