#!/usr/bin/env bash
# Run as root on the freshly extracted installed payload only.
set -euo pipefail
root=$(realpath "${1:?installed root}")
out=$(realpath "${2:?report directory}")
[[ "$root" != / && -f $root/var/lib/dpkg/status && -f $root/usr/sbin/policy-rc.d ]]
tmp=$(mktemp -d)
grep -qx "exit 101" "$root/usr/sbin/policy-rc.d"
inventory() {
  chroot "$root" dpkg-query -W -f='${binary:Package}\t${Version}\t${Architecture}\t${db:Status-Status}\n' | awk '$4=="installed"' | sort
}
inventory > "$out/packages-before.tsv"
mv "$root/etc/apt/sources.list.d/firefox-esr.sources" "$tmp/firefox-esr.sources"
mv "$root/etc/resolv.conf" "$tmp/resolv" || [[ ! -L $root/etc/resolv.conf ]]
cleanup() {
  mv "$tmp/firefox-esr.sources" "$root/etc/apt/sources.list.d/"
  rm -f "$root/etc/resolv.conf"
  if [[ -e $tmp/resolv || -L $tmp/resolv ]]; then mv "$tmp/resolv" "$root/etc/resolv.conf"; fi
  for m in proc dev; do
    if mountpoint -q "$root/$m"; then umount "$root/$m"; fi
  done
}
trap cleanup EXIT
cp -L /etc/resolv.conf "$root/etc/resolv.conf"
mount --bind /dev "$root/dev"
mount -t proc proc "$root/proc"
curl --retry 3 -fsSL https://repo.waydro.id/waydroid.gpg -o "$tmp/key"
[[ $(gpg --show-keys --with-colons "$tmp/key" | awk -F: '/^fpr:/{print $10;exit}') == 7CE0331F71E0A238BB1002D70E406D181DCEE19C ]]
install -m644 "$tmp/key" "$root/usr/share/keyrings/waydroid.gpg"
echo 'deb [arch=amd64 signed-by=/usr/share/keyrings/waydroid.gpg] https://repo.waydro.id/ resolute main' > "$root/etc/apt/sources.list.d/waydroid.list"
printf 'Package: *\nPin: origin repo.waydro.id\nPin-Priority: 100\n' > "$root/etc/apt/preferences.d/waydroid"
chroot "$root" /usr/bin/env DEBIAN_FRONTEND=noninteractive LC_ALL=C /bin/bash -es <<'CHROOT'
find /var/lib/apt/lists -type f -delete
dpkg --add-architecture i386
apt-get -o Acquire::Retries=3 -o APT::Update::Error-Mode=any update
apt-get -y --no-remove --no-install-recommends -o Dpkg::Options::=--force-confold install \
  wine wine64 wine32:i386 libwine:i386 fonts-wine libgl1:i386 libx11-6:i386 libfreetype6:i386 \
  libfuse2t64 fuse3 gdebi flatpak packagekit waydroid ufw gocryptfs qrencode \
  /tmp/alpha-native-apps.deb /tmp/alpha-files.deb /tmp/alpha-monitor.deb /tmp/alpha-fusion.deb /tmp/alpha-terminal.deb \
  /tmp/alpha-photos.deb /tmp/alpha-player.deb /tmp/alpha-notes.deb
dpkg-query -W alpha-native-apps alpha-files alpha-monitor alpha-fusion alpha-terminal alpha-photos alpha-player alpha-notes
rm /tmp/{alpha-native-apps,alpha-files,alpha-monitor,alpha-fusion,alpha-terminal,alpha-photos,alpha-player,alpha-notes}.deb
apt-get check
apt-get clean
wine --version
flatpak --version
waydroid --version
CHROOT
inventory > "$out/packages-after.tsv"
diff -u "$out/packages-before.tsv" "$out/packages-after.tsv" > "$out/packages.diff" || test $? = 1
find "$root/var/lib/apt/lists" -type f -delete
