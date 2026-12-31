#!/usr/bin/env python3
"""Look up docs/DECISIONS.md (600 KB) without reading it.

  tools/decisions.py D45               the row, and which rows changed it
  tools/decisions.py consent webhook   titles of the rows with every word, title matches first
  tools/decisions.py crates/murmur-tls titles of the decisions cited under a path
  tools/decisions.py                   every title
"""
import os
import re
import signal
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOG = os.path.join(ROOT, "docs", "DECISIONS.md")
# Prose, so a hint: "amends D9 and D41; ..." in a row, or "superseded by D117" in the old row itself.
CHANGES = re.compile(r"\b(?:supersed|amend|retir|replac|revers|extend|mov|refin)(?:es|s|ing)\b((?:(?!builds on|follows|\bby\b|\. )[^;|])*)", re.I)
CHANGED_BY = re.compile(r"\b(?:superseded|amended|retired|replaced|reversed|extended|moved|refined)\b\W+by\W+(D\d+(?:(?:,| and|, and) D\d+)*)", re.I)


def number(d):
    return int(d[1:])


def parse(text):
    """{id: row}, {id: ids of the rows that say they changed it}"""
    rows = {m[1]: m[0] for m in re.finditer(r"^\| *(D\d+) *\|.*", text, re.M)}
    changed = {d: set() for d in rows}
    for d, row in rows.items():
        changed[d].update(re.findall(r"\bD\d+\b", " ".join(CHANGED_BY.findall(row))))
        for old in re.findall(r"\bD\d+\b", " ".join(CHANGES.findall(row))):
            if old in rows and number(old) < number(d):
                changed[old].add(d)
    return rows, {d: sorted(by - {d}, key=number) for d, by in changed.items()}


def title(row):
    """The question column, without its trailing "(date, branch, ticket ...)"."""
    return re.split(r" \((?=[^()]*20\d\d-\d\d)", row.split("|")[2].strip())[0]


def find(rows, words):
    words = [w.lower() for w in words]
    hits = [d for d, row in rows.items() if all(w in row.lower() for w in words)]
    return sorted(hits, key=lambda d: not all(w in title(rows[d]).lower() for w in words))


def self_check():
    rows, changed = parse(
        "| # | Question | Default | Why |\n|---|---|---|---|\n"
        "| D1 | Guard | on; retired by D4 | x |\n| D2 | Keys | paste | x |\n"
        "| D3 | No guard (owner 2026-01-02, `feat/x`; **supersedes** D1 and part of D2; **builds on** D4) | off | guard |\n"
        "| D4 | Colour | Paste guard, amends D3 | x |\n")
    assert changed == {"D1": ["D3", "D4"], "D2": ["D3"], "D3": ["D4"], "D4": []}, changed
    assert title(rows["D3"]) == "No guard"
    assert find(rows, ["guard"]) == ["D1", "D3", "D4"] and find(rows, ["GUARD", "paste"]) == ["D4"]
    print("ok")


def main(args):
    if args == ["--self-check"]:
        return self_check()
    with open(LOG, encoding="utf-8") as f:
        rows, changed = parse(f.read())
    if len(args) == 1 and re.fullmatch(r"[Dd]\d+", args[0]):
        d = args[0].upper()
        if d not in rows:
            sys.exit(f"no {d}")
        print(rows[d])
        for by in changed[d]:
            print(f"changed by (hint): {by} {title(rows.get(by, '|||'))}")
        return
    if len(args) == 1 and os.path.exists(args[0]):
        git = subprocess.run(["git", "-C", ROOT, "grep", "-howE", "D[0-9]+", "--", os.path.abspath(args[0])], capture_output=True, text=True)
        if git.returncode > 1:  # 1 is "nothing found"
            sys.exit(git.stderr.strip())
        cited = set(git.stdout.split())
        hits = [d for d in rows if d in cited]
    else:
        hits = find(rows, args)
    for d in hits:
        print(d, title(rows[d]) + (f" [changed by {', '.join(changed[d])}]" if changed[d] else ""))
    if not hits:
        sys.exit("no decision matches")


if hasattr(signal, "SIGPIPE"):  # `| head -1` ends quietly; Windows has no SIGPIPE
    signal.signal(signal.SIGPIPE, signal.SIG_DFL)
main(sys.argv[1:])
