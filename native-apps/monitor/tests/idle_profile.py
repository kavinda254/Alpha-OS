#!/usr/bin/env python3
"""Sample the packaged Monitor process with a visible, idle window."""
import argparse
import os
from pathlib import Path
import statistics
import time


def read_ticks(proc):
    fields = (proc / "stat").read_text().rsplit(") ", 1)[1].split()
    return int(fields[11]) + int(fields[12])


def memory(proc):
    values = {}
    for line in (proc / "smaps_rollup").read_text().splitlines():
        key, _, value = line.partition(":")
        if key in {"Pss", "Rss"}:
            values[key] = int(value.split()[0]) * 1024 / 1_000_000
    return values["Pss"], values["Rss"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("--seconds", type=int, default=30)
    args = parser.parse_args()
    if args.pid <= 0 or args.seconds <= 0:
        parser.error("Specify a positive process ID and duration")
    proc = Path("/proc") / str(args.pid)
    pss, rss = [], []
    start = time.monotonic()
    before = read_ticks(proc)
    for elapsed in range(args.seconds + 1):
        time.sleep(max(0, start + elapsed - time.monotonic()))
        p, r = memory(proc)
        pss.append(p)
        rss.append(r)
    elapsed = time.monotonic() - start
    cpu = 100 * (read_ticks(proc) - before) / os.sysconf("SC_CLK_TCK") / elapsed
    print(f"{elapsed:.1f} s, {len(pss)} samples, process CPU {cpu:.2f}% of one logical CPU")
    print(f"PSS {statistics.mean(pss):.1f} MB mean, {max(pss):.1f} MB peak")
    print(f"RSS {statistics.mean(rss):.1f} MB mean, {max(rss):.1f} MB peak")


if __name__ == "__main__":
    main()
