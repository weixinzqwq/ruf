"""Offline 5225/5226 comparisons. Inputs come from earlier packets of the same pet."""
import argparse
from fractions import Fraction
import json
from pathlib import Path
import re

from aola_battle import Battle, Effect, Rules, Unit
from aola_battle.formula import HitInput, direct_damage
from aola_battle.content import bonuses, du, du_loadout, xihe
from aola_battle.domain import Action, Command, GRADES
from . import end_compare, xihe_compare
from .records import load

FIXTURE = Path(__file__).resolve().parents[1] / "tests/fixtures/real/du.json"
# Each legacy process multiplexed several games. Use the pet in the first 2413 as anchor.
LEGACY = {
    "L3": (3, "20261011-124729", 10449, 10530),
    "L4": (4, "20261011-124759", 36347, 36461),
    "L4b": (4, "20261011-124759", 29981, 30226),
    "L3b": (3, "20261012-112802", 12838, 13320),
    "L3c": (3, "20261012-112802", 22920, 23526),
}


def _numbers(value, sep="#"):
    return list(map(int, value.split(sep))) if value else []


def _pet(raw):
    return raw["m"], raw["uqi"]  # never exported


def _panels(p):
    for group in [p] + (p.get("pmmList") or p.get("b") or []):
        for row in (group.get("battleView") or {}).get("pmList", []):
            yield group, row, row["pmSView"]


def _state(n, row, raw):
    tags = raw["st"].split(",")
    reserve, = [v for v in tags if v.startswith("mtsk_")]
    return dict(line=n, form=raw["r"], hp=raw["c0"], energy=raw["gqsn"],
                effects=[v for v in tags if v.startswith(("cbf_1394_", "cbf_1049_"))],
                grades=_numbers(raw["bal"]), mtsk=_numbers(reserve[5:], "_"),
                skills=[[s["id"], int(s["pp"].split("/")[0])] for s in row["skills"]])


def _entry(n, row, raw):
    cards = re.search(r'soc="([0-9:#]+)"', raw["pcp"])[1]
    return dict(_state(n, row, raw), maximum=raw["s0"],
                ea=[sum(_numbers(raw[f"ea{i}"])) for i in range(6)],
                cards=cards.split("#"), gear=sorted(q["eq"].split(",")[1] for q in row["eqp"]),
                buffs=sorted(v for v in raw["st"].split(",") if v.startswith("cbf_")))


def _legacy(path, lo, hi):
    history, rows = {}, []
    with path.open(encoding="utf-8-sig") as stream:
        for n, line in enumerate(stream, 1):
            if n > hi:
                break
            if n < lo:
                continue
            record = json.loads(line)
            if not str(record["cmd"]).isdigit():
                continue
            cmd, p = int(record["cmd"]), record.get("param")
            if cmd not in (2411, 2412, 2413, 2417, 2423) or not isinstance(p, dict):
                continue
            panels = list(_panels(p))
            if n == lo:
                _, row, raw = panels[0]
                if cmd != 2413 or raw["r"] != 5225:
                    raise ValueError("expected a 5225 switch")
                key = _pet(raw)
                entry = _entry(n, row, raw)
            if panels and cmd in (2411, 2412, 2417):
                group, row, raw = panels[0]
                if group is p and _pet(raw) == key:
                    prior, prev, panel, source_cmd = history[key]
                    before = _state(prior, prev, panel)
                    event = dict(cmd=cmd, id=p.get("id"), before=before, after=_state(n, row, raw),
                                 before_end=source_cmd == 2423)
                    # A 2417 can repeat the previous release's damage list.
                    if cmd == 2411 and p["id"] not in (500000, 460077):
                        target, = [(v, t) for v, _, t in panels if t["m"] != key[0]]
                        own, = [v for v, _, t in panels if v is not p and _pet(t) == key]
                        source, _, t, _ = history[_pet(target[1])]
                        event.update(target=dict(line=source, form=t["r"], hp=t["c0"], maximum=t["s0"],
                                                 defense=sum(_numbers(t["ea4"])), element=t["t"],
                                                 grade=_numbers(t["bal"])[3],
                                                 effects=[q for q in t["st"].split(",") if q.startswith(
                                                     ("cbf_1005_", "cbf_1339_", "cbf_1362_"))],
                                                 keys=[int(q[8:]) for q in t["st"].split(",")
                                                       if q.startswith("ctkbuff_")]),
                                     damage=_numbers(target[0]["hpIncList"], ","),
                                     types=_numbers(target[0]["hpType"], ","),
                                     self_hp=_numbers(own["hpIncList"], ","))
                    rows.append(event)
            for _, row, raw in panels:
                history[_pet(raw)] = n, row, raw, cmd
    return dict(entry=entry, events=rows)


