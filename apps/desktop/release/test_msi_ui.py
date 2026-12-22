"""Exercise the same native MSI database build as package-mac.sh."""
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from msi_ui import install_ui


@unittest.skipUnless(all(shutil.which(tool) for tool in ("wixl", "msiinfo", "msibuild")),
                     "requires msitools")
class InstallerTest(unittest.TestCase):
    def test_interactive_install_and_silent_mode(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            shutil.copy(Path(__file__).resolve().parents[1] / "windows.wxs", folder)
            (folder / "Rikka.exe").write_bytes(b"test application")
            (folder / "RikkaUpdate.exe").write_bytes(b"test worker")
            (folder / "LICENSE").write_bytes(b"test license")
            msi = folder / "setup.msi"
            subprocess.run(["wixl", "-D", "ProductVersion=0.1.10", "-D", "UpdateWorker=1", "-a", "x64",
                            "-o", msi, "windows.wxs"], cwd=tmp, check=True)
            install_ui(msi)

            def rows(name):
                lines = subprocess.check_output(["msiinfo", "export", msi, name]).decode()
                return [line.split("\t") for line in lines.splitlines()[3:]]

            self.assertIn("RikkaUpdate.exe", [r[2] for r in rows("File")])
            execute = {r[0]:int(r[2]) for r in rows("InstallExecuteSequence")}
            self.assertLess(execute["InstallInitialize"], execute["RemoveExistingProducts"])
            self.assertLess(execute["RemoveExistingProducts"], execute["ProcessComponents"])
            sequence = {name: (cond, int(n)) for name, cond, n in rows("InstallUISequence")}
            self.assertLess(sequence["CostFinalize"][1], sequence["Welcome"][1])
            self.assertLess(sequence["Welcome"][1], sequence["ExecuteAction"][1])
            self.assertEqual(sequence["Complete"][1], -1)
            for name in ("Welcome", "Complete"):
                self.assertEqual(sequence[name][0], "NOT Installed AND UILevel = 5")
            binaries = {r[0] for r in rows("Binary")}
            self.assertTrue({"DialogBmp", "BannerBmp"}.issubset(binaries))

            dialogs = {r[0] for r in rows("Dialog")}
            controls = {(r[0], r[1]): r for r in rows("Control")}
            for row in rows("Dialog"):
                for control in row[-3:]:
                    self.assertIn((row[0], control), controls)
            for row in controls.values():
                self.assertIn(row[0], dialogs)
                if row[10]:
                    self.assertIn((row[0], row[10]), controls)
                label = row[9]
                self.assertTrue(label.isascii(), f"non-ASCII MSI text: {label!r}")
                self.assertNotIn("{\\", label[1:], f"mid-string MSI style tag: {label!r}")
            self.assertEqual(controls["Location", "Path"][8], "INSTALLDIR")
            self.assertEqual(controls["Folders", "List"][2], "DirectoryList")
            events = rows("ControlEvent")
            for page, button, event, value, _, _ in events:
                self.assertIn((page, button), controls)
                if event in ("NewDialog", "SpawnDialog"):
                    self.assertIn(value, dialogs)
            self.assertIn(["Location", "Next", "SetTargetPath", "INSTALLDIR", "1", "1"], events)
            self.assertIn(["Complete", "Open", "DoAction", "LaunchRikka", "1", "1"], events)
            self.assertIn(["LaunchRikka", "210", "RikkaExe"], [r[:3] for r in rows("CustomAction")])
