"""Encoding-preserving local file saves and durable recovery copies."""
import codecs
from dataclasses import asdict, dataclass
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import stat
import tempfile
import unicodedata

from gi.repository import Gio, GLib

MAX_OPEN_BYTES = 16 * 1024 * 1024
ENCODINGS = {
    "utf-8": (b"", "utf-8"),
    "utf-8-bom": (codecs.BOM_UTF8, "utf-8"),
    "utf-16-le": (codecs.BOM_UTF16_LE, "utf-16-le"),
    "utf-16-be": (codecs.BOM_UTF16_BE, "utf-16-be"),
}
NEWLINE = re.compile(r"\r\n|\r|\n")
DRAFT_NAME = re.compile(r"[0-9a-f]{32}\.json")


class ConflictError(ValueError):
    """The named original changed after the editor read it."""


@dataclass(frozen=True)
class TextFormat:
    encoding: str = "utf-8"
    newline: str = "\n"

    def encode(self, text):
        bom, encoding = ENCODINGS[self.encoding]
        return bom + NEWLINE.sub(self.newline, text).encode(encoding)


@dataclass(frozen=True)
class DocumentFile:
    text: str
    format: TextFormat
    fingerprint: str


@dataclass(frozen=True)
class Draft:
    id: str
    text: str
    path: Path | None
    title: str
    format: TextFormat
    base: str | None


def display(path):
    return os.fsencode(path).decode(errors="replace")


def read_bytes(path):
    # Refuse special files before opening and check the actual opened stream too.
    if not stat.S_ISREG(path.stat().st_mode):
        raise ValueError("Choose a regular text file.")
    source = Gio.File.new_for_path(str(path)).read(None)
    try:
        props = "standard::type,standard::size,etag::value"
        before = source.query_info(props, None)
        if before.get_file_type() != Gio.FileType.REGULAR:
            raise ValueError("Choose a regular text file.")
        if before.get_size() > MAX_OPEN_BYTES:
            raise ValueError("Notes can open text files up to 16 MiB.")
        data = bytearray()
        while chunk := source.read_bytes(128 * 1024, None).get_data():
            data.extend(chunk)
            if len(data) > MAX_OPEN_BYTES:
                raise ValueError("Notes can open text files up to 16 MiB.")
        after = source.query_info(props, None)
        etag = after.get_etag()
        if etag != before.get_etag() or after.get_size() != len(data):
            raise ConflictError("The file changed while it was being read. Open it again.")
        return bytes(data), etag
    finally:
        source.close(None)


def read_document(path):
    data, _etag = read_bytes(path)
    kind = "utf-8"
    for candidate, (bom, _encoding) in ENCODINGS.items():
        if bom and data.startswith(bom):
            kind = candidate
            break
    bom, encoding = ENCODINGS[kind]
    try:
        text = data[len(bom):].decode(encoding)
    except UnicodeDecodeError as error:
        raise ValueError("This file is not valid UTF-8 or BOM-marked UTF-16.") from error
    if "\0" in text:
        raise ValueError("Choose a text file without NUL characters.")
    found = NEWLINE.search(text)
    newline = found.group() if found else "\n"
    return DocumentFile(NEWLINE.sub("\n", text), TextFormat(kind, newline), sha256(data).hexdigest())


def overwrite_checked(path, data, base):
    if base is None or path.is_symlink():
        raise ConflictError("The original is unavailable or has changed. Save a copy to keep these edits.")
    try:
        current, etag = read_bytes(path)
    except (OSError, ValueError, GLib.Error) as error:
        raise ConflictError("The original could not be checked. Save a copy to keep these edits.") from error
    if etag is None or sha256(current).hexdigest() != base:
        raise ConflictError("The original changed on disk. Save a copy to keep these edits.")
    file = Gio.File.new_for_path(str(path))
    try:
        file.replace_contents(data, etag, False, Gio.FileCreateFlags.NONE, None)
    except GLib.Error as error:
        if error.matches(Gio.io_error_quark(), Gio.IOErrorEnum.WRONG_ETAG):
            raise ConflictError("The original changed on disk. Save a copy to keep these edits.") from error
        raise
    return sha256(data).hexdigest()


def save_new(path, data):
    # Publish a completed file with GIO's no-overwrite move on the same filesystem.
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".alpha-notes-", delete=False) as stream:
        staged = Path(stream.name)
        try:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
            Gio.File.new_for_path(str(staged)).move(Gio.File.new_for_path(str(path)),
                                                   Gio.FileCopyFlags.NO_FALLBACK_FOR_MOVE, None, None)
        finally:
            staged.unlink(missing_ok=True)
    return sha256(data).hexdigest()


class DraftStore:
    def __init__(self, directory):
        self.directory = directory

    def put(self, draft):
        self.directory.mkdir(parents=True, mode=0o700, exist_ok=True)
        data = asdict(draft)
        data["path"] = str(draft.path) if draft.path else None
        payload = json.dumps(data, ensure_ascii=True).encode("utf-8")
        flags = GLib.FileSetContentsFlags.CONSISTENT | GLib.FileSetContentsFlags.DURABLE
        GLib.file_set_contents_full(str(self.directory / f"{draft.id}.json"), payload, flags, 0o600)

    def remove(self, draft_id):
        (self.directory / f"{draft_id}.json").unlink(missing_ok=True)

    def recover(self):
        for snapshot in sorted(self.directory.glob("*.json")):
            if not DRAFT_NAME.fullmatch(snapshot.name):
                continue
            try:
                data = json.loads(snapshot.read_bytes())
                text, title = data["text"], data["title"]
                path = data["path"]
                base = data["base"]
                fmt = TextFormat(**data["format"])
                if (type(text) is not str or "\0" in text or type(title) is not str
                        or "\0" in title or fmt.encoding not in ENCODINGS or fmt.newline not in ("\n", "\r\n", "\r")
                        or (base is not None and not isinstance(base, str))
                        or (path is not None and (not isinstance(path, str)
                                                  or not path.startswith("/") or "\0" in path))):
                    continue
                # Reject corrupt surrogate data while preserving Unix filename bytes in path.
                text.encode("utf-8")
                title.encode("utf-8")
                yield Draft(snapshot.stem, text, Path(path) if path else None, title, fmt, base)
            except (OSError, ValueError, KeyError, TypeError):
                # Keep unreadable recovery files for manual inspection.
                continue


def word_count(text):
    count = 0
    in_word = False
    for char in text:
        if char.isalnum() or char == "_":
            if not in_word:
                count += 1
            in_word = True
        elif unicodedata.category(char)[0] != "M" and char not in ("\u200c", "\u200d"):
            in_word = False
    return count
