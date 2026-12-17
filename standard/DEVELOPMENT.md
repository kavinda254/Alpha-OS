# Standard 2.0 development log

Starting point 9b1c92d adds Power to the Dec 4 transparent installer line.
The separate Dec 5 installer-iso-remover-welcome-fix (7f0ffb6) has newer
remover changes. Neither is a verified 2.0 release. Do not mix RAR parts.

## Changes
- GTK 3 Fusion file review and explicit consent. Uses existing runtimes
  only. No new daemons or automatic downloads at sign-in. Wine prefixes
  follow absolute file paths, so moving an installer changes its prefix.
- Read-only hardware diagnostics and disk inventory. Filesystem types
  do not establish OS identity. No mounting or removal.
- Offline root staging for Power, Fusion and diagnostics.

## Reproduce from repository root
Run with Python 3.10+ on a trusted checkout.

    python3 -m unittest discover -s standard/power
    python3 -m unittest discover -s standard/tools
    python3 standard/tools/inspect_alpha.py disks
    python3 standard/tools/inspect_alpha.py hardware
    python3 standard/tools/fusion.py

Review hardware output for personal identifiers before sharing.
GTK requires python3-gi and gir1.2-gtk-3.0. Run as a desktop user.
Wine, initialized Waydroid, Flatpak and pkexec/APT are optional.
Terminal prompts from APT and Flatpak can fail without a terminal.
AppImages need existing execute permissions and compatible system libraries.

## Image integration
In a separate checkout of 7f0ffb6, fetch both LFS parts, extract part 1
with unrar and verify with sha256sum -c SHA256SUMS from that checkout.
Expected old ISO SHA256 is
88f7e45ceda4f38b3a3e97dd29155b7f91a89f728342225fc49f68947d05657e.
Identify the installer payload separately from the live root.
From this development checkout run
`python3 standard/stage.py /path/to/trusted-offline-root` for each
applicable writable unpacked Linux root. This replaces only the three
component scripts and two corresponding desktop entries. Staging does
not repack an image. Retain original boot metadata and artwork.

## Open verification
- [ ] Recover build inputs and establish Ubuntu, kernel and GNOME versions.
- [ ] Verify live and installed launchers, Settings, wallpaper and motion.
- [ ] Exercise all formats with trusted samples, including cancellation,
      offline dependencies, authentication and errors.
- [ ] Test Wi-Fi on RTL8192FU and Dell hardware. Check firmware logs.
- [ ] Verify real OS identity, backups and boot paths on disposable disks.
- [ ] Check BIOS/MBR, UEFI/GPT, Windows dual boot, reboot without media.
- [ ] Benchmark idle RAM on 4 GB. Secure Boot remains unverified.
- [ ] Generate image checksums only after packaging. No release yet.
