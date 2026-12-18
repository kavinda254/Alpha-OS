"""Local operations. Publish completed copies atomically and refuse overwrite."""

import os, ctypes, stat, tempfile, hashlib, time, threading, shutil, errno
from collections import defaultdict
from pathlib import Path


def child(folder, name):
    if not name or name in (".", "..") or "/" in name or "\x00" in name:
        raise ValueError("Enter a single file name")
    return folder / name


def rename(source, target):
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.renameat2(-100, os.fsencode(source), -100, os.fsencode(target), 1):
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), str(target))


def regular(path):
    fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    if not stat.S_ISREG(os.fstat(fd).st_mode):
        os.close(fd)
        raise ValueError("Only regular files are supported")
    return os.fdopen(fd, "rb")


def digest(path):
    with regular(path) as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def analyze(folder, duplicates=False):
    groups = defaultdict(list)
    totals = defaultdict(int)
    for base, dirs, files in os.walk(folder, followlinks=False):
        for name in files:
            p = Path(base) / name
            try:
                s = p.lstat()
            except OSError:
                continue
            if not stat.S_ISREG(s.st_mode):
                continue
            totals[p.relative_to(folder).parts[0]] += s.st_size
            if duplicates:
                groups[s.st_size].append(p)
    if not duplicates:
        return sorted(totals.items(), key=lambda item: -item[1])[:40]
    hashes = defaultdict(list)
    for paths in groups.values():
        if len(paths) > 1:
            for p in paths:
                try:
                    hashes[digest(p)].append(p)
                except OSError:
                    continue
    return [ps for ps in hashes.values() if len(ps) > 1]


class Transfer:
    def __init__(self, paths, destination, move=False):
        self.paths = list(paths)
        self.destination = destination.resolve(strict=True)
        self.move = move
        self.cancel = threading.Event()
        self.paused = threading.Event()
        self.done = self.total = self.count = self.files = 0
        self.started = None
        self.elapsed = 0
        self.completed = []

    def check(self):
        while self.paused.is_set() and not self.cancel.wait(0.1):
            pass
        if self.cancel.is_set():
            raise InterruptedError("Transfer cancelled")

    def scan(self, p):
        self.check()
        s = p.lstat()
        if stat.S_ISDIR(s.st_mode):
            for item in p.iterdir():
                self.scan(item)
        elif stat.S_ISREG(s.st_mode) or stat.S_ISLNK(s.st_mode):
            self.files += 1
            if stat.S_ISREG(s.st_mode):
                self.total += s.st_size
        else:
            raise ValueError("Special files cannot be copied")

    def copy(self, p, out):
        self.check()
        s = p.lstat()
        if stat.S_ISLNK(s.st_mode):
            out.symlink_to(os.readlink(p))
        elif stat.S_ISDIR(s.st_mode):
            out.mkdir(mode=0o700)
            for item in p.iterdir():
                self.copy(item, out / item.name)
            return
        else:
            with regular(p) as src, out.open("xb") as dest:
                while chunk := src.read(1024 * 1024):
                    self.check()
                    dest.write(chunk)
                    self.done += len(chunk)
                dest.flush()
                os.fsync(dest.fileno())
                end = os.fstat(src.fileno())
                if (s.st_ino, s.st_size, s.st_mtime_ns) != (
                    end.st_ino,
                    end.st_size,
                    end.st_mtime_ns,
                ):
                    raise OSError("Source changed during transfer")
            os.chmod(out, s.st_mode & 0o700)
            os.utime(out, ns=(s.st_atime_ns, s.st_mtime_ns))
        self.count += 1

    def run(self):
        for p in self.paths:
            target = child(self.destination, p.name)
            if os.path.lexists(target):
                raise FileExistsError(
                    f"{target} already exists. Rename it or choose another folder."
                )
            if not p.is_symlink() and self.destination.is_relative_to(p.resolve()):
                raise ValueError("Cannot transfer into itself")
            if not self.move:
                self.scan(p)
        self.started = time.monotonic()
        for p in self.paths:
            self.check()
            target = self.destination / p.name
            if self.move:
                rename(p, target)
            else:
                with tempfile.TemporaryDirectory(
                    prefix=".alpha-", dir=self.destination
                ) as staging:
                    tmp = Path(staging) / "data"
                    self.copy(p, tmp)
                    self.check()
                    rename(tmp, target)
            self.completed.append((p, target, target.lstat().st_ino))
