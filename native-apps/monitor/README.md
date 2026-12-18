# ALPHA Monitor

ALPHA Monitor is a standalone GTK4 and Libadwaita task manager built
with the shared ALPHA design system. The navigation sidebar opens detailed
60-second activity views for CPU, RAM, disk and network, plus Applications
and Processes.

## Build and test

Use Rust 1.85 or newer, GTK 4.12 or newer, and Libadwaita 1.4 or newer. On
Ubuntu 24.04 the development packages are `libgtk-4-dev` and
`libadwaita-1-dev`. From this directory:

```sh
cargo build --locked
cargo run --locked
cargo test --locked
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

## Readings

- CPU usage uses changes in aggregate CPU time from `/proc/stat`. Idle and
  I/O wait time are excluded from the busy total.
- RAM usage subtracts `MemAvailable` from `MemTotal` in `/proc/meminfo`.
- Disk read and write rates sum eligible whole-device counters in
  `/proc/diskstats`, using `/sys/block` to select hardware-backed devices
  and avoid counting partitions and stacked devices twice.
- Network receive and send rates sum non-loopback interfaces in
  `/proc/net/dev`. A system with only loopback shows network as unavailable.
- Uptime comes from `/proc/uptime`. The process count includes all process
  IDs visible in `/proc`, including sleeping processes.

Counter-based rates require two samples. Graphs leave gaps when readings are
unavailable. One background worker reads the kernel counters once per second
while the window is visible and once every five seconds while it is minimized
or unmapped. The app retains at most 64 samples.
