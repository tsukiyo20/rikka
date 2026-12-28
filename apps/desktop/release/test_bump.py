import json
from pathlib import Path
import shutil
import tempfile
import unittest

from bump import APP, ROOT, bump, next_build, validate


class BuildSequence(unittest.TestCase):
    def test_first_release_can_be_beta_or_stable(self):
        current = dict(version="1.2.10-beta.1", build=46)
        self.assertEqual(next_build(current, current["version"]), 46)
        for version in ("1.2.10-beta.2", "1.2.10"):
            self.assertEqual(next_build(current, version), 10047)

    def test_channels_share_a_sequence(self):
        for old, new in (("1.2.10-beta.2", "1.2.10"), ("1.2.10", "1.2.11-beta.1")):
            self.assertEqual(next_build(dict(version=old, build=10047), new), 10048)

    def test_invalid_or_exhausted_versions(self):
        for version, build in (("1.2.9", 10047), ("1.2.11-beta", 10047),
                               ("1.256.0", 10047), ("1.2.11", 65535)):
            with self.assertRaises(ValueError):
                next_build(dict(version="1.2.10", build=build), version)

    def test_real_metadata_round_trip(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / APP).mkdir(parents=True)
            for file in (APP / "nsh.json", APP / "Info.plist", APP / "Cargo.toml", Path("Cargo.lock")):
                shutil.copyfile(ROOT / file, root / file)
            path = root / APP / "nsh.json"
            old = json.loads(path.read_text())
            major, minor, patch = map(int, old["version"].split("-")[0].split("."))
            version = f"{major}.{minor}.{patch+1}-beta.1"
            build = bump(root, version)
            self.assertEqual(bump(root, version), build)
            self.assertEqual(validate(root, old)["version"], version)
            path.write_text(json.dumps(dict(old, version=version)))
            with self.assertRaises(ValueError):
                validate(root, old)
