# ALPHA Native Apps development checkpoint

See the [development checklist](checklist.md) and the [current development status](../../DEVELOPMENT_STATUS.md) before starting a phase.

ALPHA Monitor and ALPHA Files are installed as optional applications in the
Standard 2.0 installed payload. Launch them from the GNOME app grid. Nautilus
and the existing utilities remain available. The live payload retains the
existing Try ALPHA OS and Calamares workflow.

The applications use Python bindings for native GTK4, Libadwaita, GLib and GIO.
This follows the current ALPHA desktop tools and uses Ubuntu's distribution
libraries. The apps start on demand and run as the desktop user. The source
lives in `native-apps/alpha-native`. See [upstream research](research.md).

## Build and test

On Ubuntu 24.04 or later, install the dependencies listed in
`native-apps/packaging/control` and the CI test dependencies in
`.github/workflows/alpha-image.yml`. From the repository root:

```sh
bash standard/test.sh
xvfb-run -a /usr/bin/python3 -B standard/smoke.py
bash native-apps/tests/smoke.sh
bash native-apps/packaging/build.sh /tmp/alpha-native-apps.deb
```

The full candidate build uses a fresh checkout and pinned installer inputs,
verifies the base checksum and compares application files extracted from the
final ISO. Build artifacts and firmware checks are available from
[Actions run 50306745088](https://github.com/kavinda254/Alpha-OS/actions/runs/50306745088).
The firmware checks exercise BIOS and UEFI menus.

## Status per feature

| Area | Implemented and tested | In progress or remaining |
| --- | --- | --- |
| Design | Responsive sidebar, common components, original icons, configurable accent, light/dark, transparency, rounded/square styling and reduced motion | Sinhala UI translation, screen reader and HiDPI testing |
| Monitor overview and performance | Live CPU, RAM, disk and network sampling, history, elapsed uptime, compact view, CPU and memory graphs | Physical battery, GPU and sensors test matrix; SMART, GPU engine and additional network data |
| Monitor process and startup management | Process tree, sort/search, guarded SIGTERM and lowered priority on disposable child, user startup toggle, service inspection | Application matching is heuristic; relaunch, per-process network/GPU, admin actions and installed service integration |
| Files navigation | Tabs, dual panes, breadcrumb and address, location history, grid/list/compact/details, hidden files and filtering | Detachable tabs, thumbnail cache and advanced sidebar configuration |
| Files operations | Bounded local copies, same-filesystem moves, conflicts, batch rename, Trash/restore, ownership checks for permissions, SHA256 and undo for moves/renames | End-to-end drag/drop, remote writes, cross-filesystem moves, overwrite conflict UI, removable drives and full permissions test matrix |
| Files tools | Peek text proven, Drop shelf, tags, favorites, duplicate finder, storage analyzer, terminal panel | Broad preview-format coverage, custom folder colors/icons, indexed search, phone/cloud workflows and encrypted folders |
| Fusion | Extension handoff and review screen, explicit consent and user-only Windows execution | Real EXE/MSI, APK, DEB, AppImage, Flatpak and Flatpakref install-and-launch matrix on the new image; signature verification |
| Desktop | Application grid launchers and no changes to existing default applications | Global shortcuts and complete integration with existing ALPHA components |
| Additional apps | Settings and Store source drafts in development at this checkpoint | Package and test Settings/Store, and develop Photos, Player, Notes and Terminal |
| ISO | Successful Actions build, ISO checksum, installed-payload checks and firmware menu tests | Complete install/reboot validation of the candidate and hardware-specific scenarios |

## Evidence

The [screenshots and logs](evidence/) are from nested GNOME Shell 46 on
Wayland, using temporary profiles on Ubuntu 24.04. The 256 MiB file copy
matched SHA256. Trash restore and 5,000-entry browsing passed. Short idle
samples measured 47.94 MiB PSS for Monitor and 49.18 MiB for Files.
Xvfb samples were higher at about 125 and 127 MiB. GNOME Wayland desktop
memory on a full ALPHA OS installation remains to be measured. Fusion shows
a synthetic MSI review with Wine unavailable in the test environment.
