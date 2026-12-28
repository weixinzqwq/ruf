# P4.1 单打编码

适用规则为 `singles.synthetic.v1`，固定阵容单打。环境编码版本为 `singles.v1.K`，K 是此环境支持的最大技能数。构造时可指定支持名单的统一 `max_skills`。默认按第一次开局的两队及已配替换形态取最大技能数，之后保持不变。超过 K 或单队超过 6 只时拒绝开局。当前用具名的结构化数据，所有数值保留原值，无归一化。训练用的定长数值张量仍未交付。

## 一次决策

在 `aola_battle/` 下用 Python 3.12 以上运行。协调器持有裁判，策略只接收属于自己的不可变观测。两方策略使用同一坐标系，局外字典的键仍取绝对方号 0、1。

```python
from random import Random
from aola_battle.content import example_teams
from rl.env import BattleEnv
from rl.baselines import first_legal, random_legal

env = BattleEnv()
rng = Random(9001)
obs = env.reset(seed=13, lineup=example_teams())
while env.result() is None:
    inputs = {}
    for side, view in enumerate(obs):
        if 0 in view.required:
            inputs[side] = first_legal(view) if side == 0 else random_legal(view, rng)
    obs, rewards, terminated, truncated, info = env.step(inputs)
print(rewards, terminated, truncated)
```

`step` 在写入前核对需行动方、局内决策序号、索引范围及掩码，缺少输入、非请求方提交或过期输入抛出 `ValueError`。禁止使用另一方观测作输入。`clone()` 复制状态、随机流和两方的独立收包历史，供协调器分支验证。非终局奖励 (0, 0)，终局按双方各自结果给分，同负 (−1, −1)。回合预算用尽按截断处理，奖励 (0, 0)。`info` 仅有公开回合号。异常传播给协调器，中止该批采样。

## 编码表

| 对象 | 顺序及含义 |
|---|---|
| Observation | version、decision（局内从 1 开始的决策序号）、kind（normal、replace、extra、end）、trigger（额外选择来源）、round、required、active、teams、history、mask |
| required、active | 0 是己方，1 是对方。required 只列需提交的相对方号。active 长 2，每项为当前背包下标，空位 −1 |
| teams | 己方、对方各 6 个位置，保留背包顺序，空位 None。公开坐标用（相对方号，背包下标），不交付局内实体 ID |
| UnitView | name、form、hp、max_hp、shield、shield_max、energy、grades、effects、equipment、cards、skills、unplaced_pp、st、bal、sources、track、exile |
| track、exile | 星轨层数与时隙剩余回合，缺测为 None。换下后星轨由槽位继承，放逐期间 HP 投影为 0，返回时只刷新状态与 HP |
| grades、effects | 八项能力等级按键排序，Buff 按可见 ID 排序并保留剩余回合。装备与魂卡保留标识。列表按实长编码，空列表与未知 None 分开 |
| skills | 长 K，空槽 None。每槽为 id、name、pp、max_pp、cd。合成样本中 PP 无上限时 pp 和 max_pp 均为 None，0 表示用尽。只有己方在场技能提供真实 CD。对手和背包 CD 为 None |
| unplaced_pp | 脱敏片段只提供部分 PP 时，按技能 ID 保留原串，绝不猜槽位。st、bal 保留已下发的串 |
| sources | 字段名与最后一次收到的来源号。真实片段用原始行号，合成局用公开决策号。c0、s0 分别是体力和上限，pp:ID 表示逐技能 PP。无来源为未知 |
| history | 按发生顺序的 PublicEvent 序列。每条依次为 round、kind、actor、skill、target、amount、hp。开局、已使用技能、命中、已执行换宠、道具、跳过、阵亡、复活及变身按白名单投影，不含调试事件序号、待执行队列和随机流 |
| mask | 长 K+8。0 到 K−1 为当前技能槽，K 到 K+5 为切换或补位至对应背包位置，K+6 为当前单一道具，K+7 为跳过。单打技能目标由内核确定。非请求方全为 False |

`env.encode(Command(...))` 与 `env.decode(index)` 双向转换。`Action(view.decision, index)` 表示本次提交。两个烟测策略按掩码选取首个合法项或等概率合法项，后者接收独立的 `random.Random`。

## R11 的时点

选择晷界逐离时沿用技能下标，不扩大掩码。系统暂停等待同一方提交原本的普通或额外选择，尚未出手的对手动作不进入公开历史。已入队的逐离不能再次选择，任一队仅一名可出战成员时也不可选。额外选择完成后，逐离保持 109 先发度，其余额外技能使用 250。

开局按两队全表初始化。每次公开决策同步在场快照，离场时读取离场快照，替补只接受明确下发的字段。合成圣祭事件明确记录被献祭者 HP 归零，仅更新该字段。协调器可用 `receive_bench(viewer, owner, slot, fields)` 输入某视角的背包增量。两侧各用独立的 `verification.records.History`，缺字段和未列出的实例沿用原值，0 与明确清空的字符串会覆盖旧值。传入 grades、effects 时用完整字典。

`infer_cd` 仅接受公开可证的起始 CD、逐回合末在场记录和已知计时条件。历史缺失传 None。`excludes_switch` 仅在公开证据可排除受阻、失效、改序，换宠先发严格更高，己方已出招且对方尚未行动时排除普通换宠。两个推断均独立于裁判，不写入直接观测。实际场次未验证的配置不得用于推断。
