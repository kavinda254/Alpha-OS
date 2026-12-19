# ALPHA Monitor Phase 6 completion report

Built `alpha-monitor_0.1.0_amd64.deb` on Ubuntu 24.04. APT simulation resolved
dependencies. Both packaged launch actions worked alongside the legacy
launcher. Ctrl+Shift+Esc reopened the main window from compact mode. GNOME
global registration is opt-in.

Idle profiling ran for 30 seconds per window under Xvfb/Openbox with a
one-second refresh.

- Main overview used 44.3 MB mean PSS, 59.0 MB peak RSS and 0.40% of one core.
- Compact used 41.1 MB mean PSS, 55.3 MB peak RSS and 0.33% of one core.

Passed 23 standalone tests, three standalone GTK smokes, all 32 standard tests
and both repository GTK smoke suites. Battery, RAPL, systemd and Boost used
fixtures.

Next, verify Island pinning, global shortcut delivery, live systemd, Boost
and power telemetry under GNOME Wayland on 4 GB hardware.
