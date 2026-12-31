#!/usr/bin/env python3
"""Update Homebrew Cask, Scoop bucket, and Winget manifests for a stable release."""

import argparse
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def update_homebrew(version: str, dmg_sha: str) -> None:
    path = ROOT / "Casks" / "rikka.rb"
    text = path.read_text(encoding="utf-8")
    text = re.sub(r'version "[^"]+"', f'version "{version}"', text, count=1)
    text = re.sub(r'sha256 "[0-9a-fA-F]+"', f'sha256 "{dmg_sha.lower()}"', text, count=1)
    path.write_text(text, encoding="utf-8")


def update_scoop(version: str, zip_sha: str) -> None:
    path = ROOT / "bucket" / "rikka.json"
    data = json.loads(path.read_text(encoding="utf-8"))
    data["version"] = version
    data["architecture"]["64bit"]["url"] = (
        f"https://github.com/tsukiyolab/rikka/releases/download/v{version}/"
        f"Rikka-{version}-windows-x86_64.zip"
    )
    data["architecture"]["64bit"]["hash"] = zip_sha.lower()
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def update_winget(version: str, msi_sha: str) -> None:
    winget_dir = ROOT / "packaging" / "winget"
    for path in sorted(winget_dir.glob("tsukiyolab.Rikka*.yaml")):
        text = path.read_text(encoding="utf-8")
        text = re.sub(r"PackageVersion: .+", f"PackageVersion: {version}", text)
        text = re.sub(
            r"InstallerUrl: .+",
            f"InstallerUrl: https://github.com/tsukiyolab/rikka/releases/download/v{version}/"
            f"Rikka-{version}-windows-x86_64.msi",
            text,
        )
        text = re.sub(r"InstallerSha256: [0-9a-fA-F]+", f"InstallerSha256: {msi_sha.upper()}", text)
        text = re.sub(
            r"ReleaseNotesUrl: .+",
            f"ReleaseNotesUrl: https://github.com/tsukiyolab/rikka/releases/tag/v{version}",
            text,
        )
        path.write_text(text, encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="Stable version without leading v (e.g. 1.3.1)")
    parser.add_argument("--dmg-sha256", required=True)
    parser.add_argument("--msi-sha256", required=True)
    parser.add_argument("--zip-sha256", required=True)
    args = parser.parse_args()

    version = args.version.lstrip("v")
    if "-" in version:
        raise SystemExit(f"Refusing to update stable package manifests for pre-release {version}")

    update_homebrew(version, args.dmg_sha256)
    update_scoop(version, args.zip_sha256)
    update_winget(version, args.msi_sha256)
    print(f"Updated Homebrew, Scoop, and Winget manifests to v{version}")


if __name__ == "__main__":
    main()
