# ALPHA OS Standard 2.0 development status

## Current phase

Phase 21 integrates the nine native apps profiled in Phase 20. Standard
already staged Files, Settings, Store, Terminal, Photos, Player, Notes and
Fusion. This phase adds the standalone Monitor package alongside the classic
fallback and verifies Monitor's installed binary, desktop entry and icon.
The runner installs GNOME's Night Light schema for the Settings smoke that
stopped the previous candidate run.

Next, build the candidate and verify the actual ISO, Try ALPHA OS, Calamares,
and a disk-only restart in a throwaway 4 GiB VM. Verify applications on the
installed desktop and preserve VM screenshots and test results with the ISO.

## Final ISO preflight checkpoint

The final ISO preflight reviewed the 26 outgoing commits and eight untracked
files. A credential-pattern scan of the outgoing patches and remaining files
found no matches. Settings now checks GNOME shortcut conflicts, and the
native package and ISO payload verifier both include `shortcuts.py`.

- All 36 Standard tests and the Standard, classic native-app, Settings, Store,
  Terminal, Photos, Player and Notes GTK smokes passed on Ubuntu 24.04 under
  Xvfb where applicable. The Noble runner package list passed APT resolution
  and the workflow's YAML and Bash steps passed syntax checks.
- The [bc66348 reports](docs/verification/bc66348/) record the earlier payload,
  package inventories, runtime setup, MIME checks and test-app checksums.
  They describe [the bc66348 build](https://github.com/kavinda254/Alpha-OS/actions/runs/50244131297).
- The workflow checks the development branch SHA and runner disk space before
  building from a fresh checkout. Next, verify the candidate's checksum,
  installed payload and BIOS/UEFI menus in Actions. A complete installation
  and reboot remain outstanding.

## Phase 20 checkpoint

Phase 20 profiled nine completed native applications in a disposable GNOME
Wayland session with a 4 GiB memory cap and swap disabled. See the
[integration and performance report](docs/native-apps/phase-20-performance.md)
for per-app startup, memory, CPU, responsiveness, and memory-pressure results.

- Files used a 40,001-entry directory and Monitor used hundreds of synthetic
  processes. Files now publishes larger batches after the first results from
  local folders. Photos requests aspect-aware JPEG previews, and Notes
  prepares Markdown in a detached buffer before showing it. All nine
  workloads finished under measured pressure with zero OOM kills.
- All 36 Standard checks and targeted GTK regressions passed. GNOME checks
  verified Super+E, Alt+Space, Ctrl+Alt+T, Monitor's opt-in Ctrl+Shift+Esc,
  GIO associations and Island controls in a disposable profile. The target
  GNOME version, physical-device tests, and installer and ISO checks remain
  open.

## Previous checkpoints

Phase 19 adds [standalone ALPHA Notes](native-apps/notes/README.md), a GTK4
and GtkSourceView editor using the shared ALPHA design. It supports tabs,
Markdown highlighting and preview, search and replace, syntax highlighting,
line numbers, word count, light and dark themes, and configurable editor
fonts. It preserves UTF-8 and BOM-marked UTF-16 and includes Sinhala font
fallback.

- Notes writes private recovery copies after edits and reopens them at
  launch. Named files autosave after a pause. An external change blocks the
  original save and leaves the draft available for **Save As**. Closing dirty
  documents offers separate keep and discard choices. The next Standard build
  stages the Debian package with existing default text associations in place.
  The Standard package install list was also corrected and checked.
- The independent Debian build and five tests passed on Ubuntu 24.04. The
  packaged GTK smoke passed under Xvfb/Openbox with a 4 GiB per-process
  address-space limit. It exercised tabs, Unicode search and replace, Sinhala
  glyph coverage, Markdown rendering, editor preferences, autosave, external
  file protection, and recovery of both named and untitled drafts after a
  forced exit.
- All 36 Standard checks and the Standard desktop and classic native-app GTK
  smokes passed. ISO build and installation checks remain open.

Phase 18 adds [standalone ALPHA Player](native-apps/player/README.md) with GTK4,
Libadwaita, the shared ALPHA design and GStreamer. It plays local music and
video, manages M3U/M3U8 playlists, supports embedded and external subtitles,
and provides seeking, speed, volume, fullscreen, a compact video window,
resume and media information. MPRIS exposes transport and metadata. Island
shows the playing title, controls playback and pins the compact video window
on GNOME. The Standard build stages the package and keeps existing default
media associations.

- Player uses system GStreamer decoders and can force software decoding. The
  package adds neither codec repositories nor bundled codecs or media.
  A software decode of synthetic 4K VP8 produced 1920×1080 display frames
  under a 4 GiB process address-space limit.
- The standalone Debian build, three playlist and resume tests, and the
  packaged GTK/GStreamer/MPRIS smoke passed on Ubuntu 24.04. The smoke used
  synthetic CC0 VP8, Vorbis and subtitle fixtures and a timed test audio sink.
  It covered subtitle rendering after seeking, persisted resume, and
  fullscreen and compact video. An isolated GNOME Shell 46 X11 session showed
  the playing title in Island, pinned picture-in-picture, and paused Player
  through Island's menu.
- All 36 Standard checks and the Standard desktop and classic native-app GTK
  smokes passed. ISO build and installation checks remain open.

Phase 17 adds [standalone ALPHA Photos](native-apps/photos/README.md) with GTK4,
Libadwaita, and the shared ALPHA design. It browses folders and image
collections, with zoom, fullscreen, a slideshow, image information, rotation,
crop, and brightness and contrast controls. It exports full-resolution PNG,
JPEG and WebP files. A separate confirmed action can overwrite supported
originals. Photos can apply the current edit as the light and dark GNOME
wallpaper and integrates with ALPHA Files in both directions.

- A serial background worker decodes images up to 48 megapixels. Previews are
  capped at 2,560 pixels on either side, with a six-entry, 40 MiB LRU cache.
  The next Standard build includes the standalone package and keeps existing
  image associations. A standalone backend test browsed eight synthetic
  48-megapixel JPEGs and exported a rotated, adjusted PNG under a 4 GiB
  process address-space limit. The cache held 38 MiB and peak RSS was 803 MiB.
- The standalone Debian build and all five image tests passed on Ubuntu
  24.04. The packaged GTK smoke passed with Xvfb/Openbox. It covered browsing,
  decode-error recovery, zoom, fullscreen, slideshow, crop, adjustments,
  non-overwriting export, confirmed overwrite, and both GNOME wallpaper
  settings. A separate packaged ALPHA Files check verified selection via
  Show in ALPHA Files and launch via Open With.
- All 36 Standard tests and the Standard desktop and classic native-app GTK
  smokes passed. No ISO or installation was tested.

Phase 16 adds standalone ALPHA Terminal using GTK4, VTE, and the shared ALPHA
window design. It provides tabs, resizable horizontal and vertical splits,
independent shells, scrollback search, clipboard actions, configurable
shortcuts, color themes, font selection, and optional window transparency.
New tabs and splits inherit the active shell's local directory. ALPHA Files can
open a folder in Terminal, and Terminal can open the active directory in Files.

- Standard routes GNOME's existing Ctrl+Alt+T shortcut to ALPHA Terminal by
  default. Desktop terminal preferences and installed fallback terminals
  remain available. The standalone Debian package can be built with
  `bash native-apps/terminal/packaging/build.sh /tmp/alpha-terminal.deb`.
- All 36 standard checks passed on Ubuntu 24.04. Standard desktop, classic
  native-app, and ALPHA Settings GTK smokes passed. The rebuilt ALPHA Files
  GTK smoke verified terminal selection, fallback, and the directory passed
  to each launcher.
  The standalone package smoke exercised real split shells, pane teardown,
  search, clipboard, live directory inheritance, Files handoff, and a remapped
  shortcut. GNOME Shell 46 under Xvfb opened the packaged terminal with
  Ctrl+Alt+T, and the upstream XDG resolver selected its desktop entry.
- Next, verify the shortcut, directory handoff and transparency in the target
  ALPHA OS GNOME Wayland session and profile several open tabs under 4 GB RAM.

Phase 15 replaces App Center with ALPHA Store using the shared GTK4 and
Libadwaita design. Discover reads the configured Flatpak repositories' AppStream
metadata for featured applications, categories, search, descriptions, screenshots,
and per-app download sizes. Users can enable signed Flathub. The Installed,
Updates, and Downloads pages show the local inventory and run serialized
libflatpak transactions with progress and cancellation. Catalog loading and
installs run off the GTK thread.

- Runtimes lists installed Flatpak runtimes, removes unused user runtimes, and
  connects to Fusion for local Linux installers, Wine prefix management, and
  Waydroid session and application management. The existing App Center launcher
  ID and ALPHA Settings open the new Store.
- All 36 standard checks and the Standard desktop, classic native-app,
  Settings, and Store GTK smokes passed on Ubuntu 24.04. The packaged Store
  smoke exercised category and search filters, queued cancellation, and a real
  Flatpak install, update, uninstall, and unused-runtime cleanup against an
  isolated repository. Store displayed signed Flathub listings and a published
  screenshot. GNOME Calculator's download size was resolved before installing
  and removing it in a temporary user Flatpak installation.
- Next, verify the Store in the target ALPHA OS GNOME Wayland session, including
  system-wide Flatpak authorization, actual Wine and Waydroid installs and
  removals, and responsiveness under a 4 GB RAM limit.

Phase 14 packages ALPHA Settings with the shared GTK4 and Libadwaita design.
Its sections cover Appearance, Desktop, Display, Wi-Fi, Bluetooth, Sound,
Power, Accessibility, Keyboard Shortcuts, Privacy, Default Applications,
Compatibility, and System Information. The app writes supported preferences
through GSettings and GIO and opens native GNOME panels for device pairing,
network selection, monitor arrangement, audio device controls, and other
advanced settings. It opens ALPHA Boost, Themes, Hardware Center, Shield,
Spaces, Fusion, and App Center from the relevant sections.

- The desktop **Change Background** action opens ALPHA Appearance, which
  keeps a local wallpaper copy and updates both light and dark variants.
  ALPHA Spaces retains the updated baseline when leaving a workspace profile.
  GNOME Appearance remains available from ALPHA Settings.
- All 34 checks in `bash standard/test.sh`, the standard desktop and classic
  native-app GTK smokes, and the packaged Settings GTK smoke passed on Ubuntu
  24.04. Settings smoke opened all 13 pages and changed real dconf values,
  wallpaper URIs, ALPHA shortcuts, and document and installer associations in a
  temporary profile. Wi-Fi and Bluetooth writes used D-Bus fixtures. GNOME
  Shell 46 under Xvfb opened ALPHA Settings from the desktop right-click menu.
  The interactive wallpaper chooser applied both variants, and a workspace
  profile applied its override and then restored the updated baseline. The
  native GNOME Appearance link opened alongside ALPHA Settings.
- Next, verify the desktop menu and wallpaper behavior on the target ALPHA OS
  GNOME Wayland session, and exercise physical radios, displays and audio
  devices, plus power profiles under a 4 GB RAM limit.

Phase 13 integrates native ALPHA Files with the Standard desktop. The desktop
launcher uses the original ALPHA folder icon. The ALPHA Island GNOME Shell
extension binds Super+E. The Files menu can switch the GNOME folder handler for
the current account and restore the previous file manager. The image keeps its
existing default, with Nemo or Nautilus available as fallback.

- ALPHA Search opens folders and reveals matching files in Files. ALPHA Connect
  hands a selected local file to a paired GSConnect device after confirmation.
  ALPHA Shield opens the unlocked gocryptfs Secure Folder in Files. ALPHA Themes
  controls the Files accent, while Files follows GNOME light and dark settings
  when its appearance is set to System.
- ALPHA Fusion registers EXE, MSI, APK, DEB, AppImage, Flatpak, and Flatpakref.
  Its review displays the local source, size, runtime, unverified signature
  status, and execution or installation implications. It requires confirmation
  and rejects a file that changes while the review is open.
- Built `alpha-files` (amd64) and `alpha-fusion` (all) as Debian packages.
  All 34 checks in `bash standard/test.sh`, 16 Rust unit tests, six standalone GTK smokes, the
  Quick Share expiry test, the cross-filesystem move and Trash test, and both
  repository GTK smokes passed on Ubuntu 24.04. The packaged GNOME/GIO profile
  resolved all seven installer formats to Fusion, opened each review, and
  cancelled without running an installer. It also tested the packaged Files
  launcher, switching the `inode/directory` association in a temporary profile,
  revealing a real ALPHA Search result, writing the Files accent from ALPHA
  Themes, and Shield's locked state.
- A live GNOME Wayland shortcut, paired-phone transfer, gocryptfs mount and
  lock cycle, and full installer runtime sessions still need verification.

Phase 12 adds Smart Search, Duplicate Finder, Storage Analyzer, Integrated
Terminal, Smart Rename, and Quick Share to
[standalone ALPHA Files](native-apps/files/README.md).

- Smart Search combines name, type, extension, modification date, and size in
  the current folder. Smart Rename previews configurable name, extension,
  and sequence patterns and checks collisions before applying changes.
- Duplicate Finder groups regular files by size and SHA-256. It asks for
  confirmation before moving copies to Trash and rechecks both the retained
  and selected copies. Storage Analyzer charts allocated bytes by entry and
  reports volume capacity and usage.
- The GTK4 VTE panel opens one shell in the current local directory with a
  2,000-line scrollback limit. Quick Share serves one selected file on a
  private IPv4 subnet after **Start Sharing**. It generates a QR code and
  expires the link after five minutes or when sharing is stopped. Quick Share
  uses HTTP on trusted networks and requires `qrencode`.
- Search filter controls load on demand. Recursive scans run off the GTK
  thread. Duplicate hashing reuses one buffer, storage retains its twelve
  largest entries, and sharing streams through one bounded buffer.
- On Ubuntu 24.04, the locked release build, 16 standalone tests, six
  standalone GTK smokes, the accelerated link-expiry test, all 32 standard
  tests, and both repository GTK smoke suites passed. Phase 12 fixtures
  covered combined filters, rename previews, charts, a real VTE shell in
  the active folder, and cancellation and confirmation of duplicate Trash
  operations. A same-host download on the selected private IPv4 interface
  verified QR rendering, link access, refusal after file changes, and
  listener closure. Phone scanning, GNOME Wayland, and profiling on a 4 GB
  target remain open.

## Development container setup

The Ubuntu 24.04 dev container uses Node.js 24 and installs Codex and Context
Mode during post-create setup. A fresh Docker container ran the command as
the `vscode` user. Context Mode setup passed, `codex mcp list` showed the
server enabled, and all 32 tests in `bash standard/test.sh` passed. The next
setup check is to open a new Codespace and confirm the Context Mode hook
runs on a Codex tool call.

## Earlier checkpoints

Phase 11 adds ALPHA Peek and ALPHA Drop to
[standalone ALPHA Files](native-apps/files/README.md). Space opens a read-only
preview for selected files. Peek displays raster images, the first PDF page,
text and source code, audio and video controls, archive listings, and file
metadata. Media starts paused, and archive previews leave entries in place.
Drop collects file references from multiple folders in a floating shelf.
Copy mode preserves the sources. Move mode uses the transfer queue and
clears shelf entries after successful moves.

- The locked release build, 15 standalone tests, all five standalone GTK
  smokes, all 32 standard tests, and both repository GTK suites passed on
  Ubuntu 24.04. Peek verified image and PDF rendering, text and source code,
  WAV preparation, WebM playback, ZIP and TAR listings, and link metadata.
  The executable script fixture was previewed without running it.
- The Drop smoke dragged files from two source folders, verified copied and
  moved files with SHA-256, and kept both files when a move conflict was
  skipped. It also verified shelf removal and a copy acknowledgement for an
  ordinary drag offering both copy and move.

Phase 10 extended [standalone ALPHA Files](native-apps/files/README.md) with
split panes, session tab restoration, sidebar customization, bookmarks,
folder colors and labels, batch rename, SHA-256 checksums, ZIP and TAR
archives, and keyboard shortcuts. GIO and GVfs expose desktop-managed USB
and NTFS volumes plus network locations. Grid thumbnails load on demand
with two workers and a 64-entry cache. Archive extraction stages regular
files and directories privately and rejects unsafe paths, links, and special
files before publication.

- The locked release build, 15 standalone tests, and three standalone GTK
  smokes passed from a fresh Ubuntu 24.04 build checkout. Fixtures covered
  5,000-entry browsing, thumbnails, split-pane shortcuts, session restoration,
  sidebar preferences, Unicode ZIP and TAR round trips, and unsafe archives.
  SHA-256 matched after pane copy, extraction, and a cross-filesystem move.
- The workspace smoke mounted, read, and disconnected a loopback WebDAV
  share through GVfs. The container lacked UDisks access for physical USB
  and NTFS verification. All 32 standard tests and both repository GTK
  smoke suites passed.

Phase 9 added a transfer manager to
[standalone ALPHA Files](native-apps/files/README.md) on
`standard-2.0-development`. The manager queues local copies and moves,
runs two jobs concurrently, and shows animated progress, the current file,
file count, speed, remaining data and estimated time. It supports cancellation,
pause and resume between I/O operations, and Skip or Keep Both at conflicts.
GIO streams regular files on background workers into private staging folders.
Publication uses an exclusive rename and verifies the original destination.
Cancelling a queued job cancels pending destination validation. Cancelling an
active copy removes its unpublished staging data when the destination is still
accessible.
ALPHA Island integration is opt-in and shares transfer counts over D-Bus.

- The locked release build, 12 standalone tests and both standalone GTK
  smokes passed from a fresh Ubuntu 24.04 build checkout. Disposable tests
  covered simultaneous jobs, queued and in-flight cancellation, pause and
  resume, conflicts, low space, permission denial and simulated destination
  loss. SHA256 matched for resumed copies with data spanning chunk boundaries
  and a cross-filesystem move. The latter also verified the original in Trash.
- The GTK smoke verified the Island opt-in and D-Bus count and open-panel
  actions. The Shell extension passed syntax and schema checks. All 32
  standard tests and both existing repository GTK smoke suites passed.

Phase 8 added local file operations to
[standalone ALPHA Files](native-apps/files/README.md) on
`standard-2.0-development`. The explorer supports multi-selection, clipboard
copy and cut, paste, move, rename, file and folder creation, drag-to-copy,
Trash and restore, confirmed permanent deletion, file and folder properties,
Unix permissions, Copy Path, Open With, and Open in Terminal. Copies are
staged and conflicting names are preserved. Paste can keep both items under
distinct names. Cross-filesystem moves keep a recovery copy in Trash.

- The locked release build, six standalone tests and both GTK smokes passed
  from a fresh Ubuntu 24.04 checkout. Disposable fixtures covered Sinhala
  and Unicode names, pointer drag-and-drop, clipboard actions, permissions,
  real Trash and restore, cancelled transfers, and confirmed deletion.
  SHA256 matched for local, clipboard, and drag-and-drop copies.
- A separate cross-filesystem test verified the destination SHA256 and the
  original in Trash. All 32 standard tests and the existing desktop and
  native-app GTK smoke suites passed.

Phase 7 added [standalone ALPHA Files](native-apps/files/README.md) on
`standard-2.0-development`. The Rust, GTK4 and GIO explorer uses the shared
ALPHA design system. It includes an adaptive sidebar, independent tab history,
editable addresses and breadcrumbs, refresh and per-location search,
virtualized grid and list views, four icon sizes, hidden files, light and dark
appearance, persistent Favorites, and GVfs Recent and Trash. Directory
enumeration is asynchronous and cancellable. The existing file manager remains
the default.

- The locked standalone release build, three unit tests and the GTK/GIO smoke
  passed on Ubuntu 24.04 under Xvfb. The smoke covered 5,000 entries, cancellation
  during navigation, escaped and non-UTF-8 paths, a permission error, tab
  history, file association, real Recent and Trash, Favorites, and view and
  theme controls. A separate release launch exercised tab and address shortcuts
  at compact width.
- `bash standard/test.sh` passed all 32 tests. The standard desktop and
  existing native-app GTK smokes passed, as did the shared ALPHA design preview.

Phase 6 completed [standalone ALPHA Monitor](native-apps/monitor/README.md) on
`standard-2.0-development`. It adds battery health and supported power readings,
ALPHA Boost, startup application management, read-only system and user service
inspection, a compact window, session resource history, configurable refresh,
diagnostic export, Ctrl+Shift+Esc, and optional ALPHA Island integration.
The standalone Debian package has its own launcher and ALPHA icon and can be
installed alongside the existing monitor. See the
[Phase 6 completion report](docs/native-apps/phase-6-monitor.md) for test
coverage, idle profiling, and remaining verification.

Phase 5 extended the standalone monitor with detailed performance dashboards.

- CPU shows model, reported clocks, temperature, per-logical-CPU utilization
  and selectable history. Memory adds total and available RAM, cache, swap,
  ZRAM and 10-second memory pressure. GPU identifies DRM/PCI devices and shows
  supported driver, load, temperature and video memory data. Storage shows
  device type, capacity, read/write speed and available UDisks health data.
  Network shows interface type, upload/download rates, Wi-Fi signal and
  per-interface history. Unsupported readings show Unavailable.
- The locked standalone build, 14 targeted tests, and the five-page GTK
  smoke test under Xvfb/Openbox passed from a fresh Ubuntu 24.04 checkout.
  Tests used live procfs/sysfs readings and fixtures for hardware-specific
  inputs, including ZRAM, AMD and NVIDIA telemetry, storage health and Wi-Fi
  signal. Phase 5 testing was limited to the performance dashboards.
- Live checks on physical GPU and Wi-Fi hardware, active ZRAM and SMART/NVMe
  reporting remain open, alongside GNOME Wayland testing and profiling under
  a 4 GB RAM limit.

Phase 4 added grouped Applications and the Processes tree, property and
location actions, confirmed SIGTERM, and kernel-authorized nice changes.
The locked build, nine standalone tests, the Xvfb/Openbox disposable-process
test, all 32 standard tests and both repository GTK smoke suites passed.
Live Wine, Flatpak and Android verification and packaging remain open. Linux
priority changes retain a narrow numeric PID-reuse window.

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
- The standalone shortcut configuration draft still awaits review,
  functional tests and packaging. Runtime install-and-launch validation
  through Fusion also remains open. See the [previous checkpoint](docs/native-apps/README.md)
  for feature coverage and evidence.

## Next task

Repeat the Phase 20 check on an installed 4 GB ALPHA OS system with its
supported GNOME Shell version, GPU acceleration, and physical devices.
Verify Notes on the target GNOME Wayland desktop with the Sinhala input
method, and profile editing several large documents under 4 GB RAM.
Verify Player's hardware decoding, physical audio output, and Island
picture-in-picture on the target GNOME Wayland desktop under 4 GB RAM.
Verify ALPHA Photos and GNOME wallpaper rendering in the target Wayland
session. Measure browsing and full-resolution editing under a 4 GB RAM limit.
Verify Phase 16 in the target GNOME Wayland session under a 4 GB RAM limit.
Verify Phase 15 on the target GNOME Wayland desktop with live Fusion runtimes,
then verify Phase 14 on the same desktop with physical hardware.
Then validate Super+E, file associations, phone sending, the Shield mount and lock
cycle, and Fusion runtime installs under GNOME Wayland on ALPHA OS with 4 GB
RAM. Confirm the existing manager can be restored before wider default rollout.
Profile large duplicate and storage scans and try Quick Share from a second device
using its camera and browser. Check physical USB mount and eject, Windows NTFS access, removable-drive
interruptions, ALPHA Island integration, Peek media playback, and ALPHA Files
clipboard and Drop drag-and-drop interoperability with the existing file manager.
Track the other native app checks in the
[development checklist](docs/native-apps/checklist.md).
Monitor still needs live hardware telemetry and GNOME verification for ALPHA
Island pinning and the global shortcut.