def extract(logs, legacy):
    samples = {"open": {}, "legacy": {}}
    for suffix in ("175537", "175641", "175659"):
        path, = logs.glob(f"aola-recv-20261228-{suffix}-*.jsonl")
        data = load(path, suffix)
        game, = data["battles"]
        if not data["audit"] or data["failures"] or game["gaps"]:
            raise ValueError("incomplete log")
        pair = []
        for e in game["events"]:
            if e["cmd"] in ("2303", "2401"):
                _, row, raw = next(item for item in _panels(e["local_only"]) if item[2]["r"] == 5225)
                pair.append((_pet(raw), _entry(e["source_line"], row, raw)))
        (a, roster), (b, entry) = pair
        if a != b:
            raise ValueError("roster and entry instance mismatch")
        samples["open"][suffix] = dict(roster=roster, entry=entry)
    for name, (number, stamp, lo, hi) in LEGACY.items():
        path = legacy / f"AolaLoader_{number}/logs/aola-recv-{stamp}.jsonl"
        samples["legacy"][name] = _legacy(path, lo, hi)
    return samples


def _skills(unit):
    return [[s.id, s.pp if s.pp is not None else -1] for s in unit.skills]


def opening(sample):
    """2401 only. Configuration equality is reported separately from derived effects."""
    b = Battle([[du.du()], [xihe.xihe()]], Rules())
    u = b.current(0)
    roster = sample["roster"]
    panel, maximum = bonuses.rebuild_hp(roster["ea"][0], book_pct=9, panel_flat=642, combat_flat=4500)
    config = (roster["hp"] == panel and roster["ea"][1:] == [getattr(u, k) for k in GRADES[:5]]
              and roster["skills"] == _skills(u) and roster["cards"] == list(u.cards)
              and roster["gear"] == sorted(u.equipment))
    buffs = [f"{key}_{e.turns}" + (f"_{e.amount}" if key == xihe.TRACK else "")
             for key, e in u.effects.items()]
    expected = dict(mtsk=u.gear_state["mtsk"], grades=list(u.grades.values()), energy=u.energy,
                    hp=maximum, maximum=maximum, buffs=sorted(buffs))
    return dict(config=config, expected=expected, observed={k: sample["entry"][k] for k in expected})


def defense(row):
    """Use the actual 5225 passive. The logged crit branch is conditional."""
    fixed, direct = map(abs, row["hpIncList"])
    critical = row["hpType"] == [2, 1]
    values, damage = [], set()
    for roll in range(217, 256):
        b = Battle([[xihe.xihe()], [du.du()]], Rules(rolls=(roll,)), seed=2)
        for side, panel in enumerate((row["actor"], row["target"])):
            u = b.current(side)
            u.hp = panel["c0"]
            u.grades = dict(zip(GRADES, _numbers(panel["bal"]), strict=True))
            b._book(u, "snapshot")
        s = b.current(0).skills[0]
        s.accuracy, s.critical = 100, 100 if critical else 0
        b._use(Action(0, b.current(0).uid, Command("skill", 0)))
        trace, = [e["trace"] for e in b.events if e["kind"] == "formula"]
        if trace["inputs"]["critical"] != critical:
            raise ValueError("unexpected critical branch")
        for e in b.events:
            if e["kind"] == "damage" and e["uid"] == b.current(1).uid:
                if e["source"] == "additional":
                    damage.add(e["amount"])
                elif e["source"] == "direct":
                    values.append(e["amount"])
    model, = damage
    return dict(log=row["log"], line=row["line"], fixed=fixed, fixed_delta=model-fixed,
                direct=direct, bounds=[min(values), max(values)],
                nearest_delta=min(values, key=lambda n: abs(n-direct))-direct)


