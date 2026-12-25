"""Compare complete, matched JSONL runs. A missing trial is never a pass."""
from collections import Counter
import json
from pathlib import Path
import sys


def load(path):
    with Path(path).open(encoding="utf8") as stream:
        meta = json.loads(next(stream))
        rows = {}
        for line in stream:
            row = json.loads(line)
            key = row["id"], row["trial"]
            if key in rows or "error" in row:
                raise ValueError(f"Duplicate or failed trial in {path}: {key}")
            rows[key] = row
    if len(rows) != meta["trials"] or not rows:
        raise ValueError(f"Incomplete run in {path}")
    return meta, rows


def compare(left, right):
    before, a = load(left)
    after, b = load(right)
    if (any(before[k] != after[k] for k in ("model", "effort", "cli", "cases"))
            or before.get("windows", False) != after.get("windows", False) or a.keys() != b.keys()):
        raise ValueError("Require identical cases, trials, CLI, model and effort")
    for name, rows in [("baseline", a), ("candidate", b)]:
        clean = sum(r["clean"] for r in rows.values())
        solved = sum(r["solved"] for r in rows.values())
        print(f"{name:10} {clean}/{len(rows)} clean, {solved}/{len(rows)} solved")
        print("  Trials with each failure", dict(Counter(
            f for r in rows.values() for f in set(r["failures"]))))
    regressions = []
    for case in sorted({k[0] for k in a}):
        keys = [k for k in a if k[0] == case]
        scores = [[sum(rows[k][metric] for k in keys) for rows in (a, b)]
                  for metric in ("clean", "solved")]
        if any(x > y for x, y in scores):
            regressions.append(case)
        if any(x != y for x, y in scores):
            print(case, "clean", *scores[0], "solved", *scores[1])
    if regressions:
        print("Regressions", ", ".join(regressions))
    return int(bool(regressions))


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("Usage: python compare.py BASELINE.jsonl CANDIDATE.jsonl")
    sys.exit(compare(*sys.argv[1:]))
