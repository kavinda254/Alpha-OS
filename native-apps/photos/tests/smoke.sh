#!/usr/bin/env bash
set -euo pipefail
repo=$(cd "$(dirname "$0")/../../.." && pwd)
fixture=$(mktemp -d /tmp/alpha-photos.XXXXXX)
trap 'rm -rf -- "$fixture"' EXIT
root="$fixture/root"
export HOME="$fixture/home" XDG_CONFIG_HOME="$fixture/config" XDG_DATA_HOME="$fixture/share"
export XDG_RUNTIME_DIR="$fixture/run" XDG_CACHE_HOME="$fixture/cache"
export ALPHA_PHOTOS_TEST_ROOT="$fixture" GTK_A11Y=none GSK_RENDERER=cairo
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME/applications" "$XDG_CACHE_HOME"
mkdir -m700 "$XDG_RUNTIME_DIR"
bash "$repo/native-apps/photos/packaging/build.sh" "$fixture/alpha-photos.deb"
dpkg-deb -x "$fixture/alpha-photos.deb" "$root"
export PATH="$root/usr/bin:$PATH"
export PYTHONPATH="$root/usr/lib/alpha-photos"
cp "$root/usr/share/applications/org.alpha.Photos.desktop" "$XDG_DATA_HOME/applications/"
cat > "$XDG_DATA_HOME/applications/org.alpha.Files.Native.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=ALPHA Files
Exec=alpha-files %U
DESKTOP
mkdir -p "$fixture/bin"
cat > "$fixture/bin/alpha-files" <<'FILES'
#!/bin/sh
printf '%s\n' "$@" > "$ALPHA_PHOTOS_TEST_ROOT/files-arguments"
FILES
chmod +x "$fixture/bin/alpha-files"
export PATH="$PATH:$fixture/bin"
update-desktop-database "$XDG_DATA_HOME/applications"
/usr/bin/python3 -B -m unittest discover -s "$repo/native-apps/photos/tests" -v
timeout 50 xvfb-run -a dbus-run-session -- bash -c '
    openbox >"$ALPHA_PHOTOS_TEST_ROOT/openbox.log" 2>&1 &
    manager=$!
    trap '\''kill "$manager" 2>/dev/null || true'\'' EXIT
    /usr/bin/python3 -B "$1"
' _ "$repo/native-apps/photos/tests/smoke.py"
