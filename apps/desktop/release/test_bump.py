import json
from pathlib import Path
import shutil
import tempfile
import unittest
import tomllib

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

    def fixture(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        members = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["members"]
        files = [Path(member) / "Cargo.toml" for member in members]
        for file in files + [APP / "nsh.json", APP / "Info.plist", Path("Cargo.toml"), Path("Cargo.lock")]:
            (root / file).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / file, root / file)
        return root, json.loads((root / APP / "nsh.json").read_text())

    def test_real_metadata_round_trip(self):
        root, old = self.fixture()
        lock = root / "Cargo.lock"
        external = [p for p in tomllib.loads(lock.read_text())["package"] if "source" in p]
        major, minor, patch = map(int, old["version"].split("-")[0].split("."))
        stable = f"{major}.{minor}.{patch+1}"
        for version in (stable + "-beta.1", stable):
            build = bump(root, version)
            self.assertEqual(bump(root, version), build)
            current = validate(root, old)
            self.assertEqual(current["version"], version)
            self.assertEqual(build, next_build(old, version))
            packages = tomllib.loads(lock.read_text())["package"]
            self.assertEqual(external, [p for p in packages if "source" in p])
            old = current
        with self.assertRaises(ValueError):
            validate(root, dict(old, build=build - 1))

    def test_reject_drift_before_writing(self):
        for file, key, replacement in (
            ("crates/rikka-session/Cargo.toml", "version.workspace = true", 'version = "0.1.0"'),
            ("tools/rikka-link/Cargo.toml", "publish.workspace = true", "publish = true"),
            ("Cargo.toml", "publish = false", "publish = true"),
            ("Cargo.lock", 'name = "rikka-input"', 'name = "missing-input"'),
        ):
            with self.subTest(file=file):
                root, old = self.fixture()
                path = root / file
                path.write_text(path.read_text().replace(key, replacement))
                with self.assertRaises(ValueError):
                    bump(root, "2.0.0")
                self.assertEqual(json.loads((root / APP / "nsh.json").read_text()), old)
