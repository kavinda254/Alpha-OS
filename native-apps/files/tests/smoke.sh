#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"

run_case() (
    fixture=$(mktemp -d /tmp/alpha-files.XXXXXX)
    trap 'chmod u+rwx "$fixture/home/Restricted" 2>/dev/null || true; rm -rf -- "$fixture"' EXIT
    export ALPHA_FILES_TEST_ROOT="$fixture"
    export HOME="$fixture/home" XDG_CONFIG_HOME="$fixture/config" XDG_DATA_HOME="$fixture/share"
    export XDG_RUNTIME_DIR="$fixture/run" XDG_CURRENT_DESKTOP=GNOME
    export GTK_A11Y=none GSK_RENDERER=cairo GSETTINGS_BACKEND=memory G_DEBUG=fatal-warnings
    export LC_ALL=C.UTF-8
    export GSETTINGS_SCHEMA_DIR="$fixture/schemas"
    mkdir -p "$HOME/Downloads" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME/applications" "$fixture/bin" "$GSETTINGS_SCHEMA_DIR"
    mkdir -m700 "$XDG_RUNTIME_DIR"
    cp ../../standard/experience/org.alpha.desktop.gschema.xml "$GSETTINGS_SCHEMA_DIR/"
    glib-compile-schemas --strict "$GSETTINGS_SCHEMA_DIR"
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
    cat > "$fixture/bin/xdg-terminal-exec" <<'TERMINAL'
#!/bin/sh
pwd -P > "$ALPHA_FILES_TEST_ROOT/terminal-directory"
TERMINAL
    chmod +x "$fixture/bin/xdg-terminal-exec"
    export PATH="$fixture/bin:$PATH"
    update-desktop-database "$XDG_DATA_HOME/applications"
    xvfb-run -a dbus-run-session -- "${CARGO:-cargo}" test --locked "${1:?test}" -- --ignored
)

if [[ $# -gt 0 ]]; then
    run_case "$1"
else
    run_case file_explorer_smoke
    run_case file_operations_smoke
fi
