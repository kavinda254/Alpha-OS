#!/usr/bin/env bash
set -euo pipefail
repo=$(cd "$(dirname "$0")/../../.." && pwd)
files=$(realpath "${1:?alpha-files deb}")
fusion=$(realpath "${2:?alpha-fusion deb}")
fixture=$(mktemp -d /tmp/alpha-desktop-files.XXXXXX)
trap 'rm -rf -- "$fixture"' EXIT
root="$fixture/root"
mkdir -p "$root" "$fixture/home" "$fixture/config" "$fixture/data"
mkdir -m700 "$fixture/run"
dpkg-deb -x "$files" "$root"
dpkg-deb -x "$fusion" "$root"
cmp "$root/usr/share/applications/alpha-standard-fusion.desktop" "$repo/standard/packaging/alpha-standard-fusion.desktop"
/usr/bin/python3 -B "$repo/standard/stage.py" "$root"
export HOME="$fixture/home" XDG_CONFIG_HOME="$fixture/config" XDG_DATA_HOME="$fixture/data"
export XDG_RUNTIME_DIR="$fixture/run" XDG_DATA_DIRS="$root/usr/share:/usr/local/share:/usr/share"
export XDG_CONFIG_DIRS="$root/etc/xdg:/etc/xdg" XDG_CURRENT_DESKTOP=GNOME
export GSETTINGS_SCHEMA_DIR="$root/usr/share/glib-2.0/schemas" GSETTINGS_BACKEND=memory
export GTK_A11Y=none GSK_RENDERER=cairo LC_ALL=C.UTF-8
export PATH="$root/usr/bin:$PATH"
export ALPHA_INTEGRATION_ROOT="$root" ALPHA_FUSION_DEB="$fusion"
xvfb-run -a dbus-run-session -- /usr/bin/python3 -B "$repo/native-apps/files/tests/desktop_integration.py"
