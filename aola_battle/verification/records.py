"""Read local, decoded JSONL. Only the allow-listed excerpts may be published."""
import argparse
from copy import deepcopy
import json
from pathlib import Path

OPEN = {"2303", "2304", "2401"}
END = {"2404", "2309"}
PANEL = "r lv ea0 ea1 ea2 ea3 ea4 ea5 bal t t1 st st2 c0 s0 hdv".split()
KINDS = {"2411": "release", "2413": "switch", "2417": "snapshot",
         "2422": "refresh", "2423": "refresh", "2426": "refresh",
         "2432": "snapshot", "2437": "snapshot", "2405": "ack", "2402": "decision",
         **dict.fromkeys(OPEN, "opening"), **dict.fromkeys(END, "end")}


class History:
    """Per viewer, keep only received fields with their last source line."""
    def __init__(self):
        self.battle = None
        self.line = 0
        self.entities = {}

    def apply(self, event):
        if event["battle_id"] != self.battle:
            self.__init__()
            self.battle = event["battle_id"]
        if event["source_line"] < self.line:
            raise ValueError("out-of-order update")
        self.line = event["source_line"]
        for update in event["observed_fields"]:
            if update["entity"] is None:
                continue
            seen = self.entities.setdefault(update["entity"], {})
            fields = update["fields"]
            if "skills" in fields:
                for key in list(seen):
                    if key.startswith(("pp:", "cd:")) and int(key.split(":")[1]) not in fields["skills"]:
                        del seen[key]
            seen.update({k: (deepcopy(v), self.line) for k, v in fields.items()})

    def snapshot(self, entity):
        return deepcopy(self.entities.get(entity, {}))


def resistance(row):
    p = row["param"]
    if row["cmd"] == "54_22" and row["direction"] == "send" and p.get("handler") == "TP230818":
        return {0: 0, 3: 20, 4: 50, 5: 80}.get(p.get("ddr"))


def double_edge(fields):
    return ("summonerBuffId_1:11" in (fields.get("st") or "").split(",")
            or "Summoner_1" in (fields.get("st2") or "").split(","))


def _numbers(value):
    return [] if value is None or value == "" else [int(x) for x in str(value).split(",")]


def decode(row, line, battle, seq, aliases):
    cmd, p = str(row["cmd"]), row["param"]
    kind = "sent" if row["direction"] == "send" else KINDS.get(cmd, "unknown")
    event = dict(battle_id=battle, seq=seq, source_line=line, cmd=cmd, kind=kind,
                 actor=None, targets=[], skill_id=p.get("id") if cmd == "2411" else None,
                 segments=[], observed_fields=[], missing_fields=[], decision=None,
                 turn=p.get("turn"), direction=row["direction"], local_only=p)
    if kind == "sent":
        event["instruction"] = {k: p[k] for k in ("turn", "skillId", "itemId", "tarSId") if k in p}
        return event

    def read(view, raw, role):
        panel = raw.get("pmSView", raw)
        owner = panel.get("m", view.get("pmmId"))
        uid = panel.get("uqi")
        entity = None
        if owner is not None and uid not in (0, None, ""):
            entity = aliases.setdefault((owner, uid), f"p{len(aliases)+1}")
        else:
            event["missing_fields"].append("owner/uqi")
        fields = {k: panel[k] for k in PANEL if k in panel}
        if isinstance(raw.get("skills"), list):
            fields["skills"] = []
            for skill in raw["skills"]:
                sid = int(skill["id"])
                fields["skills"].append(sid)
                for key in ("pp", "cd"):
                    if key in skill:
                        fields[f"{key}:{sid}"] = skill[key]
        if "sks" in raw:
            fields["sks"] = raw["sks"]
        event["observed_fields"].append(dict(entity=entity, role=role, fields=fields,
            slot=view.get("slotId") if role in ("active", "old") else None))
        return entity

    def view_pets(view):
        if view.get("oldPM"):
            read(view, view["oldPM"], "old")
        role = "roster" if cmd in ("2303", "2304") else "active"
        return [read(view, pet, role) for pet in view.get("pmList", [])]

    actors = view_pets(p.get("battleView") or {})
    if len(actors) == 1:
        event["actor"] = actors[0]
    for target in p.get("pmmList") or p.get("b") or []:
        view = target.get("battleView") or {}
        pets = view_pets(view)
        for pet in target.get("pmInBagList") or []:
            read(view, pet, "bench")
        if cmd in ("2303", "2304"):
            continue
        entity = pets[0] if len(pets) == 1 else None
        event["targets"].append(dict(entity=entity, slot=view.get("slotId")))
        types, changes = _numbers(target.get("hpType")), _numbers(target.get("hpIncList"))
        if len(types) != len(changes):
            event["missing_fields"].append(f"target {len(event['targets'])}: unequal segment counts")
        if entity is None:
            event["missing_fields"].append("target")
        event["segments"].append(dict(entity=entity, hpType=types if "hpType" in target else None,
            hpIncList=changes if "hpIncList" in target else None, hpInc=target.get("hpInc")))
    if cmd == "2411":
        for key in ("actor", "targets", "skill_id"):
            if not event[key]:
                event["missing_fields"].append(key)
        event["result_desc"] = p.get("desc")
    return event


