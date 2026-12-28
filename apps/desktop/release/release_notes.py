"""Build and verify immutable translated Markdown assets before publishing feeds."""
import hashlib
import json
import sys
from pathlib import Path

LOCALES = ("zh-Hans", "zh-Hant", "ja", "ko")
LIMIT = 64 * 1024


def read(path):
    data = path.read_bytes()
    if not 0 < len(data) <= LIMIT or not data.decode("utf-8").strip() or b"\0" in data:
        raise ValueError(f"Expected nonempty UTF-8 Markdown up to {LIMIT} bytes: {path}")
    return data


def filename(locale):
    return f"notes.{locale}.md"


def prepare(source, output, base):
    fields = {"notes": read(source).decode("utf-8")}
    translated = {}
    for locale in LOCALES:
        path = source.with_suffix(f".{locale}.md")
        if not path.exists():
            continue
        data = read(path)
        name = filename(locale)
        (output / name).write_bytes(data)
        translated[locale] = dict(url=f"{base}/{name}", sha256=hashlib.sha256(data).hexdigest())
    if translated:
        fields["localizedNotes"] = translated
    return fields


def verify(folder, require_all=False):
    manifest = json.loads((folder / "latest.json").read_bytes())
    files = manifest.get("localizedNotes", {})
    if require_all and set(files) != set(LOCALES):
        raise ValueError("Publication requires Simplified and Traditional Chinese, Japanese and Korean notes")
    names = set()
    for locale, spec in files.items():
        if locale not in LOCALES:
            raise ValueError("Unknown release notes language")
        name = filename(locale)
        if not spec["url"].endswith("/" + name) or hashlib.sha256(read(folder / name)).hexdigest() != spec["sha256"]:
            raise ValueError(f"Invalid translated notes: {name}")
        names.add(name)
    return names


if __name__ == "__main__":
    verify(Path(sys.argv[1]))
