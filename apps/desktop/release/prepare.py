"""Prepare a local, signed GitHub Release directory. Never uploads anything."""
import argparse
import json
import os
import shutil
import subprocess
import tarfile
import tempfile
import zipfile
from pathlib import Path

from channels import archives, rank, validate


def prepare(build, key, notes):
    repo = os.environ["RIKKA_UPDATE_REPO"]
    public = os.environ["RIKKA_UPDATE_PUBLIC_KEY"]
    info = json.loads(Path(__file__).resolve().parents[1].joinpath("nsh.json").read_text())
    version = info["version"]
    tag = "v" + version
    if not rank(tag):
        raise ValueError("Use X.Y.Z or X.Y.Z-beta.N")
    base = f"https://raw.githubusercontent.com/{repo}/rikka-updates"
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
        info["updater"] = updater
        (work / "nsh.json").write_text(json.dumps(info))
        output = work / "assets"
        output.mkdir()
        paths = archives(version)
        for platform, archive in mac.items():
            shutil.copyfile(archive, output / paths[platform])
        shutil.copyfile(build / "Rikka-Mac-universal.dmg", output / f"Rikka-{version}-macos-universal.dmg")
        shutil.copyfile(build / "Rikka-Windows-x64.msi", output / f"Rikka-{version}-windows-x86_64.msi")
        shutil.copyfile(win, output / paths["windows-x86_64"])
        subprocess.run(["nsh", "update-manifest", "--entry", work, "--out", output,
                        "--key", key, "--notes", notes, "--base-url",
                        f"https://github.com/{repo}/releases/download/{tag}",
                        *(output / name for name in paths.values())], check=True)
        validate(repo, tag, (output / "latest.json").read_bytes())
        output.rename(dest)
    print("Prepared", dest, "(pre-release)" if "-" in version else "(stable)")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("build", "key", "notes"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    prepare(args.build.resolve(), args.key.resolve(), args.notes.resolve())
