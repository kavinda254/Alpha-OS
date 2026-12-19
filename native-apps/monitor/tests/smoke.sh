#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ ${1:-} != --session ]]; then
    exec xvfb-run -a dbus-run-session -- bash tests/smoke.sh --session
fi
: "${DISPLAY:?}" "${DBUS_SESSION_BUS_ADDRESS:?}"
fixture=$(mktemp -d)
trap 'kill ${wm:-} ${bus:-} 2>/dev/null || true; rm -rf -- "$fixture"' EXIT

export GSK_RENDERER=cairo GSETTINGS_BACKEND=memory GTK_A11Y=none G_DEBUG=fatal-warnings
export XDG_CONFIG_HOME="$fixture/config" XDG_CONFIG_DIRS="$fixture/system"
export XDG_DATA_HOME="$fixture/share" XDG_CURRENT_DESKTOP=GNOME
export ALPHA_MONITOR_STARTUP_TEST=1 ALPHA_MONITOR_TEST_BUS=1
export ALPHA_MONITOR_BOOST_TEST_OUT="$fixture/boost-opened"
mkdir -p "$XDG_CONFIG_DIRS/autostart" "$XDG_DATA_HOME/applications"

cat > "$XDG_CONFIG_DIRS/autostart/alpha-fixture.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Monitor startup fixture
Exec=/usr/bin/true
OnlyShowIn=GNOME;
DESKTOP
cat > "$XDG_DATA_HOME/applications/alpha-standard-power.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=ALPHA Boost
Exec=/usr/bin/touch "$ALPHA_MONITOR_BOOST_TEST_OUT"
DESKTOP

openbox >"$fixture/openbox.log" 2>&1 &
wm=$!
/usr/bin/python3 tests/desktop_bus.py "$fixture/ready" &
bus=$!
for _ in {1..50}; do
    [[ -f $fixture/ready ]] && break
    kill -0 "$bus"
    sleep 0.1
done
[[ -f $fixture/ready ]]

# This process uses the disposable session bus for both system and user fixtures.
DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
    "${CARGO:-cargo}" test --locked phase_six_tools_and_compact_monitor -- --ignored
grep -Fx 'Hidden=true' "$XDG_CONFIG_HOME/autostart/alpha-fixture.desktop"
test -f "$ALPHA_MONITOR_BOOST_TEST_OUT"
