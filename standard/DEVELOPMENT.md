# Component notes

See [build and testing](../DEVELOPMENT.md) for the current workflow.
The tools originated on standard-2.0-fusion-hardware at a1d4c01.

Fusion accepts local EXE, MSI, APK, DEB, executable AppImage, Flatpak bundle
and Flatpak reference files. Wine prefixes are per absolute path. Moving
a file changes the prefix. An initialized Waydroid installation and Wayland
are required for Android. Installation may require additional runtime
packages. The launcher asks for consent before invoking a runtime. It provides
no sandbox. DEB maintainer scripts may run with administrator privileges.
Interactive APT and Flatpak prompts may fail without a terminal.

Hardware Center uses NetworkManager and the installed alpha-drivers dialog.
The disk inventory only classifies devices. It never mounts or edits them.
The desktop controls use GNOME extensions supplied by the base. Check enabled
extensions before changing layouts. Turning off animations also affects the
welcome. Wallpaper selection changes both light and dark preferences.
