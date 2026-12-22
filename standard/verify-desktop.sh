#!/usr/bin/env bash
# Run from result/ against the installed payload extracted from the final ISO.
set -euo pipefail
src=../standard/experience
share=desktop/usr/share
app=$share/alpha-standard
ext=$share/gnome-shell/extensions
schemas=$share/glib-2.0/schemas
unsquashfs -no-progress -d desktop verify.sq usr/share/{alpha-standard,glib-2.0/schemas,gnome-shell/extensions/alpha-island@alpha-os}
for file in "$app"/{engine,experience}.py "$ext"/alpha-island@alpha-os/{extension.js,metadata.json} "$schemas"/org.alpha.desktop.gschema.xml "$schemas"/99_alpha_standard.gschema.override; do
  cmp "$file" "$src/${file##*/}"
  echo "Verified $file"
done
for source in ../native-apps/alpha-native/{design,files,metrics,monitor,settings,settings_backend,shortcuts,storage,store,store_backend}.py; do
  unsquashfs -cat verify.sq "usr/lib/alpha-native/${source##*/}" | cmp - "$source"
  echo "Verified $source"
done
unsquashfs -cat verify.sq usr/share/applications/alpha-standard-apps.desktop | grep -Fx 'Exec=gtk-launch org.alpha.Store'
for source in ../native-apps/packaging/desktop/*.desktop; do
  unsquashfs -cat verify.sq "usr/share/applications/${source##*/}" | cmp - "$source"
done
for page in Island Motion Spaces Connect Shield Recovery Search Themes; do
  unsquashfs -cat verify.sq "usr/share/applications/alpha-standard-${page,,}.desktop" | grep -Fx "Exec=/usr/bin/python3 /usr/share/alpha-standard/experience.py $page"
done
unsquashfs -ls verify.sq > files.txt
for file in usr/bin/alpha-files usr/bin/alpha-fusion usr/bin/alpha-terminal usr/share/applications/org.alpha.Files.Native.desktop usr/share/applications/org.alpha.Terminal.desktop usr/share/icons/hicolor/256x256/apps/org.alpha.Files.Native.png; do
  unsquashfs -ls verify.sq "$file" | grep -Fx "squashfs-root/$file"
done
unsquashfs -cat verify.sq usr/share/applications/org.alpha.Monitor.Native.desktop | cmp - ../native-apps/monitor/packaging/org.alpha.Monitor.Native.desktop
unsquashfs -cat verify.sq usr/share/icons/hicolor/scalable/apps/org.alpha.Monitor.Native.svg | cmp - ../native-apps/monitor/packaging/org.alpha.Monitor.Native.svg
mkdir -p monitor-package
dpkg-deb --fsys-tarfile alpha-monitor.deb | tar -x -C monitor-package ./usr/bin/alpha-monitor
unsquashfs -cat verify.sq usr/bin/alpha-monitor | cmp - monitor-package/usr/bin/alpha-monitor
echo 'Verified standalone ALPHA Monitor executable, desktop entry and icon'
for file in share/applications/gnome-background-panel.desktop bin/alpha-background-settings bin/alpha-terminal-default; do
  unsquashfs -cat verify.sq "usr/local/$file" | cmp - "$src/${file##*/}"
done
for source in ../native-apps/terminal/{terminal,terminal_preferences}.py; do
  unsquashfs -cat verify.sq "usr/lib/alpha-terminal/${source##*/}" | cmp - "$source"
done
unsquashfs -cat verify.sq usr/bin/alpha-photos | cmp - ../native-apps/photos/packaging/alpha-photos
unsquashfs -cat verify.sq usr/share/applications/org.alpha.Photos.desktop | cmp - ../native-apps/photos/packaging/org.alpha.Photos.desktop
for source in ../native-apps/photos/{photos,photo_image}.py; do
  unsquashfs -cat verify.sq "usr/lib/alpha-photos/${source##*/}" | cmp - "$source"
done
unsquashfs -cat verify.sq usr/bin/alpha-player | cmp - ../native-apps/player/packaging/alpha-player
unsquashfs -cat verify.sq usr/share/applications/org.alpha.Player.desktop | cmp - ../native-apps/player/packaging/org.alpha.Player.desktop
for source in ../native-apps/player/{player,playback,library,mpris}.py; do
  unsquashfs -cat verify.sq "usr/lib/alpha-player/${source##*/}" | cmp - "$source"
done
unsquashfs -cat verify.sq usr/bin/alpha-notes | cmp - ../native-apps/notes/packaging/alpha-notes
unsquashfs -cat verify.sq usr/share/applications/org.alpha.Notes.desktop | cmp - ../native-apps/notes/packaging/org.alpha.Notes.desktop
for source in ../native-apps/notes/{notes,documents,markdown_preview}.py; do
  unsquashfs -cat verify.sq "usr/lib/alpha-notes/${source##*/}" | cmp - "$source"
done
unsquashfs -cat verify.sq etc/xdg/xdg-terminals.list | sed -n '1p' | grep -Fx 'org.alpha.Terminal.desktop'
for file in usr/bin/{timeshift-launcher,deja-dup,pkexec,flatpak,grub-script-check,gnome-extensions} usr/sbin/update-grub usr/share/gnome-shell/extensions/{alpha-motion@alpha-os/{extension,welcome},gsconnect@andyholmes.github.io/extension,dash-to-panel@jderose9.github.com/extension}.js; do
  grep -Fx "squashfs-root/$file" files.txt
done
GSETTINGS_SCHEMA_DIR="$PWD/$schemas" xvfb-run -a /usr/bin/python3 -B "$src/gui_test.py" "$PWD/$app" evidence
