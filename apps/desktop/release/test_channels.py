import hashlib
import json
import unittest
from unittest.mock import patch

import channels


def release(version, pre=False, draft=False):
    names = [*channels.FILES, *channels.archives(version).values()]
    return dict(tag_name="v"+version, prerelease=pre, draft=draft,
                assets=[dict(name=n, state="uploaded", size=42) for n in names])


class Channels(unittest.TestCase):
    def test_order(self):
        items = [release("1.0.1-beta.10", True), release("1.0.0"), release("1.0.1-beta.2", True)]
        self.assertEqual(channels.select(items), {"stable": "v1.0.0", "beta": "v1.0.1-beta.10"})
        items.append(release("1.0.1"))
        self.assertEqual(channels.select(items), {"stable": "v1.0.1", "beta": "v1.0.1"})

    def test_intel_required_after_first_beta(self):
        first = release("0.1.6-beta.1", True)
        new = release("0.1.6-beta.2", True)
        for item in (first, new):
            item["assets"] = [a for a in item["assets"] if "macos-x86_64" not in a["name"]]
        self.assertEqual(channels.select([new, first]), {"beta": first["tag_name"]})

    def test_installer_required_after_beta_two(self):
        old = release("0.1.6-beta.2", True)
        new = release("0.1.6-beta.3", True)
        self.assertEqual(channels.select([old, new]), {"beta":new["tag_name"]})
        new["assets"] = [a for a in new["assets"] if not a["name"].endswith(".msi")]
        self.assertEqual(channels.select([old, new]), {"beta":old["tag_name"]})

    def test_fail_closed(self):
        missing = release("2.0.0")
        missing["assets"].pop()
        self.assertEqual(channels.select([missing, release("1.0.0", draft=True),
                         release("1.0.1-beta.1"), release("2.0.1", True), release("dev")]), {})
        self.assertEqual(channels.select([release("1.0.0-beta.1", True)]), {"beta": "v1.0.0-beta.1"})

    def test_before_first_release(self):
        trees = []

        def fake(*args, payload=None):
            if not payload:
                return "[]"
            obj = json.loads(payload)
            if isinstance(obj.get("tree"), list):
                trees.extend(obj["tree"])
            return '{"sha":"new"}'

        with patch.object(channels, "gh", fake):
            channels.sync("a/b")
        self.assertEqual(len(trees), 4)
        for entry in trees:
            if entry["path"].endswith(".json"):
                self.assertEqual(json.loads(entry["content"])["platforms"], {})

    def test_sync(self):
        writes = []

        def fake(*args, payload=None):
            if args[0] == "release":
                tag = args[2]
                dest = channels.Path(args[args.index("-D")+1])
                if "notes.ja.md" in args:
                    (dest / "notes.ja.md").write_bytes("改善".encode())
                    return ""
                dest.mkdir()
                platforms = {p: dict(url=f"https://github.com/a/b/releases/download/{tag}/{n}",
                                     sha256="a"*64, size=42)
                             for p, n in channels.archives(tag[1:]).items()}
                data = dict(id="com.rikka.app", version=tag[1:], platforms=platforms)
                if "-beta." in tag:
                    data["localizedNotes"] = {"ja": {
                        "url": f"https://github.com/a/b/releases/download/{tag}/notes.ja.md",
                        "sha256": hashlib.sha256("改善".encode()).hexdigest()}}
                (dest / "latest.json").write_text(json.dumps(data))
                (dest / "latest.json.sig").write_text("signature")
            elif payload:
                writes.append(json.loads(payload))
                return '{"sha":"new"}'
            elif "--paginate" in args:
                return json.dumps([[release("1.1.0-beta.1", True)], [release("1.0.0")]])
            else:
                return "[]"

        with patch.object(channels, "gh", fake):
            channels.sync("a/b")
        self.assertEqual(len(writes), 3)
        self.assertEqual({e["path"] for e in writes[0]["tree"]},
                         {f"{c}/{f}" for c in ("stable", "beta") for f in channels.FILES})
        self.assertEqual(writes[-1], dict(ref="refs/heads/rikka-updates", sha="new"))

    def test_validate_accepts_mirror_urls_and_rejects_unknown_hosts(self):
        tag = "v1.0.6"
        mirror = "https://dl-rikka.tsukiyooo.com"
        platforms = {p: dict(url=f"{mirror}/{tag}/{n}", sha256="b" * 64, size=100)
                     for p, n in channels.archives("1.0.6").items()}
        body = json.dumps(dict(id="com.rikka.app", version="1.0.6", platforms=platforms)).encode()
        channels.validate("tsukiyolab/rikka", tag, body, mirror=mirror)
        with patch.dict(channels.os.environ, {"RIKKA_MIRROR_URL": ""}):
            with self.assertRaises(ValueError):
                channels.validate("tsukiyolab/rikka", tag, body, mirror=None)
        with self.assertRaises(ValueError):
            channels.validate("tsukiyolab/rikka", tag, body, mirror="https://evil.example")
