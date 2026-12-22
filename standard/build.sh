#!/usr/bin/env bash
# Run in a clean checkout, with the pinned LFS checkout in original/.
set -euo pipefail
export LC_ALL=C TZ=UTC
epoch=$(git log -1 --format=%ct)
cd original
[[ $(git rev-parse HEAD) == 7f0ffb64aade9b71e3e7699ddd67632341ac9518 ]]
(( $(df -PB1 . | awk 'NR==2{print $4}') >= 36*1024**3 )) || {
  echo 'Need 36 GiB free after LFS checkout' >&2
  exit 1
}
iso=alpha-os-standard-installer-amd64.iso
out=ALPHA-OS-Standard-2.0-amd64.iso
mkdir ../result tree
bash ../native-apps/packaging/build.sh ../result/alpha-native-apps.deb
bash ../native-apps/terminal/packaging/build.sh ../result/alpha-terminal.deb
bash ../native-apps/photos/packaging/build.sh ../result/alpha-photos.deb
bash ../native-apps/player/packaging/build.sh ../result/alpha-player.deb
bash ../native-apps/notes/packaging/build.sh ../result/alpha-notes.deb
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" bash ../native-apps/files/packaging/build.sh ../result/alpha-files.deb
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" bash ../native-apps/monitor/packaging/build.sh ../result/alpha-monitor.deb
bash ../standard/packaging/build-fusion.sh ../result/alpha-fusion.deb
bash ../standard/installer/compile.sh "$PWD/libalphaprogress.so"
[[ ! -e "$iso" ]]
unrar e -idq -o- *.part1.rar "$iso"
sha256sum -c SHA256SUMS
xorriso -osirrox on -indev "$iso" -extract / tree
chmod -R u+w tree
for path in alpha/installed casper/filesystem; do
  image=tree/$path.squashfs
  [[ ! -e root ]]
  sudo unsquashfs -no-progress -d root "$image"
  if [[ $path == alpha/* ]]; then
    sudo install -m644 ../result/{alpha-native-apps,alpha-files,alpha-monitor,alpha-fusion,alpha-terminal,alpha-photos,alpha-player,alpha-notes}.deb -t root/tmp/
    sudo bash ../standard/runtimes.sh root ../result | tee ../result/runtimes.log
    sudo bash ../standard/android.sh root
  else
    sudo python3 ../standard/installer/stage_installer.py root libalphaprogress.so
  fi
  sudo python3 ../standard/stage.py root "${path##*/}"
  if [[ $path == alpha/* ]]; then
    sudo bash ../standard/check-runtime.sh root | tee ../result/mime.log
    desktop-file-validate root/usr/share/applications/alpha-standard-*.desktop
  else
    sh -n root/usr/sbin/casper-stop
  fi
  sudo mksquashfs root candidate.sq -noappend -no-progress -comp zstd -b 1M -processors 3 -all-time "$epoch" -mkfs-time "$epoch"
  sudo chown "$(id -u)" candidate.sq
  if [[ $path == alpha/* ]]; then
    unsquashfs -cat candidate.sq usr/share/alpha-standard/fusion.py | cmp - ../standard/tools/fusion.py
  else
    unsquashfs -cat candidate.sq usr/sbin/casper-stop | grep 'timeout 60'
  fi
  mv candidate.sq "$image"
  sudo rm -rf -- root
done
if [[ -f tree/md5sum.txt ]]; then
  (cd tree && find . -type f ! -name md5sum.txt ! -name boot.catalog ! -name eltorito.img -print0 | sort -z | xargs -0 md5sum >md5sum.txt)
fi
rm -f tree/boot.catalog
export SOURCE_DATE_EPOCH=$epoch
find tree -exec touch -h -d "@$epoch" {} +
xorriso -as mkisofs -iso-level 3 -R -V ISOIMAGE -o "../result/$out" \
  --grub2-mbr /usr/lib/grub/i386-pc/boot_hybrid.img \
  --protective-msdos-label -hfsplus -apm-block-size 2048 \
  -c boot.catalog -b boot/grub/i386-pc/eltorito.img \
  -no-emul-boot -boot-load-size 4 -boot-info-table --grub2-boot-info \
  -eltorito-alt-boot -e efi.img -no-emul-boot \
  -efi-boot-part --efi-boot-image tree
cd ../result
xorriso -indev "$out" -report_el_torito plain -report_system_area plain > boot.txt
cat boot.txt
grep -q 'BIOS  y' boot.txt
grep -q 'UEFI  y' boot.txt
sha256sum "$out" > SHA256SUMS
cat SHA256SUMS
sha256sum -c SHA256SUMS
stat -c '%n %s bytes' "$out" | tee integration.txt
for payload in alpha/installed casper/filesystem; do
  xorriso -osirrox on -indev "$out" -extract "/$payload.squashfs" verify.sq
  cmp verify.sq "../original/tree/$payload.squashfs"
  if [[ $payload == alpha/* ]]; then
    for name in usr/bin/{wine,wine32,waydroid,gdebi-gtk,flatpak} usr/sbin/ufw usr/share/waydroid-extra/images/{system,vendor}.img; do
      unsquashfs -ls verify.sq "$name" | grep -Fx "squashfs-root/$name" | tee -a integration.txt
    done
    unsquashfs -cat verify.sq var/lib/dpkg/status > status
    dpkg-query --admindir="$PWD" -W -f='${binary:Package}\t${Version}\t${Architecture}\t${db:Status-Status}\n' | awk '$4=="installed"' | sort | cmp - packages-after.tsv
    mkdir -p evidence
    bash ../standard/verify-desktop.sh | tee -a integration.txt
    for source in ../standard/tools/{center,fusion,inspect_alpha}.py ../standard/power/{alpha_power,zram}.py; do
      unsquashfs -cat verify.sq "usr/share/alpha-standard/${source##*/}" | cmp - "$source"
      echo "Verified $source" | tee -a integration.txt
    done
    unsquashfs -cat verify.sq usr/lib/systemd/system/alpha-zram.service | cmp - ../standard/power/alpha-zram.service
    for app in apps hardware fusion desktop power; do
      unsquashfs -cat verify.sq "usr/share/applications/alpha-standard-$app.desktop" | grep '^Exec=' | tee -a integration.txt
    done
  else
    unsquashfs -cat verify.sq etc/calamares/branding/alpha/show.qml | cmp - ../standard/installer/show.qml
    unsquashfs -cat verify.sq etc/calamares/branding/alpha/Alpha/Progress/libalphaprogress.so | cmp - ../original/libalphaprogress.so
    unsquashfs -cat verify.sq usr/sbin/casper-stop | grep 'timeout 60' | tee -a integration.txt
  fi
  rm verify.sq
done
mkdir -p evidence
for mode in bios uefi; do
  args=()
  cp /usr/share/OVMF/OVMF_VARS_4M.fd vars.fd
  if [ "$mode" = uefi ]; then args=(-drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd -drive if=pflash,format=raw,file=vars.fd); fi
  { sleep 5; echo 'sendkey down'; sleep 6; echo "screendump evidence/$mode.ppm"; echo quit; } | timeout 60 qemu-system-x86_64 -m 4096 -smp 2 -nic none -display none -monitor stdio -cdrom "$out" -boot d "${args[@]}" >/dev/null
  tesseract "evidence/$mode.ppm" stdout --psm 11 > "evidence/$mode.txt"
  grep -Ei "ALPHA|Try.*desktop|Install.*OS" "evidence/$mode.txt"
done
