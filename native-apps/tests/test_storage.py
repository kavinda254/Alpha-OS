import os, sys, unittest, tempfile, errno
from unittest.mock import patch
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "alpha-native"))
import storage as s


class Storage(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.root = Path(t.name)
        self.dst = self.root / "dst"
        self.dst.mkdir()
        self.p = self.root / "සිංහල 日本語"
        self.p.write_bytes(os.urandom(2097153))

    def test_copy_move_rename_conflict(self):
        out = self.dst / self.p.name
        s.Transfer([self.p], self.dst).run()
        self.assertEqual(s.digest(self.p), s.digest(out))
        self.assertEqual(len(s.analyze(self.root, True)), 1)
        with self.assertRaises(FileExistsError):
            s.Transfer([self.p], self.dst, True).run()
        with self.assertRaises(FileExistsError):
            s.rename(self.p, out)
        s.rename(self.p, self.root / "new")
        s.Transfer([self.root / "new"], self.dst, True).run()
        self.assertEqual(s.digest(out), s.digest(self.dst / "new"))
        with self.assertRaises(ValueError):
            s.child(self.dst, "../oops")

    def test_symlink(self):
        (self.dst / "link").symlink_to(self.p)
        dest = self.root / "next"
        dest.mkdir()
        s.Transfer([self.dst], dest).run()
        self.assertTrue((dest / "dst/link").is_symlink())
        with self.assertRaises(OSError):
            s.digest(self.dst / "link")
        with self.assertRaises(ValueError):
            s.Transfer([self.dst], self.dst).run()

    def test_interruption(self):
        for e in (errno.ENOSPC, errno.EACCES):
            with patch("storage.os.fsync", side_effect=OSError(e, "synthetic")):
                with self.assertRaises(OSError):
                    s.Transfer([self.p], self.dst).run()
        job = s.Transfer([self.p], self.dst)
        with patch("storage.os.fsync", side_effect=lambda *_: job.cancel.set()):
            with self.assertRaises(InterruptedError):
                job.run()
        self.assertEqual(list(self.dst.iterdir()), [])
        self.assertTrue(self.p.exists())
