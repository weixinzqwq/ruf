"""Conditional direct damage checks for the 20261228-211548 live singles match."""
import argparse
import csv
import json
from fractions import Fraction
from pathlib import Path

from aola_battle import Battle, Rules
from aola_battle.content import bonuses, dragon, dragon_gear, xihe
from .records import before_actions, load
from .xihe_compare import _independent_w

SAMPLE = Path(__file__).resolve().parents[1] / "tests/fixtures/real/duel_211548.json"


def check(ok, message):
    if not ok:
        raise ValueError(message)


def extract(path):
    """No raw identifiers or free text leave the local session."""
    session = load(path, "duel")
    battle, = session["battles"]
    audit = session["audit"]
    check(battle["pvp"] and not battle["video"] and battle["end"] == 60
          and not session["failures"] and not battle["gaps"] and audit["writtenRows"] == 65
          and not any(audit[k] for k in ("gaps", "droppedLogRows", "droppedChunks")), "session gap")
    events = battle["events"]
    lines = {e["source_line"]: e for e in events}
    before = dict(before_actions(events))
    lead, sun = [o["entity"] for o in lines[9]["observed_fields"]]
    for n in (4, 7):
        team = lines[n]["observed_fields"]
        check(len(team) == 6 and all(not set(o["fields"]["st"].split(",")) &
              {f"ctkbuff_{k}" for k in range(3, 7)} for o in team), "team crystal mismatch")
    ally = lines[4]["local_only"]["pmmList"][0]["battleView"]["pmList"][1]["pmSView"]
    sacrificed, = lines[32]["local_only"]["pmInBagList"]
    check(sacrificed["uqi"] == ally["uqi"] and sacrificed["c0"] == 0 and ally["r"] == 5939,
          "wrong sacrifice")
    bench = lines[7]["observed_fields"][1]["entity"]
    snapshots = []
    for n in (46, 52, 55):
        p = next(o["fields"] for o in lines[n]["observed_fields"] if o["entity"] == bench)
        check(p["r"] == 6144, "unexpected replacement")
        snapshots.append([n, p["c0"], p["s0"]])
    entry, = lines[55]["segments"]
    check(entry["entity"] == bench and entry["hpType"] == [2]
          and entry["hpIncList"] == [snapshots[2][1] - snapshots[1][1]], "replacement loss")
    result = dict(panels={}, casts=[], reserve=snapshots)
    turn = 0
    acted = set()
    for e in events:
        if e["cmd"] == "2402":
            turn += 1
            acted.clear()
        if e["kind"] != "release":
            continue
        n, actor = e["source_line"], e["actor"]
        check(not e["missing_fields"] and actor in (lead, sun), "unresolved actor")
        other = sun if actor == lead else lead
        first = other not in acted
        acted.add(actor)
        after = {o["entity"]: o["fields"] for o in e["observed_fields"]}

        def checkpoint(uid, index):
            fields = before[n][uid]
            form = fields["r"][0]
            check(form in ((5672, 5673) if uid == lead else (5939,)), "wrong active form")
            check(all(fields[k][1] < n for k in ("ea3", "ea4", "c0", "bal")), "post-action leakage")
            tags = set(fields["st"][0].split(","))
            required = {"ctkbuff_16", "cbf_1339", "cbf_1161", "cbf_1005", "cbf_1176"}
            if uid == lead:
                required.update(("ctkbuff_10", "gqzs_9.0_9.0", "summonerBuffId_3:11", "suit_1343_4_1"))
                if form == 5673:
                    required.add("cbf_1001")
            else:
                required.update(("ctkbuff_1", "gqzs_9.0_11.5", "summonerBuffId_2:11", "suit_1599_4_1"))
            check(all(k in tags or any(t.startswith(k + "_") for t in tags) for k in required),
                  f"loadout divergence L{n}")
            panel = [fields[k][0] for k in ("ea3", "ea4")]
            check(result["panels"].setdefault(str(form), panel) == panel, "panel change")
            return [form, fields["c0"][1], fields["c0"][0], fields["s0"][0],
                    int(fields["bal"][0].split("#")[index]), after[uid]["c0"],
                    int(after[uid]["bal"].split("#")[index])]

        if e["skill_id"] == 330082:
            result["sacrifice"] = [before[n][lead]["c0"][0], sacrificed["s0"],
                                   after[lead]["c0"], after[lead]["s0"]]
            continue
        self_changes = []
        for z in e["segments"]:
            check(sum(z["hpIncList"]) == z["hpInc"], f"change sum L{n}")
            if z["entity"] == actor:
                self_changes = z["hpIncList"]
        if e["skill_id"] == 330076:
            result["guard"] = self_changes
            continue
        target, = [z for z in e["segments"] if z["entity"] == other]
        result["casts"].append(dict(line=n, turn=turn, skill=e["skill_id"], first=first,
                                    actor=checkpoint(actor, 2), target=checkpoint(other, 3),
                                    types=target["hpType"], amounts=target["hpIncList"],
                                    self_changes=self_changes))
    return result


