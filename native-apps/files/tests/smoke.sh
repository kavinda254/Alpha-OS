#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
fixture=$(mktemp -d /tmp/alpha-files.XXXXXX)
trap 'chmod u+rwx "$fixture/home/Restricted" 2>/dev/null || true; rm -rf -- "$fixture"' EXIT
export ALPHA_FILES_TEST_ROOT="$fixture"
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export HOME="$fixture/home" XDG_CONFIG_HOME="$fixture/config" XDG_DATA_HOME="$fixture/share"
export XDG_RUNTIME_DIR="$fixture/run" XDG_CURRENT_DESKTOP=GNOME
export GTK_A11Y=none GSK_RENDERER=cairo GSETTINGS_BACKEND=memory G_DEBUG=fatal-warnings
export LC_ALL=C.UTF-8
mkdir -p "$HOME/Downloads" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME/applications"
mkdir -m700 "$XDG_RUNTIME_DIR"
cat > "$XDG_CONFIG_HOME/user-dirs.dirs" <<'DIRS'
XDG_DOWNLOAD_DIR="$HOME/Downloads"
DIRS
cat > "$XDG_DATA_HOME/applications/alpha-files-fixture.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Files fixture
Exec=/usr/bin/touch "$fixture/opened"
MimeType=text/plain;
DESKTOP
cat > "$XDG_CONFIG_HOME/mimeapps.list" <<'APPS'
[Default Applications]
text/plain=alpha-files-fixture.desktop;
APPS
update-desktop-database "$XDG_DATA_HOME/applications"
xvfb-run -a dbus-run-session -- "${CARGO:-cargo}" test --locked file_explorer_smoke -- --ignored
