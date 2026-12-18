# ALPHA Native Apps · Phase 1 research

**Reviewed 18 December 2026.** This review extends the [previous upstream notes](native-apps/research.md).
It used published documentation, source manifests and license files. No upstream repositories
were cloned and no reference application was built or benchmarked.

## Upstream findings

| Project | Architecture and Linux support | Reuse decision | License |
| --- | --- | --- | --- |
| Argus | Rust workspace with separate collection, service, view logic and GPUI host crates. The application targets Windows 10/11 on x64 and ARM64, with Win32 performance, process and service APIs. No supported Linux release was identified. [README](https://github.com/Ray-lea/Argus) · [Cargo manifest](https://github.com/Ray-lea/Argus/blob/main/Cargo.toml) | Use the separation of sampling and presentation, resource histories and the process table as design references. The Windows backend and GPUI host have little direct value for a GTK Linux monitor. | AGPL-3.0-or-later |
| RustyFiles | Rust workspace with shared core, platform adapters and a fork of GPUI. The macOS app has a Swift front end with a Rust bridge. Windows and macOS beta have downloads. The `rf-linux` crate is present on main, and upstream says the Linux port is in progress with no Linux download. [README](https://github.com/gelenmedya/rustyfiles/blob/main/README.md) · [Cargo manifest](https://github.com/gelenmedya/rustyfiles/blob/main/Cargo.toml) · [Linux tracking issue](https://github.com/gelenmedya/rustyfiles/issues/2466) | Use responsive dual panes, background I/O and queued transfers as references. Evaluate isolated, UI-independent components only for a demonstrated gap. For example, assess the separate archive reader for compatibility and extraction safety before adopting it. [rarchive](https://github.com/gelenmedya/rarchive) | MIT. Copyright Özer Güzel (gelenmedya). [License](https://github.com/gelenmedya/rustyfiles/blob/main/LICENSE) |
| Resources | Native Linux Rust with GTK4, Libadwaita, Cargo and Meson. It separates process data into `lib/process_data`. The Flatpak declares a Wayland socket. Current main requests GTK 4.12 and Libadwaita 1.8. [README](https://github.com/nokyan/resources) · [Cargo manifest](https://github.com/nokyan/resources/blob/main/Cargo.toml) · [Flatpak manifest](https://github.com/flathub/net.nokyan.Resources) | Use its Linux device and process-data boundaries as references. Its process-data crate is a potential reuse candidate only if the license and dependency footprint fit. | GPL-3.0-or-later per Cargo |
| COSMIC Files | Native Linux Rust and libcosmic, with Wayland and optional GIO-backed GVfs integration. Its manifest includes file watching, a thumbnailer and a completion-based I/O dependency with io_uring support. The UI and desktop features depend on the COSMIC stack. [README](https://github.com/pop-os/cosmic-files) · [Cargo manifest](https://github.com/pop-os/cosmic-files/blob/master/Cargo.toml) | The GIO/GVfs adapter and separation of thumbnailing from browsing inform the Files design. Reuse the distribution's GIO services directly and avoid adding a second UI stack. | GPL-3.0-only |
| Mission Center | Linux Rust and GTK4/Libadwaita front end, Cargo and Meson build, and a separate Magpie collection backend. The upstream README describes device and process monitoring, systemd/OpenRC services and additional setup for per-process network monitoring. Linux Flatpak is available. [README](https://gitlab.com/mission-center-devs/mission-center/-/blob/main/README.md) · [Meson build](https://gitlab.com/mission-center-devs/mission-center/-/blob/main/meson.build) · [Flathub](https://flathub.org/apps/io.missioncenter.MissionCenter) | Treat Magpie as a possible separately packaged backend if advanced hardware coverage warrants the dependency. Check its API stability, footprint and exact component license before adopting it. | GPL-3.0-or-later for Mission Center. [COPYING](https://gitlab.com/mission-center-devs/mission-center/-/blob/main/COPYING) |

The upstream RustyFiles benchmark describes a warm-cache Windows test. It does
not establish startup, memory or directory performance on ALPHA OS. No comparable
measurements were collected for the five projects. [RustyFiles benchmark](https://rustyfiles.com/)

## Recommended platform

Use a Cargo workspace with two GTK4/Libadwaita applications, a small shared UI
crate and separate testable backends. Use gtk-rs and gio-rs with GLib's main
context for UI work. Keep the GTK and Libadwaita API baseline compatible with
Ubuntu 24.04 (GTK 4.14 and Libadwaita 1.5) until the supported minimum changes.
Pin compatible bindings and test dependency resolution on the minimum image.
Use Debian packaging and existing desktop launchers. This is a direction for
future work. The current Python/GTK apps provide a behavioral baseline and
should stay available while individual Rust components are validated.
[gtk-rs bindings](https://github.com/gtk-rs/gtk4-rs) · [GTK package](https://packages.ubuntu.com/noble/libgtk-4-1) · [Libadwaita package](https://packages.ubuntu.com/noble/libadwaita-1-0)

### ALPHA Monitor

- Use one unprivileged sampler in the app process. Parse `/proc/stat`,
  `/proc/meminfo`, per-process counters and Linux disk/network counters.
  Derive rates from successive snapshots and monotonic elapsed time. Report
  inaccessible counters and unsupported sensors explicitly.
- Keep system, process and device sampling separate from row models and chart
  rendering. Use bounded histories, reuse rows by process identity and slow
  polling when minimized. Start with procfs/sysfs and add UPower or
  systemd D-Bus and optional hardware adapters as coverage requires them.
- Use `GtkColumnView` with sort and filter models and draw graphs with GTK.
  Keep control actions separate from sampling. Confirm sensitive actions,
  protect system processes, verify PID identity and use pidfds where supported.
  Defer operations that require elevation until a narrowly scoped PolicyKit
  action and its authorization behavior can be tested.

### ALPHA Files

- Represent locations with `GFile` so local paths and available GVfs URIs use the
  same navigation and enumeration interface. Use asynchronous batches,
  cancellables and request generations so leaving a location discards stale
  results. Use `GtkColumnView` and `GtkGridView` so rows and cells are recycled.
  [GIO async enumeration](https://docs.gtk.org/gio/method.File.enumerate_children_async.html) · [GTK list widgets](https://docs.gtk.org/gtk4/section-list-widget.html)
- Separate pane and tab state from a bounded transfer queue. Use GIO for
  supported copy, move and Trash operations. Validate capabilities per mount,
  preserve symlinks, surface conflicts and track partial results. For local
  copies, stage in the destination filesystem and publish only after success,
  with no implicit overwrite. Avoid deleting a move source until the
  destination copy has succeeded. Remote providers may offer different guarantees.
- Defer thumbnails and previews until visible or requested. Bound memory and
  worker concurrency. Open mounted storage through GIO and retain Nautilus as
  a fallback while transfer and device coverage are incomplete.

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
