#!/usr/bin/env python3
"""Update the Homebrew Cask manifest for a stable release."""

import argparse
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def update_homebrew(version: str, dmg_sha: str) -> None:
    path = ROOT / "Casks" / "rikka.rb"
    text = path.read_text(encoding="utf-8")
    text = re.sub(r'version "[^"]+"', f'version "{version}"', text, count=1)
    text = re.sub(r'sha256 "[0-9a-fA-F]+"', f'sha256 "{dmg_sha.lower()}"', text, count=1)
    path.write_text(text, encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--version", required=True, help="Stable version without leading v (e.g. 1.3.1)"
    )
    parser.add_argument("--dmg-sha256", required=True)
    args = parser.parse_args()

    version = args.version.lstrip("v")
    if "-" in version:
        raise SystemExit(
            f"Refusing to update stable Homebrew Cask for pre-release {version}"
        )

    update_homebrew(version, args.dmg_sha256)
    print(f"Updated Homebrew Cask to v{version}")


if __name__ == "__main__":
    main()
