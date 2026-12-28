"""Compare partial 2411 observations and independently check a simulated duel."""
import argparse
from fractions import Fraction
import json
from math import floor
from pathlib import Path

from aola_battle.core import Battle
from aola_battle.content import bonuses
from aola_battle.content.xihe import xihe
from aola_battle.domain import Command, Effect, GRADES, Rules, Unit
from aola_battle.formula import panel_stats
from aola_battle.replay import replay
from .records import before_actions, double_edge, load

FIXTURE = Path(__file__).resolve().parents[1] / "tests/fixtures/real/xihe.json"
WINDOWS = {"X": "175537", "R11": "175659", "BC": "011045"}


def _check(ok, message):
    if not ok:
        raise ValueError(message)


def _markers(actor):
    markers = {"ctkbuff_1", "ctkbuff_16", "cbf_1005", "cbf_1176", "cbf_1339",
               "suit_1599_4_1" if actor else "suit_843_4_1",
               "gqzs_9.0_11.5" if actor else "gqzs_9.0_9.0"}
    if actor:
        markers.update(("cbf_1161", "xdwct_31"))
    return markers


def _panel(history, field, after):
    """Only export damage-relevant numeric fields and known status markers."""
    panel = {key: item[0] for key, item in history.items()}
    actor = field == "ea3"
    tags = {t.rsplit("_", 1)[0] if t.startswith("cbf_") else t for t in panel["st"].split(",")}
    _check(str(390114 if actor else 490004) in panel["sks"].split("#"), "missing passive")
    row = {key: panel[key] for key in ("r", "lv", "t", "t1", "c0", "s0", "bal", field)}
    return dict(row, panel_line=history[field][1], after=after, markers=sorted(tags & _markers(actor)),
                double_edge=double_edge(panel))


def _team_keys(events):
    keys = {}
    for event in events:
        if event["cmd"] not in ("2303", "2304"):
            continue
        packet = event["local_only"]
        for side in packet.get("pmmList") or packet["b"]:
            pets = [p["pmSView"] for p in side["battleView"]["pmList"]]
            keys[pets[0]["r"]] = sorted(i for p in pets for i in (3, 4, 5, 6)
                                        if f"ctkbuff_{i}" in p["st"].split(","))
    _check(keys == {5939: [3], 5225: []}, "different team keys")


def _track_changes(events):
    changes = []
    for event in events:
        for observed in event["observed_fields"]:
            fields = observed["fields"]
            for tag in (fields.get("st") or "").split(","):
                if tag.startswith("cbf_1557_"):
                    turns, layers = map(int, tag.split("_")[2:])
                    state = [fields["r"], turns, layers]
                    if not changes or changes[-1][1:] != state:
                        changes.append([event["source_line"], *state])
    return changes


def extract(folder):
    """Rebuild the allow-listed samples, keeping private instance IDs local."""
    samples = {"observed": [], "missing_panels": [], "track": {}}
    for alias, time in WINDOWS.items():
        path, = folder.glob(f"aola-recv-20261228-{time}-*.jsonl")
        session = load(path, alias)
        battle, = session["battles"]
        _check(session["audit"] and not session["failures"] and not battle["gaps"],
               f"{alias}: missing audit or parse gap")
        events = battle["events"]
        samples["track"][alias] = _track_changes(events)
        if alias != "BC":
            _check(battle["pvp"] and not battle["video"], "expected live PvP")
            _team_keys(events)
        before = dict(before_actions(events))
        for e in events:
            if e["kind"] != "release" or e["skill_id"] not in (390111, 330083, 330084):
                continue
            _check(not e["missing_fields"], "incomplete release")
            n, actor = e["source_line"], e["actor"]
            target, = [z for z in e["segments"] if z["entity"] != actor]
            defender = target["entity"]
            a, t = before[n][actor], before[n][defender]
            row = dict(log=alias, line=n, skill=e["skill_id"],
                       hpType=target["hpType"], hpIncList=target["hpIncList"], hpInc=target["hpInc"])
            if alias == "BC":
                _check(a["r"][0] == 5673 and "ea3" not in a and "ea4" not in t,
                       "unexpected BC panel evidence")
                samples["missing_panels"].append(dict(row, target=t["r"][0]))
                continue
            heal, = [z for z in e["segments"] if z["entity"] == actor]
            _check(heal["hpType"] == [2] and heal["hpIncList"] == [heal["hpInc"]], "unexpected heal")
            post = {o["entity"]: o["fields"]["c0"] for o in e["observed_fields"]}
            samples["observed"].append(dict(row, actor=_panel(a, "ea3", post[actor]),
                                            target=_panel(t, "ea4", post[defender]), heal=heal["hpInc"]))
    return samples


