"""Conditional 400019 dummy check for the documented example, never a PvP gate."""

import argparse
import json
from fractions import Fraction
from pathlib import Path

from aola_battle.formula import (
    FIXED_400019, HitInput, boss_400019, direct_damage, double_blade_multiplier, panel_stats,
)
from .records import before_actions, load, resistance


def _check(condition, reason):
    if not condition:
        raise ValueError(reason)


def profile(actor, target, resist_pct):
    """Match pre-action panels. Account modifiers are conditional §6 inputs."""
    atk, defense = panel_stats(actor, target, "special")
    _check((actor["lv"], atk, defense) == (100, 16593, 24522), "different base profile")
    _check((actor["t"], actor["t1"], target["t"], target["t1"]) == (39, 39, 42, 42),
           "different type matchup")
    _check(actor["bal"].split("#") == ["6"] * 8 and target["bal"].split("#") == ["-6"] * 8,
           "different grade profile")
    tags = set(actor["st"].split(","))
    _check({"ctkbuff_13", "suit_1156_4_1", "xdwct_41", "gqzs_9.0_9.0"} <= tags
           and "ctkbuff_1" not in tags and any(x.startswith("cbf_1161_") for x in tags)
           and any(x.startswith("cbf_1133_") and x.endswith("_6") for x in tags)
           and "cbf_1132_" in target["st"], "different status profile")
    blade = double_blade_multiplier(actor["st"], actor["st2"])
    _check(blade == Fraction(3, 2), "missing double blade")
    # Keep the three documented scenarios separate. No fitting to observed values.
    return [direct_damage(boss_400019(HitInput(
        level=actor["lv"], power=40, attack=atk, defense=defense,
        attack_grade=6, defense_grade=-6, attack_factor=1.06, defense_factor=.85,
        before_grade=317 + 2000, heaven_sword=True, R=2.8, critical=True,
        cd=2.1, X=blade, Y=.74, Z=1.06, resistance=Fraction(resist_pct, 100), r=r,
    ))).W for r in (217, 236, 255)]


def compare(segment, estimates):
    types, amounts = segment["hpType"], segment["hpIncList"]
    _check(types and amounts and len(types) == len(amounts) and types == [1, 2] * (len(types) // 2),
           "expected alternating critical and fixed changes")
    direct = [-n for n in amounts[::2]]
    _check(min(direct) > 0, "expected damage")
    first = next(({"hit": i, "observed": w} for i, w in enumerate(direct, 1)
                  if not estimates[0] <= w <= estimates[-1]), None)
    return dict(hits=len(direct), observed=[min(direct), max(direct)],
                model=[round(float(w), 3) for w in estimates],
                first_outside=first,
                below=sum(w < estimates[0] for w in direct),
                above=sum(w > estimates[-1] for w in direct),
                fixed_matches=amounts[1::2].count(-FIXED_400019),
                listed_loss=-sum(amounts), hp_inc_matches=segment["hpInc"] == sum(amounts))


def inspect_session(path):
    data = load(path, "dummy")
    _check(data["audit"] and not data["failures"] and data["battles"], "missing audit or parse failure")
    with path.open(encoding="utf-8-sig") as stream:
        inputs = [(i, resistance(row)) for i, row in enumerate(map(json.loads, stream), 1)
                  if str(row["cmd"]) == "54_22" and row["direction"] == "send"]
    result = []
    previous = 0
    for battle in data["battles"]:
        _check(not battle["gaps"] and battle["pvp"] is False and not battle["video"] and battle["end"],
               "unsupported or incomplete battle")
        candidates = [(i, r) for i, r in inputs if previous < i < battle["start"]]
        _check(len(candidates) == 1 and candidates[0][1] is not None, "unknown dummy resistance")
        config_line, resist_pct = candidates[0]
        previous = battle["end"]
        before = dict(before_actions(battle["events"]))
        queen = False
        for event in battle["events"]:
            if event["skill_id"] not in (91163, 400019) or event["kind"] != "release":
                continue
            n, uid = event["source_line"], event["actor"]
            panels = before[n]
            actor = {k: v for k, (v, _) in panels[uid].items()}
            if event["skill_id"] == 91163:
                queen = "91166" in actor["sks"].split("#") and "suit_731_4" in actor["st"]
                continue
            _check(queen and not event["missing_fields"], "incomplete setup")
            segment, = [s for s in event["segments"] if s["entity"] != uid]
            target_id = segment["entity"]
            target = {k: v for k, (v, _) in panels[target_id].items()}
            row = compare(segment, profile(actor, target, resist_pct))
            after = {u["entity"]: u["fields"] for u in event["observed_fields"]}
            shield = int(after[uid]["hdv"].split(",")[0])
            prior = int(actor["hdv"].split(",")[0]) if "hdv" in actor else None
            row.update(config_line=config_line, resistance_pct=resist_pct, line=n,
                       attack_line=panels[uid]["ea3"][1], defense_line=panels[target_id]["ea4"][1],
                       hp_before=target["c0"], hp_after=after[target_id]["c0"],
                       shield_before=prior, shield_after=shield,
                       shield_matches=None if prior is None else
                       shield == min(20000, prior + FIXED_400019 * row["hits"]))
            result.append(row)
    _check(result, "no matching releases")
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    print(json.dumps(dict(mode="conditional", releases=inspect_session(parser.parse_args().log))))
