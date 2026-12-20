#!/usr/bin/env bash
# Build the package and exercise Store against a disposable Flatpak repository.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
fixture=$(mktemp -d /tmp/alpha-store.XXXXXX)
trap 'rm -rf -- "$fixture"' EXIT
root="$fixture/root"
export HOME="$fixture/home" XDG_CONFIG_HOME="$fixture/config" XDG_DATA_HOME="$fixture/data"
export XDG_RUNTIME_DIR="$fixture/run" FLATPAK_USER_DIR="$fixture/user-flatpak"
export FLATPAK_SYSTEM_DIR="$fixture/system-flatpak" GSETTINGS_BACKEND=memory GTK_A11Y=none GSK_RENDERER=cairo
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME"
mkdir -m700 "$XDG_RUNTIME_DIR"
bash "$repo/native-apps/packaging/build.sh" "$fixture/alpha-native-apps.deb"
dpkg-deb -x "$fixture/alpha-native-apps.deb" "$root"
arch=$(flatpak --default-arch)
app=org.alpha.StoreSmoke
runtime=org.alpha.StoreSmoke.Platform
mkdir -p "$fixture/runtime/"{files,usr} "$fixture/app/"{files/bin,export/share/applications,files/share/app-info/xmls}
printf '[Runtime]\nname=%s\n' "$runtime" > "$fixture/runtime/metadata"
printf '[Application]\nname=%s\nruntime=%s/%s/stable\nsdk=%s/%s/stable\ncommand=true\n' \
    "$app" "$runtime" "$arch" "$runtime" "$arch" > "$fixture/app/metadata"
install -m755 /usr/bin/true "$fixture/app/files/bin/true"
printf '[Desktop Entry]\nType=Application\nName=Store Smoke Test\nExec=true\n' \
    > "$fixture/app/export/share/applications/$app.desktop"
cat <<'XML' | gzip -c > "$fixture/app/files/share/app-info/xmls/$app.xml.gz"
<components>
  <component type="desktop-application">
    <id>org.alpha.StoreSmoke</id>
    <name>Store Smoke Test</name>
    <summary>Disposable installation &amp; removal test</summary>
    <description><p>Metadata for the temporary Store test repository.</p></description>
    <categories><category>Utility</category></categories>
    <launchable type="desktop-id">org.alpha.StoreSmoke.desktop</launchable>
    <screenshots><screenshot><image type="source">https://example.invalid/screenshot.png</image></screenshot></screenshots>
  </component>
</components>
XML
flatpak build-export --runtime --disable-sandbox "$fixture/repository" "$fixture/runtime" stable
flatpak build-export --update-appstream --disable-sandbox "$fixture/repository" "$fixture/app" stable
# Signature verification is disabled only for this generated, local fixture remote.
flatpak --user remote-add --no-gpg-verify alpha-store-smoke "$fixture/repository"
export PYTHONPATH="$root/usr/lib/alpha-native"
export ALPHA_STORE_TEST_ROOT="$fixture"
timeout 75 xvfb-run -a /usr/bin/dbus-run-session -- bash -c \
    'export DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"; exec /usr/bin/python3 -B "$1"' \
    _ "$repo/native-apps/tests/store_smoke.py"
