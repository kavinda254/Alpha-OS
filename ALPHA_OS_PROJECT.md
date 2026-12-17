# ALPHA OS Standard 2.0

Kavinda Dananjaya · kavinda254/Alpha-OS · standard-2.0-development

The target is a branded Ubuntu amd64 GNOME desktop for basic use with 4 GB
RAM. Preserve Windows dual boot, Try OS, installation, ALPHA GRUB, wallpapers,
the handwriting welcome and its chime. Applications use native Linux tools,
Wine or optional Waydroid. macOS applications are out of scope.

## Source inventory, 17 December 2026

All eight origin tips matched GitHub during inspection. The tracked directory
`standard` is a real directory at /workspaces/Alpha-OS/standard here.
It contained a Python GTK power controller, tests and notes. The only file
under docs was index.html, the Standard and Rescue Disk landing page.

| Branch | Tip | Material |
|---|---|---|
| boot-iso | db1502d | README and checksums, boot image in history |
| installer-iso | 23a1571 | LFS ISO |
| installer-iso-first-setup | ff548e2 | Split installer, first login and disk removal |
| installer-iso-login-refresh | 44ef2bd | Split login refresh |
| installer-iso-remover-welcome-fix | 7f0ffb6 | Split installer with newer removal and welcome changes |
| installer-iso-transparent-welcome | 5deb9c2 | Default branch, transparent welcome and website |
| standard-2.0-development | 9b1c92d | Transparent installer plus Power |
| standard-2.0-fusion-hardware | a1d4c01 | Staging, CI, Fusion and diagnostics reused here |

No standalone distribution source tree appeared in tracked history. The build
remasters an existing image. The development archives and pinned CI installer
have different SHA256 values. Selective reads of the development volumes
showed Ubuntu 26.04.1, kernel 7.0.0-44-generic, a Calamares/Openbox installer
and a separate GNOME payload. The latter contains ALPHA artwork, Motion,
GSConnect, Dash to Panel, GNOME Software, GTK 3 and alpha-drivers.
These observations need separate confirmation on the pinned base.
