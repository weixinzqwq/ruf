"""Sanitized, same-instance inputs and observations for live singles round ends."""
from pathlib import Path
import re

from .records import History, load


SAMPLE = Path(__file__).resolve().parents[1] / "tests/fixtures/real/end_2423.json"


def _panels(packet):
    """Follow records.decode's view order for the two omitted fields, gqsn and roster slot."""
    def pets(view):
        if view.get("oldPM"):
            yield view, view["oldPM"]
        for pet in view.get("pmList", []):
            yield view, pet

    yield from pets(packet.get("battleView") or {})
    for target in packet.get("pmmList") or packet.get("b") or []:
        view = target.get("battleView") or {}
        yield from pets(view)
        for pet in target.get("pmInBagList") or []:
            yield view, pet


def _fields(raw, panel):
    # Explicit numeric projection. In particular no names, full status strings or IDs of owners.
    out = {k: int(raw[k]) for k in ("r", "c0", "s0") if k in raw}
    if "gqsn" in panel:
        out["gqsn"] = int(panel["gqsn"])
    if raw.get("hdv"):
        shield, maximum, *_ = map(int, raw["hdv"].split(","))
        out.update(shield=shield, shield_max=maximum)
    if raw.get("bal"):
        grades = list(map(int, raw["bal"].split("#")))
        if len(grades) != 8:
            raise ValueError("incomplete grade vector")
        out["bal"] = grades
    if raw.get("r") == 5225 and raw.get("ea3"):
        out["ea3"] = list(map(int, raw["ea3"].split("#")))
    if "st" in raw:
        buffs = {}
        for tag in raw["st"].split(","):
            if re.fullmatch(r"mtsk_\d+_\d+_\d+", tag):
                out["mtsk"] = list(map(int, tag.split("_")[1:]))
            if not tag.startswith("cbf_"):
                continue
            if not re.fullmatch(r"cbf_[0-9]+_[0-9]+(?:_-?[0-9]+)*", tag):
                raise ValueError("unknown buff format")
            _, code, *values = tag.split("_")
            key = f"cbf_{code}"
            if key in buffs:
                raise ValueError("duplicate buff")
            buffs[key] = list(map(int, values))
        out["buffs"] = buffs
    if "skills" in raw:
        out["skills"] = raw["skills"]
        for key, value in raw.items():
            if key.startswith(("pp:", "cd:")):
                out[key] = int(str(value).split("/")[0])
    return out


def _updates(event):
    views = _panels(event["local_only"])
    for item, (view, pet) in zip(event["observed_fields"], views, strict=True):
        entity, role = item["entity"], item["role"]
        if not entity:
            raise ValueError("missing entity")
        fields = _fields(item["fields"], pet.get("pmSView", pet))
        if role == "roster":
            raw = item["fields"]
            if raw.get("ea0"):
                fields["hp_base"] = sum(map(int, raw["ea0"].split("#")))
            if "st" in raw:
                tags = raw["st"].split(",")
                fields["life_key"] = "ctkbuff_15" in tags
                fields["light_book"] = any(tag.startswith("gqzs_") for tag in tags)
        fields["role"] = "active" if role == "active" else "bench"
        fields["slot"] = view.get("slotId") if role == "active" else None
        yield dict(entity=entity, fields=fields, team_slot=view.get("slotId"))


def _snapshot(history, entity):
    fields, sources = {}, {}
    for name, (value, line) in history.snapshot(entity).items():
        if name in ("role", "slot", "skills"):
            continue
        if ":" in name:
            key, code = name.split(":")
            fields.setdefault(key, {})[code] = value
            sources.setdefault(key, {})[code] = line
        else:
            fields[name], sources[name] = value, line
    return fields, sources


def _decision(event, active):
    # 2402 / 2407 BattleNextTurn.desc[6] belongs only to the specified slot.
    parts = event["local_only"].get("desc", "").split("-")
    if len(parts) < 7 or not parts[0].isdigit() or not parts[6].isdigit():
        return None
    if ";" in event["local_only"]["desc"]:
        return None  # multi-slot descriptors are outside the singles sample
    entity = active.get(int(parts[0]))
    if not entity:
        return None
    return dict(line=event["source_line"], entity=entity, value=int(parts[6]),
                raw7=int(parts[7]) if len(parts) > 7 and parts[7].isdigit() else None)


