import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch
from io import BytesIO
from engine import calculate, files, transfer


class Engine(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.src = self.base/"sample.data"
        self.src.write_bytes(b"alpha"*60000)
        self.target = self.base/"copy.data"

    def test_math(self):
        self.assertEqual(calculate("-(3+5)*2.5"), -20)
        for item in ("1/0", "2**9999999", "open('file')", "False", "1e999", "9"*120):
            self.assertIsNone(calculate(item))

    def test_search(self):
        (self.base/".secret.data").touch()
        (self.base/"link.data").symlink_to(self.src)
        self.assertEqual(list(files(self.base, "DATA")), [self.src])

    def test_copy(self):
        progress = []
        transfer(str(self.src), self.target, lambda *v: progress.append(v), lambda: False)
        self.assertEqual(self.src.read_bytes(), self.target.read_bytes())
        self.assertEqual(progress[-1], (300000, 300000))
        with self.assertRaises(FileExistsError):
            transfer(str(self.src), self.target, None, None)

    def test_cancel(self):
        with self.assertRaises(InterruptedError):
            transfer(str(self.src), self.target, None, lambda: True)
        self.assertEqual(list(self.base.iterdir()), [self.src])

    @patch("engine.urllib.request.urlopen")
    def test_https_stream(self, request):
        data = BytesIO(b"abc")
        data.geturl = lambda: "https://example.org/"
        data.headers = {"Content-Length": "3"}
        request.return_value = data
        transfer(data.geturl(), self.target, lambda *_: None, lambda: False)
        self.assertEqual(self.target.read_bytes(), b"abc")