def _actor(name, entry, account=None):
    profile = "L3" if name in ("L3", "L3c") else "L4"
    options = (490017, 460077) if name == "L3c" else None
    stats = du_loadout.panel(profile)
    if name == "L3b":
        stats.update(hp=entry["maximum"], max_hp=entry["maximum"],
                     **dict(zip(GRADES[:5], entry["ea"][1:], strict=True)))
    if account is None:
        # L3's +194 is fitted, L4's +317 is a historical hypothesis.
        account = dict(guild_attack=194 if profile == "L3" else 317)
    u = du.du(profile=profile, stats=stats, optional=options, account=account)
    if name == "L3b":
        bonuses.equip(u, keys=[15, 13], summoner=[9, 11], book=[9, 11], tote=60, account=account)
        u.skills = [s for s in u.skills if s.id != 390039]
    if list(u.cards) != entry["cards"] or sorted(u.equipment) != entry["gear"]:
        raise ValueError("legacy loadout changed")
    return u


def _strike(name, entry, event, combo, seed, account):
    pre, target = event["before"], event["target"]
    if max(pre["line"], target["line"]) >= event["after"]["line"]:
        raise ValueError("a checkpoint is not strictly earlier than the attack")
    t = Unit("foe", "foe", target["hp"], target["maximum"], 1, [],
             form=target["form"], element=target["element"], sp_defense=target["defense"])
    bonuses.equip(t, keys=target["keys"])
    # 430074 on form 5856 gives 40% resistance. Its observed star dream gives 50%.
    if t.form == 5856:
        for q in target["effects"]:
            key, duration = q.rsplit("_", 1)
            t.effects[key] = Effect(key, int(duration), amount={"cbf_1005": 40, "cbf_1339": 50}[key])
    b = Battle([[_actor(name, entry, account)], [t]], Rules(rolls=(217,)), seed=seed)
    if pre["form"] == 5226:
        du.to_immortal(b, 0)
    u = b.current(0)
    u.hp, u.energy = pre["hp"], pre["energy"]
    if event["before_end"]:
        u.energy = min(u.energy_max, u.energy + u.end_energy)
    u.grades = dict(zip(GRADES, pre["grades"], strict=True))
    u.gear_state["mtsk"] = pre["mtsk"].copy()
    b.current(1).grades["sp_defense"] = target["grade"]
    b._book(u, "snapshot")
    b._book(b.current(1), "snapshot")
    index = next((i for i, s in enumerate(u.skills) if s.id == event["id"]), None)
    if index is None:
        return None  # 490018 observed on 5226, absent from its selectable moves
    s = u.skills[index]
    remaining = dict(pre["skills"])[s.id]
    s.pp = None if remaining < 0 else remaining
    s.accuracy, s.critical = 100, 100 if event["types"][0] else 0
    b._use(Action(0, u.uid, Command("skill", index), "combo" if combo else "normal"))
    direct, = [e["direct"] for e in b.events if e["kind"] == "hit"]
    drain, = [e["hp"] for e in b.events if e["kind"] == "du_drain"]
    extras = [e["amount"] for e in b.events if e["kind"] == "damage" and e["uid"] == t.uid
              and e["source"] not in ("direct", du_loadout.SUIT)]
    trace, = [e["trace"]["inputs"] for e in b.events if e["kind"] == "formula"]
    inputs = {k: Fraction(v) if isinstance(v, str) else v for k, v in trace.items()}
    if inputs["critical"] != bool(event["types"][0]):
        raise ValueError("unexpected historical critical branch")
    grid = [int(direct_damage(HitInput(**{**inputs, "r": r})).W) for r in range(217, 256)]
    if grid[0] != direct:
        raise ValueError("trace and engine disagree")
    buff = u.effects.get("sp_attack_up")
    return dict(grid=grid, drain=drain, extras=extras, hp=u.hp, reserve=u.gear_state["mtsk"][1],
                buff_turns=buff.turns if buff else None,
                pp=s.pp if s.pp is not None else -1, energy=u.energy)