def parse(lines, alias):
    """One local session per file. Retain line order, including equal timestamps."""
    battles, failures = [], []
    current = None
    video = False
    skipped = 0
    for line, raw in enumerate(lines, 1):
        try:
            row = json.loads(raw)
            cmd = str(row["cmd"])
            if cmd == "Video_1":
                video = True
            if cmd in OPEN and (not current or cmd == "2303" or cmd == "2401" and active):
                current = dict(id=f"{alias}-{len(battles)+1}", version=None, video=video,
                               pvp=None, start=line, end=None, events=[], gaps=[])
                battles.append(current)
                aliases, active = {}, False
                video = False
            if not current:
                skipped += 1
                continue
            if cmd == "2401":
                active = True
                current["pvp"] = row["param"].get("pvp")
            events = current["events"]
            events.append(decode(row, line, current["id"], len(events)+1, aliases))
            if cmd in END:
                current["end"] = line
                current = None
        except (ValueError, TypeError, KeyError, AttributeError):
            failures.append(line)
            if current:
                current["gaps"].append(line)
    return dict(battles=battles, failures=failures, skipped=skipped)


def load(path, alias):
    with path.open(encoding="utf-8-sig") as stream:
        result = parse(stream, alias)
    audit = path.with_name(path.name.replace("aola-recv-", "aola-audit-"))
    result["audit"] = None
    if audit != path and audit.exists():
        rows = audit.read_text(encoding="utf-8-sig").splitlines()
        end = json.loads(rows[-1]) if rows else {}
        result["audit"] = {k: end.get(k) for k in ("event", "writtenRows", "gaps", "droppedLogRows", "droppedChunks")}
        total = result["skipped"] + len(result["failures"]) + sum(len(b["events"]) for b in result["battles"])
        if (end.get("event") != "end" or end.get("writtenRows") != total
                or any(end.get(k) != 0 for k in ("gaps", "droppedLogRows", "droppedChunks"))):
            for battle in result["battles"]:
                battle["gaps"].append("audit: interval unknown")
    return result


def before_actions(events):
    """Take inputs before applying the current packet. No result fields in inputs."""
    history = History()
    for e in events:
        if e["battle_id"] != history.battle:
            history = History()
        if e["cmd"] == "2411":
            entities = [e["actor"]] + [t["entity"] for t in e["targets"]]
            yield e["source_line"], {p: history.snapshot(p) for p in entities if p is not None}
        history.apply(e)


def excerpt(events, alias):
    """Project named regression windows only. Do not export complete rosters."""
    lines = {"A": [26, 34, 35, 36, 40], "BC": range(38, 49),
             "R11": [26, 29, 31, 38, 46, 47, 48, 54, 55, 57, 58, 60, 69, 70]}[alias]
    names = {"BC": {5672: "B", 5673: "B", 5512: "C"},
             "R11": {5939: "X", 6012: "W", 6006: "L", 5044: "Y"}}
    remap = {}
    result = []
    for e in events:
        if e["source_line"] not in lines:
            continue
        out = {k: deepcopy(e[k]) for k in ("battle_id", "seq", "source_line", "cmd", "kind",
               "actor", "skill_id", "segments", "targets", "missing_fields")}
        out["observed_fields"] = []
        if alias == "R11" and e["cmd"] == "2423":
            lists = [len(t.get("pmInBagList", [])) for t in e["local_only"].get("pmmList", [])]
            out["bench_count"] = sum(lists)
            out["bench_sizes"] = lists
        for u in e["observed_fields"]:
            fields = u["fields"]
            entity = u["entity"]
            if alias == "A":
                if e["source_line"] != 26:
                    continue
                keys = ("c0", "s0")
            else:
                name = names[alias].get(fields.get("r"))
                if not name or entity is None:
                    continue
                if entity in remap and remap[entity] != name or entity not in remap and name in remap.values():
                    raise ValueError("ambiguous fixture alias")
                remap[entity] = name
                keys = ["c0", "s0", "r"]
                if name == "X":
                    keys += ["bal", "st", "st2", "pp:390111"]
                if name == "B":
                    keys += ["skills", "pp:330078", "pp:330083", "pp:330076"]
            out["observed_fields"].append(dict(entity=remap.get(entity, entity), role=u["role"],
                                             fields={k: fields[k] for k in keys if k in fields}))
        out["actor"] = remap.get(out["actor"], out["actor"])
        for t in out["targets"] + out["segments"]:
            t["entity"] = remap.get(t["entity"], t["entity"])
        result.append(out)
    return result


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("log", type=Path)
    cli.add_argument("--alias", choices=("A", "BC", "R11"), required=True)
    cli.add_argument("--excerpt", type=Path)
    args = cli.parse_args()
    data = load(args.log, args.alias)
    if args.excerpt and data["battles"]:
        if args.excerpt.resolve() == args.log.resolve():
            cli.error("refusing to overwrite input")
        fragment = excerpt(data["battles"][0]["events"], args.alias)
        if not fragment:
            cli.error("no events in the selected window")
        args.excerpt.write_text(json.dumps(fragment, ensure_ascii=False, indent=2)+"\n", encoding="utf8")
    for battle in data["battles"]:
        battle["events"] = len(battle["events"])
    print(json.dumps(data))
    raise SystemExit(bool(data["failures"] or not data["battles"]))
