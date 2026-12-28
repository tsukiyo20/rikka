"""Advance the shared Rikka Beta/Stable build sequence or check a CI merge."""
import argparse
import json
import plistlib
import re
import subprocess
import tomllib
from pathlib import Path

from channels import rank

ROOT = Path(__file__).resolve().parents[3]
APP = Path("apps/desktop")


def next_build(previous, version):
    old, new = rank("v" + previous["version"]), rank("v" + version)
    if not old or not new or new < old or max(new[:2]) > 255:
        raise ValueError("Expected a non-decreasing release version within MSI limits")
    build = previous["build"]
    if type(build) is not int or not 1 <= build <= 65535:
        raise ValueError("Invalid previous build")
    if new == old:
        return build
    if build == 65535:
        raise ValueError("MSI build number exhausted")
    return 10047 if build == 46 else build + 1


def workspace_names(root, version):
    workspace = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]
    shared = workspace["package"]
    if shared.get("version") != version or shared.get("publish") is not False:
        raise ValueError("Expected the release version and publish = false in workspace.package")
    names = set()
    for member in workspace["members"]:
        manifest = root / member / "Cargo.toml"
        package = tomllib.loads(manifest.read_text())["package"]
        for field in ("version", "publish"):
            if package.get(field) != {"workspace": True}:
                raise ValueError(f"{manifest} must inherit {field}")
        names.add(package["name"])
    return names


def validate(root, previous):
    app = root / APP
    info = json.loads((app / "nsh.json").read_text())
    version, build = info["version"], info["build"]
    expected = next_build(previous, version)
    if type(build) is not int or build != expected:
        raise ValueError(f"Expected build {expected} for {version}")
    plist = plistlib.loads((app / "Info.plist").read_bytes())
    if (plist["CFBundleVersion"], plist["CFBundleShortVersionString"]) != (str(build), version.split("-")[0]):
        raise ValueError("Info.plist and nsh.json differ")
    names = workspace_names(root, version)
    packages = tomllib.loads((root / "Cargo.lock").read_text())["package"]
    for name in names:
        versions = [p["version"] for p in packages if p["name"] == name and "source" not in p]
        if versions != [version]:
            raise ValueError(f"Wrong or missing local version for {name} in Cargo.lock")
    return info


def bump(root, version):
    app = root / APP
    path = app / "nsh.json"
    old = json.loads(path.read_text())
    validate(root, old)
    build = next_build(old, version)
    if old["version"] == version:
        return build
    changes = {path: json.dumps(dict(old, version=version, build=build), indent=2) + "\n"}
    manifest = root / "Cargo.toml"
    before = f'version = "{old["version"]}"'
    after = f'version = "{version}"'
    header, section = manifest.read_text().split("[workspace.package]", 1)
    changes[manifest] = header + "[workspace.package]" + section.replace(before, after, 1)
    if tomllib.loads(changes[manifest])["workspace"]["package"]["version"] != version:
        raise ValueError("Unable to update workspace.package.version")
    lock = root / "Cargo.lock"
    entries = lock.read_text().split("[[package]]")
    names = workspace_names(root, old["version"])
    prefixes = tuple(f'\nname = "{name}"\n{before}\n' for name in names)
    updated = 0
    for i, entry in enumerate(entries[1:], 1):
        if entry.startswith(prefixes) and "\nsource =" not in entry:
            entries[i] = entry.replace(before, after, 1)
            updated += 1
    if updated != len(names):
        raise ValueError("Unable to update all workspace packages in Cargo.lock")
    changes[lock] = "[[package]]".join(entries)
    plist = app / "Info.plist"
    body = plist.read_text()
    for key, value in (("CFBundleVersion", str(build)), ("CFBundleShortVersionString", version.split("-")[0])):
        body, count = re.subn(f"<key>{key}</key>\\s*<string>[^<]*</string>",
                              f"<key>{key}</key><string>{value}</string>", body)
        if count != 1:
            raise ValueError(f"Missing or duplicated {key}")
    changes[plist] = body
    for file, text in changes.items():
        file.write_text(text)
    validate(root, old)
    return build


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--version")
    args = parser.parse_args()
    if args.check:
        # The first parent of GitHub's pull_request merge commit is the base.
        base = subprocess.check_output(["git", "show", "HEAD^1:apps/desktop/nsh.json"], cwd=ROOT)
        info = validate(ROOT, json.loads(base))
        print(f"Verified {info['version']} (Build {info['build']})")
    else:
        print(f"{args.version} (Build {bump(ROOT, args.version)})")
