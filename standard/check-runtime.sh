#!/usr/bin/env bash
set -euo pipefail
root=$1
for type in application/{x-msdownload,x-msi,vnd.android.package-archive,vnd.debian.binary-package,vnd.appimage,vnd.flatpak,vnd.flatpak.ref}; do
  echo "$type"
  chroot "$root" env LC_ALL=C HOME=/tmp XDG_CURRENT_DESKTOP=GNOME gio mime "$type" | grep -F 'Default application' | grep -F alpha-standard-fusion.desktop
done
for image in system vendor; do
  test -s "$root/usr/share/waydroid-extra/images/$image.img"
done
chroot "$root" dpkg --audit
chroot "$root" /bin/sh -ec 'for tool in wine wine32 wine64 waydroid flatpak gdebi-gtk ufw; do command -v "$tool"; done'
grep -E 'CONFIG_(ANDROID_BINDER|IA32_EMULATION)' "$root"/boot/config-*
