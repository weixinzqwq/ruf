"""Compare one singles end step from pre-2423 state. No action or RNG reconstruction."""
import argparse
from collections import Counter
import csv
import json
from pathlib import Path

from aola_battle import Battle, Effect, Rules, Skill, Unit
from aola_battle.content import bonuses, catalog, xihe
from aola_battle.domain import GRADES
from .end_packets import SAMPLE, extract


ENERGY_FORMS = {5225, 5623, 5672, 5673, 5755, 5939, 6012}


def _roster_bonus(b):
    # Conditional R11 reconstruction only. Do not fit missing HP from the result.
    panel, combat = bonuses.rebuild_hp(b["hp_base"], combat_flat=4500 if b["light_book"] else 0,
                                       life_key=b["life_key"])
    return combat - panel


def _restore(row):
    b = row["before"]
    uid, form = row["entity"], b["r"]
    hp, maximum = b["c0"], b["s0"]
    if row["before_is_roster"]:
        bonus = _roster_bonus(b)
        hp, maximum = hp + bonus, maximum + bonus
    skills = [Skill(int(code), code, 0, None if pp < 0 else pp, cd=b["cd"][code])
              for code, pp in b["pp"].items()]
    u = Unit(uid, uid, hp, maximum, 1, skills, form=form,
             grades=dict(zip(GRADES, b["bal"], strict=True)),
             shield=b.get("shield", 0), shield_max=b.get("shield_max", 0))
    if form in ENERGY_FORMS:
        u.energy_max, u.end_energy = 6, 2
    if form == 5672:
        catalog.cosmic_rhythm(u)
        u.entry_energy, u.entry_grades = 0, {}  # already on the field
    u.energy = b["gqsn"]
    for key, values in b["buffs"].items():
        if key == "cbf_1287" and form == 5939 and row["extra_lines"]:
            continue  # fate was consumed before the end step
        amount = 0
        if key == xihe.TRACK:
            amount = values[1]
        if key == "cbf_1176":
            amount = {5225: 40, 5623: 30, 5672: 30, 5673: 30, 5939: 30}.get(form, 0)
        u.effects[key] = Effect(key, values[0], amount=amount)
    if form == 5225:
        u.sp_attack = sum(b["ea3"])
        u.ability_pct["sp_attack"] = 11
        if "mtsk" in b:
            u.gear_state["mtsk"] = b["mtsk"].copy()
    if "exile" in row:
        e = row["exile"]
        u.exile_turns = e["turns"]
        u.gear_state["exile_hp"] = e["hp"] + (_roster_bonus(b) if e["roster"] else 0)
    return u


def predict(window, order):
    teams = [[], []]
    for row in sorted(window["units"], key=lambda x: (x["before_role"] != "active", x["entity"])):
        team = teams[row["side"]]
        if (row["before_role"] == "active") != (not team):
            raise ValueError("expected one pre-step lead per side")
        team.append(_restore(row))
    battle = Battle(teams, Rules())
    battle.entry_order = order
    battle.round = window["round"]
    battle.completed = battle.round - 1
    battle.request = None
    battle.run_round_end()
    battle.audit()
    units = {u.uid: u for team in battle.teams for u in team}
    changes = {uid: [] for uid in units}
    for event in battle.events:
        if event["kind"] == "damage" and event["lost"]:
            changes[event["uid"]].append(-event["lost"])
        if event["kind"] == "heal" and event["actual"]:
            changes[event["uid"]].append(event["actual"])
    return units, changes


def _transfer(owner, target, grades):
    gain, loss = ([new - old for new, old in zip(grades[r["entity"]], r["before"]["bal"], strict=True)]
                  for r in (owner, target))
    return sum(gain) in (5, 6) and all(x >= 0 and x == -y for x, y in zip(gain, loss))


