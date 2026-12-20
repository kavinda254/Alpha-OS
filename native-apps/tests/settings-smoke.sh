#!/usr/bin/env bash
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
fixture=$(mktemp -d /tmp/alpha-settings.XXXXXX)
trap 'rm -rf -- "$fixture"' EXIT
root="$fixture/root"
mkdir -p "$root" "$fixture/home" "$fixture/config" "$fixture/share/applications"
mkdir -m700 "$fixture/run"
bash "$repo/native-apps/packaging/build.sh" "$fixture/alpha-native-apps.deb"
dpkg-deb -x "$fixture/alpha-native-apps.deb" "$root"
# Keep a native GNOME launcher in the staged /usr tree to check it is preserved.
cat > "$root/usr/share/applications/gnome-background-panel.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=GNOME Appearance
Exec=gnome-control-center background
DESKTOP
/usr/bin/python3 -B "$repo/standard/stage.py" "$root"
desktop-file-validate "$root/usr/local/share/applications/gnome-background-panel.desktop"
grep -Fx 'Exec=gnome-control-center background' "$root/usr/share/applications/gnome-background-panel.desktop"
grep -Fx 'Exec=/usr/local/bin/alpha-background-settings' "$root/usr/local/share/applications/gnome-background-panel.desktop"
test -x "$root/usr/local/bin/alpha-background-settings"
sed -i "s|^Exec=/usr/local/bin/|Exec=$root/usr/local/bin/|" "$root/usr/local/share/applications/gnome-background-panel.desktop"
sed -i "s|/usr/lib/alpha-native/settings.py|$root/usr/lib/alpha-native/settings.py|" "$root/usr/share/applications/org.alpha.Settings.desktop"
export HOME="$fixture/home" XDG_CONFIG_HOME="$fixture/config" XDG_DATA_HOME="$fixture/share"
export XDG_DATA_DIRS="$root/usr/local/share:$root/usr/share:/usr/local/share:/usr/share" XDG_RUNTIME_DIR="$fixture/run"
export GSETTINGS_SCHEMA_DIR="$root/usr/share/glib-2.0/schemas" GSETTINGS_BACKEND=dconf
export PYTHONPATH="$root/usr/lib/alpha-native" GTK_A11Y=none GSK_RENDERER=cairo
export ALPHA_SETTINGS_ROOT="$root" XDG_CURRENT_DESKTOP=GNOME
timeout 60 xvfb-run -a /usr/bin/dbus-run-session -- bash -c 'export DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"; exec /usr/bin/python3 -B "$1"' _ "$repo/native-apps/tests/settings_smoke.py"
