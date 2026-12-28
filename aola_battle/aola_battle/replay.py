"""Portable JSON input and deterministic full-event replay, without pickle."""
import json
from dataclasses import asdict
from pathlib import Path
from fractions import Fraction

from .core import Battle
from .domain import Command, Effect, Rules, Skill, Unit

FORMAT = "aola.singles/1"


def _unit(data):
    u = dict(data)
    skills = []
    for row in u["skills"]:
        s = dict(row)
        s["multipliers"] = {k: Fraction(v) if isinstance(v, str) else v
                            for k, v in s.get("multipliers", {}).items()}
        for name in ("buff", "debuff"):
            if s.get(name) is not None:
                s[name] = Effect(**s[name])
        skills.append(Skill(**s))
    u["skills"] = skills
    u["effects"] = {k: Effect(**v) for k, v in u.get("effects", {}).items()}
    if u.get("end_effect"):
        u["end_effect"] = Effect(**u["end_effect"])
    u["heal_on_hits"] = {int(k): v for k, v in u.get("heal_on_hits", {}).items()}
    if u.get("transformation"):
        u["transformation"] = _unit(u["transformation"])
    return Unit(**u)


def from_setup(data):
    return Battle([[_unit(u) for u in t] for t in data["teams"]],
                  Rules(**data["rules"]), data["seed"])


def snapshot(b):
    return dict(teams=[[asdict(u) for u in team] for team in b.teams], round=b.round,
                completed=b.completed, result=b.result, truncated=b.truncated,
                active=b.active, items=b.items, entry_order=b.entry_order,
                pending=asdict(b.request) if b.request else None,
                audit=b.audit())


def record(b):
    if b.failure is not None:
        raise ValueError("cannot publish a failed simulation as a replay")
    data = dict(format=FORMAT, initial=b.initial, history=b.history, events=b.events,
                final=snapshot(b))
    return json.loads(json.dumps(data, ensure_ascii=False, allow_nan=False, default=_number))


def _number(v):
    if isinstance(v, Fraction):
        return str(v)
    raise TypeError(type(v).__name__)


def save(path, data):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, allow_nan=False, indent=2,
                               default=_number), encoding="utf-8")


def replay(data):
    if data["format"] != FORMAT:
        raise ValueError("unsupported replay format")
    if data["initial"]["rules"]["version"] != Rules().version:
        raise ValueError("unsupported rules version")
    b = from_setup(data["initial"])
    for step in data["history"]:
        b.step({int(k): Command(**v) for k, v in step["commands"].items()}, step["id"])
    actual = record(b)
    # v0.1 predates per-skill penetration and the added optional setup fields.
    if "gear_state" not in data["initial"]["teams"][0][0]:
        for event in actual["events"]:
            if event["kind"] == "formula":
                event["trace"]["inputs"].pop("penetration")
    if "bonuses" not in data["initial"]["teams"][0][0]:
        expected = dict(data["final"])
        expected["teams"] = [[asdict(_unit(u)) for u in team] for team in expected["teams"]]
        data = {**data, "final": json.loads(json.dumps(expected, default=_number))}
    for i, (a, z) in enumerate(zip(actual["events"], data["events"]), 1):
        if a != z:
            field = next(k for k in sorted(a.keys() | z.keys())
                         if k not in a or k not in z or a[k] != z[k])
            raise ValueError(f"divergence at event {i} ({a['kind']}) field {field}")
    if len(data["events"]) != len(actual["events"]):
        raise ValueError("divergent event count")
    if actual["final"] != data["final"]:
        raise ValueError("divergent final state")
    return b
