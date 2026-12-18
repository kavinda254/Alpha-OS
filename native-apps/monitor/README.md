# ALPHA Monitor

ALPHA Monitor is a standalone GTK4 and Libadwaita task manager overview built
with the shared ALPHA design system. The navigation sidebar opens detailed
60-second activity views for CPU, RAM, disk and network.

## Build and test

Use Rust 1.85 or newer, GTK 4.12 or newer, and Libadwaita 1.4 or newer. On
Ubuntu 24.04 the development packages are `libgtk-4-dev` and
`libadwaita-1-dev`. From this directory:

```sh
cargo build --locked
cargo run --locked
cargo test --locked
```

The graphical test uses Xvfb, D-Bus and Openbox. It exercises the live
overview, navigation and the refresh cadence through minimize and restore.

```sh
GSK_RENDERER=cairo GSETTINGS_BACKEND=memory GTK_A11Y=none G_DEBUG=fatal-warnings \
  xvfb-run -a dbus-run-session -- sh -c '
    openbox &
    wm=$!
    trap "kill $wm" EXIT
    cargo test --locked live_overview_and_minimized_polling -- --ignored
  '
```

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
