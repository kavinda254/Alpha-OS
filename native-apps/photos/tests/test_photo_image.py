import errno
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from PIL import Image

import photo_image
from photo_image import Edit, PreviewCache, browse, decode, save


class PhotosTest(unittest.TestCase):
    def setUp(self):
        self.tmp = TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.directory = Path(self.tmp.name)
        self.source = self.directory / "A.png"
        Image.new("RGBA", (100, 80), (100, 80, 50, 64)).save(self.source)
        self.photo, self.base = decode(self.source, preview=True)

    def test_collection_and_cache_bounds(self):
        other = self.directory / "b.PNG"
        Image.new("RGB", (100, 80)).save(other)
        self.assertEqual(browse([other]), ([self.source, other], 1))
        self.assertEqual(browse([other, self.source, other]), ([other, self.source], 0))
        with patch.object(photo_image, "CACHE_BYTES", 33_000):
            cache = PreviewCache()
            first, image = cache.load(self.source)
            self.assertIs(cache.load(self.source)[1], image)
            cache.load(other)
            self.assertEqual(list(cache.entries), [other])
            self.assertLessEqual(cache.bytes, 33_000)
            Image.new("RGB", (63, 40)).save(other)
            self.assertEqual(cache.load(other)[0].size, (63, 40))
            self.assertEqual(first.size, (100, 80))

    def test_crop_after_rotation_and_alpha_adjustments(self):
        image = Image.new("RGBA", (100, 80), (200, 20, 10, 64))
        image.paste((20, 200, 10, 120), (0, 40, 100, 80))
        state = Edit(turns=1, brightness=20).crop((0, 0, 0.5, 1))
        result = state.apply(image)
        self.assertEqual(result.size, (40, 100))
        self.assertEqual(result.getpixel((0, 0)), (24, 240, 12, 120))
        self.assertEqual(state.crop((0, 0.5, 1, 1)).size(image.size), (40, 50))

    def test_oriented_preview_is_scaled_but_export_is_full_resolution(self):
        source = self.directory / "oriented.jpg"
        destination = self.directory / "export.png"
        image = Image.new("RGB", (3000, 1200), "blue")
        exif = image.getexif()
        exif[274] = 6
        image.save(source, exif=exif)
        photo, preview = decode(source, preview=True)
        self.assertEqual(photo.size, (1200, 3000))
        self.assertLess(max(preview.size), max(photo.size))
        save(source, destination, photo, Edit().crop((0, 0, 1, 0.5)))
        with Image.open(destination) as output:
            self.assertEqual(output.size, (1200, 1500))

    def test_save_as_guards_original_and_preserves_existing_target(self):
        original = self.source.read_bytes()
        destination = self.directory / "edited.png"
        with patch.object(photo_image.os, "link", side_effect=OSError(errno.EPERM, "no links")):
            save(self.source, destination, self.photo, Edit(turns=1))
        with Image.open(destination) as exported:
            self.assertEqual(exported.size, (80, 100))
        with self.assertRaises(FileExistsError):
            save(self.source, destination, self.photo, Edit())
        with self.assertRaises(FileExistsError):
            save(self.source, self.source, self.photo, Edit())
        self.assertEqual(self.source.read_bytes(), original)
        save(self.source, self.source, self.photo, Edit(turns=1), overwrite=True)
        with self.assertRaisesRegex(ValueError, "source changed"):
            save(self.source, self.source, self.photo, Edit(turns=1), overwrite=True)
        self.assertEqual(decode(self.source, preview=True)[0].size, (80, 100))
        self.assertFalse(list(self.directory.glob(".alpha-photos-*")))

    def test_pixel_limit_and_animated_file(self):
        with patch.object(photo_image, "MAX_PIXELS", 50):
            with self.assertRaisesRegex(ValueError, "megapixels"):
                decode(self.source, preview=True)
        animated = self.directory / "movie.png"
        frame = Image.new("RGB", (10, 10), "red")
        frame.save(animated, save_all=True, append_images=[Image.new("RGB", (10, 10), "blue")])
        photo, preview = decode(animated, preview=True)
        self.assertFalse(photo.can_overwrite)
        self.assertEqual(preview.getpixel((0, 0)), (255, 0, 0))
        with self.assertRaisesRegex(ValueError, "cannot be overwritten"):
            save(animated, animated, photo, Edit(turns=1), overwrite=True)
