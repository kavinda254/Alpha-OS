# Phase 20 native app integration and performance

December 21, 2026. Packages were built from a fresh Standard development
checkout. The test session used Ubuntu 24.04 libraries, GNOME Shell 46 with
Mutter 46.2, a nested Wayland compositor, Cairo rendering, two CPUs of
quota, and a 4 GiB Linux cgroup with swap disabled. It used a disposable home
directory and local fixtures. Mutter identified every measured toplevel as a
native Wayland client. The fixture allowed the Island extension to load on
Shell 46 by disabling the version check in that profile.

## Measurements

Startup is one launch-to-toplevel sample per app, observed through Mutter
at roughly 75 ms intervals. Idle memory is median process PSS over two
seconds. Active memory is sampled peak PSS during the named action and a
two-second observation period. CPU is the application's user and system
time as a percentage of one logical core over those intervals. Child
shells, services, and the compositor have their own processes. Action
latency includes dispatch and observation overhead through the application,
AT-SPI, or MPRIS. Shared page cache and warm fixtures affected the runs.

| App | Startup ms | Idle PSS MiB | Active peak PSS MiB | Idle CPU % | Active CPU % | Action | Normal ms | Pressure ms |
| --- | ---: | ---: | ---: | ---: | ---: | --- | ---: | ---: |
| Files | 504 | 37.8 | 104.4 | 3.0 | 70.0 | Populate 40,001 entries, then filter to one item | 3,284 + 243 | 638 + 351 |
| Monitor | 458 | 35.6 | 65.3 | 0.5 | 48.5 | Open Processes with 420 synthetic processes, then find a known PID | 1,203 + 275 | 1,367 + 346 |
| Settings | 255 | 45.6 | 46.1 | 0.0 | 9.6 | Open Display settings | 467 | 382 |
| Store | 359 | 53.2 | 53.7 | 3.4 | 5.2 | Open the local Installed view | 264 | 351 |
| Terminal | 320 | 47.0 | 47.6 | 0.0 | 1.3 | Run a shell command producing 6,000 lines through VTE | 219 | 305 |
| Notes | 497 | 55.6 | 66.1 | 2.5 | 24.1 | Open a Unicode Markdown file and render its preview | 1,195 | 954 |
| Photos | 249 | 48.4 | 126.3 | 0.0 | 13.5 | Open and decode a 24 MP JPEG preview | 553 | 533 |
| Player | 326 | 50.9 | 89.9 | 0.0 | 61.9 | Start synthetic 720p VP8 playback | 331 | 282 |
| Fusion | 218 | 33.6 | 33.6 | 0.0 | 0.0 | Read a synthetic MSI review with Wine unavailable | 6 | 6 |

Fusion's action result is the review content check after its dialog opened.
The pressure run kept the desktop and applications open, touched 3,168 MiB of
anonymous memory, and repeatedly read a 500 MiB test file. The cgroup reached
4 GiB, recorded 4,662 `memory.events max` events and 73,963 µs of full memory
stall time, and recorded zero OOM kills. Monitor's process-table check was
completed in a separate run with the same cap, 3,456 MiB of anonymous load,
745 max events, and zero OOM kills. Warm cache and differing process
coexistence account for some of the latency variation. [Linux cgroup v2 documentation](https://docs.kernel.org/6.6/admin-guide/cgroup-v2.html)

## Changes measured

- Files still publishes the first 256 results promptly and retains small
  remote batches. Subsequent local reads publish up to 1,024 entries. After
  a warm-up, three alternating samples per build reduced the median
  40,001-entry enumeration from **2,597 ms to 2,088 ms**. Post-filter PSS
  rose from **98.9 MiB to 103.9 MiB**, and filter latency changed from
  **274 ms to 306 ms**. The targeted Files GTK test passed navigation,
  cancellation, and search checks.
- Photos uses the source aspect ratio when requesting JPEG decoder scaling.
  Three alternating 24 MP decoder runs kept the same 2,560 × 1,707 output
  and reduced median decode time from **589.0 ms to 218.6 ms** and median
  peak process RSS from **259.7 MiB to 102.8 MiB**. In the desktop runs,
  sampled action peak PSS changed from **283.6 MiB to 126.3 MiB**.
- Notes prepares Markdown text and its ranges in a detached GTK buffer,
  then attaches the prepared buffer to the preview. Three alternating
  runs with 8,002 spans reduced median buffer preparation from **58.5 ms to
  3.8 ms**. This timing covers building the GTK buffer. The packaged GTK
  smoke rechecked styled Unicode text, editing, autosave, and draft recovery.

## Desktop and regression coverage

- Super+E, Alt+Space, and Ctrl+Alt+T launched Files, Search, and Terminal
  through real GNOME Wayland key events. The staged Alt+F3 window-menu
  binding leaves Alt+Space available for Search. The tested GNOME schemas
  exposed one owner for each of the three shortcuts. Enabling Monitor's
  opt-in Ctrl+Shift+Esc in its menu registered the shortcut and a real
  Wayland key event launched Monitor. One Super+E event sent during Shell
  startup was missed. A repeat after the desktop settled launched Files.
- Island pinned Monitor's compact window and Player's picture-in-picture
  window, displayed the Player title, and paused playback through MPRIS.
  GIO resolved the text, image, media, folder and Fusion handlers in the
  disposable profile.
- All 36 Standard checks passed. The Standard desktop, classic native-app,
  Settings, Store, Terminal, Notes, Photos and Player GTK smokes passed.
  The targeted standalone Files and Monitor GTK smokes passed. Store's
  standalone smoke used real install, update and uninstall operations on a
  temporary Flatpak repository.

## Remaining verification

Verify the supported GNOME Shell 49/50 sessions on an installed 4 GB system,
including physical audio and GPU decode, hardware Monitor telemetry, Sinhala
input, removable disks, phone sharing and live Fusion runtimes. This nested
session used software graphics, synthetic media and folders, and an isolated
desktop profile. Over the two-second observation windows, the populated
Monitor view used 35.0% of one core and Player's software VP8 playback used
65.2%. Sustained use and real-device performance remain to be measured.
ISO build, firmware and full installation checks remain open.
