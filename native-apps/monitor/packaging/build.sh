#!/usr/bin/env bash
set -euo pipefail

output=${1:-}
if [[ -n $output ]]; then
    output=$(realpath -m "$output")
fi
cd "$(dirname "$0")/.."
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
version=$(sed -nE 's/^version = "([^"]+)"$/\1/p' Cargo.toml)
architecture=$(dpkg-architecture -qDEB_HOST_ARCH)
if [[ -z $output ]]; then
    output="$PWD/dist/alpha-monitor_${version}_${architecture}.deb"
fi
mkdir -p "$(dirname "$output")"

export CARGO_TARGET_DIR="$target"
"${CARGO:-cargo}" build --locked --release
desktop-file-validate packaging/org.alpha.Monitor.Native.desktop

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
stage="$work/debian/alpha-monitor"
install -Dm755 "$target/release/alpha-monitor" "$stage/usr/bin/alpha-monitor"
install -Dm644 packaging/org.alpha.Monitor.Native.desktop "$stage/usr/share/applications/org.alpha.Monitor.Native.desktop"
install -Dm644 packaging/org.alpha.Monitor.Native.svg "$stage/usr/share/icons/hicolor/scalable/apps/org.alpha.Monitor.Native.svg"
install -Dm644 ../COPYRIGHT "$stage/usr/share/doc/alpha-monitor/copyright"
install -Dm644 README.md "$stage/usr/share/doc/alpha-monitor/README.md"

cat > "$work/debian/control" <<'CONTROL'
Source: alpha-monitor

Package: alpha-monitor
Architecture: any
CONTROL
dependencies=$(cd "$work" && dpkg-shlibdeps -O debian/alpha-monitor/usr/bin/alpha-monitor)

mkdir -p "$stage/DEBIAN"
cat > "$stage/DEBIAN/control" <<CONTROL
Package: alpha-monitor
Version: $version
Architecture: $architecture
Maintainer: Kavinda Dananjaya <166293518+kavinda254@users.noreply.github.com>
Section: admin
Priority: optional
Depends: ${dependencies#shlibs:Depends=}
Suggests: alpha-native-apps, gnome-system-monitor, gvfs, power-profiles-daemon, udisks2, network-manager
Description: Native ALPHA OS resource and process monitor
 GTK4 and Libadwaita resource dashboards, process controls, startup and
 service inspection, compact monitor, and session diagnostic export.
CONTROL
find "$stage" -type d -exec chmod 755 {} +
chmod 644 "$stage/DEBIAN/control"
dpkg-deb --root-owner-group --build "$stage" "$output"