def compare(window):
    (first, changes), (second, reverse) = (predict(window, order) for order in ((0, 1), (1, 0)))
    leads = [r for r in window["units"] if r["before_role"] == "active"]
    du = next((r for r in leads if r["before"]["r"] == 5225 and "500000" in r["before"]["pp"]), None)
    rows = []

    def check(field, before, actual, project, group="engine", line=None, skip=False):
        a, b = project(first), project(second)
        if actual is None or skip:
            status = "missing"
        elif group == "invariant" and not (a and b and actual):
            status = "diff"
        elif a != b:
            status = "order_unknown"
        else:
            status = "match" if actual == a else "diff"
        rows.append(dict(log=window["log"], battle=window["battle"], turn=window["round"],
                         lines="+".join(map(str, window["lines"])), entity=uid, role=r["before_role"],
                         form=pre["r"], field=field, group=group, before=before,
                         expected=a if a == b else [a, b], observed=actual,
                         source=line or r["after_sources"].get(field), status=status))

    for r in window["units"]:
        uid, pre, post = r["entity"], r["before"], r["after"]
        derived = r["before_is_roster"] or r.get("exile", {}).get("roster")
        group = "roster" if derived else "engine"
        check("c0", pre["c0"], post.get("c0"), lambda p: p[uid].hp, group)
        check("s0", pre["s0"], post.get("s0"), lambda p: p[uid].max_hp, group)
        if r["before_role"] != "active":
            continue
        if "mtsk" in pre:
            check("mtsk", pre["mtsk"], post.get("mtsk"), lambda p: p[uid].gear_state["mtsk"],
                  "roster" if any(x["before_is_roster"] for x in window["units"]) else "engine")
        for key in ("shield", "shield_max"):
            check(key, pre.get(key), post.get(key), lambda p: getattr(p[uid], key),
                  skip=key not in pre)
        if du is None:
            check("bal", pre["bal"], post.get("bal"), lambda p: list(p[uid].grades.values()))
        elif r is du:
            target = next(x for x in leads if x is not du)
            observed = {x["entity"]: x["after"].get("bal") for x in leads}
            check("transfer", None, _transfer(du, target, observed) if all(observed.values()) else None,
                  lambda p: _transfer(du, target, {k: list(v.grades.values()) for k, v in p.items()}),
                  "invariant", r["after_sources"].get("bal"))
        buffs = post.get("buffs")
        check("buffs", {k: v[0] for k, v in pre["buffs"].items()},
              None if buffs is None else {k: v[0] for k, v in buffs.items()},
              lambda p: {k: v.turns for k, v in p[uid].effects.items()},
              "fate" if "cbf_1287" in pre["buffs"] and r["extra_lines"] else "engine")
        if xihe.TRACK in pre["buffs"] or (buffs and xihe.TRACK in buffs):
            check("track", pre["buffs"].get(xihe.TRACK, [0,0])[1],
                  None if buffs is None else buffs.get(xihe.TRACK, [0,0])[1],
                  lambda p: p[uid].effects[xihe.TRACK].amount if xihe.TRACK in p[uid].effects else 0,
                  line=r["after_sources"].get("buffs"))
        check("pp", pre["pp"], post.get("pp"),
              lambda p: {str(s.id): s.pp if s.pp is not None else -1 for s in p[uid].skills})
        check("cd", pre["cd"], post.get("cd"),
              lambda p: {str(s.id): s.cd for s in p[uid].skills},
              "cd_probe" if 330076 in r["used"] else "engine")
        check("gqsn", pre["gqsn"], post.get("gqsn"), lambda p: pre["gqsn"],
              "snapshot", skip=r["gqsn_before_decision"])
        nxt = window["next_energy"]
        if nxt and nxt["entity"] == uid:
            check("next_energy", pre["gqsn"], nxt["value"], lambda p: p[uid].energy,
                  line=nxt["line"], skip=r["gqsn_before_decision"] or pre["r"] not in ENERGY_FORMS)
        segments = [s for packet in window["packets"] for s in packet["segments"] if s["entity"] == uid]
        net = [s["hpInc"] for s in segments]
        detail = [s["hpIncList"] for s in segments]
        check("hpInc", 0, sum(net) if net and None not in net else None,
              lambda p: p[uid].hp - pre["c0"], "segments", window["lines"])
        check("hpIncList", [], [v for vs in detail for v in vs] if detail and None not in detail else None,
              lambda p: (changes if p is first else reverse)[uid], "segments", window["lines"])
    return rows

def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path, action="append", help="local aola-recv JSONL with audit")
    parser.add_argument("--csv", type=Path)
    args = parser.parse_args(argv)
    if args.log:
        windows = [w for path in args.log for w in extract(path, path.stem.split("-")[3])]
    else:
        windows = json.loads(SAMPLE.read_text(encoding="utf-8"))
    if not windows:
        raise ValueError("no round ends")
    rows = [row for w in windows for row in compare(w)]
    if args.csv:
        args.csv.parent.mkdir(parents=True, exist_ok=True)
        with args.csv.open("w", newline="", encoding="utf-8-sig") as stream:
            writer = csv.DictWriter(stream, fieldnames=rows[0])
            writer.writeheader()
            writer.writerows(rows)
    print(len(windows), "windows,", sum(len(w["lines"]) for w in windows), "packets")
    for group in sorted({r["group"] for r in rows}):
        print(group, dict(Counter(r["status"] for r in rows if r["group"] == group)))
    for row in rows:
        if row["status"] == "diff":
            print(row)
    return int(any(r["status"] == "diff" for r in rows))


if __name__ == "__main__":
    raise SystemExit(main())
