# 背包视图切换的 SWF 生命周期试点

## 12 月 13 日战后影片追踪

PID 28664 的 20 次战后第二轮回收都有对应采样。第 7、10 场取样时下一场已开始。分组按 `completedCycle` 去重，53 条记录对应 52 轮。第 569 行第 205 轮的 545 份影片中，462 个分组键对应 83 个额外实例，255 份可追溯至舞台应用域定义或类符号。第 579 行第 208 轮有 567 份影片，其附带的分组仍是第 205 轮。[采样来源](../src/optimization/engine/desktop/src/aola_diagnostics.rs) · [分组与观察上限](../src/optimization/engine/core/src/library.rs)

- 对齐第 20 场二次回收，PID 10384 第 745 行有 791 份影片、284 个同键额外实例，影片数据 543.4 MiB。这次相应为 545 份、83 个和 366.7 MiB。动态影片会按导出类等信息归组，重复不能直接认定为泄漏。
- `HudCommonBg` 在第 1 至第 20 场二次回收后依次有 2 至 21 份。21 份的影片数据合计 11,949 字节。其关联对象的内存没有计入该项。
- `SkillWindWordMv` 和 `McAIPetAppear` 在第 14、15、18、20 场后分别各有 1、2、3、3 份。编号 3886 和 3882 在第 77 和 205 轮均可见。第 205 轮榜单去重后有 16 组 `mmo.petfight*` 资源各 3 份，合计 45.84 MiB，包含全部副本。
- 该轮采到 21 份影片同属一个应用域，创建轮次集中在 73 至 75，关联的 LoaderInfo 均已回收。每轮最多列出 32 个实例，每组最多 2 个，52 轮中有 44 轮达到总上限。域编号仅在同一快照内有效。建议按持久域编号追踪战斗结束后的静态容器、计时器与回调，不宜据此强卸载共享资源。

[逐场数据](../build/audit-28664/battles.csv) · [影片分组](../build/audit-28664/tracked-movies.csv) · [加载器采样](../build/audit-28664/loader-samples.csv)

## M4 战后留存审计

**2026-12-13，PID 28664。两项均未达到修改补丁的门槛。** HUD 能定位到 `play.swf` 的显示列表清理缺口。战斗域有多个条件性持有者，当前样本没有把某一条强引用和三次增长逐一对应起来。

本次复核了 [20 场战后数据](../build/audit-28664/battles.csv)、[463 行分组](../build/audit-28664/tracked-movies.csv) 和 [1,505 行加载器样本](../build/audit-28664/loader-samples.csv)。下文行号来自 [audit.py](../build/audit-28664/audit.py) 导出的 `line`。沙箱拒绝读取 `dist/aola-wx`，提权申请未能提交，未直接复读 `performance-1797133921516329100-28664.jsonl`、startup、manifest、实跑 FWS 或缓存。因此没有逐帧事件、孤儿树、在途请求和回调先后顺序的实跑结论。

JDK 21 + FFDec 在内存中读取本周 `petfightnew~2026121050380262`、`controlv2~2026120353512417`、同名控制补丁的 [构建存档](../build/long-run-reclamation-20261208/weekly-data/patches/)、[12 月 10 日 play 和 interfaces](../resources/swf-reference/pet-lifecycle/)、[loader、baseservice 和版本表](../build/pet-audit-10384/source/)，并对照 `resources/original` 的旧版 play、loader、library_common、library_interfaces 和 library_util。战斗补丁按本周原件重建，未确认与实跑文件逐字节相同。下文 `#` 表示所属 ABC 内的 method index，`+` 是方法体内十六进制偏移。FFDec 无法还原的闭包直接核对 AVM2 指令。AS3 行号对应 [已有的导出目录](../build/pet-audit-10384/decompiled/)。

### HUD 背景的加载和保留