def _simulate(a, t, critical, r, account):
    """One known hit, with a 5225 defensive snapshot and no opponent action."""
    attack, defense = panel_stats(a, t, "special")
    u = xihe(account=account)
    _check((u.form, u.level, u.sp_attack, u.max_hp) == (a["r"], a["lv"], attack, a["s0"]),
           "different Xihe panel")
    u.hp = a["c0"]
    skill = u.skills[0]
    _check(skill.id == 390111, "expected 390111")
    skill.accuracy, skill.critical = 100, int(critical) * 100
    # Passive 490004 (direct and fixed resistance), suit 843 (star dream).
    target = Unit("du", "渡", t["c0"], t["s0"], 1, [], form=t["r"], level=t["lv"],
                  sp_defense=defense, element=t["t"], light=True,
                  effects={k: Effect(k, 999, amount=pct) for k, pct in
                           (("cbf_1005", 50), ("cbf_1176", 40), ("cbf_1339", 50))})
    bonuses.equip(target, "R11_5225", account=account)
    b = Battle([[u], [target]], Rules(rolls=(r,)))
    # Each packet is a separate pre-action checkpoint, including the re-entry at L67.
    for side, panel in enumerate((a, t)):
        actor = b.current(side)
        actor.grades = dict(zip(GRADES, map(int, panel["bal"].split("#")), strict=True))
        b._book(actor, "observed_grades")
    b.step({0: Command("skill", 0), 1: Command("skip")}, b.request.id)
    trace, = [e["trace"] for e in b.events if e["kind"] == "formula"]
    _check((trace["inputs"]["r"], trace["inputs"]["critical"]) == (r, critical),
           "forced conditions changed")
    direct, = [e["direct"] for e in b.events if e["kind"] == "hit"]
    damage = [e for e in b.events if e["kind"] == "damage" and e["uid"] == target.uid]
    fixed, = [e["amount"] for e in damage if e["source"] == "additional"]
    heal, = [e for e in b.events if e["kind"] == "heal" and e["source"] == "first_hit_heal"]
    return direct, fixed, heal["requested"], heal["actual"], tuple(e["source"] for e in damage)


def compare(row, account=None):
    """Compare the full conditional roll grid. Never infer a roll from observed loss."""
    if account is None:
        account = bonuses.EXAMPLE_ACCOUNT
    a, t = row["actor"], row["target"]
    _check((row["skill"], a["r"], t["r"], a["t"], a["t1"], t["t"], t["t1"])
           == (390111, 5939, 5225, 38, 38, 48, 48), "different matchup")
    _check(set(a["markers"]) == _markers(True) and set(t["markers"]) == _markers(False)
           and not a["double_edge"] and t["double_edge"], "unexpected bonus profile")
    _check(a["panel_line"] < row["line"] and t["panel_line"] < row["line"], "post-action input")
    _check(row["hpType"] in ([2, 0], [2, 1]) and len(row["hpIncList"]) == 2
           and max(row["hpIncList"]) < 0, "unexpected fixed/direct segments")
    _check(sum(row["hpIncList"]) == row["hpInc"] == t["after"] - t["c0"]
           and a["after"] == min(a["s0"], a["c0"] + row["heal"]), "HP ledger mismatch")
    critical = row["hpType"][1] == 1
    fixed, direct = map(abs, row["hpIncList"])
    sims = [_simulate(a, t, critical, r, account) for r in range(217, 256)]
    (fixed_sim, heal, actual, order), = {s[1:] for s in sims}
    values = [s[0] for s in sims]
    return dict(log=row["log"], line=row["line"], critical=critical,
                direct=direct, model=[values[0], values[19], values[-1]],
                mid_delta=values[19]-direct, in_range=min(values) <= direct <= max(values),
                on_grid=direct in values, nearest_delta=min(values, key=lambda x: abs(x-direct))-direct,
                fixed_model=fixed_sim, fixed_delta=fixed_sim-fixed,
                heal_model=heal, heal_delta=heal-row["heal"], actual_heal=actual,
                actual_heal_delta=actual-(a["after"]-a["c0"]),
                packet_order=["additional", "direct"], engine_order=list(order))