def windows(battle, alias, number=1):
    """Group adjacent 2423 packets once. Never take a missing result from input history."""
    if not battle["pvp"] or battle["video"] or battle["gaps"]:
        raise ValueError("expected live PVP with no gaps")
    history = History()
    roster_lines = set()
    exiles = {}
    active, slots, team_slots = {}, {}, {}
    uses, extras = [], []
    decision = None
    turn = 0
    events = [e for e in battle["events"] if e["direction"] == "recv"]
    i = 0
    while i < len(events):
        e = events[i]
        cmd, line = e["cmd"], e["source_line"]
        if cmd == "2423":
            if decision is None or len(active) != 2:
                raise ValueError("missing decision or active pair")
            after = History()
            packets, changes = [], []
            while i < len(events) and events[i]["cmd"] == "2423":
                packet = events[i]
                if packet["missing_fields"]:
                    raise ValueError("incomplete 2423")
                changes.append(dict(packet, observed_fields=list(_updates(packet))))
                after.apply(changes[-1])
                packets.append(dict(line=packet["source_line"], segments=packet["segments"]))
                i += 1
            if {k for k, v in after.entities.items() if v["role"][0] == "active"} != set(active.values()):
                raise ValueError("incomplete 2423 active pair")
            # Missing bench rows must never silently lower the predicted reserve.
            if any("pp:500000" in history.entities[uid] for uid in active.values()):
                required = {uid for uid, fields in history.entities.items()
                            if fields.get("c0", (0,))[0] or (uid in exiles and exiles[uid][0] == turn)}
                if required - after.entities.keys():
                    raise ValueError("incomplete life core targets")
            units = []
            for entity, observed in after.entities.items():
                previous = history.snapshot(entity)
                if not previous or team_slots.get(entity) not in slots:
                    raise ValueError("unseen entity")
                before, sources = _snapshot(history, entity)
                result, result_sources = _snapshot(after, entity)
                role = observed["role"][0]
                units.append(dict(entity=entity, side=slots[team_slots[entity]], role=role,
                                  slot=previous["slot"][0], before_role=previous["role"][0],
                                  before_is_roster=sources.get("c0") in roster_lines,
                                  gqsn_before_decision=sources.get("gqsn", decision) < decision,
                                  after_role=role, before=before, sources=sources,
                                  after=result, after_sources=result_sources,
                                  used=[u["skill"] for u in uses if u["entity"] == entity],
                                  extra_lines=[u["line"] for u in extras if u["entity"] == entity]))
                if entity in exiles and before.get("c0") == 0:
                    end_turn, saved = exiles[entity]
                    if turn <= end_turn:
                        units[-1]["exile"] = dict(saved, turns=end_turn-turn+1)
            energy = None
            if i < len(events) and events[i]["cmd"] == "2402":
                energy = _decision(events[i], active)
            yield dict(log=alias, battle=number, round=turn, decision_line=decision,
                       lines=[p["line"] for p in packets], packets=packets, units=units,
                       uses=uses, extras=extras, next_energy=energy)
            for packet in changes:
                history.apply(packet)
            decision = None
            continue
        if cmd in ("2303", "2304"):
            roster_lines.add(line)
        elif cmd == "2402":
            turn += 1
            decision, uses, extras = line, [], []
        elif cmd == "2407":
            extra = _decision(e, active)
            if extra:
                extras.append(dict(line=line, entity=extra["entity"]))
        elif cmd == "2411" and e["actor"] and e["skill_id"]:
            uses.append(dict(line=line, entity=e["actor"], skill=int(e["skill_id"])))
        if cmd == "2401":
            # Numeric side is a label, not proof of the server's passive order.
            slots = {item["slot"]: n for n, item in enumerate(e["observed_fields"])}
            if len(slots) != 2 or len(e["observed_fields"]) != 2 or None in slots:
                raise ValueError("expected two opening slots")
        if e["observed_fields"]:
            updates = list(_updates(e))
            for item, raw in zip(updates, e["observed_fields"], strict=True):
                slot, entity = item["team_slot"], item["entity"]
                # 390115 may report the second exiled unit only on the replacement packet.
                if (cmd in ("2411", "2413") and uses and uses[-1]["skill"] == 390115
                        and item["fields"].get("c0") == 0 and "skfzzt" in raw["fields"].get("st", "").split(",")):
                    hp, source = history.snapshot(entity).get("c0", (0, None))
                    if hp > 0:
                        exiles[entity] = turn + 2, dict(hp=hp, line=source, roster=source in roster_lines)
                if slot is not None:
                    team_slots[entity] = slot
                if item["fields"]["role"] == "active":
                    active[slot] = entity
            history.apply(dict(e, observed_fields=updates))
        i += 1


def extract(path, alias):
    session = load(Path(path), alias)
    if not session["audit"] or session["failures"] or not session["battles"]:
        raise ValueError("missing audit or incomplete session")
    return [row for n, b in enumerate(session["battles"], 1) for row in windows(b, alias, n)]
