#!/usr/bin/python3
"""Read-only diagnostics. Never mount, modify or remove partitions."""
import json
from pathlib import Path
import subprocess
import sys


def realtek(bus=Path("/sys/bus/usb/devices"), firmware=Path("/usr/lib/firmware")):
    for usb in bus.glob("*"):
        try:
            if (usb/"idVendor").read_text().strip().lower() != "0bda":
                continue
            if (usb/"idProduct").read_text().strip().lower() != "f192":
                continue
        except OSError:
            continue
        drivers = {link.resolve().name for link in bus.glob(usb.name + ":*/driver")}
        interfaces = [dev.name for dev in bus.glob(usb.name + ":*/net/*")]
        fw = any((firmware/"rtlwifi").glob("rtl8192fufw.bin*"))
        yield (f"RTL8192FU 0bda:f192 · driver {', '.join(sorted(drivers)) or 'unbound'} · "
               f"interface {', '.join(interfaces) or 'missing'} · firmware file "
               f"{'present' if fw else 'missing'}")


def inventory(devices, model="", table=""):

    for d in devices:
        scheme = d.get("pttype") or table
        model_name = d.get("model") or model
        fs = (d.get("fstype") or "").lower()
        if d["type"] == "disk":
            state = "disk " + (scheme or "unknown")
        elif any(d.get("mountpoints") or []):
            state = "protected: mounted or active"
        elif fs in {"ntfs", "ntfs3", "vfat", "exfat", "bitlocker"}:
            state = "protected: possible Windows, EFI or data"
        elif scheme and scheme not in ("dos", "gpt"):
            state = "protected: unsupported partition table"
        elif d["type"] == "part" and fs in {"ext4", "ext3", "xfs", "btrfs"} and not d.get("children"):
            state = "Linux filesystem; OS unconfirmed"
        else:
            state = "protected: unknown or complex layout"
        yield [model_name, d["path"], d["size"], fs, d.get("label"), state]
        yield from inventory(d.get("children") or [], model_name, scheme)


def query(*args):
    try:
        proc = subprocess.run(args, capture_output=True, text=True,
                              errors="replace", timeout=10)
        return proc.stdout if proc.returncode == 0 else "Unavailable: " + proc.stderr.strip()
    except (OSError, subprocess.TimeoutExpired) as exc:
        return str(exc)


def main():
    if sys.argv[1:] == ["wifi"]:
        print(*(list(realtek()) or ["No 0bda:f192 USB adapter detected"]), sep="\n")
        for command in ("rfkill list wifi", "nmcli radio wifi", "nmcli device status"):
            print(query(*command.split()))
        return
    if sys.argv[1:] == ["disks"]:
        raw = query("lsblk", "-J", "-o", "NAME,PATH,MODEL,SIZE,TYPE,FSTYPE,LABEL,MOUNTPOINTS,PTTYPE")
        try:
            rows = list(inventory(json.loads(raw)["blockdevices"]))
        except (ValueError, KeyError, TypeError):
            sys.exit("Disk inspection failed: " + repr(raw[:300]))
        print("Model, device, size, filesystem, label, inspection result")
        for row in rows:
            print(json.dumps(row))
        return
    if sys.argv[1:] != ["hardware"]:
        sys.exit("Usage: inspect_alpha.py disks | hardware | wifi")
    for command in ("lsusb", "lspci -nnk", "nmcli device status", "rfkill list",
                    "systemctl is-active NetworkManager", "dpkg-query -W linux-firmware",
                    "uname -r", "modinfo rtl8xxxu", "modinfo rtw88_8192fu",
                    "gnome-shell --version", "gnome-control-center --version",
                    "journalctl -k -b --no-pager -n 80 --grep=firmware|wlan|wifi|rtl|rtw"):
        print("\n#", command, flush=True)
        print(query(*command.split()))


if __name__ == "__main__":
    main()
