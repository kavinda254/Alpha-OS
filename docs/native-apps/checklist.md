# ALPHA Native Apps development checklist

Follow the [current phase and next task](../../DEVELOPMENT_STATUS.md). Check a
box once its acceptance conditions are met. Link to the check, result, or commit
and record any remaining gaps in the status file.

## Completed foundation

- [x] Review Argus, RustyFiles, Mission Center, Resources, COSMIC Files and
  Nautilus for architecture, dependencies and licensing. See the [research notes](research.md).
- [x] Add the shared GTK4 and Libadwaita shell, palette, light and dark themes,
  original icons and optional reduced motion.
- [x] Package the initial Monitor and Files apps with desktop launchers.
- [x] Capture nested GNOME Wayland screenshots and test logs for live graphs and
  local file operations. See the [checkpoint and evidence](README.md#evidence).

## Priority 1 · Monitor and Files

- [ ] Validate Monitor readings for supported battery, GPU, temperature, disk and
  network devices. Check that unavailable readings are labeled accurately.
- [ ] Improve application grouping, supported relaunch and service inspection.
  Validate process controls with disposable processes and test hidden-window sampling.
- [ ] Test Files drag-and-drop, permission errors and cancellation during real
  transfers. Verify file integrity and source preservation using SHA256.
- [ ] Validate large directory performance, conflict handling, cross-filesystem
  moves and browsing removable or network locations. Keep destructive disk
  tests in throwaway VMs with synthetic disks.
- [ ] Finish and test Peek formats, Drop, folder appearance, smart search,
  storage tools and the terminal panel. Validate phone, cloud and encrypted
  storage integrations where supported.
- [ ] Check keyboard navigation, screen readers, HiDPI and Sinhala, including
  translated text and filenames. Measure idle PSS, CPU and startup latency in
  GNOME Wayland under a 4 GB RAM constraint.

## Priority 2 · Desktop integration

- [ ] Audit existing shortcuts before applying the requested bindings. Verify
  each binding in GNOME without replacing existing assignments.
- [ ] Validate Island, Motion, Spaces, Connect, Shield, Recovery, Search, Themes,
  Boost and Fusion integration where applicable.
- [ ] Keep working file managers and monitors available. Change defaults only
  after the critical Files and Monitor functional tests pass.

## Priority 3 · Fusion and installer

- [ ] Verify review, cancellation, runtime selection, installation and launch
  for trusted EXE, MSI, APK, DEB, AppImage, Flatpak and Flatpakref samples.
- [ ] Record signature availability, runtime versions and any failures. Confirm
  Wine runs as the desktop user.
- [ ] Record outstanding Calamares and installed desktop validation. Use
  throwaway VMs when that phase is requested.

## Priority 4 · Additional native apps

- [ ] Review, package and functionally test Settings against GNOME settings.
- [ ] Improve and test Store through Linux, Windows and Android package managers.
- [ ] Develop and test Photos, Player, Notes and Terminal with maintained native
  backends and the common design system.

## Priority 5 · Candidate image

- [ ] Rebuild the ISO only when explicitly requested. Publish the candidate
  ISO, SHA256 checksum, package inventory and test evidence.
- [ ] Verify Try ALPHA OS, full installation, restart without media and native
  application behavior in a disposable 4 GB RAM, two-core VM. Record firmware
  menu checks separately from installation and reboot.
