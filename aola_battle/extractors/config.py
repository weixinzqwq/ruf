"""Read the 20261210 decompiled PMDataList without executing ActionScript."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re

COLUMNS = json.loads((Path(__file__).resolve().parents[1] / "data/normalized/columns.json").read_text())
TABLE = re.compile(r"public static const (\w+):Object")
ENTRY = re.compile(r'"([^"]+)"\s*:\s*new (PMSkill|PMData)\((.*)\),?$', re.S)


def records(lines):
    group = ""
    pending = ""
    start = 0
    for n, text in enumerate(lines, 1):
        line = text.strip()
        if not line:
            continue
        header = TABLE.match(line)
        if pending and not line.startswith(","):
            yield start, group, pending
            pending = ""
        if header:
            group = header[1]
        elif re.fullmatch(r"pm(?:SkillMap1?|DataMap[0-3]?)", group) and line != "};":
            if not pending:
                start = n
            pending += line
    if pending:
        yield start, group, pending


def convert(group, text):
    entry = ENTRY.fullmatch(text)
    if not entry:
        raise ValueError("malformed constructor")
    kind = "skill" if group.startswith("pmSkill") else "pet"
    if entry[2] != {"skill": "PMSkill", "pet": "PMData"}[kind]:
        raise ValueError("wrong table")
    raw = json.loads("[" + entry[3] + "]")
    if not raw or str(raw[0]) != entry[1]:
        raise ValueError("key mismatch")
    values = {}
    for key, index in COLUMNS[kind].items():
        v = raw[index] if index < len(raw) else None
        values[key] = int(v) if isinstance(v, str) and re.fullmatch(r"-?\d+", v) else v
    if kind == "skill":
        flag = values["skillType"]
        values["isPassiveSkill"] = None if flag in (None, "") else flag == -1
    return kind, raw, values


def extract(lines, output=None):
    seen, counts, issues = {}, Counter(), []
    for line, table, text in records(lines):
        counts["input"] += 1
        source = dict(line=line, table=table)
        try:
            kind, raw, values = convert(table, text)
        except ValueError as exc:
            counts["failed"] += 1
            issues.append(dict(**source, error=str(exc)))
            continue
        key = kind, values["id"]
        if key in seen:
            first, prior = seen[key]
            reason = "duplicate" if prior == raw else "conflict"
            counts[reason] += 1
            issues.append(dict(**source, error=reason, first=first, id=values["id"]))
        else:
            reason = "unique"
            seen[key] = line, raw
            counts[kind] += 1
        if output is not None:
            output.write(json.dumps(dict(**source, kind=kind, status=reason, raw=raw,
                                         values=values), ensure_ascii=False) + "\n")
    return dict(counts=dict(counts), issues=issues)


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("source", type=Path)
    cli.add_argument("--output", type=Path, help="private JSONL export, outside repository")
    args = cli.parse_args()
    with args.source.open(encoding="utf-8-sig") as src:
        if args.output:
            with args.output.open("x", encoding="utf8") as out:
                report = extract(src, out)
        else:
            report = extract(src)
    print(json.dumps(report))
    raise SystemExit(bool(report["counts"].get("failed") or not report["counts"]))
