"""Unprivileged Linux telemetry. No zero substitution for missing sensors."""

import os, time, signal, subprocess, re
from pathlib import Path
import psutil as ps

NA = "Unavailable"


def read(path, default=NA):
    try:
        return Path(path).read_text(errors="replace").strip()
    except OSError:
        return default


def command(*args):
    try:
        return subprocess.check_output(
            args, timeout=4, stderr=subprocess.DEVNULL, text=True
        ).strip()
    except (OSError, subprocess.SubprocessError):
        return NA


def size(n):
    if n is None:
        return NA
    for unit in ("B", "KiB", "MiB", "GiB", "TiB"):
        if n < 1024 or unit == "TiB":
            return f"{n:.1f} {unit}"
        n /= 1024


def rate(n):
    return size(n) + "/s" if n is not None else NA


def cpuinfo():
    lines = read("/proc/cpuinfo").splitlines()
    return next(
        (l.partition(":")[2].strip() for l in lines if l.startswith("model name")), NA
    )


def devices():
    for d in sorted(Path("/sys/block").iterdir()):
        if d.name.startswith(("loop", "ram", "dm-", "zram", "sr")):
            continue
        kind = (
            "NVMe"
            if d.name.startswith("nvme")
            else {"1": "Rotational", "0": "Non-rotating"}.get(
                read(d / "queue/rotational"), NA
            )
        )
        yield d.name, kind + "   " + size(
            int(read(d / "size", "0")) * 512
        ) + "   " + read(d / "device/model", "")


def graphics():
    for c in Path("/sys/class/drm").glob("card*"):
        if not re.fullmatch("card[0-9]+", c.name):
            continue
        d = c / "device"
        busy = read(d / "gpu_busy_percent")
        vram = read(d / "mem_info_vram_used")
        temp = next(d.glob("hwmon/*/temp1_input"), None)
        yield (
            int(busy) if busy.isdigit() else None
        ), f'{c.name}   {read(d/"vendor")} / {read(d/"device")}   {(d/"driver").resolve().name if (d/"driver").exists() else NA}\nVRAM used   {size(int(vram)) if vram.isdigit() else NA}   Temperature   {int(read(temp))/1000 if temp and read(temp).isdigit() else NA}'


def key(p):
    return p.pid, p.create_time()


def category(p):
    group = read(f"/proc/{p.pid}/cgroup", "")
    exe = p.name().lower()
    if "app-flatpak-" in group or Path(f"/proc/{p.pid}/root/.flatpak-info").exists():
        return "Flatpak"
    if "waydroid" in group:
        return "Waydroid"
    if exe in ("wine", "wine64", "wineserver", "wine-preloader", "wine64-preloader"):
        return "Wine"
    if ".service" in group:
        return "Service"
    return "Linux"


def control(identity, lower=False):
    """Require an owned, ordinary application scope or a direct child. Never escalate."""
    pid, _ = identity
    fd = os.pidfd_open(pid)
    try:
        p = ps.Process(pid)
        group = read(f"/proc/{pid}/cgroup", "")
        if (
            pid <= 1
            or pid == os.getpid()
            or key(p) != identity
            or not os.getuid()
            or p.uids().real != os.getuid()
            or p.uids().effective != os.getuid()
            or p in ps.Process().parents()
            or p.name()
            in (
                "gnome-shell",
                "systemd",
                "dbus-daemon",
                "Xwayland",
                "gdm",
                "gnome-session-b",
            )
            or (p.ppid() != os.getpid() and not re.search(r"/app-[^/]+\.scope$", group))
        ):
            raise PermissionError("Protected process or stale selection")
        if lower:
            p.nice(min(19, p.nice() + 1))
        else:
            signal.pidfd_send_signal(fd, signal.SIGTERM)
    finally:
        os.close(fd)