def _independent_w(x):
    """Re-evaluate §§1–4 from logged operands without calling the engine's formula."""
    def n(key):
        return Fraction(str(x[key]))

    def grade(i):
        return Fraction(4 + i, 4) if i >= 0 else Fraction(4, 4 - i)

    g = x["as_attack_grade"] if x["as_attack_grade"] is not None else x["attack_grade"]
    d = (n("attack") * n("attack_factor") + n("before_grade")) * grade(g) + n("after_grade")
    s = n("defense") * n("defense_factor") * grade(x["defense_grade"])
    penetration = x["penetration"] or (45 if x["heaven_sword"] else 0)
    if penetration:
        s = max(s * Fraction(100 - penetration, 100), 2000)
    k = (n("level") * 8 + 40) / 1000
    power = (n("power") + n("p0")) * (n("a") + n("b")) * n("c")
    critical = Fraction(3, 2) + n("cd") if x["critical"] else 1
    resistance = min(1, max(0, n("resistance") + n("resistance_delta")))
    a = n("X") * (1 - resistance)
    q = (a + min(a, 1) * n("Y")) * n("Z")
    return max(0, (k * power * critical * d / s + 8) * n("R") * (1 + n("T"))
               * n("r") / 255 * q * n("V"))


def compare_replay(path):
    """Verify the whole replay first, then only compare hits between the named leads."""
    data = json.loads(path.read_text(encoding="utf-8"))
    replay(data)
    leads = [(team[0]["uid"], team[0]["form"]) for team in data["initial"]["teams"]]
    _check(leads == [("xihe", 5939), ("dragon", 5672)], "expected a --xihe replay")
    rows, formulas = [], {}
    for e in data["events"]:
        if {e.get("uid"), e.get("target")} != {"xihe", "dragon"}:
            continue
        if e["kind"] == "formula":
            formulas[e["parent"], e["segment"]] = e["trace"]
        if e["kind"] != "hit" or e["direct"] is None:
            continue
        trace = formulas.pop((e["parent"], e["segment"]))
        cap = e["cap"]
        x = trace["inputs"]
        raw = _independent_w(x)
        _check(raw == Fraction(trace["W"]) == Fraction(cap["raw"]), "W divergence")
        amount = raw
        if cap["skill_cap"] is not None and Fraction(cap["total"]) > cap["skill_cap"]:
            amount *= cap["skill_cap"] / Fraction(cap["total"])
        if cap["hit_cap"] is not None:
            amount = min(amount, cap["hit_cap"])
        _check(floor(amount) == cap["amount"] == e["direct"], "settlement divergence")
        rows.append(dict(round=e["round"], release=e["release"], actor=e["uid"], skill=e["skill"],
                         segment=e["segment"], critical=x["critical"], roll=x["r"],
                         direct=e["direct"], recomputed=floor(amount), delta=floor(amount)-e["direct"]))
    _check(rows and not formulas, "incomplete pair trace")
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--logs", type=Path, help="verify the fixture against the local receive logs")
    parser.add_argument("--replay", type=Path, help="independent arithmetic check of a --xihe replay")
    profiles = parser.add_mutually_exclusive_group()
    profiles.add_argument("--no-account", action="store_true", help="omit guild, trainer and tree bonuses")
    profiles.add_argument("--flat-only", action="store_true", help="only §6 guild and trainer attack")
    args = parser.parse_args()
    samples = json.loads(FIXTURE.read_text(encoding="utf-8"))
    if args.logs:
        _check(extract(args.logs) == samples, "source and fixture diverged")
    account = {} if args.no_account else bonuses.EXAMPLE_ACCOUNT
    if args.flat_only:
        account = {k: bonuses.EXAMPLE_ACCOUNT[k] for k in ("guild_attack", "trainer_attack")}
    result = dict(account=account, forced=["hit", "critical"], roll_grid=[217, 255],
                  conditional=[compare(row, account) for row in samples["observed"]],
                  missing_panels=samples["missing_panels"], track=samples["track"])
    if args.replay:
        result["simulated_pair"] = compare_replay(args.replay)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
