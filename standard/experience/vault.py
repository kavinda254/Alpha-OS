"""ALPHA Shield manages a local gocryptfs vault without storing a password."""
import fcntl
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess

FS_NAME = "alpha-shield"


def locations():
    root = Path(os.environ.get("XDG_DATA_HOME") or Path.home()/".local/share")/"alpha/shield"
    return root, root/"encrypted", root/"Secure Folder"


def mounted(folder):
    for line in Path("/proc/self/mountinfo").read_text().splitlines():
        left, _, right = line.partition(" - ")
        fields = left.split()
        if len(fields) < 5:
            continue
        point = re.sub(r"\\([0-7]{3})", lambda match: chr(int(match[1], 8)), fields[4])
        if point == str(folder.resolve()):
            return right.split()[:2] == ["fuse.gocryptfs", FS_NAME]
    return False


def private_directory(path, mode=0o700):
    path.mkdir(mode=mode, parents=True, exist_ok=True)
    data = path.lstat()
    if not stat.S_ISDIR(data.st_mode) or data.st_uid != os.getuid() or data.st_mode & 0o077:
        raise ValueError("The Shield folder must be a private directory owned by your account.")


def action(operation, password=""):
    root, encrypted, folder = locations()
    gocryptfs, fusermount = shutil.which("gocryptfs"), shutil.which("fusermount3")
    if not gocryptfs or not fusermount:
        raise ValueError("Install gocryptfs and fuse3 to use the Shield Secure Folder.")
    if os.getuid() == 0:
        raise PermissionError("Open Shield as your desktop user.")
    private_directory(root)
    lock = os.open(root/"operation.lock", os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC | os.O_RDWR, 0o600)
    with os.fdopen(lock, "rb") as guard:
        try:
            fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as exc:
            raise ValueError("Shield is already working on this folder.") from exc
        if operation == "lock":
            if not mounted(folder):
                return
            subprocess.run([fusermount, "-u", os.fspath(folder)], check=True,
                           timeout=20, capture_output=True, text=True)
            return
        if operation != "unlock":
            raise ValueError("Unknown Shield operation.")
        if mounted(folder):
            return
        if not password or "\n" in password or "\r" in password:
            raise ValueError("Enter a nonempty passphrase on a single line.")
        private_directory(encrypted)
        private_directory(folder, 0o500)
        if any(folder.iterdir()) or os.path.ismount(folder):
            raise ValueError("Shield needs an empty mount folder.")
        secret = password + "\n"
        config = encrypted/"gocryptfs.conf"
        if config.is_symlink():
            raise ValueError("Shield configuration must be a regular file.")
        if not config.is_file():
            if any(encrypted.iterdir()):
                raise ValueError("The encrypted folder contains data without a Shield configuration.")
            subprocess.run([gocryptfs, "-init", "-passfile", "/dev/stdin", os.fspath(encrypted)],
                           input=secret, check=True, capture_output=True, text=True, timeout=45)
        fd = os.open(folder, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
        try:
            os.fchmod(fd, 0o700)
            subprocess.run([gocryptfs, "-q", "-passfile", "/dev/stdin", "-fsname", FS_NAME,
                            "-noexec", os.fspath(encrypted), os.fspath(folder)],
                           input=secret, check=True, capture_output=True, text=True, timeout=45)
        finally:
            try:
                os.fchmod(fd, 0o500)
            finally:
                os.close(fd)
        if not mounted(folder):
            raise RuntimeError("The Shield filesystem did not mount.")