def unit(data, state):
    form, _, hp, maximum, *_ = state
    if form == 5939:
        u = xihe.xihe()
        bonuses.equip(u, keys=(16, 1), book=(9, 11.5), summoner=(2, 11), tote=31,
                      account=bonuses.EXAMPLE_ACCOUNT)
    else:
        u = bonuses.equip(dragon.star_dragon(), "E")
        if form == 5673:
            u = u.transformation
    ea3, ea4 = data["panels"][str(form)]
    if form == 5673:
        # The unchanged packet panel is not the attack base used after sacrifice.
        check(ea3 == "6350#5420#2635#1#1#635#1#1#1#1#1", "unknown star base")
    else:
        u.sp_attack = sum(map(int, ea3.split("#")))
    u.sp_defense = sum(map(int, ea4.split("#")))
    u.hp, u.max_hp = hp, maximum
    return u


def hp_bonus_bounds(inputs, hp, maximum, damage):
    """Envelope for a hypothetical additive Y bonus, not a fitted skill formula."""
    share = Fraction(hp, maximum)
    # Remove only the provisional HP term. At r=255, W is affine in added Y here.
    y = Fraction(inputs["Y"]) - share
    base = _independent_w(dict(inputs, Y=y))
    slope = _independent_w(dict(inputs, Y=y+1)) - base
    check(inputs["r"] == 255 and slope > 0, "cannot invert HP term")
    # damage <= (base + slope * bonus) * r/255 < damage+1
    lower = max(0, (damage-base)/slope)
    upper = min(1, (Fraction((damage+1)*255, 217)-base)/slope)
    return dict(hp_pct=round(float(share)*100, 3), lower_pct=round(float(lower)*100, 3),
                upper_pct=round(float(upper)*100, 3))


def compare(data, *, freeze=False):
    """Condition on observed previous HP changes, not a fitted server roll."""
    rows = []
    for cast in data["casts"]:
        a, t = cast["actor"], cast["target"]
        b = Battle([[unit(data, a)], [unit(data, t)]], Rules(rolls=(255,)))
        u, v = b.current(0), b.current(1)
        if not cast["first"]:
            b.acted.add(v.uid)
        s = next(s for s in u.skills if s.id == cast["skill"])
        hp, count = t[2], 0
        for typ, amount in zip(cast["types"], cast["amounts"], strict=True):
            check(typ in (0, 1, 2), "unknown hpType")
            if typ != 2:
                check(amount < 0, "unexpected direct heal")
                # Random grade changes on first hit are visible only after the cast.
                idx = 4 if freeze or count == 0 else 6
                u.grades["sp_attack"], v.grades["sp_defense"] = a[idx], t[idx]
                v.hp, s.critical = hp, 100 * typ
                hit, = b._roll_hits(u, v, s, 1, None)
                trace = b.events[-1]["trace"]
                high = _independent_w(trace["inputs"])
                check(high == Fraction(trace["W"]) and int(high) == hit.amount, "arithmetic divergence")
                grid = [int(high * r / 255) for r in range(217, 256)]
                delta = min(grid, key=lambda value: abs(value + amount)) + amount
                bounds = hp_bonus_bounds(trace["inputs"], hp, t[3], -amount) if s.hp_scaling else None
                count += 1
                rows.append(dict(line=cast["line"], segment=count, skill=s.id, hp=hp,
                                 critical=bool(typ), observed=-amount, low=grid[0], mid=grid[19],
                                 high=grid[-1], nearest_delta=delta, inside=grid[0] <= -amount <= grid[-1],
                                 hp_bonus=bounds, trace=trace))
            hp = min(t[3], max(0, hp + amount))
        check(count == s.hits and hp == t[5], "target balance or hit count")
        check(min(a[3], a[2] + sum(cast["self_changes"])) == a[5], "actor balance")
    return rows


