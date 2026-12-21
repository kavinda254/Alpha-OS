#!/usr/bin/env bash
set -euo pipefail
repo=$(cd "$(dirname "$0")/../../.." && pwd)
fixture=$(mktemp -d /tmp/alpha-player.XXXXXX)
trap 'rm -rf -- "$fixture"' EXIT
root="$fixture/root"
export HOME="$fixture/home" XDG_CONFIG_HOME="$fixture/config" XDG_STATE_HOME="$fixture/state"
export XDG_DATA_HOME="$fixture/share" XDG_RUNTIME_DIR="$fixture/run" XDG_CACHE_HOME="$fixture/cache"
export ALPHA_PLAYER_TEST_ROOT="$fixture" GTK_A11Y=none GSK_RENDERER=cairo GSETTINGS_BACKEND=memory
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_STATE_HOME" "$XDG_DATA_HOME/applications" "$XDG_CACHE_HOME"
mkdir -m700 "$XDG_RUNTIME_DIR"
bash "$repo/native-apps/player/packaging/build.sh" "$fixture/alpha-player.deb"
dpkg-deb -x "$fixture/alpha-player.deb" "$root"
export PATH="$root/usr/bin:$PATH"
export PYTHONPATH="$root/usr/lib/alpha-player"
cp "$root/usr/share/applications/org.alpha.Player.desktop" "$XDG_DATA_HOME/applications/"
update-desktop-database "$XDG_DATA_HOME/applications"
/usr/bin/python3 -B -m unittest discover -s "$repo/native-apps/player/tests" -v
timeout 65 xvfb-run -a dbus-run-session -- bash -c '
    openbox >"$ALPHA_PLAYER_TEST_ROOT/openbox.log" 2>&1 &
    manager=$!
    trap '\''kill "$manager" 2>/dev/null || true'\'' EXIT
    /usr/bin/python3 -B "$1"
' _ "$repo/native-apps/player/tests/smoke.py"
