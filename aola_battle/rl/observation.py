"""R11. Allow-list a public projection before writing per-viewer last-seen values."""
from dataclasses import dataclass
from typing import NamedTuple

from verification.records import History


class SkillView(NamedTuple):
    id: int
    name: str | None
    pp: int | None
    max_pp: int | None
    cd: int | None


@dataclass(frozen=True)
class UnitView:
    name: str | None
    form: int | None
    hp: int | None
    max_hp: int | None
    shield: int | None
    shield_max: int | None
    energy: int | None
    grades: tuple | None
    effects: tuple | None
    equipment: tuple | None
    cards: tuple | None
    skills: tuple[SkillView | None, ...]
    unplaced_pp: tuple[tuple[int, str], ...]
    st: str | None
    bal: str | None
    sources: tuple[tuple[str, int], ...]
    track: int | None = None
    exile: int | None = None


class PublicEvent(NamedTuple):
    round: int
    kind: str
    actor: tuple[int, int]
    skill: int | None = None
    target: tuple[int, int] | None = None
    amount: int | None = None
    hp: int | None = None


@dataclass(frozen=True)
class Observation:
    version: str
    decision: int
    kind: str
    trigger: str | None
    round: int
    required: tuple[int, ...]
    active: tuple[int, int]
    teams: tuple[tuple[UnitView | None, ...], ...]
    history: tuple[PublicEvent, ...]
    mask: tuple[bool, ...]


def public_fields(unit):
    from aola_battle.content.xihe import TRACK
    fields = {
        "track": unit.effects[TRACK].amount if TRACK in unit.effects else 0,
        "exile": unit.exile_turns,
        "name": unit.name, "form": unit.form, "c0": unit.hp, "s0": unit.max_hp,
        "shield": unit.shield, "shield_max": unit.shield_max, "energy": unit.energy,
        "grades": tuple(sorted(unit.grades.items())),
        "effects": tuple(sorted((e.id, e.turns) for e in unit.effects.values())),
        "equipment": tuple(unit.equipment), "cards": tuple(unit.cards),
        "skills": tuple(s.id for s in unit.skills),
        "details": tuple((s.name, s.max_pp) for s in unit.skills),
    }
    fields.update({f"pp:{s.id}": s.pp for s in unit.skills})
    return fields


def read_unit(history: History, entity: str, width: int, own_cd=()) -> UnitView:
    """Project both P0 packet fields and synthetic packets. Never copy a raw event."""
    record = history.snapshot(entity)
    fields = {k: v for k, (v, _) in record.items()}
    slots = fields.get("skills", ())
    if len(slots) > width:
        raise ValueError("skill table exceeds the encoding width")
    skills = []
    keys = ["name", "form", "c0", "s0", "shield", "shield_max", "energy",
            "grades", "effects", "equipment", "cards"]
    visible = set(keys + ["st", "bal", "skills", "track", "exile"])
    for i, skill in enumerate(slots):
        name, limit = fields["details"][i] if "details" in fields else (None, None)
        key = f"pp:{skill}"
        visible.add(key)
        pp = fields.get(key)
        if isinstance(pp, str):
            pp, limit = map(int, pp.split("/"))
        skills.append(SkillView(skill, name, pp, limit, own_cd[i] if own_cd else None))
    skills.extend([None] * (width - len(skills)))
    # Some anonymized packet excerpts retain PP by ID but omit the full slot table.
    extra = []
    for key, value in fields.items():
        if key.startswith("pp:") and key not in visible:
            extra.append((int(key[3:]), value))
            visible.add(key)
    sources = tuple(sorted((k, line) for k, (_, line) in record.items() if k in visible))
    return UnitView(*(fields.get(k) for k in keys), tuple(skills), tuple(sorted(extra)),
                    fields.get("st"), fields.get("bal"), sources, fields.get("track"), fields.get("exile"))


def infer_cd(start: int | None, active_at_ends: tuple[bool, ...] | None, *, bench_cd: bool):
    """Estimate only when the public activation and subsequent clock are known."""
    if start is None or active_at_ends is None:
        return None
    return max(0, start - sum(active or bench_cd for active in active_at_ends))


def excludes_switch(history: tuple[PublicEvent, ...], round_no: int,
                    switch_priority: int, attack_priority: int, *, order_certain: bool):
    """V07. Caller must independently establish ordinary, unblocked, fixed ordering."""
    actions = [e for e in history if e.round == round_no and e.kind in ("use", "switch", "item", "skip")]
    return (order_certain and switch_priority > attack_priority
            and any(e.kind == "use" and e.actor[0] == 0 for e in actions)
            and not any(e.actor[0] == 1 for e in actions))
