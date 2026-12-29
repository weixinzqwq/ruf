"""Offline CLI. Simulations and interactive matches share the same public API."""
import argparse
import json
from pathlib import Path

from .content import demo
from .content.du_moves import IMMORTAL_COSTS
from .content.xihe import EXILE
from .replay import from_setup, record, replay, save


def describe(b, side, command):
    if command.kind == "skill":
        s = b.current(side).skills[command.index]
        priority = 250 if b.request.kind == "extra" and s.id != EXILE else s.priority
        if b.request.source == "du_suit":
            priority = 300
        stats = [f"先发 {priority}", f"PP {s.pp if s.pp is not None else '∞'}"]
        if s.hp_cost_pct:
            stats.append(f"耗当前 HP {s.hp_cost_pct}%")
        if s.transform:
            stats.append("献祭首个存活替补 · 限一次")
        if s.id == EXILE:
            stats.append("独立指令 · 仍需选本次行动")
        if s.id == 500000:
            stats.append("本次行动后变身 · 仍需选择技能或道具")
        if s.id in IMMORTAL_COSTS:
            stats.append(f"消耗不朽者体力 {IMMORTAL_COSTS[s.id]}")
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
        pair = b.rules.content == "xihe-dragon.singles.v1"
        du_match = b.rules.content == "du-xihe.singles.v1"
        if (du_match or pair or (b.rules.content == "star-dragon.singles.v1" and side == 0)) and b.request.kind != "replace":
            choices = [c for c in legal if c.kind == "skill"]
            order = (330082, 330084, 330083, 330077, 410055, 320094)
            if du_match and side == 0:
                order = (500000, 490003, 490002, 500004, 500002, 500001)
            elif (pair and side == 0) or du_match:
                order = (390113, 390111, 320142, 440133)
            elif pair and b.round == 1:
                order = (330077, 410055, 320094) + order
            for skill_id in order:
                for c in choices:
                    if b.current(side).skills[c.index].id == skill_id:
                        return c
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
            source = {"combo": "连击", "counter": "反击", "extra": "额外行动", "du_suit": "套装行动",
                      "shadow": "叠影斩", "du_form": "变身行动"}.get(e["source"], "使用")
            print(f"{who} {source}「{skills.get((e['uid'], e['skill']), e['skill'])}」")
        elif kind == "du_form":
            print("渡变为不朽者" if e["form"] == 5226 else "渡恢复本体")
        elif kind == "du_cost":
            print(f"  不朽者消耗 {e['amount']} 体力，剩余 {e['remaining']}")
        elif kind == "damage":
            print(f"  {who} 护盾吸收 {e['absorbed']}，损失 {e['lost']} HP，剩余 {e['hp_after']} HP")
        elif kind == "heal":
            print(f"  {who} 回复 {e['actual']} HP")
        elif kind == "end_hp":
            print(f"  {who} 回合末体力 {e['hp_before']} → {e['hp_after']}")
        elif kind == "star_domain":
            print(f"  {who} 的星神之域挡下了本次攻击")
        elif kind == "track":
            print(f"  {who} 星轨剩余 {e['layers']} 层")
        elif kind in ("exile", "return", "recall"):
            label = {"exile": "被放逐", "return": "从时隙返回", "recall": "由星轨复活"}[kind]
            print(f"  {who} {label}")
        elif kind in ("star_echo", "overflow"):
            label = "寂照恒宙" if kind == "star_echo" else "溢伤传导"
            print(f"  {label} → {names[e['target']]}  {e['amount']}")
        elif kind == "sacrifice":
            print(f"  献祭 {who}")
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
            if b.request.source == "after_exile_choice":
                print("已选择晷界逐离，请继续选择行动。")
            if b.request.source == "after_core_choice":
                print("已选择生命之核，请继续选择行动。")
            for side in range(2):
                u = b.current(side)
                if u:
                    print(f"{names[u.uid]}  HP {u.hp}/{u.max_hp}  盾 {u.shield}  光能 {u.energy}")
                    if "mtsk" in u.gear_state and not u.gear_state.get("body_lost"):
                        _, hp, cap = u.gear_state["mtsk"]
                        print(f"  不朽者体力 {hp}/{cap}")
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
    parser = argparse.ArgumentParser(description="奥拉单打离线演练，--dragon 可试玩上古星龙")
    parser.add_argument("mode", choices=["demo", "play", "replay", "setup"], nargs="?", default="demo")
    parser.add_argument("--seed", type=int, default=7)
    parser.add_argument("--rounds", type=int, default=50)
    parser.add_argument("--input", type=Path)
    parser.add_argument("--output", type=Path)
    presets = parser.add_mutually_exclusive_group()
    presets.add_argument("--dragon", action="store_true", help="使用上古星龙 6v6 单打演练阵容")
    presets.add_argument("--xihe", action="store_true", help="我方羲和对上古星龙，6v6 单打")
    presets.add_argument("--du", action="store_true", help="我方渡对羲和，6v6 单打")
    parser.add_argument("--attack", type=int, choices=(330077, 410055, 320094),
                        help="指定星龙的可替换攻击技能")
    args = parser.parse_args()
    if (args.dragon or args.xihe or args.du) and args.input:
        parser.error("presets and --input are alternative setups")
    if args.attack and not (args.dragon or args.xihe):
        parser.error("--attack requires --dragon or --xihe")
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
        if args.du:
            from .content.du import practice
            b = practice(args.seed, args.rounds)
        elif args.xihe:
            from .content.xihe import practice
            b = practice(args.seed, args.rounds, args.attack or 330077)
        elif args.dragon:
            from .content.dragon import practice
            b = practice(args.seed, args.rounds, args.attack or 330077)
        else:
            b = from_setup(data) if data is not None else demo(args.seed, args.rounds)
        if args.mode == "setup":
            save(args.output, b.initial)
            return
        run(b, args.mode == "play")
    if args.output:
        save(args.output, record(b))
    print(json.dumps(dict(mode=args.mode, version=b.rules.version, content=b.rules.content, seed=b.seed,
                          round=b.round, completed=b.completed, result=b.result,
                          truncated=b.truncated, decisions=len(b.history),
                          events=len(b.events), draws=b.draws, net_loss=b.audit()),
                     ensure_ascii=False))


if __name__ == "__main__":
    main()
