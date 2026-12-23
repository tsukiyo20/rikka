"""Check the same metadata transformation used by the Mac packager."""
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest


class DistributionIdentity(unittest.TestCase):
    def test_distribution_never_inherits_dev_identity(self):
        from prepare import distribution_info
        dev = json.loads((Path(__file__).resolve().parents[1] / 'nsh.json').read_text())
        self.assertEqual(dev["id"], "com.rikka.dev")
        self.assertEqual(distribution_info(), dict(id="com.rikka.app", name="Rikka", version=dev["version"]))


@unittest.skipUnless(sys.platform == "darwin", "uses macOS plutil")
class MacProfiles(unittest.TestCase):
    def profile(self, **overrides):
        here = Path(__file__).resolve().parent
        with tempfile.TemporaryDirectory() as tmp:
            plist = Path(tmp) / "Info.plist"
            shutil.copyfile(here.parent / "Info.plist", plist)
            subprocess.run(
                ["bash", here / "mac-profile.sh", plist],
                env={"PATH": os.defpath, **overrides}, check=True, capture_output=True,
            )
            info = plistlib.loads(plist.read_bytes())
            return info["CFBundleIdentifier"], info["CFBundleName"]

    def test_profiles_are_distinct(self):
        self.assertEqual(self.profile(), ("com.rikka.dev", "Rikka (dev)"))
        self.assertEqual(self.profile(RIKKA_MAC_PROFILE="test"), ("com.rikka.test", "Rikka (test)"))
        self.assertEqual(self.profile(RIKKA_UPDATE_REPO="example/app"), ("com.rikka.app", "Rikka"))
        with self.assertRaises(subprocess.CalledProcessError):
            self.profile(RIKKA_MAC_PROFILE="test", RIKKA_UPDATE_REPO="example/app")
        with self.assertRaises(subprocess.CalledProcessError):
            self.profile(RIKKA_MAC_PROFILE="app")
