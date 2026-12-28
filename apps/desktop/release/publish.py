"""Publish only after GitHub confirms every draft asset matches the local build."""
import hashlib
import json
import os
from pathlib import Path
import sys

import release_notes
from channels import FILES, archives, gh, rank, validate


def verify(release, tag, commit, assets):
    if (release["tag_name"] != tag or not release["draft"]
            or release["target_commitish"] != commit
            or release["prerelease"] != ("-beta." in tag)):
        raise ValueError("Release identity or channel mismatch")
    remaining = set(assets)
    for item in release["assets"]:
        name = item["name"]
        remaining.remove(name)
        data = assets[name].read_bytes()
        if (not data or item["state"] != "uploaded" or item["size"] != len(data)
                or item["digest"] != "sha256:" + hashlib.sha256(data).hexdigest()):
            raise ValueError(f"Invalid upload: {name}")
    if remaining:
        raise ValueError(f"Missing uploads: {sorted(remaining)}")


def publish(root, notes):
    repo = os.environ["GITHUB_REPOSITORY"]
    commit = os.environ["GITHUB_SHA"]
    version = json.loads(Path("apps/desktop/nsh.json").read_text())["version"]
    tag = "v" + version
    if not rank(tag) or not notes.read_text().strip():
        raise ValueError("Invalid version or empty release notes")
    folder = root / tag
    validate(repo, tag, (folder / "latest.json").read_bytes())
    if json.loads((folder / "latest.json").read_bytes())["notes"] != release_notes.read(notes).decode():
        raise ValueError("English GitHub notes differ from the prepared feed")
    names = {*release_notes.verify(folder, require_all=True), *FILES, *archives(version).values(), f"Rikka-{version}-macos-universal.dmg"}
    assets = {p.name: p for p in folder.iterdir()}
    if names != set(assets):
        raise ValueError("Unexpected package contents")
    if gh("api", f"repos/{repo}/commits/main", "--jq", ".sha").strip() != commit:
        raise ValueError("main has advanced during packaging")
    # Reject existing tags, including an older release that was deleted.
    refs = json.loads(gh("api", f"repos/{repo}/git/matching-refs/tags/{tag}"))
    releases = json.loads(gh("api", "--paginate", "--slurp", f"repos/{repo}/releases?per_page=100"))
    if (any(r["ref"] == f"refs/tags/{tag}" for r in refs)
            or any(r["tag_name"] == tag for page in releases for r in page)):
        raise ValueError("Version already exists")
    beta = ["--prerelease"] if "-beta." in tag else []
    title = "Rikka " + version.replace("-beta.", " Beta ")
    gh("release", "create", tag, "--draft", *beta, "--target", commit,
       "--title", title, "--notes-file", str(notes), *map(str, assets.values()))
    release = json.loads(gh("release", "view", tag, "--json", "apiUrl"))
    verify(json.loads(gh("api", release["apiUrl"])), tag, commit, assets)
    print(gh("release", "edit", tag, "--draft=false", *beta))


if __name__ == "__main__":
    publish(*map(Path, sys.argv[1:]))
