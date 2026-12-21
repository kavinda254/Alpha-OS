"""Local playlist and resume state for ALPHA Player."""
import json
import math
import os
from pathlib import Path
import stat
import tempfile
from urllib.parse import unquote_to_bytes, urlsplit

MAX_QUEUE = 1000
MAX_PLAYLIST_BYTES = 1024 * 1024
MAX_RESUMES = 128
PLAYLIST_SUFFIXES = {".m3u", ".m3u8"}


def display(path):
    return os.fsencode(path).decode(errors="replace")


def local_file(file):
    path = file.get_path()
    if path is None or not Path(path).is_file():
        raise ValueError("Choose a local media file.")
    return Path(path)


def load_playlist(path):
    with path.open("rb") as source:
        data = source.read(MAX_PLAYLIST_BYTES + 1)
    if len(data) > MAX_PLAYLIST_BYTES:
        raise ValueError("Playlists can be up to 1 MiB.")
    entries = []
    for line in data.decode("utf-8-sig", errors="surrogateescape").splitlines():
        if not line or line.startswith("#") or "\0" in line:
            continue
        if "://" in line:
            uri = urlsplit(line)
            if uri.scheme != "file" or uri.netloc not in ("", "localhost"):
                continue
            line = os.fsdecode(unquote_to_bytes(uri.path))
            if not line.startswith("/") or "\0" in line:
                continue
        entries.append(path.parent / line)
        if len(entries) > MAX_QUEUE:
            raise ValueError("Playlists can contain up to 1,000 tracks.")
    return entries


def export_playlist(path, entries):
    lines = ["#EXTM3U"]
    for entry in entries:
        if "\r" in str(entry) or "\n" in str(entry):
            raise ValueError("M3U playlists cannot store filenames containing line breaks.")
        lines.append(str(entry))
    atomic_write(path, ("\n".join(lines) + "\n").encode("utf-8", errors="surrogateescape"))


def atomic_write(path, data):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as stream:
        staged = Path(stream.name)
        try:
            stream.write(data)
            stream.flush()
            os.replace(staged, path)
        finally:
            staged.unlink(missing_ok=True)


def media_version(path):
    try:
        info = path.stat()
    except OSError:
        return None
    if not stat.S_ISREG(info.st_mode):
        return None
    return [info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns]


def subtitle_uri(path, staged):
    if path.suffix.lower() == ".srt":
        with path.open("rb") as stream:
            sample = stream.read(256)
        if 0 < len(sample) < 256:
            # GStreamer's typefinder needs more data than a very short SRT provides.
            if sample.startswith(b"\xff\xfe"):
                newline = b"\n\0"
            elif sample.startswith(b"\xfe\xff"):
                newline = b"\0\n"
            else:
                newline = b"\n"
            atomic_write(staged, sample + newline * 256)
            return staged.as_uri()
    return path.as_uri()


class Library:
    def __init__(self, path):
        self.path = path
        try:
            with path.open("rb") as source:
                data = json.loads(source.read(2 * MAX_PLAYLIST_BYTES))
        except (OSError, ValueError):
            data = {}
        if not isinstance(data, dict):
            data = {}
        queue = data.get("queue")
        self.queue = [Path(value) for value in queue[:MAX_QUEUE]
                      if isinstance(value, str) and value.startswith("/") and "\0" not in value
                      ] if isinstance(queue, list) else []
        index = data.get("index")
        self.index = min(max(0, index if type(index) is int else 0), len(self.queue) - 1)
        records = data.get("resume")
        self.resume = dict(list(records.items())[-MAX_RESUMES:]) if isinstance(records, dict) else {}
        volume = data.get("volume", 1.0)
        self.volume = min(max(volume, 0.0), 1.0) if type(volume) in (float, int) and math.isfinite(volume) else 1.0
        self.muted = data.get("muted") is True

    def position(self, path, version):
        info = self.resume.get(str(path))
        if isinstance(info, list) and len(info) == 2 and info[0] == version and version is not None:
            return info[1] if type(info[1]) is int and info[1] > 0 else 0
        return 0

    def remember(self, path, version, position, duration):
        key = str(path)
        self.resume.pop(key, None)
        # Skip intros and completed media, and avoid recording unknown durations.
        if version is not None and 5_000_000 <= position < duration - 3_000_000:
            self.resume[key] = [version, position]
        while len(self.resume) > MAX_RESUMES:
            self.resume.pop(next(iter(self.resume)))

    def save(self):
        self.path.parent.mkdir(parents=True, mode=0o700, exist_ok=True)
        data = {"queue": [str(path) for path in self.queue], "index": self.index,
                "resume": self.resume, "volume": self.volume, "muted": self.muted}
        atomic_write(self.path, json.dumps(data).encode())
