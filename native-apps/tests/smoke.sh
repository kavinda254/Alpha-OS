#!/usr/bin/env bash
set -euo pipefail
export ALPHA_DISPOSABLE=yes GSK_RENDERER=cairo GSETTINGS_BACKEND=memory
unset ALPHA_SHOTS
for app in monitor files; do
  export HOME="$(mktemp -d)"
  export XDG_RUNTIME_DIR="$HOME/run"
  mkdir -m700 "$XDG_RUNTIME_DIR"
  timeout 50 xvfb-run -a dbus-run-session /usr/bin/python3 -B native-apps/tests/graphical.py "$app"
done
