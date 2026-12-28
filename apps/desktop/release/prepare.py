"""Prepare a local, signed GitHub Release directory. Never uploads anything."""
import argparse
import hashlib
import json
import os
import plistlib
import shutil
import subprocess
import tarfile
import tempfile
import zipfile
from pathlib import Path

import release_notes
from channels import archives, rank, validate


def distribution_info():
    desktop = Path(__file__).resolve().parents[1]
    # nsh.json is the developer launch target. Distributed updates use the
    # identity of the installer, including when preparing Windows assets.
    info = json.loads((desktop / "nsh.json").read_text())
    plist = plistlib.loads((desktop / "Info.plist").read_bytes())
    if plist["CFBundleIdentifier"] != "com.rikka.app":
        raise ValueError("Unexpected distribution ID")
    return dict(id=plist["CFBundleIdentifier"], name=plist["CFBundleName"], version=info["version"])


def return_capability(version, msi):
    """Verify the compiled MSI before promising support in the signed feed."""
    def rows(table):
        data = subprocess.check_output(["msiinfo", "export", msi, table], text=True)
        return [line.split("\t") for line in data.splitlines()[3:]]

    stable = "-" not in version
    expected = "NOT WIX_DOWNGRADE_DETECTED"
    if stable:
        expected += ' OR RIKKA_RETURN_STABLE = "1"'
    upgrades = [r[4] for r in rows("Upgrade") if r[-1] == "WIX_DOWNGRADE_DETECTED"]
    if (expected not in [r[0] for r in rows("LaunchCondition")]
            or upgrades != ["1" if stable else "2"]):
        raise ValueError("MSI downgrade policy differs from release channel")
    return {"returnToStable": {"protocol": 1, "schema": 2}} if stable else {}


def prepare(build, key, notes):
    repo = os.environ["RIKKA_UPDATE_REPO"]
    public = os.environ["RIKKA_UPDATE_PUBLIC_KEY"]
    mirror = (os.getenv("RIKKA_MIRROR_URL") or "").rstrip("/")
    info = distribution_info()
    version = info["version"]
    tag = "v" + version
    if not rank(tag):
        raise ValueError("Use X.Y.Z or X.Y.Z-beta.N")
    base = mirror or f"https://raw.githubusercontent.com/{repo}/rikka-updates"
    updater = dict(url=f"{base}/stable/latest.json", publicKey=public,
                   channels={"beta": f"{base}/beta/latest.json"})
    expected = {k: info[k] for k in ("id", "name", "version")}
    expected.update(updater)
    mac = {"macos-aarch64": build / "Rikka-Mac-arm64.tar.gz",
           "macos-x86_64": build / "Rikka-Mac-x86_64.tar.gz"}
    win = build / "Rikka-Windows-x64.zip"
    path = "nsh/assets/nsh-updater.json"
    for archive in mac.values():
        with tarfile.open(archive) as bundle:
            plist = plistlib.loads(bundle.extractfile("Rikka.app/Contents/Info.plist").read())
            if plist["CFBundleIdentifier"] != expected["id"]:
                raise ValueError(f"Unexpected bundle ID in {archive}")
            if json.load(bundle.extractfile(f"Rikka.app/Contents/Resources/{path}")) != expected:
                raise ValueError(f"Unexpected updater config in {archive}")
    with zipfile.ZipFile(win) as portable:
        if json.loads(portable.read(f"Rikka/{path}")) != expected:
            raise ValueError(f"Unexpected updater config in {win}")
    dest = build / tag
    if dest.exists():
        raise FileExistsError(dest)
    with tempfile.TemporaryDirectory(dir=build) as tmp:
        work = Path(tmp)
        output = work / "assets"
        output.mkdir()
        paths = archives(version)
        for platform, archive in mac.items():
            shutil.copyfile(archive, output / paths[platform])
        shutil.copyfile(build / "Rikka-Mac-universal.dmg", output / f"Rikka-{version}-macos-universal.dmg")
        msi = build / "Rikka-Windows-x64.msi"
        files = subprocess.check_output(["msiinfo", "export", msi, "File"], text=True)
        if "RikkaUpdate.exe" not in files:
            raise ValueError("MSI lacks its update worker")
        capability = return_capability(version, msi)
        shutil.copyfile(msi, output / paths["windows-x86_64-msi"])
        shutil.copyfile(win, output / paths["windows-x86_64"])
        platforms = {}
        for platform, name in paths.items():
            payload = (output / name).read_bytes()
            download_url = (
                f"{mirror}/{tag}/{name}"
                if mirror
                else f"https://github.com/{repo}/releases/download/{tag}/{name}"
            )
            platforms[platform] = dict(url=download_url,
                                       sha256=hashlib.sha256(payload).hexdigest(), size=len(payload))
        base = f"{mirror}/{tag}" if mirror else f"https://github.com/{repo}/releases/download/{tag}"
        fields = release_notes.prepare(notes, output, base)
        manifest = output / "latest.json"
        manifest.write_text(json.dumps(dict(id=info["id"], version=version,
                                           platforms=platforms, **capability, **fields), indent=2))
        validate(repo, tag, manifest.read_bytes(), mirror=mirror or None)
        # The NSH CLI accepts ZIP and tar.gz only. Use the same NSH library
        # to sign the complete manifest, including the Windows Installer entry.
        subprocess.run(["cargo", "run", "--locked", "-p", "nsh-app-rikka", "--example",
                        "sign-feed", "--", manifest, key], check=True,
                       cwd=Path(__file__).resolve().parents[3])
        output.rename(dest)
    print("Prepared", dest, "(pre-release)" if "-" in version else "(stable)")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("build", "key", "notes"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    prepare(args.build.resolve(), args.key.resolve(), args.notes.resolve())