def diagnostics(data):
    """Keep follow-up hypotheses separate from the unchanged engine."""
    casts = {c["line"]: c for c in data["casts"]}
    four, eight = casts[46], casts[52]
    evidence = [(18, data["guard"][1]), (20, four["self_changes"][1]),
                (23, eight["self_changes"][1]), (31, four["self_changes"][0]),
                (31, eight["self_changes"][0])]
    # floor(stat * pct / 100) == observed
    low = max((value*100+pct-1)//pct for pct, value in evidence)
    high = min(((value+1)*100-1)//pct for pct, value in evidence)
    b = Battle([[unit(data, four["actor"])], [unit(data, four["target"])]], Rules())
    stat = dragon_gear.stat(b.current(0), "sp_attack")
    reserve = data["reserve"]
    hp = eight["target"][2]
    for i, amount in enumerate(eight["amounts"]):
        if hp > 0 and hp + amount <= 0:
            check(eight["types"][i] in (0, 1), "not direct lethal")
            break
        hp += amount
    else:
        raise ValueError("missing lethal segment")
    echo = []
    for c in (four, eight):
        direct = [-v for k, v in zip(c["types"], c["amounts"], strict=True) if k != 2]
        echo.append(dict(line=c["line"], total=sum(direct), last=direct[-1],
                         whole_cap=min(22500, sum(direct)*44//100),
                         last_only=direct[-1]*44//100))
    return dict(entry_attack=[low, high], echo=echo,
                first_if_full=reserve[0][2]-reserve[0][1], second=reserve[0][1]-reserve[1][1],
                lethal_overflow=-amount-hp, replacement_loss=reserve[1][1]-reserve[2][1],
                star_attack=stat, observed=[value for _, value in evidence],
                predicted=[stat*pct//100 for pct, _ in evidence])


def export_csv(path, rows):
    with path.open("w", encoding="utf-8-sig", newline="") as stream:
        out = csv.writer(stream, lineterminator="\n")
        out.writerow("回包行 技能 段 暴击 段前HP 实测 低217 中236 高255 最近档减实测 区间内 攻级 防级 P C D S N X Y Z u V Qeff".split()
                     + ["暂用线性血量项(%)", "推算血量增伤下界(%)", "推算血量增伤上界(%)"])
        for row in rows:
            trace = row["trace"]
            x = trace["inputs"]
            out.writerow([row[k] for k in ("line", "skill", "segment", "critical", "hp",
                                           "observed", "low", "mid", "high", "nearest_delta", "inside")]
                         + [trace["used_attack_grade"], x["defense_grade"]]
                         + [round(float(Fraction((x if k in ("X", "Y", "Z", "V") else trace)[k])), 8)
                            for k in "P C D S N X Y Z u V Qeff".split()]
                         + [(row["hp_bonus"] or {}).get(k) for k in ("hp_pct", "lower_pct", "upper_pct")])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path, help="recheck local evidence against the anonymous sample")
    parser.add_argument("--csv", type=Path, help="export per-segment operands")
    args = parser.parse_args()
    data = json.loads(SAMPLE.read_text(encoding="utf-8"))
    if args.log:
        check(extract(args.log) == data, "source differs from sample")
    rows = compare(data)
    if args.csv:
        export_csv(args.csv, rows)
    print(json.dumps(dict(segments=rows, inside=sum(r["inside"] for r in rows),
                          exact=sum(r["nearest_delta"] == 0 for r in rows),
                          diagnostics=diagnostics(data)), indent=2))


if __name__ == "__main__":
    main()
