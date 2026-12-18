# ALPHA Native Apps · Phase 1 research

**Reviewed 18 December 2026.** This review extends the [previous upstream notes](native-apps/research.md).
It used published documentation, source manifests and license files. No upstream repositories
were cloned and no reference application was built or benchmarked.

## Upstream findings

| Project | Architecture and Linux support | Reuse decision | License |
| --- | --- | --- | --- |
| Argus | Rust workspace with separate collection, service, view logic and GPUI host crates. Supports Windows 10 22H2 and later on x64 and ARM64, with DirectX 11 and Win32 APIs. Linux is outside the documented support scope. [README](https://github.com/Ray-lea/Argus) · [Cargo manifest](https://github.com/Ray-lea/Argus/blob/main/Cargo.toml) | Study resource histories and process-table state in `argus-view-logic`, whose manifest describes logic independent of GPUI. Implement those patterns against GTK models and Linux counters. [View-logic manifest](https://github.com/Ray-lea/Argus/blob/main/crates/argus-view-logic/Cargo.toml) | AGPL-3.0-or-later per Cargo. [License](https://github.com/Ray-lea/Argus/blob/main/LICENSE) |
| RustyFiles | Rust workspace with shared `rf-core`, platform adapters and a GPUI-based Windows interface. The macOS beta has a Swift front end and Rust bridge. The Linux port is in progress on main, with an `rf-linux` platform crate and no published Linux download listed in the README. [README](https://github.com/gelenmedya/rustyfiles/blob/main/README.md) · [Cargo manifest](https://github.com/gelenmedya/rustyfiles/blob/main/Cargo.toml) · [Linux adapter](https://github.com/gelenmedya/rustyfiles/blob/main/crates/rf-linux/Cargo.toml) | Use responsive dual panes, tabs and queued transfers as references. `rf-core` exposes sorting, filtering and navigation history. An isolated module is a candidate if GTK or GLib leaves a demonstrated gap and the behavior matches Linux filename and locale requirements. [Core module map](https://github.com/gelenmedya/rustyfiles/blob/main/crates/rf-core/src/lib.rs) | MIT. Copyright Özer Güzel (gelenmedya). [License](https://github.com/gelenmedya/rustyfiles/blob/main/LICENSE) |
| Resources | Native Linux Rust with GTK4, Libadwaita, Cargo and Meson. The Flatpak declares a Wayland socket. The reviewed manifest requests GTK 4.12 and Libadwaita 1.8. The requested GitHub repository was archived on 12 May 2026. [README and archive notice](https://github.com/nokyan/resources) · [Cargo manifest](https://github.com/nokyan/resources/blob/main/Cargo.toml) · [Flatpak manifest](https://github.com/flathub/net.nokyan.Resources) | Closest reference for the Monitor UI toolkit and Linux sampling boundaries. The `process-data` crate is a reference for separating process collection, with its own GPL-3.0-or-later declaration. Its dependency footprint and maintenance would need review for direct reuse. [Process data manifest](https://github.com/nokyan/resources/blob/main/lib/process_data/Cargo.toml) | GPL-3.0-or-later per Cargo. [License](https://github.com/nokyan/resources/blob/main/LICENSE) |
| COSMIC Files | Native Linux Rust and libcosmic, with Wayland and optional GIO-backed GVfs integration. Its manifest includes file watching, a separate thumbnailer and completion-based file I/O with io_uring support. [README](https://github.com/pop-os/cosmic-files) · [Cargo manifest](https://github.com/pop-os/cosmic-files/blob/master/Cargo.toml) | Study the mount adapter and thumbnailer boundary, and use the upstream regression checklist as a test reference. The adapter itself imports COSMIC and iced types, so call the system GIO services directly from ALPHA Files. [GVfs adapter](https://github.com/pop-os/cosmic-files/blob/master/src/mounter/gvfs.rs) · [Testing checklist](https://github.com/pop-os/cosmic-files/blob/master/TESTING.md) | GPL-3.0-only per Cargo. [License](https://github.com/pop-os/cosmic-files/blob/master/LICENSE) |
| Mission Center | Native Linux Rust and GTK4/Libadwaita front end, built with Cargo and Meson. It launches or connects to the separate Magpie collector over local IPC. Linux distribution options include Flatpak, Snap and AppImage. Upstream documents NVTOP-backed GPU metrics, systemd/OpenRC services and extra setup for per-process network monitoring. [README](https://gitlab.com/mission-center-devs/mission-center/-/raw/main/README.md) · [Meson build](https://gitlab.com/mission-center-devs/mission-center/-/raw/main/meson.build) · [IPC client](https://gitlab.com/mission-center-devs/mission-center/-/raw/main/src/magpie_client/client.rs) · [Packages](https://missioncenter.io/) | Revisit Magpie only if advanced hardware coverage justifies a helper, its IPC and packaging costs. Verify protocol stability, permissions and dependency licenses before adoption. [Magpie entry point](https://gitlab.com/mission-center-devs/gng/-/raw/main/src/main.rs) | GPL-3.0-or-later in the reviewed Mission Center client and Magpie entry-point headers. [Mission Center COPYING](https://gitlab.com/mission-center-devs/mission-center/-/raw/main/COPYING) · [Magpie COPYING](https://gitlab.com/mission-center-devs/gng/-/raw/main/COPYING) |

The upstream RustyFiles benchmark describes a warm-cache Windows test. It does
not establish startup, memory or directory performance on ALPHA OS. No comparable
measurements were collected for the five projects. [RustyFiles benchmark](https://rustyfiles.com/)

## Recommended platform

Use a Cargo workspace with two GTK4/Libadwaita applications and separate,
testable backends. Share UI code when both apps need the same integration.
Use gtk-rs and gio-rs with GLib's main context for UI work. Keep the GTK and Libadwaita API baseline compatible with
Ubuntu 24.04 (GTK 4.14 and Libadwaita 1.5) until the supported minimum changes.
Pin compatible bindings and test dependency resolution on the minimum image.
Use Debian packaging and existing desktop launchers. This is a direction for
future work. The current Python/GTK apps provide a behavioral baseline and
should stay available while individual Rust components are validated.
[gtk-rs bindings](https://github.com/gtk-rs/gtk4-rs) · [Ubuntu GTK package](https://packages.ubuntu.com/eu/source/noble/s390x/gtk4) · [Ubuntu Libadwaita package](https://lists.ubuntu.com/archives/noble-changes/2024-March/018563.html)

### ALPHA Monitor

- Use one unprivileged sampler in the app process. Parse `/proc/stat`,
  `/proc/meminfo`, per-process counters and Linux disk/network counters.
  Derive rates from successive snapshots and monotonic elapsed time. Report
  inaccessible counters and unsupported sensors explicitly.
- Read counters off the UI thread and publish the latest snapshot without
  queueing stale samples. Keep system, process and device sampling separate
  from row models and chart rendering. Use bounded histories, reuse rows by
  PID and process start time, and slow
  polling when minimized. Start with procfs/sysfs and add UPower or
  systemd D-Bus and optional hardware adapters as coverage requires them.
- Use `GtkColumnView` with sort and filter models and draw graphs with GTK.
  Keep control actions separate from sampling. Confirm termination, acquire a
  pidfd, check the selected process's start time and signal through that
  descriptor so PID reuse cannot redirect the signal. If the handle or
  identity cannot be verified, report the action as unavailable. Let the
  kernel enforce permissions and defer elevated operations. [Process start time](https://man7.org/linux/man-pages/man5/proc_pid_stat.5.html) · [Pidfd signaling](https://man7.org/linux/man-pages/man2/pidfd_send_signal.2.html)

### ALPHA Files

- Represent locations with `GFile` so local paths and available GVfs URIs use the
  same navigation and enumeration interface. Use asynchronous batches,
  cancellables and request generations so leaving a location discards stale
  results. Use each enumerator's child `GFile` as the operation target and
  preserve native filenames even when their display labels are lossy. Use
  `GtkColumnView` and `GtkGridView` so rows and cells are recycled.
  [GIO async enumeration](https://docs.gtk.org/gio/method.File.enumerate_children_async.html) · [GTK list widgets](https://docs.gtk.org/gtk4/section-list-widget.html)
- Separate pane and tab state from a bounded transfer queue. GIO copies
  individual files, so the queue owns directory traversal, conflict policy,
  progress and cancellation. Preserve symlinks as links and track partial
  results. For local copies, stage on the destination filesystem and publish
  only after success with no implicit overwrite. For cross-filesystem moves,
  delete the source only after the destination has been published. Surface
  cleanup failures and check provider capabilities before offering Trash or
  promising local-style transfer guarantees. [GIO copy limits](https://docs.gtk.org/gio/method.File.copy.html) · [GIO move behavior](https://docs.gtk.org/gio/method.File.move.html)
- Defer thumbnails and previews until visible or requested. Bound memory and
  worker concurrency. Use `GVolumeMonitor` for drives, volumes and mounts,
  and keep Nautilus available while transfer and device coverage are incomplete.
  [GIO volume monitor](https://docs.gtk.org/gio/class.VolumeMonitor.html)

## License and validation gates

Use behavior and interface ideas from these projects with original ALPHA code
and artwork. This phase imports no upstream code or assets. Before adopting a
component, pin its revision, record the SPDX identifier and copyright,
and check its transitive dependencies and asset licenses. Preserve the
copyright and permission notice for any MIT reuse. For GPL and AGPL reuse,
confirm compatibility and plan for corresponding source and notices before
distribution. Review the AGPL network-source provision if a modified covered
component is offered for remote interaction. [MIT](https://opensource.org/license/mit) · [GPLv3](https://www.gnu.org/licenses/gpl-3.0.html) · [AGPLv3](https://www.gnu.org/licenses/agpl-3.0.html)

In an authorized implementation phase, compare against the existing apps on
GNOME Wayland with 4 GB RAM. Measure idle PSS, startup and CPU use. Exercise
Monitor with disposable processes and Files against temporary folders with
large listings, canceled copies, denied permissions and conflicting names.
Record evidence before changing defaults. A prototype, ISO rebuild and full OS
test are outside this phase.
