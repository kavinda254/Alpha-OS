"""Bounded decoding, nondestructive edits and local image export for ALPHA Photos."""
from collections import OrderedDict
from dataclasses import dataclass, replace
import errno
import os
from pathlib import Path
import shutil
import stat
import tempfile

from PIL import Image, ImageOps, UnidentifiedImageError

FORMATS = {
    ".jpg": "JPEG", ".jpeg": "JPEG", ".jpe": "JPEG", ".png": "PNG",
    ".webp": "WEBP", ".gif": "GIF", ".bmp": "BMP", ".tif": "TIFF", ".tiff": "TIFF",
}
EXPORT_FORMATS = {".png": "PNG", ".jpg": "JPEG", ".jpeg": "JPEG", ".webp": "WEBP"}
PREVIEW_EDGE = 2560
MAX_PIXELS = 48_000_000
CACHE_BYTES = 40 * 1024 * 1024
CACHE_ITEMS = 6
ROTATIONS = (None, Image.Transpose.ROTATE_270, Image.Transpose.ROTATE_180,
             Image.Transpose.ROTATE_90)


@dataclass(frozen=True)
class Edit:
    # Crop coordinates are normalized against the EXIF-oriented original.
    area: tuple = (0.0, 0.0, 1.0, 1.0)
    turns: int = 0
    brightness: int = 0
    contrast: int = 0

    def crop(self, bounds):
        left, top, right, bottom = bounds
        for _ in range(self.turns):
            left, top, right, bottom = top, 1 - right, bottom, 1 - left
        x, y, end_x, end_y = self.area
        width, height = end_x - x, end_y - y
        return replace(self, area=(x + left * width, y + top * height,
                                   x + right * width, y + bottom * height))

    def pixel_box(self, size):
        return tuple(round(value * size[index % 2]) for index, value in enumerate(self.area))

    def size(self, original):
        left, top, right, bottom = self.pixel_box(original)
        dimensions = (right - left, bottom - top)
        return dimensions[::-1] if self.turns % 2 else dimensions

    def apply(self, image):
        if self.area != Edit.area:
            left, top, right, bottom = self.pixel_box(image.size)
            left = min(left, image.width - 1)
            top = min(top, image.height - 1)
            image = image.crop((left, top, max(left + 1, right), max(top + 1, bottom)))
        if self.turns:
            image = image.transpose(ROTATIONS[self.turns])
        if self.brightness or self.contrast:
            brightness = 1 + self.brightness / 100
            contrast = (100 + self.contrast) / (100 - self.contrast)
            curve = [max(0, min(255, round((value * brightness - 128) * contrast + 128)))
                     for value in range(256)]
            image = image.point(curve * 3 + (list(range(256)) if image.mode == "RGBA" else []))
        return image


@dataclass(frozen=True)
class Photo:
    size: tuple
    format: str
    frames: int
    version: tuple

    @property
    def can_overwrite(self):
        return self.frames == 1 and self.format in EXPORT_FORMATS.values()


def version(info):
    if not stat.S_ISREG(info.st_mode):
        raise ValueError("Choose a regular image file.")
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns


def browse(paths):
    """A single file browses its siblings. Multiple files form their own collection."""
    first = paths[0]
    if len(paths) > 1:
        return list(dict.fromkeys(paths)), 0
    folder = first if first.is_dir() else first.parent
    try:
        with os.scandir(folder) as entries:
            images = sorted((Path(entry.path) for entry in entries
                             if Path(entry.name).suffix.lower() in FORMATS and entry.is_file()),
                            key=lambda path: (path.name.casefold(), path.name))
    except OSError:
        if folder != first:
            return [first], 0
        raise
    if folder == first:
        return images, 0
    if first not in images:
        images.insert(0, first)
    return images, images.index(first)


