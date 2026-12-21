import codecs
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from gi.repository import GLib

from documents import (ConflictError, Draft, DraftStore, TextFormat, overwrite_checked,
                       read_document, save_new, word_count)
from markdown_preview import render


class NotesTest(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def test_utf16be_and_crlf_survive_a_save(self):
        path = self.root / "සිංහල.txt"
        original = codecs.BOM_UTF16_BE + "සිංහල\r\nආයුබෝවන් 👋\r\n".encode("utf-16-be")
        path.write_bytes(original)
        source = read_document(path)
        self.assertEqual(source.text, "සිංහල\nආයුබෝවන් 👋\n")
        self.assertEqual(source.format.encode(source.text), original)
        self.assertEqual(TextFormat(newline="\r\n").encode("one\r\ntwo\n"), b"one\r\ntwo\r\n")
        overwrite_checked(path, source.format.encode(source.text + "नमस्ते"), source.fingerprint)
        self.assertEqual(path.read_bytes(), original + "नमस्ते".encode("utf-16-be"))

    def test_external_edits_and_existing_save_as_target_are_protected(self):
        path = self.root / "original.txt"
        path.write_bytes(b"Original")
        source = read_document(path)
        path.write_bytes(b"Other app")
        with self.assertRaises(ConflictError):
            overwrite_checked(path, b"Draft", source.fingerprint)
        with self.assertRaises(GLib.Error):
            save_new(path, b"Draft")
        self.assertEqual(path.read_bytes(), b"Other app")
        copy = self.root / "copy.txt"
        save_new(copy, b"Draft")
        self.assertEqual(copy.read_bytes(), b"Draft")
        path.unlink()
        with self.assertRaises(ConflictError):
            overwrite_checked(path, b"Draft", source.fingerprint)
        self.assertFalse(path.exists())
        self.assertFalse(list(self.root.glob(".alpha-notes-*")))

    def test_invalid_text_is_never_decoded_lossily(self):
        path = self.root / "binary"
        for data in (b"\x00hello", b"\xffcaf\xe9"):
            path.write_bytes(data)
            with self.assertRaises(ValueError):
                read_document(path)
            self.assertEqual(path.read_bytes(), data)

    def test_recovery_round_trip_and_corrupt_snapshot(self):
        store = DraftStore(self.root / "recovery")
        path = self.root / "සිංහල.md"
        draft = Draft("e" * 32, "# සිංහල 👋\n", path, path.name, TextFormat(), "base")
        store.put(draft)
        file = store.directory / (draft.id + ".json")
        self.assertEqual(file.stat().st_mode & 0o777, 0o600)
        (store.directory / ("a" * 32 + ".json")).write_text("{broken", encoding="utf-8")
        self.assertEqual(list(store.recover()), [draft])
        store.put(Draft(draft.id, "", None, "Untitled", TextFormat(), None))
        self.assertEqual(list(store.recover())[0].text, "")
        store.remove(draft.id)
        self.assertEqual(list(store.recover()), [])

    def test_unicode_words_and_markdown_spans(self):
        self.assertEqual(word_count("සිංහල වචන, cafe\u0301 नमस्ते — 👋"), 4)
        spans = render("# සිංහල\n\n**Hello**, *Unicode*. [Link](https://example.invalid).\n\n"
                       "1. first\n2. second\n\n<script>unsafe()</script>\n")
        self.assertIn(("සිංහල", ("heading",)), spans)
        self.assertIn(("Hello", ("strong",)), spans)
        self.assertIn(("Unicode", ("em",)), spans)
        self.assertIn(("Link", ("link",)), spans)
        text = "".join(chunk for chunk, _tags in spans)
        self.assertIn("2. second", text)
        self.assertIn("<script>unsafe()</script>", text)
        self.assertNotIn("https://example.invalid", text)
