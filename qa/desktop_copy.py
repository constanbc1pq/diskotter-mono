"""Check English and Simplified Chinese messages. Optionally export a review CSV."""
import argparse
import csv
import json
import plistlib
import re
from pathlib import Path

DESKTOP = Path(__file__).resolve().parents[1] / "apps/desktop"


def collect(app):
    rows = {}

    def add(key, pair):
        if key in rows or len(pair) != 2 or not all(s.strip() for s in pair):
            raise ValueError(f"Duplicate or missing translation: {key}")
        slots = [sorted(re.findall(r"\{\d+\}", text)) for text in pair]
        if slots[0] != slots[1]:
            raise ValueError(f"Inconsistent placeholders: {key}")
        rows[key] = pair

    ui = DESKTOP / "ui"
    raw = (ui / "strings.js").read_text()
    body = raw.split("Object.freeze({", 1)[1].rsplit("})", 1)[0]
    for key, pair in json.loads("{" + body.rstrip().rstrip(",") + "}", object_pairs_hook=list):
        add(key, pair)
    html = (ui / "index.html").read_text()
    required = set(re.findall(r'data-(?:i18n|placeholder|aria-label)="([^"]+)"', html))
    for path in ["i18n.js", "main.js", "mac.js", "history.js"]:
        required.update(re.findall(r"\b(?:tr|message)\('([^']+)'(?=\s*[,)])", (ui / path).read_text()))
    if required - rows.keys():
        raise ValueError(f"Untranslated messages: {sorted(required - rows.keys())}")

    native = (DESKTOP / "src/language.rs").read_text()
    for key, en, zh in re.findall(r'^\s*(\w+):\s*"([^"]+)",\s*"([^"]+)";', native, re.M):
        add("native." + key, [en, zh])
    for en, zh in re.findall(r'label\("([^"]+)",\s*"([^"]+)"\)', native):
        add("menu." + en.replace(" ", "_").lower(), [en, zh])
    zh, en = re.search(r'\.set_title\(if chinese \{\s*"([^"]+)"\s*\} else \{\s*"([^"]+)"', native).groups()
    add("native.title", [en, zh])
    if app:
        resources = app / "Contents/Resources"
        en, zh = [plistlib.loads((resources / (loc + ".lproj") / "InfoPlist.strings").read_bytes())
                  for loc in ("en", "zh-Hans")]
        if not en or en.keys() != zh.keys():
            raise ValueError("Inconsistent macOS purpose strings")
        for key in en:
            add("macOS." + key, [en[key], zh[key]])
    return rows


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", type=Path, help="Include the built app's macOS purpose strings")
    parser.add_argument("--csv", type=Path, help="Write bilingual copy for review")
    args = parser.parse_args()
    copy = collect(args.app)
    if args.csv:
        with args.csv.open("w", encoding="utf-8-sig", newline="") as target:
            writer = csv.writer(target)
            writer.writerow(["Key", "English", "简体中文"])
            writer.writerows([key, *pair] for key, pair in copy.items())
    print(f"Checked {len(copy)} bilingual entries")
