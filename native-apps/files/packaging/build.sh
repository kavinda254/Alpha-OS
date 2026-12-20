#!/usr/bin/env bash
set -euo pipefail

output=$(realpath -m "${1:?output deb path}")
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR
CARGO_TARGET_DIR=$(realpath -m "${CARGO_TARGET_DIR:-target}")
version=$(sed -nE 's/^version = "([^"]+)"$/\1/p' Cargo.toml)
architecture=$(dpkg-architecture -qDEB_HOST_ARCH)
mkdir -p "$(dirname "$output")"
"${CARGO:-cargo}" build --locked --release
desktop-file-validate packaging/org.alpha.Files.Native.desktop

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
stage="$work/debian/alpha-files"
install -Dm755 "$CARGO_TARGET_DIR/release/alpha-files" "$stage/usr/bin/alpha-files"
install -Dm644 packaging/org.alpha.Files.Native.desktop "$stage/usr/share/applications/org.alpha.Files.Native.desktop"
install -Dm644 packaging/org.alpha.Files.Native.png "$stage/usr/share/icons/hicolor/256x256/apps/org.alpha.Files.Native.png"
install -Dm644 ../COPYRIGHT "$stage/usr/share/doc/alpha-files/copyright"
install -Dm644 README.md "$stage/usr/share/doc/alpha-files/README.md"

cat > "$work/debian/control" <<'CONTROL'
Source: alpha-files

Package: alpha-files
Architecture: any
CONTROL
dependencies=$(cd "$work" && dpkg-shlibdeps -O debian/alpha-files/usr/bin/alpha-files)
mkdir -p "$stage/DEBIAN"
cat > "$stage/DEBIAN/control" <<CONTROL
Package: alpha-files
Version: $version
Architecture: $architecture
Maintainer: Kavinda Dananjaya <166293518+kavinda254@users.noreply.github.com>
Section: utils
Priority: optional
Depends: ${dependencies#shlibs:Depends=}
Recommends: alpha-fusion, desktop-file-utils, hicolor-icon-theme, gvfs, gvfs-backends, qrencode
Suggests: nemo | nautilus, poppler-utils, libgtk-4-media-gstreamer, gocryptfs, gnome-shell-extension-gsconnect
Description: Native ALPHA OS file manager
 GTK4 file explorer with desktop and ALPHA integration.
CONTROL
find "$stage" -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group --build "$stage" "$output"
