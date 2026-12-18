#!/usr/bin/env bash
# Official Waydroid x86_64 VANILLA + MAINLINE OTA manifests, LineageOS 20.
set -euo pipefail
root=$(realpath "${1:?installed root}")
[[ "$root" != / && -x $root/usr/bin/waydroid ]]
dest="$root/usr/share/waydroid-extra/images"
mkdir -p "$dest"
tmp=$(mktemp -d)
fetch() {
  local kind=$1 path=$2 hash=$3 zip="$tmp/image.zip"
  for url in "https://downloads.sourceforge.net/project/waydroid/images/$path" \
             "https://sourceforge.net/projects/waydroid/files/images/$path/download" \
             "https://netix.dl.sourceforge.net/project/waydroid/images/$path"; do
    if curl -fLsS --retry 2 --max-time 300 -o "$zip" "$url" &&
        echo "$hash  $zip" | sha256sum -c -; then
      unzip -p "$zip" "$kind.img" > "$dest/$kind.img"
      test -s "$dest/$kind.img"
      rm -f "$zip"
      return
    fi
  done
  echo "No verified $kind archive available" >&2
  return 1
}
fetch system system/lineage/waydroid_x86_64/lineage-20.0-20260927-VANILLA-waydroid_x86_64-system.zip 053552725bf4ae25e2d3f7e6f1947203294aa9d73dc17fe1f3abe646e5d3bd8a
fetch vendor vendor/waydroid_x86_64/lineage-20.0-20261022-MAINLINE-waydroid_x86_64-vendor.zip 91663c337013145208b6c533d7e1fa2a915a9864ddc8fc56966f40cd759648ac
