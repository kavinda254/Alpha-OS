#!/usr/bin/env bash
set -euo pipefail
repo=$(cd "$(dirname "$0")/../../.." && pwd)
fixture=$(mktemp -d /tmp/alpha-terminal.XXXXXX)
trap 'rm -rf -- "$fixture"' EXIT
root="$fixture/root"
export HOME="$fixture/home" XDG_CONFIG_HOME="$fixture/config" XDG_DATA_HOME="$fixture/share"
export XDG_RUNTIME_DIR="$fixture/run" XDG_CACHE_HOME="$fixture/cache"
export ALPHA_TERMINAL_TEST_ROOT="$fixture" GTK_A11Y=none GSK_RENDERER=cairo GSETTINGS_BACKEND=memory
export SHELL=/bin/sh
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME/applications" "$XDG_CACHE_HOME"
mkdir -m700 "$XDG_RUNTIME_DIR"
bash "$repo/native-apps/terminal/packaging/build.sh" "$fixture/alpha-terminal.deb"
dpkg-deb -x "$fixture/alpha-terminal.deb" "$root"
export PATH="$root/usr/bin:$PATH"
export PYTHONPATH="$root/usr/lib/alpha-terminal"
mkdir "$fixture/fallback"
cat > "$fixture/fallback/x-terminal-emulator" <<'FALLBACK'
#!/bin/sh
printf '%s\n' fallback > "$ALPHA_TERMINAL_TEST_ROOT/used-fallback"
FALLBACK
chmod +x "$fixture/fallback/x-terminal-emulator"
env PATH="$fixture/fallback" /bin/sh "$repo/standard/experience/alpha-terminal-default"
test -f "$fixture/used-fallback"
timeout 55 xvfb-run -a /usr/bin/dbus-run-session -- bash -c '
    openbox >"$ALPHA_TERMINAL_TEST_ROOT/openbox.log" 2>&1 &
    manager=$!
    trap '\''kill "$manager" 2>/dev/null || true'\'' EXIT
    /usr/bin/python3 -B "$1"
' _ "$repo/native-apps/terminal/tests/smoke.py"
