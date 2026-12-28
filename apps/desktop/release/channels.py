"""Project complete GitHub releases onto two NSH feeds without any signing keys."""
import release_notes
import json
import os
import re
import subprocess
import tempfile
from pathlib import Path

BRANCH = "rikka-updates"
FILES = ("latest.json", "latest.json.sig")
PLATFORMS = {"macos-aarch64": "tar.gz", "macos-x86_64": "tar.gz", "windows-x86_64": "zip"}


def rank(tag):
    number = r"(0|[1-9][0-9]*)"
    match = re.fullmatch(r"v" + r"\.".join([number] * 3) + r"(?:-beta\." + number + ")?", tag)
    if not match:
        return None
    major, minor, patch, beta = match.groups()
    return int(major), int(minor), int(patch), beta is None, int(beta or 0)


def archives(version):
    names = {platform: f"Rikka-{version}-{platform}.{ext}" for platform, ext in PLATFORMS.items()}
    # Existing signed manifests cannot be changed retroactively.
    if version not in ("0.1.6-beta.1", "0.1.6-beta.2"):
        names["windows-x86_64-msi"] = f"Rikka-{version}-windows-x86_64.msi"
    return names


def required_archives(tag):
    paths = archives(tag[1:])
    # The first release predates Intel update archives. Its signed feed is immutable.
    if tag == "v0.1.6-beta.1":
        del paths["macos-x86_64"]
    return paths


def select(releases):
    latest = {}
    for release in releases:
        tag = release["tag_name"]
        order = rank(tag)
        if release["draft"] or not order:
            continue
        # Fail closed on mislabeled releases, including a beta promoted in place.
        if release["prerelease"] == order[3]:
            continue
        required = set(FILES) | set(required_archives(tag).values())
        uploaded = {a["name"] for a in release["assets"] if a["state"] == "uploaded" and a["size"]}
        if not required <= uploaded:
            continue
        for channel in (["beta"] if release["prerelease"] else ["stable", "beta"]):
            if channel not in latest or order > rank(latest[channel]):
                latest[channel] = tag
    return latest


def validate(repo, tag, body, mirror=None):
    data = json.loads(body)
    # Published Beta 1 and 2 manifests are immutable.
    expected_id = "dev.rikka.desktop" if tag in ("v0.1.6-beta.1", "v0.1.6-beta.2") else "com.rikka.app"
    if data["id"] != expected_id or data["version"] != tag[1:]:
        raise ValueError("Manifest identity or version differs from the release")
    mirror = (mirror or os.getenv("RIKKA_MIRROR_URL") or "").rstrip("/")
    for locale, spec in data.get("localizedNotes", {}).items():
        name = release_notes.filename(locale)
        urls = {f"https://github.com/{repo}/releases/download/{tag}/{name}"}
        if mirror:
            urls.add(f"{mirror}/{tag}/{name}")
        if locale not in release_notes.LOCALES or spec["url"] not in urls or not re.fullmatch("[a-f0-9]{64}", spec["sha256"]):
            raise ValueError("Invalid release notes metadata")
    for platform, name in required_archives(tag).items():
        asset = data["platforms"][platform]
        allowed = {f"https://github.com/{repo}/releases/download/{tag}/{name}"}
        if mirror:
            allowed.add(f"{mirror}/{tag}/{name}")
        if asset["url"] not in allowed or not re.fullmatch("[a-f0-9]{64}", asset["sha256"]) or asset["size"] <= 0:
            raise ValueError(f"Invalid asset for {platform}")


def gh(*args, payload=None):
    return subprocess.check_output(["gh", *args], input=payload, text=True)


def sync(repo):
    api = f"repos/{repo}"
    refs = json.loads(gh("api", f"{api}/git/matching-refs/heads/{BRANCH}"))
    parent = next((r["object"]["sha"] for r in refs if r["ref"] == f"refs/heads/{BRANCH}"), None)
    pages = json.loads(gh("api", "--paginate", "--slurp", f"{api}/releases?per_page=100"))
    selected = select(r for page in pages for r in page)
    print("Selected", selected)
    tree = []
    with tempfile.TemporaryDirectory() as root:
        for channel, tag in selected.items():
            path = Path(root, channel)
            gh("release", "download", tag, "--repo", repo, "-D", str(path),
               "-p", FILES[0], "-p", FILES[1])
            validate(repo, tag, (path / FILES[0]).read_bytes())
            locales = json.loads((path / FILES[0]).read_bytes()).get("localizedNotes", {})
            if locales:
                patterns = [arg for locale in locales for arg in ("-p", release_notes.filename(locale))]
                gh("release", "download", tag, "--repo", repo, "-D", str(path), *patterns)
                release_notes.verify(path)
            for name in FILES:
                tree.append(dict(path=f"{channel}/{name}", mode="100644", type="blob",
                                 content=(path / name).read_bytes().decode("utf-8")))
    # Serve a signed no-update response even before the first stable release.
    for channel in {"stable", "beta"} - selected.keys():
        for name in FILES:
            content = (Path(__file__).parent / "empty" / name).read_text()
            tree.append(dict(path=f"{channel}/{name}", mode="100644", type="blob", content=content))

    def write(path, method="POST", **data):
        return json.loads(gh("api", "-X", method, f"{api}/git/{path}", "--input", "-",
                             payload=json.dumps(data)))

    # Build an independent tree containing only signed metadata. A stale job
    # cannot overwrite a newer commit because the ref update is fast-forward.
    sha = write("trees", tree=tree)["sha"]
    if parent and json.loads(gh("api", f"{api}/git/commits/{parent}"))["tree"]["sha"] == sha:
        return
    commit = write("commits", message="Refresh Rikka update channels", tree=sha,
                   parents=[parent] if parent else [])
    if parent:
        write(f"refs/heads/{BRANCH}", "PATCH", sha=commit["sha"], force=False)
    else:
        write("refs", ref=f"refs/heads/{BRANCH}", sha=commit["sha"])


if __name__ == "__main__":
    sync(os.environ["GITHUB_REPOSITORY"])
