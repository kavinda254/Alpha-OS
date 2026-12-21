from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from library import Library, MAX_QUEUE, MAX_RESUMES, export_playlist, load_playlist, media_version


class LibraryTest(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name)
        self.media = self.path / "Track with spaces.ogg"
        self.media.write_bytes(b"synthetic")
        self.state = self.path / "state.json"

    def test_resume_keeps_only_matching_incomplete_tracks(self):
        library = Library(self.state)
        version = media_version(self.media)
        library.remember(self.media, version, 7_000_000, 32_000_000)
        library.queue = [self.media]
        library.index = 0
        library.muted = True
        library.save()
        restored = Library(self.state)
        self.assertEqual(restored.position(self.media, version), 7_000_000)
        self.assertEqual(restored.queue[restored.index], self.media)
        self.assertTrue(restored.muted)
        self.media.write_bytes(b"replacement data")
        self.assertEqual(restored.position(self.media, media_version(self.media)), 0)
        restored.remember(self.media, version, 30_000_000, 32_000_000)
        self.assertEqual(restored.position(self.media, version), 0)

    def test_playlist_round_trip_and_limit(self):
        path = self.path / "list.m3u8"
        export_playlist(path, [self.media])
        self.assertEqual(load_playlist(path), [self.media])
        path.write_text(f"#EXTM3U\nTrack with spaces.ogg\n{self.media.as_uri()}\nhttps://example.invalid/radio\n",
                        encoding="utf-8")
        self.assertEqual(load_playlist(path), [self.media, self.media])
        path.write_text("track.ogg\n" * (MAX_QUEUE + 1), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "1,000"):
            load_playlist(path)

    def test_corrupt_state_and_resume_bound(self):
        self.state.write_text("{broken", encoding="utf-8")
        library = Library(self.state)
        self.assertEqual(library.queue, [])
        for index in range(MAX_RESUMES + 1):
            library.remember(self.path / str(index), [1, 2, 3, 4], 9_000_000, 25_000_000)
        self.assertEqual(len(library.resume), MAX_RESUMES)
        self.assertNotIn(str(self.path / "0"), library.resume)
