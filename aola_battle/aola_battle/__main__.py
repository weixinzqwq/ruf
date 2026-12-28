"""Offline CLI. Simulations and interactive matches share the same public API."""
import argparse
import json
from pathlib import Path

from .content import demo
from .replay import from_setup, record, replay, save


def describe(b, side, command):
    if command.kind == "skill":
        s = b.current(side).skills[command.index]
        stats = [f"先发 {s.priority}", f"PP {s.pp if s.pp is not None else '∞'}"]
        for label, value in (("威力", s.power), ("光能消耗", s.energy), ("耗血", s.hp_cost),
                             ("回复", s.heal), ("护盾", s.shield), ("冷却", s.cooldown)):
            if value:
                stats.append(f"{label} {value}")
        if s.hits > 1:
            stats.append(f"{s.hits} 段")
        if s.no_repeat and b.current(side).last_skill == s.id:
            stats.append("连用无效")
        return f"{s.name}  " + " · ".join(stats)
    if command.kind == "switch":
        u = b.teams[side][command.index]
        return f"换入 {u.name}  HP {u.hp}/{u.max_hp}"
    return {"item": "使用道具", "skip": "跳过"}[command.kind]


def choose(b, side, interactive):
    legal = b.legal(side)
    if not interactive:
        return legal[0]
    print("\n".join(f"{i+1}. {describe(b,side,c)}" for i,c in enumerate(legal)))
    while True:
        answer = input("选择编号 > ").strip()
        if answer.isdecimal() and 1 <= int(answer) <= len(legal):
            return legal[int(answer)-1]


def show_events(events, names, skills):
    for e in events:
        kind = e["kind"]
        who = names.get(e.get("uid"), "")
        if kind == "use":
            source = {"combo": "连击", "counter": "反击", "extra": "额外行动"}.get(e["source"], "使用")
            print(f"{who} {source}「{skills.get((e['uid'], e['skill']), e['skill'])}」")
        elif kind == "damage":
            print(f"  {who} 护盾吸收 {e['absorbed']}，损失 {e['lost']} HP，剩余 {e['hp_after']} HP")
        elif kind == "heal":
            print(f"  {who} 回复 {e['actual']} HP")
        elif kind == "accuracy" and not e["landed"]:
            print(f"  第 {e['segment']} 段未命中")
        elif kind == "outcome":
            reason = {"control": "受控无法出手", "repeat": "连用无效，仅扣 PP",
                      "resource": "资源不足", "blocked": "攻击被无效", "no_ally": "献祭失败"}
            if e["status"] in reason:
                print(f"{who} {reason[e['status']]}")
        elif kind in ("switch", "faint", "revive", "skip", "item", "transform"):
            label = {"switch": "上场", "faint": "阵亡", "revive": "复活", "skip": "跳过",
                     "item": "使用道具", "transform": "变身"}[kind]
            print(f"{who} {label}")


def run(b, play=False):
    while b.request:
        if play:
            names = {u.uid: ("我方" if i == 0 else "对方")+u.name
                     for i, team in enumerate(b.teams) for u in team}
            skills = {(u.uid, s.id): s.name for team in b.teams for u in team for s in u.skills}
            phase = {"normal": "选择行动", "replace": "选择替补", "extra": "额外选招"}[b.request.kind]
            print(f"\n第 {b.round} 回合  {phase}")
            for side in range(2):
                u = b.current(side)
                if u:
                    print(f"{names[u.uid]}  HP {u.hp}/{u.max_hp}  盾 {u.shield}  光能 {u.energy}")
        start = len(b.events)
        commands = {s: choose(b, s, play and s == 0) for s in b.request.sides}
        b.step(commands, b.request.id)
        if play:
            show_events(b.events[start:], names, skills)
    if play:
        print("达到模拟回合上限" if b.truncated else
              {(-1, -1): "双方同负", (1, -1): "我方获胜", (-1, 1): "对方获胜"}[b.result])
    return b


def main():
    parser = argparse.ArgumentParser(description="奥拉单打离线演练，内置阵容为合成样例")
    parser.add_argument("mode", choices=["demo", "play", "replay", "setup"], nargs="?", default="demo")
    parser.add_argument("--seed", type=int, default=7)
    parser.add_argument("--rounds", type=int, default=50)
    parser.add_argument("--input", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.mode == "replay" and not args.input:
        parser.error("replay needs --input")
    if args.mode == "setup" and not args.output:
        parser.error("setup needs --output")
    if args.input and args.output and args.input.resolve() == args.output.resolve():
        parser.error("input and output paths must differ")
    data = json.loads(args.input.read_text(encoding="utf-8-sig")) if args.input else None
    if args.mode == "replay":
        b = replay(data)
    else:
        b = from_setup(data) if data is not None else demo(args.seed, args.rounds)
        if args.mode == "setup":
            save(args.output, b.initial)
            return
        run(b, args.mode == "play")
    if args.output:
        save(args.output, record(b))
    print(json.dumps(dict(mode=args.mode, version=b.rules.version, seed=b.seed,
                          round=b.round, completed=b.completed, result=b.result,
                          truncated=b.truncated, decisions=len(b.history),
                          events=len(b.events), draws=b.draws, net_loss=b.audit()),
                     ensure_ascii=False))


if __name__ == "__main__":
    main()
