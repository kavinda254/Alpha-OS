# ALPHA OS Standard 2.0 development status

## Current phase

Phase 4 adds Applications and Processes to [standalone ALPHA Monitor](native-apps/monitor/README.md)
on `standard-2.0-development`. The shared ALPHA shell now includes grouped
application icons, an expandable process tree, live CPU and resident memory,
sortable columns, search, and ownership, state and runtime filters.

- Processes support properties, opening the executable directory, confirmed
  SIGTERM, and nice-value changes for permitted tasks. The app runs as the
  desktop user and protects system and session processes. Linux checks
  scheduling authorization. The numeric priority syscall retains a narrow
  PID-reuse window despite process identity and liveness checks.
- The locked standalone build and nine non-graphical tests passed in a fresh
  Ubuntu 24.04 checkout with Rust 1.85.1, GTK 4.14.5 and Libadwaita 1.5.0.
  The tests covered procfs parsing, runtime evidence, application grouping,
  and protected process controls against disposable child processes.
- The standalone Xvfb/Openbox smoke test passed with disposable processes. It
  covered live process readings, grouped application icons, the tree and flat
  views, search, filtering, sorting, properties, priority changes,
  cancellation and confirmed termination. An isolated GIO folder handler
  received the executable location. Overview sampling through minimize and
  restore also passed.
- `bash standard/test.sh` passed all 32 tests and shell syntax checks.
  The existing `standard/smoke.py` and `native-apps/tests/smoke.sh` GTK smoke
  suites passed under Xvfb.
- Live Wine, Flatpak and Waydroid or Anbox verification, GNOME Wayland testing,
  4 GB profiling and packaging remain open.

## Previous checkpoint

Phase 3 introduced the standalone Monitor dashboard with live CPU, RAM, disk
and network graphs, uptime and process count from Linux `/proc` and `/sys`.
The standalone build and five sampler tests passed. The Xvfb/Openbox smoke
test exercised graphs, wide and compact navigation, and sampling every five
seconds when minimized with immediate refresh on restore.

Phase 2 completed the shared design system. The
[Rust design library and standalone preview](native-apps/design-system/README.md)
provide a GTK4/Libadwaita window, header, adaptive sidebar, reusable controls,
the official ALPHA palette, light and dark themes, three accents and reduced
motion.

- The independent preview test passed on Ubuntu 24.04 with Rust 1.85.1,
  GTK 4.14.5 and Libadwaita 1.5.0 under Xvfb. It exercised catalog search,
  progress and status, theme and accent changes, the motion override and
  desktop reset, and wide and compact navigation and card layouts.
- `bash standard/test.sh` passed all 32 tests and shell syntax checks.
  The GTK smoke tests `standard/smoke.py` and `native-apps/tests/smoke.sh`
  passed under Xvfb. The preview was not tested on GNOME Wayland, benchmarked
  under a 4 GB RAM limit, or included in an ISO build.

- [Phase 1 research](docs/NATIVE_APPS_RESEARCH.md) recommends an unprivileged
  Linux sampler for Monitor and an asynchronous GIO backend for Files.
- Monitor and Files ship as optional apps in candidate commit `255cb14`.
  Nested GNOME Wayland testing covered live Monitor graphs and a 256 MiB
  SHA256-verified Files copy, Trash restore and browsing 5,000 entries.
- GitHub Actions verified the candidate checksum, installed payload and BIOS/UEFI
  menus. Full installation and reboot of this candidate remain open.
  [Candidate build](https://github.com/kavinda254/Alpha-OS/actions/runs/50306745088)
- Settings, shortcut configuration and Store have local source drafts awaiting
  review, functional tests and packaging. Runtime install-and-launch validation
  through Fusion also remains open. See the [previous checkpoint](docs/native-apps/README.md)
  for feature coverage and evidence.

## Next task

Validate runtime grouping with live Wine, Flatpak and Android workloads on
GNOME Wayland. Exercise minimize and restore, keyboard navigation, screen
readers and scaling, and profile the app under a 4 GB RAM limit before
packaging. Files cancellation during a real transfer, drag-and-drop and
permission-denied handling remain open in the
[development checklist](docs/native-apps/checklist.md).
