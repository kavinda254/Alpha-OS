# ALPHA OS Standard 2.0 development status

## Current phase

Phase 2 design system complete on `standard-2.0-development`. The
[Rust design library and standalone preview](native-apps/design-system/README.md)
provide a GTK4/Libadwaita window, header, adaptive sidebar, reusable controls,
the official ALPHA palette, light and dark themes, three accents and reduced
motion. The existing packaged apps have yet to adopt the Rust library.

- The independent preview test passed on Ubuntu 24.04 with Rust 1.85.1,
  GTK 4.14.5 and Libadwaita 1.5.0 under Xvfb. It exercised catalog search,
  progress and status, theme and accent changes, the motion override and
  desktop reset, and wide and compact navigation and card layouts.
- `bash standard/test.sh` passed all 32 tests and shell syntax checks.
  The GTK smoke tests `standard/smoke.py` and `native-apps/tests/smoke.sh`
  passed under Xvfb. The preview was not tested on GNOME Wayland, benchmarked
  under a 4 GB RAM limit, or included in an ISO build.

## Previous checkpoint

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

When app integration is authorized, exercise keyboard navigation, screen
reader behavior and scaling on GNOME Wayland, and profile the preview under
a 4 GB RAM limit before adopting the shared shell. Files cancellation during
a real transfer, drag-and-drop and permission-denied handling remain open in
the [development checklist](docs/native-apps/checklist.md).
