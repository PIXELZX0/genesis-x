#!/usr/bin/env python3
"""Lists string keys the Android app uses that no table has.

Shared keys live in ios/GXKit/.../strings/<lang>.json; Android-only ones (android.*)
in android/app/src/main/assets/strings-android/<lang>.json. Run from the repo root.
"""
import json, pathlib, re, sys

root = pathlib.Path(__file__).resolve().parents[2]
shared = root / "ios/GXKit/Sources/GXKit/Resources/strings"
own = root / "android/app/src/main/assets/strings-android"
src = root / "android/app/src/main/java"

def table(lang):
    d = json.loads((shared / f"{lang}.json").read_text())
    p = own / f"{lang}.json"
    if p.exists():
        d.update(json.loads(p.read_text()))
    return d

used = {}
pat = re.compile(r'\b(?:t|L\.t|L\.n|io\.genesisx\.app\.core\.t)\(\s*"([a-zA-Z][\w.]*)"')
for f in src.rglob("*.kt"):
    for m in pat.finditer(f.read_text()):
        used.setdefault(m.group(1), f.relative_to(root))

# Keys chosen in an expression, such as t(if (x) "a.b" else "a.c"): any dotted
# literal on a line that translates, whose first part names a table namespace.
spaces = {k.split(".")[0] for k in table("en")}
lit = re.compile(r'"([a-z][a-zA-Z]*(?:\.[a-zA-Z0-9_]+)+)"')
for f in src.rglob("*.kt"):
    for line in f.read_text().splitlines():
        if not re.search(r'\b(?:t|L\.t|L\.n|L\.tr)\(', line):
            continue
        for m in lit.finditer(line):
            k = m.group(1)
            if k.split(".")[0] in spaces and not k.endswith(".json"):
                # L.tr("a.b", value) looks up "a.b.<value>": the prefix is what must exist.
                if re.search(r'\btr\(\s*' + re.escape(m.group(0)), line) and any(x.startswith(k + ".") for x in table("en")):
                    continue
                used.setdefault(k, f.relative_to(root))

bad = 0
for lang in ("en", "ko"):
    d = table(lang)
    for k, f in sorted(used.items()):
        if k in d or f"{k}.one" in d or f"{k}.other" in d:
            continue
        print(f"{lang}: {k}  ({f})")
        bad += 1
# Android keys in one language but not the other.
for a, b in (("en", "ko"), ("ko", "en")):
    pa = own / f"{a}.json"; pb = own / f"{b}.json"
    if pa.exists() and pb.exists():
        for k in sorted(set(json.loads(pa.read_text())) - set(json.loads(pb.read_text()))):
            print(f"{b}: {k} missing (in {a})"); bad += 1
sys.exit(1 if bad else 0)
