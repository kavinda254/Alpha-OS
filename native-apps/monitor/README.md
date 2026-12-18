# ALPHA Monitor

ALPHA Monitor is a standalone GTK4 and Libadwaita task manager built
with the shared ALPHA design system. The navigation sidebar opens CPU, Memory,
GPU, Storage and Network dashboards, plus Applications and Processes.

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
Unavailable, and graphs leave gaps. One worker reads the kernel counters
once per second while the window is visible and once every five seconds while
it is minimized or unmapped. The app retains at most 64 samples. Detailed
hardware probes run when their panel is visible, with slower vendor and D-Bus
queries cached separately.