def attacks(name, block, account=None):
    """Independent release checkpoints. No future target stats or fitted direct rolls."""
    previous = None
    for e in block["events"]:
        if "target" not in e:
            continue
        combo = e["id"] == previous == 500004
        previous = e["id"]
        post = e["after"]
        row = dict(log=name, line=post["line"], skill=e["id"], target=e["target"]["form"],
                   observed=e["damage"], reserve=post["mtsk"][1])
        seeds = (0, 1) if e["id"] == 490017 else (0,)
        sims = [_strike(name, block["entry"], e, combo, seed, account) for seed in seeds]
        if sims[0] is None:
            yield dict(row, unsupported=True)
            continue
        a = sims[0]
        values = sorted({n for sim in sims for n in sim["grid"]})
        direct, drain, *extras = map(abs, e["damage"])
        if e["id"] == 490017:
            row["buff_match"] = f'cbf_1049_{a["buff_turns"]}' in post["effects"]
        yield dict(row, bounds=[[s["grid"][0], s["grid"][-1]] for s in sims],
                   nearest_delta=min(values, key=lambda n: abs(n-direct))-direct,
                   in_range=any(s["grid"][0] <= direct <= s["grid"][-1] for s in sims),
                   drain_delta=a["drain"]-drain, heal_delta=a["drain"]-e["self_hp"][0],
                   extras=a["extras"], extras_match=a["extras"] == extras,
                   reserve_delta=a["reserve"]-row["reserve"], hp_delta=a["hp"]-post["hp"],
                   pp_delta=a["pp"]-dict(post["skills"])[e["id"]],
                   energy_delta=a["energy"]-post["energy"])


def transitions(name, block):
    """Force each recorded switch of form. Check retained state, not its trigger."""
    lead = Unit("lead", "lead", 1, 1, 1, [])
    b = Battle([[lead, _actor(name, block["entry"])], [Unit("foe", "foe", 1, 1, 1, [])]], Rules())
    b._leave(0, "switch")
    b._enter(0, 1, "switch")
    u = b.current(0)
    entry = block["entry"]
    yield dict(log=name, line=entry["line"], form=u.form, entry=True,
               energy=u.energy == entry["energy"], skills=_skills(u) == entry["skills"],
               reserve=u.gear_state["mtsk"] == entry["mtsk"], grades=list(u.grades.values()) == entry["grades"])
    for e in block["events"]:
        if e["cmd"] != 2417:
            continue
        before, after = e["before"], e["after"]
        if before["form"] != u.form:
            raise ValueError("missing transformation")
        u.hp, u.energy = before["hp"], before["energy"]
        u.grades = dict(zip(GRADES, before["grades"], strict=True))
        u.gear_state["mtsk"] = before["mtsk"].copy()
        pp = dict(before["skills"])
        for skill in u.skills:
            skill.pp = None if pp[skill.id] < 0 else pp[skill.id]
        if u.form == 5225:
            du.to_immortal(b, 0)
        else:
            du.restore(b, u)
        expected = dict(form=u.form, hp=u.hp, energy=u.energy, mtsk=u.gear_state["mtsk"],
                        grades=list(u.grades.values()), skills=_skills(u))
        yield dict(log=name, line=after["line"], form=u.form,
                   diffs=[k for k in expected if expected[k] != after[k]])


def compare(samples):
    ends = [r for w in json.loads(end_compare.SAMPLE.read_text("utf8")) if w["log"] == "175659"
            for r in end_compare.compare(w) if r["form"] == 5225 and r["field"] in ("c0", "mtsk", "next_energy")]
    defense_rows = json.loads(xihe_compare.FIXTURE.read_text("utf8"))["observed"]
    return dict(open={name: opening(s) for name, s in samples["open"].items()},
                incoming=[defense(row) for row in defense_rows], end=ends,
                changes=[r for name, block in samples["legacy"].items() for r in transitions(name, block)],
                attacks=[r for name, block in samples["legacy"].items() for r in attacks(name, block)])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--logs", type=Path, help="December aola-data/logs directory")
    parser.add_argument("--legacy", type=Path, help="October dist containing AolaLoader_3 and AolaLoader_4")
    args = parser.parse_args()
    samples = json.loads(FIXTURE.read_text("utf8"))
    if args.logs or args.legacy:
        if not (args.logs and args.legacy):
            parser.error("provide both --logs and --legacy for source re-extraction")
        if samples != extract(args.logs, args.legacy):
            raise ValueError("source excerpts differ from du.json")
    print(json.dumps(compare(samples), ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
