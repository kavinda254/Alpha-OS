# ALPHA Monitor

ALPHA Monitor is a standalone GTK4 and Libadwaita task manager built
with the shared ALPHA design system. The navigation sidebar opens CPU, Memory,
GPU, Storage and Network dashboards, plus Applications and Processes.
Power, Startup, Services and History are also available from the sidebar.

## Build and test

Use Rust 1.85 or newer, GTK 4.12 or newer, and Libadwaita 1.4 or newer. On
Ubuntu 24.04 the development packages are `libgtk-4-dev` and
`libadwaita-1-dev`. From this directory:

```sh
cargo build --locked
cargo run --locked
cargo test --locked
```

To test just the performance dashboards, run the following tests and use
`performance_dashboard_live_hardware_pages` in place of
`live_monitor_navigation_and_controls` in the Xvfb command below.

```sh
cargo test --locked metrics::tests
cargo test --locked telemetry::tests
cargo test --locked hardware_bus::tests
```

Run the tests as a regular user. The graphical test uses Xvfb, D-Bus and
Openbox. It exercises the live overview, minimize and restore, application
grouping, process search and sorting, properties, priority and termination
using disposable child processes.

```sh
GSK_RENDERER=cairo GSETTINGS_BACKEND=memory GTK_A11Y=none G_DEBUG=fatal-warnings \
  xvfb-run -a dbus-run-session -- sh -c '
    openbox &
    wm=$!
    trap "kill $wm" EXIT
    cargo test --locked live_monitor_navigation_and_controls -- --ignored
  '
```

Run `bash tests/smoke.sh` for the Phase 6 GTK test. It uses temporary XDG
directories, a disposable D-Bus session, and Python with PyGObject for the
systemd and power-profile fixtures.

## Native package

On Ubuntu 24.04 or a compatible ALPHA OS build environment, run
`bash packaging/build.sh` from this directory. The script needs Cargo,
`dpkg-dev`, and `desktop-file-utils` and produces
`dist/alpha-monitor_0.1.0_<architecture>.deb`. Install the file with
`apt install ./dist/<package>.deb`. The package has its own binary, desktop ID
and icon. The legacy ALPHA and GNOME monitors can stay installed and remain
available as fallbacks.

## Desktop tools

