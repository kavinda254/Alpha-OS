#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"

run_case() (
    fixture=$(mktemp -d /tmp/alpha-files.XXXXXX)
    server=
    trap 'if [[ -n "$server" ]]; then kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true; fi; chmod u+rwx "$fixture/home/Restricted" 2>/dev/null || true; rm -rf -- "$fixture"' EXIT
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
    if [[ $1 == file_workspace_smoke ]]; then
        /usr/bin/python3 -B tests/webdav.py > "$fixture/server-uri" &
        server=$!
        for _ in {1..100}; do
            [[ -s "$fixture/server-uri" ]] && break
            sleep 0.05
        done
        export ALPHA_FILES_TEST_SERVER
        read -r ALPHA_FILES_TEST_SERVER < "$fixture/server-uri"
    fi
    if [[ $1 == file_peek_smoke ]]; then
        /usr/bin/python3 -B tests/preview_fixtures.py "$HOME/Previews"
    fi
    xvfb-run -a dbus-run-session -- "${CARGO:-cargo}" test --locked "${1:?test}" -- --ignored
)

if [[ $# -gt 0 ]]; then
    run_case "$1"
else
    run_case file_explorer_smoke
    run_case file_operations_smoke
    run_case file_workspace_smoke
    run_case file_peek_smoke
    run_case file_drop_smoke
    run_case file_phase12_smoke
    run_case file_share_expiry
fi
