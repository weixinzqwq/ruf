# 机制与内容覆盖

这里的“已测”表示自动化断言通过。实战证据单列。测试名称中的编号表示相关分支，完整验收仍以[执行方案](../../aola_battle_engine_execution_plan.md)为准。

| 模块 | 已测入口 | 尚未覆盖或需核实 |
|---|---|---|
| 晶钥、召唤师、账号、魂器 | [加成与校验](bonuses.md)、[用例](../tests/content/test_bonuses.py) | 同 ID 团队晶钥叠加、部分召唤师交互和巨化作用基数仍需更多样本 |
| 5939 羲和 | [技能与状态](../reports/P2-xihe.md)、[套装及魂卡](xihe_loadout.md)、[双向差分](../reports/xihe_compare.md) | [羲和与星龙实战](../reports/duel_211548.md)修正星神特攻后 16/20 段在暂用区间内，取整、溢伤、背包扣血与暴击概率待核实 |
| 回合末、星轨与渡 500000 | [结算顺序与补位](../tests/core/test_round_end.py)、[燃烧与储量](../tests/content/test_life_core.py)、[2423 实战差分](../reports/end_2423.md) | 星轨归零、负体力时的百分比基数、330076 CD、盾值需补证 |
| 5225、5226 渡 | [双形态和行动](../reports/P2-du.md)、[技能](du_moves.md)、[装配](du_loadout.md)、[实战差分](../reports/du_compare.md) | 直伤、带负数的不朽者体力、跨技能附加固伤与不朽者单独存活的行为需补证 |
| 先发、速度、资源、技能失败 | [轮次](../tests/core/test_turns.py)、[交互](../tests/core/test_interactions.py) | 真实先发度表、全部 O03 和 M05 多行动组合 |
| 持续效果、控制、等级 | [效果](../tests/core/test_effects.py)、[交互](../tests/core/test_interactions.py) | 不同内容的驱散顺序、异常概率和通用免疫 |
| 公式、护盾、限伤、无效 | [数值](../tests/formula)、[整招结算](../tests/scenarios/test_protection.py) | 随机分布、缺少的乘区输入、单打实际落血 |
| 多段、补位、复活和反击 | [反应与补位](../tests/scenarios/test_reactions.py)、[回放](../tests/replay) | M11 全组合、特殊复活时点、通用召唤与退场 |
| 5672、5673 上古星龙 | [6v6 技能、被动、形态与装备魂卡](../reports/P2-star-dragon.md)及[内容测试](../tests/content) | [按体力增伤](../reports/duel_211548.md)暂用线性近似，330084 不含此项。未验证完整 PVP 落血、复活背包、通用击杀监听或双打 |
| 400019 | [内容片段](../aola_battle/content/catalog.py)、[场景](../tests/scenarios/test_content.py) | 指定头领条件 |
| 真实样本 | [P0](../reports/P0.md)、[P3](../reports/P3.md)、[木人桩](../reports/conditional.md) | 三场开发资料无双方完整决策。木人桩 27 段超暂用区间 |
| RL | [环境与策略](../tests/rl)、[P4.1](../reports/P4.1.md) | 合成结构化观测、合法动作和简单策略可运行。训练与真实评估未执行 |

## 阵容边界

`example.v1` 的[固定样例](../aola_battle/content/__init__.py)双方均为巡风首发、磐石替补。技能为破阵、疾袭、聚能盾及震荡、反震、恢复。巡风回合末回光，磐石受击后每回合最多反击一次。无后续形态。用 README 的 `setup` 命令可导出完整配置。

P2.2 上古星龙相关进展见专项报告。A、C、E 批及 B、D 批其余内容延期。5672 → 5673 仅有局部实证，不能登记为完整可用队伍。`reports/eligible_rosters.json` 保持空名单。