20 场后 `HudCommonBg` 依次为 2 至 21 份，每份 569 字节，合计 11,949 字节。影片 189 和 585 分别出生于第 8、19 轮，第 205 轮仍在，分属当轮第 2、4 组，LoaderInfo 均为 `collected`。这能排除仅仅复用同一个 SWF 创建更多实例的解释。[player.rs 661–674](../src/optimization/engine/core/src/player.rs#L661) 只遍历舞台域的脚本定义和类符号。`stageRooted=0` 完全允许子域实例仍挂在显示列表上。

1. `petfightnew` 的 `FightPanel` 构造函数 #4034 +ef/+fa 隐藏 HUD 和控制条。`dispose` #4178 +5a4 切回基础层，+601 调用 `GCManager.disposeSpecialResource`，普通场 +66e 派发 `FIGHT_END`，+720/+72b 恢复 HUD 和控制条。`GameOptionMgr.setHudVisible` 转到 [GameOptionService.as 454–471](../build/pet-audit-10384/decompiled/base/scripts/mmo/option/GameOptionService.as#L454) #1231，分别对三个图标服务调用 `setAllVisable`。`ServiceConfig` 把这些服务映射到 `baseservice/iconservice`。控制补丁存档的 `Control.hide/show` #19938/#19939 +08 调的是 `ControlBarSkinHandler.removeFromStage/addToStage`。
2. `loader` 的 `GCManager` 开启 `IS_OPEN_GC`，关闭 `IS_ALL_LOADER_OPEN` 和 `IS_OPEN_FIGHT_OPS`。#5 +11 调 [SubDomain.disposeSpecialResource](../build/pet-audit-10384/decompiled/loader/scripts/mmo/loader/scheduler/SubDomain.as#L133) #10 +1e/+20，`disposeDomain` 将 `domainMap[ITEM_DOMAIN]` 置空。下次 `getDomain` 缺项时由 `ResDomain.createDomain` 新建当前域的子域。这里能证实的是退场调用，未拿同名的 `disposeSubDomainBeforeFight` 推断入场调用。
3. `play` 的 [HudIconBase.setIconData 147–149](../build/pet-audit-10384/decompiled/playfull/scripts/mmo/play/activity/framework/util/HudIconBase.as#L147) #2 +3a/+43 在有子图标时新建 `mmo.play.activity.framework.util.HudSubIconPanel` 并调用 `init`。通过图标过滤后，#13 +1a0/+1a2 创建回调并调用 [loadCommonRes 123–136](../build/pet-audit-10384/decompiled/playfull/scripts/mmo/play/activity/framework/util/HudSubIconPanel.as#L123)。#6 +0d 取 `ITEM_DOMAIN`，#7 +0c 检查 `hasDefinition("mmo.baricons.HudCommonBg")`。命中则直接回调，缺失才会在 +3a 请求 `bariconpanels/hudcommonres`。`ResScheduler.getRes → ResManager.loadResource → DomainLoader.load` #4 +86/+89 使用指定域调用 `loadBytes`。即使命中字节缓存，新域仍需注册类。版本表无该键，`VersManager.getVersion` 在版本非空且无覆盖时回退到 `1210`，实际请求版本与导出文件还需缓存佐证。
4. **显示列表路径**从 `LayerManager._layers[BASE_LAYER].subLayers[BASE_CONTROL]` 到 `_mcContainer` 再到 `_mcBg`。构造函数 #1 +55/+5b 把容器加入基础层，[完成回调 262–271](../build/pet-audit-10384/decompiled/playfull/scripts/mmo/play/activity/framework/util/HudSubIconPanel.as#L262) #12 +39/+49/+4b/+5b 取类、实例化、保存并 `addChildAt(bg,0)`。父图标移除时，[onIconRemoved 290–310](../build/pet-audit-10384/decompiled/playfull/scripts/mmo/play/activity/framework/util/HudSubIconPanel.as#L290) #15 +5f 仅对 `_iconArr` 的成员调用 `stopAndRemove`，+1a/+7d/+8e 移除监听。`removeAll` #4 也未移除背景或容器。`ActTipsMc.dispose` 清监听并置空自身引用。常规战斗的两个 `switchLayer` 调用仅传一个参数，[LayerManager.as 149–175](../build/pet-audit-10384/decompiled/loader/scripts/mmo/loader/layer/LayerManager.as#L149) 默认 `HIDE=0`，只改变可见性和位置。

上述路径解释了域重置后再次加载以及旧背景能继续存活的原因。尚缺 `baseservice/iconservice` 从显示切换到重新调用 `setIconData` 的实跑链，也没有每份背景的父链快照。第 186 行的新图标和第 212 行的对照场都出现 `YBFDIcon`、`ZSZZTHIcon`。不能由此确定是哪个图标触发重建。[Rust 的 play 依赖替换](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_display_patch.rs#L76) 确实存在，但 [PetLifecyclePatch.java](../src/tools/swf-patches/PetLifecyclePatch.java#L391) 仅选取 `GQPetInfoTips` 和 `PetIconHandler`。未见针对 HUD 资源的拦截。背景对应的 play 类超出本次可修改范围。


### 战斗域的证据强度

| 战后采样 | 非舞台域影片 MiB | 能沿编号核对的事实 |
|---|---:|---|
| 1–4 场，29、81、139、166 行 | 9.611、17.398、37.758、22.132 | 两个标记未上榜。第 3 场超过 22.1，空单元格不能按 0 计。 |
| 5 场，170–192 行 | 22.132 → 80.135 | 第 186 行 3919、3921 的 LoaderInfo 仍为 current，active 均为 false。第 187 行两者变为 collected，与 3882、3886、3892、3911 同组。第 569 行 3882、3886、3919、3921 仍在同一组，该组共 21 份，出生于第 73–75 轮。 |
| 6、8、14 场 | 77.877、83.418、78.215 | 212→213、306→307、409→410 行两个标记均从 2 降到 1。第 212 行有 4750、4752 和两种 CriticalNormal，第 306 行有 6098、6103 和两种 CriticalNormal。第 298 行已降至 1，第 299 行又是 2，此时下一场已经开始。 |
| 15 场，445–466 行 | 78.215 → 144.368 | 461 行标记各 2 份，32 个加载器名额已满。直到 468 行才看到 10045 与 10084、10086 同组。498 行 10045 与 10043、10044 同组。这三份立绘及签到资源出生于第 165 轮，到 569 行仍同组，且与第 5 场不同域。 |
| 18 场，510–530 行 | 141.024 → 209.105 | 524、525、527 行标记各 3 份。第 560→561 行从 4 回到 3，569 行仍为 3。**所有加载器样本里最大的 `cycle − age` 只有 167**，没有直接采到第 18 场的新域。 |

三个窗口内导出分组的行只有 186、187、461、524、525、527。每行 32 条加载器样本中均无活动加载、LoaderInfo 监听或外部回调，唯一直接匹配的舞台监听属于 188 号 `aola-helper/theme/skin10.swf`，对照场也有。按第 5、15、18 场的顺序，二次 GC 后影片数为 354、438、476，`orphanSlots` 为 301、363、583。对照第 6、8、14 场分别为 354、475、379 和 288、335、312。槽数没有对象身份，无法判定某个特效在退场时仍在播放。

末次独立分组为第 569 行、第 205 轮，非舞台域影片合计 195.925 MiB，包含其他资源。三次净增分别为 58.003、66.153、68.081 MiB。无法把这个总量整体归到三个域，也无法换算成约 1 GiB 的专属 CPU 内存。`loaderRetention` 的 `collected` 只描述该影片的 LoaderInfo。`active=false` 对已回收对象也成立，不能排除其他加载或迟到回调。

**值得复查的共同资源**是 `mmo.gqpet.xinghuanshi.effect.XingHuanShiTurnCountEffect`。第 468 行同时采到 3913 和 10117，分别在第 5、15 场对应的两个域中。第 5 场还有 `GQHuanLingShiAppearEffect_5748` 和 `pet6068_2_1_11`、`pet6068_2_1_1`，第 15 场有 `GQHuanLingShiStandEffect_5772_1` 和 `pet5978_2_1_11`、`pet5978_2_1_1`。`BackGroundViewHandler.changeXingHuanShiPetDownTurnCount` #1502 +32 取 `fightPanel.layerPetUp`，计数非正时 +6e 移除，缺少视图时 +a0/+aa/+bf 在战斗域提交请求，闭包 #1501 +26 把结果加入捕获的层。`GQHuanLingShiEffectHelper.addIconMc` #1017 和闭包 #1016 +27 同样捕获下层，#1013 +41 的 `AFTER_USE_SKILL` 有 #1015 +13 配对注销。局部图层互相引用不足以证明外部持有。第 18 场与对照场均无完整资源清单，不能断言这些效果仅在异常场执行。

### 战斗字节码审计

以下以 `mmo.petfightnew` 及其 `common` 子包为主。`FightData` 创建的是资源子域。持有一个来自 `petfightnew` 代码模块的函数并不自动意味着它持有每场的资源子域。

- **创建与清理**。`PetFightService.enterFight` #4556 +0c 调 `FightData.resetDomainIfStale`。`initDomain` #119 +0a/+0d 新建并保存子域。`loadRoleIcon` #4560 经闭包 #4558、#4557 加载立绘和签到，再经 `playStartMv` #4562、#4561 进入 `StartMovie`。`FightPanel.close` #4177 +69/+84 移除面板并销毁。#4178 +5dc/+5e5 调 `disposeManagers` 和 `FightController.dispose`。#4084 依次释放 FightMovie、EnterFrame、TweenMax 和 FrameRate 四个管理器。`FightMovieManager.dispose` #272 停播、移除子项、换空列表并清单例。`FightEnterFrameManager` #242 +2a 注册舞台 ENTER_FRAME，#247 +1c 移除。`FightTweenMaxManager.dispose` #259 暂停并 kill 已登记的 Tween。`FightController.dispose` #3887 +ca/+d3 清理影片池和位图缓存，+f7 至 +107 只在代次匹配时调用 `FightData.dispose` #152，后者 +04/+0b 清域和单例。控制器 #3887 +133 调 `removeListeners` #3888，+155 清面板。没有代次不匹配或退场中断的实跑证据。
- **标记的用途**。`StartMovie.initSendLoading` #5300 +13 进入 `PreLoadAssetsUtil.loadAssets`，#1346 +1c 将 `pet/petfightnew_skillwindword` 加入队列。`preloadRes` #1341 还按 `FightResConfig.PRELOAD_RES_LIST` 预载两种普通暴击、回复和 Pet2011 素材。`SkillWindWordMc` #5291 +10、`McAIPetAppear.initEffectMc` #5617、`CriticalMovieHelper.playNormalMovie` #1294 都从战斗域取资源。分组名取自[动态影片首个导出符号](../src/optimization/engine/core/src/library.rs#L455)，出现标记不能证明执行过对应动画。
- **待完成请求**。`ResManager.instance.resInfoList → ResInfo.domainList → ResDomainInfo.domain / callbackList` 是真实的强引用路径。完成后 `ResInfo.as` 151–152 先移除域记录再回调，`ResDomainInfo.as` 120–121 清列表和域，`ResManager.as` 144–152 移除请求。`DomainLoader.onLoadByteError` 会重新调度，不能由 LoaderInfo 消失推断请求已清空。`SkillEffectLoader` #3940 +0e 持有域，#3945 只设释放标志。`BossMovieHelper.getBossMovieMc`、`GQWanyuZhichaoEffectHelper.playAttackMovie` #676 等按域异步取资源。缺少退出后仍存活的请求、加载器或回调编号。`InspectorErrorWatch.domainTags` 虽是强键字典，所查 loader 的 `OPEN_LEAK_CHECK=false` 阻止 `tagDomain` 写入。
- **已有补丁**。[battle_patch.java](../src/tools/swf-patches/battle_patch.java#L93) 识别本周已有的普通影片和大招加载器清理。`MCPetContainer.dispose` #5279 与 `GQKillBigMovieLoader.dispose` #1048 分别清加载器及其回调、域。#1045/#1046 都有迟到保护。`StartMovie.dispose` #5311 +77 和 3v3 #1267 +50 都释放预载器。官方 #1351 只清两条队列和单例，离线补丁在 +13 增加 `setproperty callBack`，#1340 已有空队列返回。
- **宿主和时间回调**。`WxNativeAuto` 由 `NewSkillPanel` #5491 +2d 绑定、#5485 +b7 解绑，最后一枚按钮退出时清两项回调。`WxBattleBackground` 经 `BackGroundViewHandler` #1490 +0d、#1486 +09 绑定和拆除，同层才注销。`WxBattleEffects` 额外子域的请求由 `cancelCompleteBurst` 及 15 秒超时处理，重入和释放均有取消点。`WxGameUi.as` 8–17、83–87 保存控制域，战斗服务只作局部查询。官方战斗 ABC 的指令扫描未见 `ExternalInterface.addCallback` 或 `setInterval`。`GQKillBigMovieLoader` #1033 有 3 秒兜底，#1024 注册 SOUND_COMPLETE，#1023 关闭声音并停止声道。`FightPanel.dispose` +6c0 在自动战斗且非回放时向 `SocketClient` 注册 `cmdAutoFight`，#4185 +12 在响应时注销。没有缺失响应或这些回调跨场存活的证据。


### 光启大招有一条可复查的跨域路径

这条路径在 12 月 10 日官方文件和本地重建物中都存在。能证明的是在指定条件下跳过注销，缺少三场实际走到分支的证据。

1. `MCPetContainer.onStartCriEff → showGQKillBigMovie` #5255 +a4/+a7 用 `FightData.instance.applicationDomain` 构造 `GQKillBigMovieLoader`，官方 +128、重建 +160/+178 创建闭包 #5254。若命中 `ExcludeIds`，`loadMovie` #1028 在官方 +24/+25、重建 +45/+46 调 `applyLoaded(null)`。#1044 +0d 继续调用 `loadJumpTipsOnMovie` #1047，+37/+47 用加载器的域请求 `pet/gqkillbigmovie/tips/gqkillbigmoviejumptips`。成功时 #1045 +1e 传入影片和 `mmo.petfightnew.GQKillBigMovieJumpTips` 实例，失败时 #1046 +1d 只传影片。
2. #5254 经 `newactivation` 和 `pushscope` 保存环境。官方 +30/+35 将影片和提示存入槽 1、2，+39 创建 `onReplayEnd` #5249。当前动作和面板仍有效时，+6f 先向 `CommonEventDispatcher.instance` 注册 `PetFightEvent.REPLAY_END`，+78 才判断影片是否为空。**空影片时** +7f 继续当前动作，+83 直接跳到 +239 返回，跳过 +20c/+20f 的末帧脚本注册。重建物同一路径为 +80、+89、+90、+94 → +24a，跳过 +21d/+220。
3. 末帧 #5253 +24 和回放结束 #5249 +0e 都会注销监听。普通战斗 `FightPanel.dispose` #4178 +66e 派发 `FIGHT_END`，+61d 的 `REPLAY_END` 属于回放分支。如果空影片时提示实例加载成功，监听就可能继续持有该场资源。非空影片在末帧前被中断也值得核查。单看注册不能证明存活时间或具体资源域。
4. `mmo.common.eventdispatcher.CommonEventDispatcher → BtCommonEventDispatcher → AbstractBtEventDispatcher`。在 `library_util~2026090340574444`，`addEventListener` #2 +0a/+16 分别执行 `EventCounterManager.instance.push` 和父类注册。`pushToMap` #4 +66/+93 将监听存入 `_map[type]` 数组。移除时 #3 +06/+12 调父类注销和 `pop`，#5 +57 执行 `splice`。强引用可以沿共享事件表 → #5249 → 闭包环境槽 2 → 提示实例 → 资源域延续。即使 #5249 自身只访问影片，Ruffle 的 [newfunction](../src/optimization/engine/core/src/avm2/activation.rs#L1844) 仍捕获[作用域](../src/optimization/engine/core/src/avm2/scope.rs#L94)。事件库为参考快照，PID 28664 的可读导出中缺少可核对的注册和注销对。

### M3 下一轮如何判定

- 按 `(processId, movieGeneration, domainId)` 追踪非空的[持久域号](../src/optimization/engine/desktop/src/aola_diagnostics.rs#L41)。对齐入场、退出、二次 GC 与后续空闲期的 `completedCycle`，按 `movieId` 和 `completedCycle − ageCycles` 归入创建批次。排除类似第 7、10 场已进入下一场的时间点。对照 `ordinaryOrphanSample.petAndLoaderRoots[].firstChildMovieId`、立绘和预载标记，核实新域是否跨场存活以及下一场正常释放的域是否与之不同。
- [采样实现](../src/optimization/engine/core/src/library.rs#L1114) 按登记顺序从榜内选取，每键至多 2 条、每轮至多 32 条。52 轮中有 44 轮达到上限。持续域号只能连接已采到的记录，第三份仍可能缺席。直接舞台监听和外部回调字段不覆盖公共事件表或间接闭包。
- 如要定位持有者，还需要针对相应域记录 #5254 两个实参是否为空、监听注册与注销原因、末帧是否执行、退出时未完成的资源请求、控制器代次和自动战斗响应。HUD 对照 `setAllVisable → setIconData` 实际次数和基础层里旧容器的父链。这些是后续验证条件，本轮未增加诊断代码。

### 离线回归与复现命令

从仓库根目录运行。仅生成本地候选，不安装、不更新运行包。下列两组循环分别汇总失败数，执行时各自以该数作为进程退出码。测试目录使用一次性空目录。

```powershell
$env:PYTHONDONTWRITEBYTECODE='1'
$sw='src/tools/swf-patches'
$m=Join-Path $env:TEMP 'aola-m4-28664-offline-2eaeaeb6'
$r=(Resolve-Path 'build\optimization-target\release\deps\tests-ee183a921bf1f051.exe').Path
$env:AOQI_STAGE3_MODE='all'
python -B src/tools/swf-patches/patch_wx_battle.py --weekly-source 'resources/original/petfightnew~2026121050380262.swf' --output-dir $m

$failed=0
foreach($t in @('test_battle_backdrop','test_battle_gc','test_battle_patch','test_battle_switch_timing')){
    Write-Output $t
    python -B "$sw/$t.py" --candidate "$m\baseline.swf" --runner $r --work "$m\$t"
    Write-Output "$t exit=$LASTEXITCODE"
    if($LASTEXITCODE){$failed++}
}
Write-Output "failures=$failed"

$failed=0
foreach($t in @('test_battle_pet_cleanup','test_wx_battle_auto','test_wx_battle_background','test_wx_battle_burst','test_wx_battle_effects')){
    Write-Output $t
    python -B "$sw/$t.py" --candidate "$m\swf-battle\wx-model.swf" --runner $r --work "$m\$t"
    Write-Output "$t exit=$LASTEXITCODE"
    if($LASTEXITCODE){$failed++}
}
Write-Output "failures=$failed"
```

重建成功，`baseline.swf` 为 6,577,281 字节、1 个 ABC，`swf-battle/wx-model.swf` 为 6,589,021 字节、4 个 ABC。两组分别通过 3/4 和 5/5。**本周原样测试合计 8/9**。唯一失败为 `test_battle_gc.py`，在 [BattleGcProbeAccess.java 30–40](../src/tools/swf-patches/harness/BattleGcProbeAccess.java#L30) 抛出 `FightPanel changed`，尚未执行 AVM2。类号仍为 720，构造器、`disposeManagers`、`dispose` 的方法号已由 4023、4073、4167 移至 4034、4084、4178。官方原件和两份本地候选一致。

以下两次对照均通过。第一条使用旧版原件和原探针。第二次仅在临时副本替换三个方法号，保留指令和运行时断言，检查本周基线的初始行为及 `off`、`legacy`、`current` 三种延时策略。两次对照不计入上述通过数。

```powershell
python -B "$sw/test_battle_gc.py" --candidate "resources/original/petfightnew~261112849126071.swf" --runner $r --work "$m\gc-1112"
$h=Join-Path $m 'gc-fixture'
New-Item -ItemType Directory -Path "$h\harness" -ErrorAction Stop | Out-Null
Copy-Item -LiteralPath "$sw\test_battle_gc.py","$sw\test_notice_patch.py" -Destination $h
Copy-Item -LiteralPath "$sw\harness\BattleGcProbe.as" -Destination "$h\harness"
$src=[IO.File]::ReadAllText((Resolve-Path "$sw\harness\BattleGcProbeAccess.java").Path)
[IO.File]::WriteAllText("$h\harness\BattleGcProbeAccess.java",$src.Replace('4023','4034').Replace('4073','4084').Replace('4167','4178'),[Text.UTF8Encoding]::new($false))
$env:PYTHONPATH=(Resolve-Path $sw).Path
python -B "$h\test_battle_gc.py" --candidate "$m\baseline.swf" --runner $r --work "$m\gc-1210"
```

未改仓库测试、生产代码、官方文件或实跑包。反编译全程在内存中完成。清理申请未能提交，离线测试产物保留在上述 `$m`，复跑请换用新的空目录。

## 12 月 12 日影片与孤儿关联采样

原日志无法区分同一资源的多个实例，也无法直接把孤儿 Loader 与子影片对应起来。保留 `aola-data/diagnostics/performance-*.jsonl` 的现有输出，WX 工具与背包优化同时启用时默认开启受限的 GC 后采样。启动前可显式设置 `AOLA_MOVIE_RETAIN_DIAG=0` 关闭或 `=1` 开启。普通帧孤儿快照沿用启动脚本中的 `AOLA_ORDINARY_ORPHANS=1`。

| 位置 | 含义 |
| --- | --- |
| [core/src/library.rs](../src/optimization/engine/core/src/library.rs) | 以单个播放器的建库顺序分配 movieId，在 `knownMoviesBreakdown.petGroups` 额外列出至多 12 组宠物资源。原有 `loaderRetention` 弱引用追踪补充 movieId，最多 32 份，每键至多两份，保留域分组、年龄、挂载、加载与监听信息。 |
| [core/src/orphan_census.rs](../src/optimization/engine/core/src/orphan_census.rs) | `ordinaryOrphanSample.petAndLoaderRoots` 在原有最多 256 个样本中按类、所属影片、首个子项影片、子项数及时间轴休眠状态聚合至多 32 组。被省略的条数见 `petAndLoaderRootsOmitted`。只读取现有对象元数据，采样结果不持有显示对象。 |
| [core/src/orphan_manager.rs](../src/optimization/engine/core/src/orphan_manager.rs) | 过去每次登记都遍历弱引用列表。现在以地址集合判断重复，弱引用移除时同步删除集合项。遍历仍按原有弱列表顺序进行。保留 AVM2 的挂载、唤醒、脚本及回收判断，日志不写对象地址。 |
| [desktop/src/aola_diagnostics.rs](../src/optimization/engine/desktop/src/aola_diagnostics.rs) | 序列化编号、分组及数量。跨窗口只在同一 processId 和 movieGeneration 中按编号比对。 |

追踪时先看各次 `knownMoviesBreakdown.completedCycle`，不要拿上一轮分组和当前 `gc.knownMovies` 相减。可用 `petAndLoaderRoots[].firstChildMovieId` 对照 `loaderRetention[].movieId` 查找脱离舞台的加载内容。壳对象自身的 movieId 可能与子项不同。相同影片编号可以对应多个显示实例，domainGroup 只在本次快照内有效。未入样、空编号或缺少监听字段均不能证明已释放。

复测分三组，分别只切宠、反复打开关闭背包与仓库、反复进入和退出 Tote 页。每组从新进程开始，关闭后等待多轮 GC，在相同空闲时间比较 `ToteBag_Code`、`ToteBag_LineUpTipsView`、`ToteBag_MainPl` 的数量、年龄和相同编号是否仍在。发现持续增长时再查持有者。当前没有强制卸载共享域、清空全局缓存或按孤儿数触发全量 GC。[切宠改动与验收](背包详情与SWF去重.md#12-月-12-日切宠与旧请求清理)

## 目标与资源

试点观察背包从普通视图切换到传奇视图后，用户在位移动画结束前关闭背包，旧控件是否继续移动。最初在 2026-11-06 的归档原件上复现；2026-11-21 登录采集取得了新版官方背包。

## 11 月 21 日实机采集

本次 `capture-21269-6015` 正常退出，两份 SWF 各收到一次完整网络响应。以下时间相对于启动日志起点。

| 资源 | 首次实收 | 版本 | 大小 | 与首版试点的关系 |
| --- | ---: | --- | ---: | --- |
| `library/util` | 21.232 秒 | `2026090340574444` | 158,135 字节 | 与归档完整内容一致，保留原 TweenLite 依赖 |
| `pet/newpetpackage` | 42.565 秒 | `2026111953323155` | 1,525,161 字节 | 背包已换版，按本次实收原件重新构建 |

原件已归档到 `resources/swf-reference/lifecycle/2026111953323155/newpetpackage~2026111953323155.swf`。与历史背包逐 tag 对比，舞台头、3,357 个顶层 tag 的类型及顺序相同，官方更新改变了其中唯一的 DoABC。性能日志含 9 次背包详情响应和结束记录，首末跨度约 94 秒，期间记录到 4 种物理窗口尺寸。这个会话可确认官方资源版本，尚未加载功能候选，也缺少关闭时旧控件坐标的游戏内计数。[原始采集结果](../dist/aola-swf-lifecycle-20261121/runs/capture-21269-6015/resource-load.json)

第二个背包详情响应的采样中出现一次 `PackageSkinManager.changeClassify()`。初始化和用户点击都可能进入这个方法。v1 没有记录对应的关闭和复开，因此无法从这次采集还原一次完整操作。9 次详情响应均有记录，日志中有一次未处理的外部桥调用，资源本身正常取得。[脱敏运行摘要](evidence/swf-lifecycle/live-capture-20261121/summary.json)

## 当前版本的适配

从新原件重新导出的 16 个背包类、3 个补间库类与上轮导出一致。13 个目标方法的原始 P-code 内容一致，但四个方向或位置相关方法的 body index 发生变化。下表记录结束动画使用的方法编号，编号以相应版本的 DoABC 为准。[方法复核](../build/swf-patches/pet-skin-lifecycle/current-preflight/class-comparison.json)

| `disappear()` 的实现 | 历史版 body | 本次实收版 body |
| --- | ---: | ---: |
| `MotionLeft` | 281 | 267 |
| `MotionDown` | 272 | 272 |
| `MotionRight` | 286 | 277 |
| `MotionUp` | 267 | 282 |
| `MotionNormal` | 277 | 287 |

当前控制件为 1,525,214 字节，两次独立生成的压缩文件一致；解压后的全部 2,197,537 字节与本次实收原件一致。重新构建的功能候选为 1,525,329 字节，两次构建逐字节一致。13 个方法的修改重新通过本版 ABC 静态检查，其余 tag 与本次原件完全相同。旧版控制件和候选均不能用于这一版。[当前控制件报告](../build/swf-patches/roundtrip-pet-skin/2026111953323155/report.json) · [当前候选报告](../build/swf-patches/pet-skin-lifecycle/2026111953323155/report.json)

用同一本仓库 release 测试器，对当前原件先测无修改回写，再按 A/B、B/A、A/B 顺序各测一对。7 次运行全部通过。原件 90/90 次关闭后旧控件继续移动，功能候选 0/90 次。两组各 105 个外部动画都恰好完成一次并达到预期终点，五种位移动画的自然终点也一致。两组在正常清扫后保留的旧目标键都是 0。这里测量的是当前背包真实字节码和替代面板素材的 Sprite，游戏内画面、点击与长期帧时间另行验收。[当前版逐轮证据](evidence/swf-lifecycle/harness-series-2026111953323155-20261121T094610831282Z/sequence.json)

新版加载器用两份实收原件和独立重建的两个对照文件完成 15 项专项回归。旧版 URL 即使返回新版的字节也会回退。原件、回写和候选三组都要在同一播放器中先确认 util、再确认背包的完整响应，才记录本组命中。功能组还会逐字节检查候选的 42 处许可改动及所有其余区间。[三组加载验收](evidence/swf-lifecycle/loader-current/equal-dependency.log) · [两次独立构建](../build/swf-patches/pet-skin-lifecycle/2026111953323155/reproducibility.json)

桌面宿主只记录四种成功返回的动作。在当前原件、回写版和候选各 1,509 个方法中，分别定位了同样的 6 个相关方法。只有 `onClickMe → changeStyle → changeClassify` 才计一次点击切换。只有面板 `disposeEvent` 越过重复关闭守卫、调用皮肤管理器并成功返回，才计一次清理。这个点位于面板的关闭通知之后、共享缓存清理之前。[方法与事件对照](evidence/swf-lifecycle/operations-2026111953323155/bindings.json)

在带新观测的 release 测试器中重跑原件，开关开启时记录了预期的 42 次分类返回，关闭时为 0。两次都通过了行为断言；Sprite 测试没有执行完整 UI，三种 UI 专属事件均为 0。主验收另用独立重建的功能候选复测，得到相同的 42 次分类返回和 0 次 UI 事件。[观测开关对照](evidence/swf-lifecycle/operation-headless-20261121T095239Z/operations.json)

### 当前版的实机操作

已核对分发包内的四份 SWF、五个启动入口和最终 release 程序。83 个诊断样例覆盖错版、错序、跨播放器复开及时间边界；另从实际分发的汇总入口运行了 12 个正反例。[最终包验收](evidence/swf-lifecycle/capture-current-20261121/package.json) · [诊断样例](evidence/swf-lifecycle/capture-current-20261121/summary-tests.json)

首次验证使用 v2 的功能候选 B。正常登录，进入固定地图并打开背包，选择带“点击查看海报形态”按钮的亚比。先切换一次并等动画自然结束，检查画面。随后再切换一次，在 1 秒内关掉背包，重新打开并检查图片、按钮及输入，然后正常退出游戏。每次启动都有独立运行目录。[启动功能候选 B](../dist/aola-swf-lifecycle-20261121-current/run-lifecycle.cmd) · [启动原件 A](../dist/aola-swf-lifecycle-20261121-current/run-original.cmd) · [退出后回退官方](../dist/aola-swf-lifecycle-20261121-current/run-official.cmd)

在 `runs/lifecycle-*/resource-load.json` 中，先看 `resource_load_verified`，再看 `operations.verified_resource_quick_reopens`。前者要求实收资源校验通过。后者大于 0，表示同一个播放器命中资源后出现了面板构造、点击切换、清理、再构造，且最后一次点击切换到清理的间隔不足 1 秒。计时取自方法成功返回。自动分类单独计数；若复开复用了旧面板，报告可保留切换和清理间隔，但不会猜测发生了一次新构造。复开后的画面和输入由操作者核对。正式短测和长测按下方固定口径执行。

### 第一次 v2 功能实测

`lifecycle-27130-9074` 正常结束，同一播放器先确认工具库，再通过网络命中 1,525,329 字节的背包功能候选。记录了 2 次面板构造、2 次点击切换和 1 次面板清理，形成 1 次有序复开。最后一次点击切换到面板清理间隔 12.702 秒，未覆盖 1 秒动画内提前关闭。玩家本次报告切换不同亚比时卡住 2～3 秒。8 次详情处理的时间和归因另记。[运行结果](../dist/aola-swf-lifecycle-20261121-current/runs/lifecycle-27130-9074/resource-load.json) · [亚比切换停顿](背包详情与SWF去重.md#切换亚比时的实机停顿)

## 历史试点材料

| 材料 | 位置 | 用途 |
| --- | --- | --- |
| 原版背包 `pet/newpetpackage~2026102936286521.swf` | `doc/archive/历史修改证据.zip` 内的 `evidence/pet-detail-20261106/source/pet_newpetpackage~2026102936286521.swf` | 固定离线原件，保留未修改脚本、时间轴和素材 |
| TweenLite 所在工具库 | `resources/original/library_util~2026090340574444.swf` | 验证实际补间的注册、更新与自然结束 |
| 原类的接口与父类 | `resources/original/library_interfaces~2026102936286521.swf`、`resources/original/library_common~2026102936286521.swf` | 为离线测试器提供真实的接口定义及 DialogBase |
| 背包补丁的历史加载记录 | [2026-11-06 背包实验](背包详情与SWF去重.md) | 追溯该历史版本以及当时的原件／候选模式 |

## 谁持有对象，在哪里结束

| 操作 | 调用链 | 观察内容 |
| --- | --- | --- |
| 开始切换 | `SimpleViewController.onClickMe` 的 `btnshowlegendview` 分支 → `changeStyle` → `PackageSkinManager.changeClassify` → `Style.appear/disappear` → 对应的 `Motion` | 每个样式的目标控件与由此次切换创建的位移补间 |
| 逐帧更新 | `TweenLite` 根时间线推进，`MotionUp.disappear` 等方法创建的补间写入目标坐标 | 同一控件退出后的坐标变化次数、最终坐标与自然结束时间 |
| 关闭背包 | `PetPackagePanel.close` 或 `dispose` → `disposeEvent` 的 `_isDispose` 守卫 → `PET_SERVICE_DISPOSE` → `on_pet_package_disposed` → `PackageSkinManager.dispose` | 原管理器清空单例引用。补间自身保留目标，旧目标是否继续更新需动态验证 |
| 再次打开 | 新面板取得新的管理器并重新注册样式 | 前一代的工作是否影响新面板，仍在场的其他控件是否继续正常更新 |

离线运行保留共享的 TweenLite 根时间线。单个面板可以持有自己的动画句柄；关停共享时间线或清空全部目标的动画会影响其他使用者。库会周期性清理已经结束的补间，短暂保留和持续增长需要分别度量。

## 预先固定的验收口径

1. 原件、无逻辑修改回写版与功能候选使用同一组输入。先观察自然结束，再在补间活跃时关闭，最后进行重复关闭和快速复开。每轮使用新进程或可验证的干净状态。
2. 原类隔离测试记录目标坐标和退出后仍活跃的补间。功能候选的目标是关闭后旧目标位置保持稳定，同场其他动画及新面板仍按原顺序到达各自终点。业务完成通知、输入恢复及最终画面另外在完整游戏中核对。
3. 完整游戏短测固定地图、角色、背包及皮肤、视图按钮、窗口像素、画质与倍率。先确认该资源实际命中，再预热 5 次、测量 30 次；A/B 交替顺序，至少取得 3 对有效轮次。未出现指定按钮、未实际触发过渡或缺少关键记录的轮次单列。
4. 长测每组 10～15 分钟，轮次一致，起止都在同一地图关闭背包。记录最后一个旧补间自然结束与正常 GC 周期完成后的值，比较退出活动和资源保留。仅有周期汇总时，逐帧 p95、p99 留空。
5. 本试点的允许常驻对象包括仍在使用的共享补间引擎、其他控件的动画和当前打开的背包。若要限制 SWF 缓存，需先取得明确的空闲资源所有者、工作集及复用频率。

## 历史原件与回写验收

用 `python src/tools/swf-patches/inventory.py --output build/swf-patches/acceptance/inventory.json` 重建历史清单，与首份输出直接比较一致。31 份历史启动日志包含 18 条活动面板完整响应记录，涉及 4 个资源；另有背包原件和旧修改版各一次本地替换命中。后两条证明当时使用过相应本地文件。本次官方版本见上方实机采集。[取证清单](evidence/swf-lifecycle/inventory-20261121/inventory.json)

用 `python src/tools/swf-patches/roundtrip.py` 从归档原件在两个新目录分别重建。该脚本固定 Temurin 21.0.12.1+1 与 FFDec 24.1.0 nightly 3326，定位到 `PackageSkinManager.dispose` 的 method 224、body 220。整类原样回编使解压内容多出 880 字节，已排除。方法级 P-code 原样回写产生两个逐字节一致的 1,525,029 字节文件，原件为 1,524,948 字节。解压后两者的 2,197,440 字节完全一致，覆盖 SWF 舞台信息、3,357 个顶层 tag 和唯一的 DoABC。这个版本用于测量回写工具的影响。[回写结果](../build/swf-patches/roundtrip-pet-skin/20261121/report.json)

重新从原件导出的 16 个背包类和 3 个 TweenLite 相关类，均与历史导出逐行一致。背包有 6 处位移补间创建点，时长 1 秒，均未设置业务完成回调。实际视图按钮调用 `changeStyle(classify, false)`，这条分支更新标签；初始化等其他路径才会请求背景。自然结束后，TweenLite 每经过 60 次根帧更新清扫已结束的索引项。[方法与所有权记录](evidence/swf-lifecycle/pilot-20261121/ownership.json)

## 首版生命周期候选

创建位移补间的六处代码在返回的补间句柄上记录拥有者。标记复用每个 Motion 自己创建的位置对象。关闭面板时管理器逐个释放 Style，Motion 只停止拥有者标记相同的句柄，同时解除目标引用。清理已关闭实例时，仅当该实例仍是当前单例才清空单例。其余所有者可以继续在同一控件上播放动画。

修正版由 `python src/tools/swf-patches/patch_skin.py` 从归档原件生成。独立重建得到完全相同的 1,525,194 字节。静态校验核对完整 ABC 和其余所有 tag，只允许一个 ABC 内 1,502 个方法体中的 13 个修改，以及相应的局部寄存器数量和公共名称。首版因后向跳转缺少 AVM2 的 `label` 指令被运行器拒绝，修正版的静态检查也覆盖这个条件。[构建复核](../build/swf-patches/pet-skin-lifecycle/reproducibility.json)

以下结果来自本仓库编译的 Ruffle release 测试器，观测夹具以 Sprite 代替背包美术，执行真实归档的 PackageSkinManager、Style、Motion 和 TweenLite 字节码。先运行一次无逻辑修改回写对照，然后按 A/B、B/A、A/B 各启动一个独立进程测量。每轮 5 次预热、30 次提前关闭，7 次运行全部通过。自然结束、快速复开和同一目标上其他拥有者的动画另设断言。[三对短测逐轮记录](evidence/swf-lifecycle/harness-series-20261121T090436586674Z/sequence.json)

| 局部指标 | 原件 | 修正版 |
| --- | ---: | ---: |
| 90 次关闭后仍活动的位移补间 | 90 | 0 |
| 90 次关闭后旧控件继续移动 | 90 | 0 |
| 暂时关闭 TweenLite 的自动覆盖，连续切换产生 3 个位移补间，关闭后仍活动 | 3 | 0 |
| 同目标其他动画逐个恰好完成一次并达到终值（含预热） | 105/105 | 105/105 |
| 五种位移自然结束、再返回原点 | 全部通过 | 全部通过 |
| 旧管理器二次关闭后，新单例仍可用 | 否 | 是 |
| 等待正常清扫后，索引中保留的旧目标 | 0 | 0 |

两组最终都能清扫旧目标。此次改善集中在关闭与原定动画结束之间，不能据此得出长期内存或帧率结论。隔离试验没有调用完整面板的业务通知，没有覆盖实际游戏画面、输入、GPU 及账号所在场景。[主验收独立重建的功能候选运行记录](evidence/swf-lifecycle/harness-20261121T090503159204Z/report.json)

## 空闲资源与缓存

本次实收的背包有 152 份脚本。12 份 AS 的反编译输出有缺失，已用全部 152 份 P-code 和唯一 DoABC 的字符串常量池复核。模块内对 `PackageCacheManager` 的唯一外部直接调用在关闭入口，调用的是 `dispose`；直接写入或查询这个缓存均为 0 次。13 份皮肤控制脚本未直接引用 `BitmapData` 或此缓存。模块中唯一的 `cacheAsBitmap` 赋值用于显示中的属性图标背景；138 个嵌入图像定义也无法给出当前空闲显存。[当前原件的缓存所有权](evidence/swf-lifecycle/live-capture-20261121/cache-ownership.json)

位移层持有 UI 控件、位置和短时补间，继续使用共享索引的自然清扫。暂不增加对象池或缓存预算。若长测发现增长，需在实际写入或借用的一侧量出在用条目、空闲条目、估算字节和重建次数。历史进程的 10 次完整 GC 快照仅提供全局资源盘点。皮肤背景的异步加载另有调用链。[历史资源所有权](evidence/swf-lifecycle/inventory-20261121/ownership.json)

## 首版官方原件采集（已完成）

此次登录使用首版实验包中的 `run-capture.cmd`，取得了两份官方响应。今后官方更新时，可用采集入口登录并打开背包，让宿主保存游戏实际收到的下列资源。

| 所需原件 | 采集包内的位置 | 用途 |
| --- | --- | --- |
| 背包模块 | `runs/capture-*/swf-capture/newpetpackage~<实际版本>.swf` | 确认管理器、13 个目标方法、视图按钮及关闭调用链的版本 |
| 补间库 | `runs/capture-*/swf-capture/library_util~<实际版本>.swf` | 确认 TweenLite 的调度表、拥有者标记、停止和清扫语义 |
| 本次加载结果 | `runs/capture-*/resource-load.json` | 查看每项的实际版本、网络／缓存来源、与历史原件的直接比对结果及拒用原因 |

每次启动使用独立数据目录。仅配置开关、只取得其中一份 SWF、没有本轮网络命中或游戏异常退出，都不足以确认两项当前资源。若内容或版本变化，先用新原件重新定位并生成控制件，再决定是否适用相同补丁。对外复核只需两份 SWF 和结果 JSON。

## 首版实验包与回退

实验包位于 `dist/aola-swf-lifecycle-20261121`，构建标记为 `swf-lifecycle-pilot-v1`。五个入口使用相同 EXE，固定为 50 fps、子树实验开关关闭。功能候选只在手动选择的入口启用。

| 入口 | 用途 | 有效命中条件 |
| --- | --- | --- |
| [run-capture.cmd](../dist/aola-swf-lifecycle-20261121/run-capture.cmd) | 在当前会话采集两份官方响应 | 两个资源均有本轮网络完整响应，含版本、字节数和归档比对结果 |
| [run-official.cmd](../dist/aola-swf-lifecycle-20261121/run-official.cmd) | 回到官方资源 | 退出旧进程后，用此入口重新启动 |
| [run-original.cmd](../dist/aola-swf-lifecycle-20261121/run-original.cmd) | 历史原件 A | 当次背包的精确来源、版本、完整字节与归档一致 |
| [run-roundtrip.cmd](../dist/aola-swf-lifecycle-20261121/run-roundtrip.cmd) | 无逻辑修改回写对照 | 当次背包原件一致，且控制件解压内容与原件完全一致 |
| [run-lifecycle.cmd](../dist/aola-swf-lifecycle-20261121/run-lifecycle.cmd) | 功能候选 B | 同一播放器中先确认 util，再确认背包。两份官方实收内容均与归档一致，候选仅含编入程序的固定改动 |

受限加载器直接比较实收原件和试点参考，校验 42 处已审变更及全部未变化区间。错源、换版、缺失依赖、内容不符或命中缺失会使本轮无效。真实材料通过 14 项离线 navigator 专项回归，覆盖实际 fetch 缓存路径和两个播放器之间的隔离。独立 HTTP 回环用例在本机因 Windows 10013 受阻。真实游戏的 HTTP 命中、回退后显示和交互需由登录后的正常会话验收。[专项通过记录](evidence/swf-lifecycle/loader-regression/frontend-accepted.log) · [回环记录](evidence/swf-lifecycle/loader-regression/loopback-final.log)

交付时逐字节复核包内四份 SWF，EXE 的 `--help` 正常退出。另以 26 个诊断样例核对运行结果判定，覆盖依赖顺序颠倒、缺失命中、错误字节数、版本变化和异常退出。首次上线采集前，正式登录器和子树实验仍沿用各自既有入口。[包内清单](evidence/swf-lifecycle/capture-20261121/package.json) · [诊断样例结果](evidence/swf-lifecycle/capture-20261121/summary-tests.json)
