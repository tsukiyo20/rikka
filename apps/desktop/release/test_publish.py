import hashlib
import tempfile
import unittest
from pathlib import Path

import publish


class DraftVerification(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        asset = Path(root.name) / "app.msi"
        asset.write_bytes(b"test")
        self.files = {asset.name: asset}
        self.release = dict(tag_name="v1.0.0-beta.1", draft=True,
                            target_commitish="commit", prerelease=True,
                            assets=[dict(name=asset.name, size=4, state="uploaded",
                                         digest="sha256:" + hashlib.sha256(b"test").hexdigest())])

    def verify(self):
        publish.verify(self.release, "v1.0.0-beta.1", "commit", self.files)

    def test_draft(self):
        self.verify()

    def test_wrong_release(self):
        for field, value in (("prerelease", False), ("draft", False),
                             ("target_commitish", "old"), ("tag_name", "v1.0.0")):
            with self.subTest(field=field), self.assertRaises(ValueError):
                publish.verify(dict(self.release, **{field: value}), "v1.0.0-beta.1",
                               "commit", self.files)

    def test_bad_upload(self):
        for field, value in (("state", "starter"), ("size", 2), ("digest", "sha256:wrong")):
            with self.subTest(field=field), self.assertRaises(ValueError):
                bad = dict(self.release["assets"][0], **{field: value})
                publish.verify(dict(self.release, assets=[bad]), "v1.0.0-beta.1",
                               "commit", self.files)
        self.release["assets"].clear()
        with self.assertRaises(ValueError):
            self.verify()
