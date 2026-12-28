"""Compare ordered, projected event traces. This module cannot grant training."""
import argparse
from collections import Counter
from difflib import SequenceMatcher
import json
from pathlib import Path


def identity(e):
    return (e["battle_id"], e.get("decision"), e.get("origin"), e.get("actor"),
            e.get("release"), e["cmd"], e.get("skill_id"),
            tuple((t.get("slot"), t.get("entity")) for t in e.get("targets", [])))


def leaves(value, prefix=""):
    if isinstance(value, dict) and value:
        for k, v in value.items():
            yield from leaves(v, f"{prefix}.{k}" if prefix else k)
    elif isinstance(value, list) and value:
        for i, v in enumerate(value):
            yield from leaves(v, f"{prefix}[{i}]")
    else:
        yield prefix, value


def compare(actual, prediction, *, injected=(), intervals=None, stop=None):
    """Injection keys are (source_line, field_path). stop is the first illegal line."""
    counts = Counter(dict(exact=0, different=0, missing=0, injected=0, unaligned=0,
                          inside=0, outside=0, excluded=0))
    issues, first, last = [], None, None
    intervals = intervals or {}
    actual_keys, predicted_keys = [list(map(identity, rows)) for rows in (actual, prediction)]
    matcher = SequenceMatcher(None, actual_keys, predicted_keys, autojunk=False)
    comparable = matched = 0

    def issue(i, j, name, path, a, b):
        nonlocal first
        counts[name] += 1
        detail = dict(line=actual[i]["source_line"] if i < len(actual) else None,
                      actual_index=i, predicted_index=j, status=name, field=path, actual=a, predicted=b)
        issues.append(detail)
        if first is None and name in ("different", "outside", "unaligned"):
            first = dict(detail, last_match=last, actual_prefix=actual[:i+1],
                         predicted_prefix=prediction[:j+1])

    for op, i0, i1, j0, j1 in matcher.get_opcodes():
        if op != "equal":
            for n in range(max(i1-i0, j1-j0)):
                i, j = min(i0+n, i1), min(j0+n, j1)
                if stop is not None and (i >= len(actual) or actual[i]["source_line"] >= stop):
                    counts["excluded"] += 1
                    continue
                issue(i, j, "unaligned", op, actual_keys[i] if i < i1 else None,
                      predicted_keys[j] if j < j1 else None)
            continue
        for i, j in zip(range(i0, i1), range(j0, j1)):
            e, p = actual[i], prediction[j]
            line = e["source_line"]
            if stop is not None and line >= stop:
                counts["excluded"] += 1
                continue
            left, right = dict(leaves(e)), dict(leaves(p))
            tested = failed = False
            for path in sorted(left.keys() | right.keys()):
                root = path.split(".")[0].split("[")[0]
                if root in ("source_line", "seq", "battle_id", "cmd", "actor", "skill_id",
                            "decision", "origin", "release", "missing_fields", "rule_trace"):
                    continue
                a, b = left.get(path), right.get(path)
                key = (line, path)
                if key in injected:
                    issue(i, j, "injected", path, a, b)
                elif a is None or (b is None and key not in intervals):
                    issue(i, j, "missing", path, a, b)
                elif key in intervals:
                    lo, hi = intervals[key]
                    issue(i, j, "inside" if lo <= a <= hi else "outside", path, a, [lo, hi])
                elif root not in ("kind", "direction") and not isinstance(a, (list, dict)):
                    tested = True
                    if a != b or type(a) is not type(b):
                        failed = True
                        issue(i, j, "different", path, a, b)
                    else:
                        counts["exact"] += 1
            if tested:
                comparable += 1
                if not failed:
                    matched += 1
                    last = p
    denominator = counts["exact"] + counts["different"]
    return dict(events=len(actual), comparable=comparable, matched_on_comparable_fields=matched,
                coverage=comparable / len(actual) if actual else None,
                field_match_rate=counts["exact"] / denominator if denominator else None,
                counts=dict(counts), first=first, issues=issues, stopped_at=stop)


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("actual", type=Path)
    cli.add_argument("prediction", type=Path)
    cli.add_argument("--stop", type=int)
    cli.add_argument("--replay", action="store_true",
                     help="compare nominal opponent damage from an engine replay")
    cli.add_argument("--injected", type=Path, help="JSON array of [line, path]")
    args = cli.parse_args()
    actual = json.loads(args.actual.read_text(encoding="utf8"))
    predicted = json.loads(args.prediction.read_text(encoding="utf8"))
    if args.replay:
        from .project import recorded_damage, simulated_damage
        actual = recorded_damage(actual)
        predicted = simulated_damage(predicted)
    result = compare(actual, predicted, stop=args.stop,
                     injected={tuple(x) for x in json.loads(args.injected.read_text())} if args.injected else ())
    print(json.dumps(result))
    raise SystemExit(1 if result["first"] else 0 if result["comparable"] else 2)
