# 奥拉星离线单打模拟器

在这个目录运行 Python 3.12 或更高版本。试玩、生成阵容和重放只用标准库，不需要启动游戏。内置的巡风、磐石是合成样例，双方各有一只在场和一只替补。双方可以换宠、用技能、用道具和跳过。

## 试玩渡对羲和

~~~powershell
Set-Location D:\game\aola_ruffle\aola_battle
python -B -m aola_battle play --du
python -B -m aola_battle demo --du --seed 7 --output local/du.json
python -B -m aola_battle replay --input local/du.json
python -B -m verification.du_compare
~~~

不朽者体力足够时，可先选生命之核，再选择本体技能或道具，行动后进入变身选招。见[两条体力与调度规则](reports/P2-du.md)、[全部技能](docs/du_moves.md)、[装备和魂卡](docs/du_loadout.md)、[实战逐笔复算](reports/du_compare.md)。当前直伤仍有差异。

## 核对实战回合末

运行 `python -B -m verification.end_compare --csv local/end_2423.csv` 复算五场脱敏单打数据。当前有一处烬耀守命 CD 差异，命令会返回 1。见[逐轮报告和原日志复查方法](reports/end_2423.md)。

## 试玩羲和对上古星龙

~~~powershell
Set-Location D:\game\aola_ruffle\aola_battle
python -m aola_battle play --xihe
python -m aola_battle demo --xihe --seed 7 --output local/pair.json
python -m aola_battle replay --input local/pair.json
python -m verification.xihe_compare --replay local/pair.json
~~~

你操作羲和。首发可选参商错刃、流云叠影、曦光逆刻或独立指令晷界逐离。星龙先尝试苍陨衡星，第二回合尝试圣祭。种子 7 展示首击被挡后命运回合再次出手，种子 2 还能看到羲和使用爆发。两边各有五只演练替补。导出阵容用 `setup --xihe --output local/pair-setup.json`。

默认接入[晶钥、召唤师与账号](docs/bonuses.md)。见[羲和技能和状态](reports/P2-xihe.md)及[伤害差分](reports/xihe_compare.md)。不传 `--replay` 也可直接复算三次羲和攻击渡的脱敏样本。另用 `python -m verification.duel_211548` 复算[两只首发实战互攻的 20 段直伤](reports/duel_211548.md)。

## 试玩上古星龙

~~~powershell
Set-Location D:\game\aola_ruffle\aola_battle
python -m aola_battle play --dragon --output local/dragon.replay.json
python -m aola_battle replay --input local/dragon.replay.json
~~~

默认第 1 回合输入 `4` 发动「宸星圣祭」，再输入 `1` 选择「逆衡星规」。也可以先用 `3` 体验「苍陨衡星」的两段攻击和一次连击。菜单会随光能、PP 和形态改变，后续以屏幕编号为准。

`--dragon` 使用真实技能、1343 套装和样本 E 的面板及魂卡，五只队友和六只对手是演练用亚比。`--attack 410055` 或 `--attack 320094` 可替换默认的 330077。用 `demo --dragon` 自动运行，或用 `setup --dragon --output local/dragon.json` 导出可编辑阵容。自动星龙优先圣祭，随后优先爆发和四段攻击。详见[技能说明、用户确认与验收](reports/P2-star-dragon.md)。

## 基础合成对局

~~~powershell
Set-Location D:\game\aola_ruffle\aola_battle
python -m aola_battle play --output local/my-game.json
python -m aola_battle replay --input local/my-game.json
~~~

输入行动编号。对手固定选择第一个合法动作。阵亡时选择替补，额外行动会再次请求技能。结果数组按我方、对方排列，胜为 1，负为 −1，双方全灭为同负。`truncated=true` 表示达到模拟预算，双方记 0。`net_loss` 是各实例初始与最终 HP 的差值，包含回血影响。

## 复现和自定义

~~~powershell
python -m aola_battle demo --seed 7 --output local/demo.replay.json
python -m aola_battle replay --input local/demo.replay.json
python -m aola_battle setup --seed 7 --output local/teams.json
python -m aola_battle play --input local/teams.json
~~~

- `demo` 让双方都选第一个合法动作。种子 7 的参考结果为第 9 回合我方获胜，完成 8 个回合末，11 次决策，451 个事件，41 次抽样。
- `setup` 导出可编辑的初始状态。修改 `teams`、`rules` 和 `seed` 后用 `--input` 载入，文件内的种子和回合预算优先。队内第一只首发，所有实例的 `uid` 全局唯一。`skills` 中的 `power` 走公式，`damage` 供人工指定每段伤害，二者互斥。`priority` 为技能先发度，`switch_priority`、`item_priority`、`skip_priority` 为模式参数。完整字段见[数据定义](aola_battle/domain/__init__.py)。
- `replay` 读取模拟器回放，重新执行指令，核对事件和终态。游戏原始收包另走[证据提取流程](reports/P0.md)。`local/` 不跟踪，重复使用相同输出路径会覆盖文件。

## 从 Python 调用

~~~python
from aola_battle import demo

battle = demo(seed=7)
while battle.request:
    decision = battle.request
    actions = {side: battle.legal(side)[0] for side in decision.sides}
    battle.step(actions, decision.id)
print(battle.result, battle.audit())
~~~

需要比较不同选招时在决策处用 `battle.clone()`。裁判对象含隐藏状态，策略只读取 [BattleEnv 的本方观测及动作掩码](docs/encoding.md)。环境支持每方最多六只的合成单打。当前[正式训练名单](reports/eligible_rosters.json)为空。

## 验收入口

| 任务 | 结果与限制 |
|---|---|
| 配置、日志和羲和背包观测 | [P0](reports/P0.md) · [字段来源](docs/sources.md) |
| 单打结算、克隆、重放、审计 | [P1](reports/P1.md) · [规则范围](docs/rules.md) |
| 直伤、护盾、限伤和技能片段 | [P2](reports/P2.md) · [公式](docs/formula.md) · [覆盖表](docs/coverage.md) |
| 真实记录对齐和伤害比较 | [P3](reports/P3.md) · [木人桩 617 段复算](reports/conditional.md) |
| 决策、可见信息和合法动作 | [P4.1](reports/P4.1.md) |

在安装了 pytest 8 或以上版本的解释器中运行 `python -m pytest -q tests`。目前没有接入游戏、训练脚本、双打调度或完整的 Boss 模式。后续任务和各项通过条件见[执行方案](../aola_battle_engine_execution_plan.md)。
