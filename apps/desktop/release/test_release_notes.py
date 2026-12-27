import json
import tempfile
import unittest
from pathlib import Path

import channels
import release_notes as notes


class ReleaseNotes(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.source = root / "notes.md"
        self.source.write_text("## Improvements\n")
        self.out = root / "v1.2.10-beta.2"
        self.out.mkdir()
        self.mirror = "https://dl-rikka.tsukiyooo.com"
        self.base = self.mirror + "/" + self.out.name

    def prepare(self):
        fields = notes.prepare(self.source, self.out, self.base)
        (self.out / "latest.json").write_text(json.dumps(fields))
        return fields

    def test_five_languages_and_immutable_translation_hashes(self):
        for locale, text in zip(notes.LOCALES, ["优化", "優化", "改善", "개선"]):
            self.source.with_suffix(f".{locale}.md").write_text("## " + text)
        fields = self.prepare()
        self.assertEqual(fields["notes"], self.source.read_text())
        self.assertEqual(len(notes.verify(self.out, require_all=True)), 4)
        platforms = {p: dict(url=f"{self.base}/{n}", sha256="b"*64, size=100)
                     for p, n in channels.archives(self.out.name[1:]).items()}
        fields.update(id="com.rikka.app", version=self.out.name[1:], platforms=platforms)
        channels.validate("a/b", self.out.name, json.dumps(fields), self.mirror)
        fields["localizedNotes"]["ja"]["url"] = "https://other.invalid/notes.ja.md"
        with self.assertRaises(ValueError):
            channels.validate("a/b", self.out.name, json.dumps(fields), self.mirror)
        (self.out / "notes.ja.md").write_text("Changed")
        with self.assertRaises(ValueError):
            notes.verify(self.out)

    def test_legacy_feed_is_readable_but_incomplete_publication_is_detected(self):
        self.assertNotIn("localizedNotes", self.prepare())
        self.assertEqual(notes.verify(self.out), set())
        with self.assertRaises(ValueError):
            notes.verify(self.out, require_all=True)

    def test_bad_translation_is_not_signed(self):
        for data in [b" ", b"\xff", b"\x00", b"x" * (notes.LIMIT + 1)]:
            self.source.with_suffix(".ko.md").write_bytes(data)
            with self.assertRaises(ValueError):
                self.prepare()