class Sampler:
    def __init__(self):
        self.old = {}
        self.model = cpuinfo()
        self.disks = dict(devices())
        self.cores = ps.cpu_count(logical=False)

    def sample(self):
        now = time.monotonic()
        current = {}

        def change(k, n):
            current[k] = (now, n)
            if k in self.old:
                t, v = self.old[k]
                if n >= v and now > t:
                    return (n - v) / (now - t)

        def cpu(k, t):
            total = sum(t[:8])
            busy = total - t.idle - t.iowait
            dt = change((k, "total"), total)
            db = change((k, "busy"), busy)
            return min(100, 100 * db / dt) if dt and db is not None else None

        load = cpu("all", ps.cpu_times())
        cores = [cpu(i, t) for i, t in enumerate(ps.cpu_times(percpu=True))]
        rows = []
        for p in ps.process_iter():
            try:
                with p.oneshot():
                    identity = key(p)
                    times = p.cpu_times()
                    pct = change(identity, 100 * (times.user + times.system))
                    try:
                        io = p.io_counters()
                        speed = change(("io", identity), io.read_bytes + io.write_bytes)
                    except ps.AccessDenied:
                        speed = None
                    rows.append(
                        (
                            p.name(),
                            p.pid,
                            p.ppid(),
                            pct,
                            p.memory_info().rss,
                            speed,
                            p.status(),
                            category(p),
                            identity,
                        )
                    )
            except (ps.Error, OSError):
                continue
        mem = ps.virtual_memory()
        swap = ps.swap_memory()
        sensors = ps.sensors_temperatures()
        temp = max(
            (
                s.current
                for k in ("coretemp", "k10temp", "cpu_thermal", "zenpower")
                for s in sensors.get(k, [])
                if s.current is not None
            ),
            default=None,
        )
        battery = ps.sensors_battery()
        secs = battery.secsleft if battery else -1
        power = next(Path("/sys/class/power_supply").glob("BAT*"), None)
        health = watts = status = NA
        if power:
            status = read(power / "status")
            for unit in ("energy", "charge"):
                full = read(power / (unit + "_full"))
                design = read(power / (unit + "_full_design"))
                if full.isdigit() and design.isdigit() and int(design):
                    health = f"{100*int(full)/int(design):.1f}%"
                    break
            draw = read(power / "power_now")
            if draw.isdigit():
                watts = f"{int(draw)/1e6:.2f} W"
        net = ps.net_io_counters(pernic=True)
        disk = ps.disk_io_counters(perdisk=True)

        def throughput(label, entries, a, b):
            lines = []
            total = None
            for k, c in entries.items():
                x = change((label, k, 0), getattr(c, a))
                y = change((label, k, 1), getattr(c, b))
                if x is not None and y is not None:
                    total = (total or 0) + x + y
                lines.append(f"{k}    ↓ {rate(x)}     ↑ {rate(y)}")
            return total, "\n".join(lines) or NA

        network, adapters = throughput(
            "net",
            {k: c for k, c in net.items() if k != "lo"},
            "bytes_recv",
            "bytes_sent",
        )
        activity, drives = throughput(
            "disk",
            {k: c for k, c in disk.items() if k in self.disks},
            "read_bytes",
            "write_bytes",
        )
        gpu, ginfo = next(graphics(), (None, NA))
        uptime = int(time.clock_gettime(time.CLOCK_BOOTTIME))
        freq = ps.cpu_freq()
        zram = [read(p) for p in Path("/sys/block").glob("zram*/mm_stat")]
        values = {
            "CPU": load,
            "Memory": mem.percent,
            "GPU": gpu,
            "Disk": activity,
            "Network": network,
            "CPU temperature": temp,
            "Battery": battery.percent if battery else None,
            "Uptime": uptime,
            "Applications": None,
        }
        details = {
            "CPU": f"{self.model}\n{self.cores or NA} physical  ·  {len(cores)} logical  ·  {int(freq.current) if freq else NA} MHz\n"
            + "   ".join(
                f"{i}   {n:.0f}%" for i, n in enumerate(cores) if n is not None
            ),
            "Memory": f'Usable {size(mem.total)}    Used (total − available) {size(mem.total-mem.available)}    Available {size(mem.available)}\nCache {size(mem.cached)}    Swap {size(swap.used)} / {size(swap.total)}\nZRAM mm_stat   {", ".join(zram) or NA}\nPressure   '
            + read("/proc/pressure/memory"),
            "Disk": drives
            + "\n"
            + "\n".join(k + "   " + v for k, v in self.disks.items())
            + "\nSMART   "
            + NA,
            "Network": adapters
            + "\n"
            + "\n".join(
                f'{k}   {"Wi-Fi" if Path("/sys/class/net",k,"wireless").exists() else "Network"}    Received {size(n.bytes_recv)}   Sent {size(n.bytes_sent)}'
                for k, n in net.items()
                if k != "lo"
            )
            + "\n"
            + read("/proc/net/wireless"),
            "GPU": ginfo,
            "Battery": f'{status}   ·   Health {health}   ·   Power {watts}\nRemaining   {str(secs//60)+" min" if secs>=0 else NA}',
        }
        self.old = current
        return values, details, rows