def decode(path, *, preview, expected=None):
    # Nonblocking open also avoids waiting on a FIFO if the path changes after selection.
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NONBLOCK), "rb") as source:
        stamp = version(os.fstat(source.fileno()))
        if expected is not None and stamp != expected:
            raise ValueError("The source changed on disk. Reopen it before editing.")
        with Image.open(source, formats=tuple(dict.fromkeys(FORMATS.values()))) as image:
            width, height = image.size
            if width * height > MAX_PIXELS:
                raise ValueError("Images up to 48 megapixels can be opened.")
            orientation = image.getexif().get(274)
            dimensions = (height, width) if orientation in (5, 6, 7, 8) else (width, height)
            # One extra frame is enough to distinguish a still image from a sequence.
            try:
                image.seek(1)
            except EOFError:
                frames = 1
            else:
                frames = 2
                image.seek(0)
            photo = Photo(dimensions, image.format, frames, stamp)
            if preview:
                # JPEG draft sizing is evaluated before EXIF rotation. Preserve
                # the source aspect ratio so the decoder can use reduced IDCT.
                scale = min(1, PREVIEW_EDGE / max(width, height))
                image.draft("RGB", (max(1, round(width * scale)), max(1, round(height * scale))))
            ImageOps.exif_transpose(image, in_place=True)
            mode = "RGBA" if image.mode in ("LA", "PA", "RGBA") or "transparency" in image.info else "RGB"
            result = image.convert(mode)
            if image.mode not in ("RGB", "RGBA", "RGBX", "P", "PA"):
                result.info.pop("icc_profile", None)
            if preview:
                result.thumbnail((PREVIEW_EDGE, PREVIEW_EDGE), Image.Resampling.LANCZOS)
    return photo, result


class PreviewCache:
    """The serial image worker owns this LRU. File changes invalidate old pixels."""
    def __init__(self):
        self.entries = OrderedDict()
        self.bytes = 0

    def load(self, path):
        stamp = version(path.stat())
        previous = self.entries.pop(path, None)
        if previous and previous[0].version == stamp:
            self.entries[path] = previous
            return previous[:2]
        if previous:
            self.bytes -= previous[2]
        try:
            photo, image = decode(path, preview=True)
        except UnidentifiedImageError as error:
            raise ValueError("The image is damaged or uses an unsupported format.") from error
        size = image.width * image.height * 4  # Pillow can use four bytes for RGB.
        if size <= CACHE_BYTES:
            while self.entries and (self.bytes + size > CACHE_BYTES or len(self.entries) >= CACHE_ITEMS):
                _, (_, _, removed) = self.entries.popitem(last=False)
                self.bytes -= removed
            self.entries[path] = (photo, image, size)
            self.bytes += size
        return photo, image


def save(source, destination, photo, edit, *, overwrite=False):
    """Render at source resolution, publishing only after encoding succeeds."""
    format_name = EXPORT_FORMATS.get(destination.suffix.lower())
    if not format_name:
        raise ValueError("Choose a PNG, JPEG or WebP filename.")
    if overwrite and (destination != source or source.is_symlink() or not photo.can_overwrite
                      or photo.format != format_name):
        raise ValueError("This original cannot be overwritten. Save a new file instead.")
    if not overwrite and os.path.lexists(destination):
        raise FileExistsError("A file with that name already exists. Choose a new filename.")
    _, original = decode(source, preview=False, expected=photo.version)
    edited = edit.apply(original)
    if format_name == "JPEG" and edited.mode == "RGBA":
        background = Image.new("RGB", edited.size, "white")
        background.paste(edited, mask=edited.getchannel("A"))
        edited = background
    options = {"quality": 92} if format_name in ("JPEG", "WEBP") else {}
    profile = original.info.get("icc_profile")
    if profile:
        options["icc_profile"] = profile
    with tempfile.NamedTemporaryFile(prefix=".alpha-photos-", dir=destination.parent,
                                     delete=False) as output:
        staging = Path(output.name)
        try:
            edited.save(output, format=format_name, **options)
            output.flush()
            if overwrite:
                info = source.lstat()
                if version(info) != photo.version:
                    raise ValueError("The source changed on disk. Reopen it before editing.")
                os.fchmod(output.fileno(), stat.S_IMODE(info.st_mode) & 0o777)
            os.fsync(output.fileno())
            if overwrite:
                os.replace(staging, destination)
            else:
                publish_new(staging, destination)
        finally:
            staging.unlink(missing_ok=True)


def publish_new(staging, destination):
    # Prefer atomic publication. FAT volumes need an exclusive destination instead.
    try:
        os.link(staging, destination)
        return
    except OSError as error:
        if error.errno not in (errno.EOPNOTSUPP, errno.EPERM, errno.EXDEV, errno.ENOSYS):
            raise
    with staging.open("rb") as encoded, destination.open("xb") as target:
        try:
            shutil.copyfileobj(encoded, target)
            target.flush()
            os.fsync(target.fileno())
        except Exception:
            destination.unlink(missing_ok=True)
            raise
