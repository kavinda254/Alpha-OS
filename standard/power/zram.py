"""Opt-in compressed swap for low-memory machines. Never reuse a device."""
from pathlib import Path
import re
import subprocess


def configure(memory_kib, run=subprocess.run, devices=Path("/sys/block")):
    if memory_kib <= 0 or memory_kib > 4 * 1024**2 or any(devices.glob("zram*")):
        return False
    run(["/usr/sbin/modprobe", "zram"], check=True)
    size = memory_kib // 2
    device = run(["/usr/sbin/zramctl", "--find", "--size", f"{size}K"],
                 text=True, capture_output=True, check=True).stdout.strip()
    if not re.fullmatch(r"/dev/zram[0-9]+", device):
        raise ValueError("Unexpected zram device")
    try:
        run(["/usr/sbin/mkswap", device], check=True)
        run(["/usr/sbin/swapon", "--priority", "100", device], check=True)
    except (OSError, subprocess.CalledProcessError):
        run(["/usr/sbin/zramctl", "--reset", device], check=False)
        raise
    return True


if __name__ == "__main__":
    total = next(line for line in Path("/proc/meminfo").read_text().splitlines()
                 if line.startswith("MemTotal:"))
    configure(int(total.split()[1]))