- **Power** shows charge, capacity-based battery health, cycle count and
  battery power from Linux power-supply telemetry. It can also show average
  CPU package power from readable RAPL counters. Battery and package power
  measure different parts of the system. ALPHA Boost opens from this page
  when its launcher is present, and the active profile is displayed when the
  power profiles service responds.
  [Linux power supplies](https://docs.kernel.org/power/power_supply_class.html)
  [Linux power capping](https://docs.kernel.org/power/powercap/powercap.html)
- **Startup** enables and disables per-user startup entries, and adds installed
  desktop applications. It uses XDG per-user overrides for system entries and
  can remove entries created by ALPHA Monitor.
  [Desktop autostart specification](https://specifications.freedesktop.org/autostart/latest/)
- **Services** lists system and user systemd services. Open a row to inspect
  its unit state, file, main PID and last result when available. The page uses
  read-only D-Bus calls.
  [systemd D-Bus interface](https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.systemd1.html)
- **History** plots up to 15 minutes of aggregate session readings. Use
  **Export Diagnostic Report** in the menu to save a text snapshot and
  history table. Reports omit process command lines and network identifiers.
- **Compact Monitor** is a separate, movable window. Launch it from the menu,
  the desktop launcher action, or `alpha-monitor --compact`. On GNOME,
  **Show Monitor in ALPHA Island** adds optional launcher actions and pins the
  compact window above others when the updated Island extension is enabled.
  [Mutter window API](https://mutter.gnome.org/meta/class.Window.html)
- **Refresh interval** offers one, two or five seconds and saves the choice
  per user. When both windows are minimized or hidden, sampling slows to five
  times the visible interval, with a minimum of five seconds.
- **Ctrl+Shift+Esc** opens the main window while Monitor has focus. Use
  **Enable Ctrl+Shift+Esc Globally** to add the per-user GNOME shortcut.
  Existing shortcut assignments take precedence. Remove the binding in
  GNOME's Custom Shortcuts settings.

The default Cairo renderer avoids initializing graphics backends unused by
Monitor's interface. An explicitly configured GTK renderer takes precedence.
[GTK runtime settings](https://docs.gtk.org/gtk4/running.html)

## Applications and processes

Applications groups processes identified through desktop entries, verified
Flatpak metadata, desktop launch scopes, or related Wine and Android runtime
processes. Expand a group to select an individual process. Processes provides
an expandable parent-child tree and a flat view. Click a column header to
sort, or combine search with ownership, state and runtime filters.

CPU is measured from process CPU time, with 100% representing one logical
CPU. RAM is resident set size. Application rows sum their members' resident
memory, so shared pages can be counted more than once. Runtime labels come
from readable evidence such as Flatpak instance metadata, known Wine
executables, and Waydroid or Anbox executables and cgroups.

The Actions menu opens properties or the executable's directory in the
default file manager when the executable is present in the host filesystem.
End Task confirms before sending SIGTERM to the selected process through a PID
file descriptor. Change Priority sets the selected process leader's nice
value. Linux authorizes the change using the caller's credentials and
scheduling limits. The Monitor reports permission errors and runs without
an elevated helper. It protects other users' processes, core system and
desktop session tasks, itself, and its ancestors.
[Linux PID file descriptor manual](https://man7.org/linux/man-pages/man2/pidfd_send_signal.2.html)

The Monitor checks process identity before and after changing priority.
Linux's priority syscall takes a numeric task ID, so a narrow PID reuse
window remains if that task exits during the call.
[Linux scheduling priority manual](https://man7.org/linux/man-pages/man2/setpriority.2.html)

## Performance readings

- CPU utilization comes from aggregate and per-logical-CPU counters in
  `/proc/stat`. Idle and I/O wait are excluded from busy time. The CPU page
  shows the processor model, reported clock range, CPU temperature and
  selectable 60-second logical CPU history. Clock reporting depends on the
  kernel frequency driver and may reflect the last requested frequency.
- Memory shows `MemTotal`, `MemAvailable`, `Cached` and swap usage from
  `/proc/meminfo`. ZRAM shows capacity, original and compressed data, and
  allocated RAM per device. Memory pressure shows the kernel's 10-second
  some-stall and full-stall percentages.
  [Linux memory pressure](https://docs.kernel.org/accounting/psi.html)
  [Linux ZRAM](https://docs.kernel.org/admin-guide/blockdev/zram.html)
- GPU detection uses DRM and PCI devices and their kernel driver bindings.
  Compatible sysfs drivers report utilization, temperature and video memory.
  NVIDIA cards can supply these readings through an installed `nvidia-smi`.
  Model names come from device metadata or local hardware databases.
  [AMDGPU monitoring](https://docs.kernel.org/gpu/amdgpu/thermal.html)
  [NVIDIA telemetry queries](https://nvidia.custhelp.com/app/answers/detail/a_id/3751)
- Storage displays whole-device capacity and read/write rates using Linux
  512-byte sector counters. The device type uses kernel and device metadata.
  Available health data is read from UDisks' cached ATA SMART or NVMe health
  properties. ALPHA Monitor does not start SMART scans or disk self-tests.
  [Linux disk statistics](https://docs.kernel.org/admin-guide/iostats.html)
  [UDisks ATA health](https://storaged.org/doc/udisks2-api/latest/gdbus-org.freedesktop.UDisks2.Drive.Ata.html)
  [UDisks NVMe health](https://storaged.org/doc/udisks2-api/latest/gdbus-org.freedesktop.UDisks2.NVMe.Controller.html)
- Network shows Wi-Fi and Ethernet interfaces, per-interface upload/download
  and selectable histories. Wi-Fi signal is shown in dBm when the kernel
  reports it or as access-point quality when NetworkManager provides it.
  The aggregate graph uses non-loopback counters from `/proc/net/dev`.
  [NetworkManager signal quality](https://www.networkmanager.dev/docs/api/latest/gdbus-org.freedesktop.NetworkManager.AccessPoint.html)
- Uptime comes from `/proc/uptime`. The process count includes all process
  IDs visible in `/proc`, including sleeping processes.

Counter-based rates require two samples. Missing readings are marked
Unavailable, and graphs leave gaps. One worker reads the kernel counters at
the configured cadence. The detail graphs retain up to 60 seconds, while
aggregate session history retains up to 15 minutes. Detailed hardware probes
run when their panel is visible, with slower vendor and D-Bus queries cached
separately.
