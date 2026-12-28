"""Project one offline match per input, comparing only opposing negative hpIncList entries.

The caller must bind the same anonymous unit IDs in the setup and the reference.
Never extract choices or predictions from a received skill display.
"""
from aola_battle.replay import replay


def _row(seq, actor, skill, target, losses):
    return dict(battle_id="single", cmd="2411", source_line=seq, actor=actor,
                skill_id=skill, targets=[dict(entity=target)], losses=losses)


def recorded_damage(events):
    if len({e["battle_id"] for e in events}) > 1:
        raise ValueError("select one battle before comparing")
    result = []
    for event in events:
        if event["kind"] != "release":
            continue
        for s in event.get("segments", []):
            losses = [-n for n in s.get("hpIncList", []) if n < 0]
            if s.get("entity") != event.get("actor") and losses:
                if not s.get("entity") or not event.get("actor") or not event.get("skill_id"):
                    raise ValueError(f"missing identity at line {event['source_line']}")
                result.append(_row(event["source_line"], event["actor"],
                                   event["skill_id"], s["entity"], losses))
    return result


def simulated_damage(data):
    battle = replay(data)
    by_release = {}
    for e in battle.events:
        if e["kind"] != "hit":
            continue
        key = (e["release"], e["target"])
        row = by_release.setdefault(key, _row(e["seq"], e["uid"], e["skill"], e["target"], []))
        row["losses"].extend(n for n in (e["direct"], e["fixed"]) if n)
        row.setdefault("rule_trace", []).append({"segment":e["segment"], "cap":e["cap"]})
    return [r for r in by_release.values() if r["losses"]]
