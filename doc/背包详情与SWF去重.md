# 背包详情与SWF去重

## 特性升级每页六十格

12 月 31 日将 `Petcard2LevelupMain` 从 10 列 × 2 行扩为 10 列 × 6 行，保留原格子大小。面板使用 `AlignType.NONE`，按 960 × 560 舞台定位。[WxTraitPatch.java](../src/tools/swf-patches/WxTraitPatch.java)同步修改 `ppage` 常量、类初始化赋值、`cellPlaces` 和时间轴的 `c_0` 至 `c_59`。等级与名称底板单独分层，避免遮住页码。右侧集中显示目标、经验和操作按钮，筛选菜单展开时覆盖优先级按钮。

[离线测试](../src/tools/swf-patches/harness/WxTraitProbe.as)用 64 件可用材料核对 60 + 4 分页、末格勾选与翻页回显、全选本页、筛选后回到首页、跨页选果、切换优先级、满级停止和溢出确认。「跨页选材」跳过紫色和金色，原版「全选本页」仍可选中紫色。[Ruffle 离线预览](../build/trait-up-grid-20261231/preview2.png)用编号代替材料图标，未登录实服或吞噬材料。

## 特性背包每页六十格

「进阶培养 → 特性 → 特性背包」由 `PetCard2Panel.onClickPC2P` 经 `IPetcard2PackageService.showPanel` 打开 `mmo.pet.petcard2package.Petcard2Package`。本周原件版本为 `2026123095735436`。原版 4 列 × 3 行，`PageComponent` 和格子初始化都读取 `perPage`。仅改默认常量会被类初始化器重新赋为 12。

[补丁](../src/tools/swf-patches/patch_trait_bag.py)同步改动常量和初始化赋值，按原格子复制出 `s0` 至 `s59`，统一缩放内容容器到 94%。原面板约 325 × 325，现约 672 × 503。标题、筛选项、关闭按钮、页码底色与翻页按钮分别定位。沿用原版排序、筛选、菜单、装备和升级实例传递逻辑。升级材料选择页仍由 `traitUpgrade` 单独维护。

[离线回归](../src/tools/swf-patches/test_trait_bag.py)加载实际候选与[模拟服务](../src/tools/swf-patches/harness/WxTraitBagProbe.as)。63 个样本分为 60 和 3，检查第 60 格、次页首格、返回首页、紫色、空列表、能量果、菜单传递的实例号和释放。原升级选材回归也通过。FFDec 时间轴导出用于检查格子位置。测试使用模拟数据，未登录实服核验图标、文字和悬浮提示。

## 特性升级跨页选材

进入指定特性的升级窗口，默认「能量果优先」。点「全选本页」左边带双向箭头的按钮切换为「特性优先」，再点一次切回。切换时立即重选。点下方「跨页选材」可按当前顺序重新选择，按钮显示当前总张数。两种操作都会回到全部品质、清除此前手选的材料并跨页重选。可以翻页检查、手动调整，再点「确定」查看游戏的吞噬确认和溢出提示。原来的「全选本页」行为保持不变，手动操作仍然可以选中贵重材料。

[WxTraitPatch.java](../src/tools/swf-patches/WxTraitPatch.java) 向 `Petcard2LevelupMain` 添加选择方法，复用原版 `updatePetcardsData` 和 `canFeed`，排除已装备、数量为零、目标自身和不可吞噬实例。[WxTraitMaterials.as](../src/tools/swf-patches/WxTraitMaterials.as) 按当前面板的优先级选材。「能量果优先」按品质 6、3、4 依次选取，「特性优先」按 3、4、6 依次选取，即先绿后蓝，不足才补能量果。同组优先用吸收经验较小的材料。跳过紫色 5、金色 7 及未识别品质。以目标满级累计经验减当前累计经验计算差额，逐件扣减 `absorbedExp`，最后一件可能溢出。不调用吞噬方法，也不改动原版确认、变更复查和发包逻辑。

`61-8` 的 `cards` 中，`ci` 是实例号，`ct` 用于查特性定义，`uu` 代表占用状态，`exp` 是累计经验。游戏从登录初始化数据或回包填充本地材料服务。按钮直接读服务，无需重复请求背包。升级请求 `61-18` 的 `target` 和 `input` 引用实例号。

[离线回归](../src/tools/swf-patches/test_trait_upgrade.py) 在实际升级 SWF 中注入模拟材料服务，检查按钮布局、原版全选、筛选重置、跨页、双向切换、材料不足时补选、排除紫金、重复点击、满级截断、溢出确认和关闭后行为。12 月 31 日用只读查询得到的 896 条实例离线复测，满级还需 27800 经验的目标选中 228 颗迷你能量果和 291 张绿色特性，预览 27840，提示溢出 40。同一快照切换为「特性优先」后选中 348 张绿色特性，切回后恢复原来的 519 件。[切换复测](../build/trait-priority-20261231/live-replay.log) 使用模拟服务，未向实服提交吞噬，未验证服务端单次材料数量限制。[本机复测](../build/trait-instance-20261231/live-replay.log)

## 12 月 31 日背包周更兼容

对照两份官方 `newpetpackage` 的 ABC，`2026122432763035` 的 `PetCard2.dispose()` 缺少父类清理，`2026123095735436` 已在方法开头调用 `super.dispose()`。原补丁要求方法内没有父类调用，因此新版在发布前报 `Unrecognized pet lifecycle layout: PetCard2`。

[PetLifecyclePatch.backpack](../src/tools/swf-patches/PetLifecyclePatch.java) 对 `PetCard2`、`AstralSpirit`、`Inscription` 仍要求直接继承 `PetDetailBase`。缺少父类调用时沿用原插入逻辑。已有调用时，只接受无异常表、标准作用域开头、以当前实例无参调用父类 `dispose` 且全方法只有这一处父类调用的结构。两版实测补丁应用后，三个类各调用一次父类清理，新版 `PetCard2.dispose()` 的方法字节保持原样。[原始指令对照](../build/weekly-petcard/compare.txt) · [两版验证](../build/weekly-petcard/verification.txt)

新版 `PetPackagePanel.setTabInfoVisible()` 在遍历前调用 `canShowPetCard2()` 并读取第三组标签。原离线探针删掉了这个方法且只有一组标签，导致官方原版先报 `#1069`。[测试类裁剪](../src/tools/swf-patches/harness/PetActiveTabProbeAccess.java)在存在此方法时保留入口，在隔离环境中模拟无卡片服务的返回值。[技能页探针](../src/tools/swf-patches/harness/PetActiveTabProbe.as)补齐标签组和对应的空页面数组。保留正式背包的卡片资格判断和测试的两种监听顺序、原预期输出。两版原件与各自补丁共四组均通过。另测重复调用、目标错误和参数数量错误均被拒绝。[切页指令](../build/weekly-petcard/tabs.txt) · [异常结构](../build/weekly-petcard/negative.txt)

## 12 月 13 日切宠实测

[PID 28664 启动日志](../dist/aola-wx/aola-data/diagnostics/startup-1797133921472-28664.jsonl) 第 149 行命中 ToteBag 版本 `2026111247635694`，之后记录了 29 次 `backpack-close-gc`。从第 30 轮至第 205 轮共 49 份独立分组快照，`ToteBag_Code`、`ToteBag_MainPl`、`ToteBag_LineUpTipsView` 每组均为 1 份。上版 PID 9088 第 4 场后各 4 份，旧 PID 10384 第 20 场后各 20 份。

编号 999、1000 对应的 LoaderInfo 长期为 `current`，采到的 Loader 无父容器、无活动加载。1001 的 LoaderInfo 为 `collected`。第 170 轮采到一次 `onKChange`，第 175 轮及之后的同编号样本都未再出现。未发现逐次复制，仍有一组影片长期存活。

详情外层响应 272 次，无丢样，P95 为 715.52 ms。仅第 439 行一次超过 1 秒，耗时 1,041.45 ms。另有 66 次战斗切宠事件，其中 61 次有呈现间隔，P95 为 170.33 ms。两个指标口径不同。孤儿槽位峰值 2,223，末次 445，进入、构造和脚本执行占帧阶段独占 CPU 时间 71.65%。[复测报告](../build/audit-28664/report.html)

## 12 月 13 日 ToteBag 释放与复用

PID 9088 的日志中有多个 ToteBag Loader 跨轮 GC 存活。原 `TotePanel.initUI` 每次通过 `ResDomain.createDomain` 建立新域。内层 `ToteBag_MainPl.dispose` 已移除两项宠物数据监听并释放预设列表，但阵容提示框的 `_mcHolder` 被移到了外层 `PetPackagePanel`，原预设列表没有调用提示框自己的清理函数。

1. [PetLifecyclePatch.java](../src/tools/swf-patches/PetLifecyclePatch.java) 核对两版背包的资源路径、类名和原回调，再将加载和关闭接入 [WxBackpackMorph.as](../src/tools/swf-patches/WxBackpackMorph.as)。同一面板的在途请求合并。关闭时清除回调，丢弃并释放晚到的面板。失败或取消后可重试。已有的类定义只用弱键保存，重开时新建面板，类已回收时走原加载器。保留原 `onLoaded`，其第二个域参数在两版中均未使用。没有强制卸载共享域。
2. [patch_pet_lifecycle.py](../src/tools/swf-patches/patch_pet_lifecycle.py) 增加第四份依赖 `totebag_code~2026111247635694.swf`。关闭预设列表时移除舞台键盘监听，执行父类清理并释放阵容提示框。沿用提示框已有的图标取消、鼠标解绑及外层容器移除逻辑。清空数据与刷新引用，忽略过期的阵容及图标回包。
3. [aola_display_patch.rs](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_display_patch.rs) 只处理匹配路径、版本和原文的资源。`swf-backpack/totebag_code.swf` 存放原版，运行时按配方生成候选。变版或原文不匹配时放行原资源。`AOLA_PET_LIFECYCLE=0` 只关闭附加依赖补丁。周更工具和运行时检查 `aolaLoadTote`，避免过期的 WX 候选覆盖新配方。

两份背包分别核对 3359 个 SWF 标签，只有辅助脚本和主脚本的 DoABC 改变。ToteBag 的 7 个标签中只修改一个 DoABC。离线测试覆盖重复请求、关闭后回包、重试、重开独立实例、预设列表释放和延迟回调。在本机额外提取两版 `TotePanel` 的实际 `initUI`、回调和 `dispose`。各自首次成功后连续重开 100 次，每次都产生独立面板，关闭后子面板从显示列表移除，新增加载域数为 0。测试对外部加载器和父类使用替身，本地通用库仅有 11 月版可供参考。

安装后的 Release 还做了[弱键对照](../build/tote-9088/evidence/weak-reopen.json)。每版 100 轮分别加入 100 个外层面板和 100 个内层面板弱键。脚本保留最后一对局部引用时，两版各清理 198 个。清空这对引用后，PID 24472 和 33484 在第 2 次 GC 采样已各清理 200 个，第 4 次 GC 后正常退出。计数器另外 4 次插入来自辅助逻辑，无跟踪对照为插入 4 次、清理 0 次。这项验证不包含线上资源和业务服务持有的对象。

完整游戏中仍需验证改名、保存、图标提示、切宠及重开。按同一 PID 对照多轮 GC 后的三类 ToteBag 影片、脱离舞台的 Loader 编号与私有内存走势，区分仍被共享的定义和逐次增加的旧实例。

## 12 月 12 日切宠与旧请求清理

[PID 10384 的原始日志](../dist/aola-wx/aola-data/diagnostics/performance-1797041675326709900-10384.jsonl) 中，312 次详情外层调用有 32 次超过 1 秒，P95 为 1,275.34 ms，最慢 1,822.09 ms。第 777 行的 `PetDetailDataMap/onPMDetailUpdate` 包含下游同步调用，耗时 1,541.46 ms。第 279 轮 GC 后剩余 905 份影片，这个值包含正常存活资源。第 277 轮的分组记录里有三类 ToteBag 资源各 21 份。尚缺实例持有关系及系统硬缺页记录。[本地分析与时间线](../build/pet-audit-10384/核查报告.md)

### 改动范围

- [PetLifecyclePatch.java](../src/tools/swf-patches/PetLifecyclePatch.java) 由 [WxBackpackPatch.java](../src/tools/swf-patches/WxBackpackPatch.java) 在两份 WX 背包及周更构建中调用。`PetCardList.onPetDetailedCached` 和 `PetDetectInfo.onSelectedData` 复用同一次事件中的只读详情。会改变锁定状态的 `HKTipsPanel` 仍使用自己的数据。隐藏时保留最新值，显示魂卡、展开检测页或返回技能页时按需刷新。没有改动数据服务的全局缓存或发包行为。
- `AstralSpirit`、`Inscription`、`PetCard2` 的 dispose 先调用父类解除详情及局部更新监听，`PackageControlBar` 也移除页签监听。正常切宠时保留仍在使用的控件。宿主与周更脚本检查 `aolaPendingDetailPaint` 和 `aolaFlushDetection`，旧版同名候选回退到包内配方。
- `petwarehouse~2026110521924920.swf` 的 `PetWareHousePanel.onPetDetail` 只接受当前卡片的 ID，保留服务端回包缓存。旧页释放后清空 views，`PetDetail.reset/dispose` 清理实际使用的图标管理器。
- `interfaces~2026121050380262.swf` 的 `PetIconLoader_Movie_New.stopLoad` 按 URL 和回调取消 0 号文件，阻止晚到的完成或失败重试。独立大位图中断时调用原来的解绑与 unloadAndStop，旧 Loader 事件受来源检查。容器在自身解除离开舞台监听，停载后忽略成功回调。
- `play~2026121050380262.swf` 的 `PetIconHandler.dispose` 显式移除宿主监听。`GQPetInfoTips` 销毁后忽略迟到回复，仅在宿主仍引用当前实例时清空 ActPetTips。共享域和其他请求继续按既有逻辑管理。

### 构建与验收

[辅助补丁脚本](../src/tools/swf-patches/patch_pet_lifecycle.py) 读取本地 `resources/swf-reference/pet-lifecycle/` 下三份带版本的官方原件。生成候选时核对 ABC 原始字节，仅改动 6 个 DoABC 标签。运行 `python src/tools/swf-patches/patch_pet_lifecycle.py --output-dir build/pet-lifecycle-check` 可在新目录复核配方。换版后应先复核类、方法、分支和公开接口，再更新版本、大小及配方。WX 打包仅随包复制本地已有的对应原件。

[响应过滤器](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_display_patch.rs) 要求指定官方路径和版本、完整响应及与随包原件字节相同。资源缺失、不同版本、范围请求或内容不符均保留原响应。运行时使用 `swf-backpack/` 下的 `interfaces.swf`、`play.swf`、`petwarehouse.swf` 作为原件对照。启动前设置 `AOLA_PET_LIFECYCLE=0` 可单独停用这三处辅助改动。旧播放器和旧背包在本机 `build/pet-fix-10384/rollback/`，回退时退出游戏并恢复这两项。

两份背包均通过模型、阵容、列表、普通页签和活动页签的 AVM2 回归。[生命周期夹具](../src/tools/swf-patches/test_pet_lifecycle.py) 执行补丁的真实条件分支，用计数器替换后续完整绘制，用本地模拟服务检查主文件取消、独立位图停载、移出舞台解绑、提示重绑、迟到回包及重新显示。两份背包及三个依赖共回读 26 份目标类指令。另已检查原始 URL、缓存响应、篡改回退和旧周更候选。[本地测试记录](../build/pet-fix-10384/evidence/) · [诊断字段与复测](SWF生命周期试点.md#12-月-12-日影片与孤儿关联采样)

未登录游戏复现。仍需按相同宠物、页签、窗口与渲染设置比较冷加载和热缓存的详情 P95、超秒次数、每帧孤儿阶段耗时，并检查切换、关闭重开、锁定和正常模型缩放。

## 12 月 10 日自制模型开启时的卡顿

PID 18452 的 226 条实机记录中，首条建立基线，后续 225 个区间覆盖 1,181.4 秒。按区间秒数加权，逻辑帧率为 21.39 FPS，实际呈现为 20.98 FPS。24,783 次呈现间隔中有 98 次超过 1 秒。所有样本均开启原生 Spine。下表使用北京时间，时间为采样窗口末尾。[原始性能日志](../dist/aola-wx/aola-data/diagnostics/performance-1796906695198177400-18452.jsonl)

| 时间 | 呈现表现 | 同窗口计时 |
| --- | --- | --- |
| 20:54:19 | 11.4 秒内平均 3.8 FPS | 一次 Socket 回调执行 6.55 秒，调用栈末端只记为匿名函数。该窗口没有详情响应记录 |
| 20:58:25 | 7.0 秒内平均 4.5 FPS | Flash 帧更新共用 5.57 秒，其中孤儿对象的帧构造用时 2.29 秒、帧脚本用时 1.56 秒。同期 Spine 求姿用时 3.8 毫秒 |
| 21:00:15 | 5.36 秒只呈现两帧，0.37 FPS | 一次 `PetDataService/onViewSinglePet` 回调用时 2.24 秒，其中 `PetDetailDataMap/onPMDetailUpdate` 占 1.84 秒。同期 Spine 接管、求姿与上传的计数或耗时增量均为零 |

全程 60 次单宠详情回包的同步处理耗时中位数为 858 毫秒，最初 15 次为 373 毫秒，最后 15 次为 1,531 毫秒。另有 7 次缓存详情派发，中位数 445 毫秒。在 21:00:15 的同一条调用链里，魂卡面板 `HKTipsPanel/onDetailUpdate` 用时 534 毫秒，`PetDetectInfo/onSelectedData` 用时 419 毫秒。归档背包脚本显示，两个监听器各自读取详情并刷新界面；`getPetDetailInfo` 命中原始数据时仍会构造并解析新的详情对象。这些回调在收包之后运行，计时包含嵌套调用。本次使用 summary 采样，无法把各监听器的耗时进一步分配给解析、控件刷新和内嵌时间轴。[归档魂卡监听器](../build/backpack-smoothness-20261205/callback-evidence/archived/scripts/mmo/petpackage/panel/inclusion/HKTipsPanel.as) · [详情对象读取](../build/backpack-smoothness-20261205/callback-evidence/archived/scripts/mmo/petpackage/data/PetDetailDataMap.as)

全程 Flash 帧更新 461.61 秒，其中孤儿对象的进入帧、构造和执行帧脚本三项合计 334.80 秒，占 72.5%。该调度也会在部分嵌套时间轴跳转中执行。采样中孤儿槽位最多 3,261 个；槽位数包含待清理条目，现有记录无法确定具体模型或面板拥有这些对象。[AVM2 帧调度](../src/optimization/engine/core/src/frame_lifecycle.rs)

Spine 共接管 25,153 次绘制，求姿 7.70 秒，上传 60 页共 1.64 秒，采样时驻留贴图峰值 509.15 MiB。这两个耗时仅覆盖求姿与上传，不包含后台解码、缓存失效重绘和 GPU 执行。判断模型替换的增量成本，需要用同一版播放器、相同画质和宠物顺序，从新进程分别开启和关闭工具窗「播放」中的「启用 H5 原生高清模型 (Spine)」，重复背包切宠和战斗，按场景比较结果。本轮日志生成后运行包 EXE 已更新；本次完成日志与源码核对，尚缺同版本同场景的开关对照。[Spine 计时](../src/optimization/engine/core/src/aola_spine.rs) · [桌面诊断](../src/optimization/engine/desktop/src/aola_diagnostics.rs)

## 12 月 5 日背包切换与渲染优化

基线取自 PID 7272 和 29432 的性能记录。方案列出的切宠回调峰值为 2.08～2.72 秒。PID 7272 的一个 4× MSAA 背包样本每帧平均渲染 22.97 毫秒，重置 441.56 次 DX12 命令列表。另一个高拆批样本每帧平均只有 0.91 个滤镜通道，拆批还包含普通颜色通道的多重采样解析。[离线基线摘录](../build/backpack-smoothness-20261205/renderer-baseline.json)

1. 两份背包原件中的 21 个互斥叶子页签按实际可见状态订阅 `PET_DETAIL_UPDATE`。隐藏时注销监听，重开时从当前亚比的缓存补刷一次，销毁后忽略在途回调。`SimpleBar` 和 `SimpleViewController` 保留订阅。两个卡片列表去掉重复详情查询，`GodCardList` 和 `PackageControlBar` 在同一事件内共享只读解析结果。`HKTipsPanel` 会修改自己的详情对象，因此保留独立解析。`PetDetectInfo` 仅在同一原始包已走详情事件并完成刷新时跳过重复响应。独立模块 `petcardnew~2026011522824387.swf` 未在本地找到，`PetCardPanelNew.updateClickPet` 的增量重绘待取得原片后处理。[页签与详情补丁](../src/tools/swf-patches/PetTabSwitchPatch.java)
2. 背包移除旧过场、全幅背景和入口角标时停止已确认的退场动画子树。旧模型清理由官方 `PetIconContainer.dispose` 完成，已带有停止逻辑。两份日志的高频符号 18 和 26 来自未知影片组，背包原片中的同号符号只有一帧，6044 的四片背包模型均没有这两个符号。关闭经识别的背包面板后，帧末调度在既有预算内推进一个新的 GC 周期，普通切宠没有新增 GC 请求。[背包展示补丁](../src/tools/swf-patches/WxBackpackVisualPatch.java) · [GC 调度](../src/optimization/engine/core/src/player/aoqi_gc.rs) · [6044 符号回读](../build/backpack-smoothness-20261205/sprite-6044-parts.log)
3. DX12 颜色通道的合法 MSAA 源和解析目标可在已有内联路径录制，深度、模板、查询和需补初始化的通道仍走原有路径。12 次解析的定向夹具中，原生命令列表由 28 降至 2，重置由 28 降至 3，输出像素一致。另有 252 组混合像素对照通过。「背包列表精简特效」默认关闭，仅简化左侧槽位已确认的叠加发光或模糊装饰，关闭时恢复作者滤镜。主模型、海报和配置图标布局沿用原行为。[DX12 对照](../build/backpack-smoothness-20261205/renderer-dx12-tests-final.log) · [混合对照](../build/backpack-smoothness-20261205/renderer-blend-dx12.log)

两版原件均完成补丁重打，通过离线 AVM2 页签、详情、形态和阵容回归。关包后的渐进周期在两种核心调度模式下均通过测试，`build.ps1 -Action test` 与 Edge 工具窗回归通过。周更验证复用 12 月 3 日的本地版本目录和运行包清单副本。同版本旧背包自动重打，通过 FFDec 回读、AVM2 验证和隔离发布。战斗、公告、控制栏和启动四项继续复用，复跑报告为 `up-to-date`。运行包中的真实周更清单保持原样，旧背包条目由播放器回退到已经更新的包内配方。[Rust 回归](../build/backpack-smoothness-20261205/release-tests.log) · [周更验证](../build/backpack-smoothness-20261205/weekly-upgrade-retry.json) · [复跑](../build/backpack-smoothness-20261205/weekly-repeat.json)

正式 `release` 构建已原地更新 `dist/aola-wx`。更新项为 `aola-native-test.exe`、`swf-backpack/supplied-wx.swf` 和 `swf-backpack/archived-wx.swf`。更新前后与离线启动后均核对其余 2115 个条目的元数据，包含数据、配置及现有周更补丁。旧版本的三个文件保存在本次构建目录的 `previous-package`。[正式构建](../build/backpack-smoothness-20261205/release-build-final.log) · [更新记录](../build/backpack-smoothness-20261205/install.log) · [离线窗口验证](../build/backpack-smoothness-20261205/installed-smoke.log)

前端组件 192 项常规测试通过，并在普通与 WX 两种模式下分别验证了两版背包的本机回环加载、缓存命中和原件保留。[背包加载回归](../build/backpack-smoothness-20261205/navigator-check.log)

登录验收使用同一地图、帧率、画质、窗口和亚比顺序。打开背包连续切宠 20 次，检查属性、技能、装备、魂卡、魂器、晶钥、形态和阵容，再关背包并退出。分别对比 `performance-*.jsonl` 的回调次数、停顿峰值、呈现帧率、孤儿耗时和 DX12 重置次数。离线测试结果用于核对行为和像素，实际 FPS 与方案中的数值目标由这一轮同场景复测确认。

## 11 月 23 日背包切换修复

使用[背包切换优化版](../dist/aola-backpack-switch-20261123/run-game.cmd)。同目录的[原版背包对照](../dist/aola-backpack-switch-20261123/run-original-backpack.cmd)只关闭 `AOLA_OPTIMIZE_BACKPACK`。两个入口共用同一份 EXE、游戏设置和包内 `aola-data`。新目录首次使用需手动登录。

### 哪部分导致切换停顿

合作方提供的[静态分析](../NewPetPackage_switch_stutter_analysis.txt)指出，命中详情缓存仍会同步广播 `PET_DETAIL_UPDATE`。已打开的页、隐藏页和背包槽位均可能响应。11 月 21 日实机记录的第 8 次详情处理耗时 2,438 ms，其中技能页完整刷新两次共 793 ms，六槽列表刷新一次 241 ms，45 次详情读取共 26 ms。这些方法会嵌套，耗时不能相加。11 月 23 日修复前的 MyPro 包另录到 7 次已缓存详情，处理耗时中位数 859 ms，最长 1,827 ms，另有 8 次网络回包后的详情处理。两轮实机操作条件不同。[逐次记录与日志位置](evidence/backpack-switch-20261123/before.json)

本次按实机耗时优先处理技能页重复绘制、隐藏详情页更新和槽位时间轴跳转。详情对象仍由各消费者独立取得，模型、背景和皮肤前置动画沿用游戏原逻辑。

### 修复与离线验收

| 位置 | 触发条件与处理 | 原版与候选的对照结果 |
| --- | --- | --- |
| 技能页 `PetDetailSkill` | 收到详情广播时，已显示且初始化完成的技能页，由自身监听用最新详情绘制一次。首次、重新显示、手动切页和等待初始化仍进入原路径 | 从亚比 1 切至 2，主面板先响应时绘制顺序由 `1,2` 变为 `2`；技能页先响应时由 `2,2` 变为 `2` |
| 能力、学习力、道具、神卡页 | 这四页隐藏后只记最近选中的 ID，重新显示时用当前缓存取详情。异步初始化完成时仍能登记就绪状态 | 连续两次隐藏详情广播，每页解析次数 2 → 0。重开、同 ID 缓存修订、无缓存、异步返回和销毁均有专项回归 |
| 六槽 `PetSingleIconBase` | 血条、选中底图、普通底图和空槽按实际目标帧判断；同帧执行 `stop()`，变帧仍走 `gotoAndStop`。整排仍能响应队伍和属性变化 | 六个非空槽位同帧刷新时，三个状态图层合计跳转 18 → 0；实测血量和类别变帧、第三个槽位就地变更、重排、空槽补回、全屏选中标记 |

在项目提供样本的真实列表方法中，用 6 个槽位和 1,780 个无父 MovieClip 做 CPU 对照。每批切换 16 次，并定期改变 HP 和类别，保留全屏栏的工作。同一 release 引擎交替跑 12 对新进程，各预热 1 批、计量 5 批。每批实际跳转 384 → 104；五批总耗时的中位数为 **209 → 55.5 ms**，12 对均较快。计时区间只覆盖列表选择和刷新，服务和图层素材由夹具提供。[逐对计时和测试条件](evidence/backpack-switch-20261123/list-timing.json)

两份 SWF 各有 3,357 个顶层标签，逐一比较只有 DoABC 改变。每份均改动 13 个原方法体，另增一个技能页方法。提供样本的解压长度从 2,197,510 变为 2,197,985 字节，归档版从 2,197,545 变为 2,198,020 字节。两次独立重建得到相同候选。四个分页把待处理 ID 存在各自已注册的监听函数上，保留原有实例字段布局。两版共完成 12 次 AVM2 原件及候选回归，覆盖同类双实例、销毁后移除监听，以及两只已销毁页面经过 120 帧后都能被回收。[逐版方法清单与回归输出](evidence/backpack-switch-20261123/acceptance.json) · [候选重建脚本](../src/tools/swf-patches/patch_backpack_switch.py)

检测页是剩余的一个热点。第 8 次历史响应中 `PetDetectInfo.refreshView` 一次耗时 306 ms。数据缓存按自己维护的当前 ID 派发详情事件；检测页另按服务返回的当前 ID 处理原始回包。这两个条件并不相同，面板隐藏时也会更新后续回包依赖的 `_petBriefInfo`。本包保留这些回调。

### 如何核对实机效果

两个入口分别启动新进程，固定窗口、地图、技能页和亚比顺序。背包打开后等 6 秒，先切一轮让详情和素材就绪，再以相同顺序往返切换 8 次。可另外打开能力、学习力、道具和神卡页，核对数据是否跟随刚选中的亚比。先后两组使用相同的首次加载条件。

在优化组最新的 `aola-data/diagnostics/startup-*.jsonl` 查找 `"type":"backpack-swf"` 和 `"result":"hit"`。同条记录的 `mode` 标识 `supplied` 或 `archived`，`source` 标识网络或缓存。包只替换与对应官方原件完整字节相同的响应，未命中时继续使用游戏返回的内容。根目录提供样本来自无版号的官方地址，另一份原件绑定 `2026111953323155`。

本地 HTTP 回环验收已覆盖两份原件。首次请求经过播放器网络路径，返回预期候选；关闭补丁并禁用网络后，另一播放器从同一公共缓存读回原件。同包还测试了版号与内容不符时回退。实际游戏会话是否命中可用上述启动日志判断。

对照两次进程各自的 `performance-*.jsonl`，在 `petDetailResponses.responses` 中按 `root` 比较 `totalMs`。`PetDetailDataMap/tryDispatcherCurrentDetailedCachedEvent` 是已缓存详情派发；`PetDataService/onViewSinglePet` 是收到详情回包以后进入的处理。两者都只计同步回调。点击到模型首帧还包括其他载入和动画。

## 操作与实现

此前完整tick计时定位到sockets阶段的`PetDataService/onViewSinglePet`及嵌套详情派发，再追踪消费者的重复详情读取。

针对2026-11-06核对的官方版本，在`PetCardList.onPetDetailedCached`和`GodCardList.onPetDetailedCached`各删除一次重复`getPetDetailInfo`。保留每个消费者自己的详情对象、事件顺序与资源，不引入全局共享详情对象缓存。

静态检查：152个脚本只有目标两处行为变化；3357个SWF tag仅一个DoABC变化，非代码资源、SymbolClass和时间轴保持。正确候选是历史`newpetpackage-detail-v4.swf`；早期候选已拒用，不能重新交付。

## 版本与测试结论

- 当时`pet/newpetpackage`版本为`2026102936286521`，**不是对2026-11-21官方当前版本的确认**。
- 运行日志已确认实际替换命中；仅有`petPatchMode`不能证明加载成功。
- 每次详情响应少2次读取/解析，但两组显示FPS约11.92/11.94，未见整体改善；窗口像素尺寸和后续错误存在差异。
- 用户当时确认两组显示正常。没有把结果扩大为全场景兼容性或长期性能通过。

## 后续方法

11 月 23 日 MyPro 实验覆盖了首次资源载入的两段工作。满足条件的 URL 电影加载可后台解压 CWS；`DomainLoader` 反复读取 `LoaderInfo.bytes` 时写入完整数据少一遍零填充。按同一顺序切换亚比时，应分别记录首次载入、前台 `loadBytes` 和热缓存后的详情响应。[真实资源验收与包内入口](WX对照与移植.md)

11 月 6 日的两处详情去重仅保留作历史实验。11 月 21 日的子树 A/B 包使用官方背包。11 月 23 日的背包切换包使用本页开头说明的两份新补丁。

复核历史试验时，应核对版本与原件字节、脚本和非代码标签，再从该历史包的 `startup` 日志查找 `pet-swf-replacement` 实际命中。在线对照需固定窗口和顺序。

卡片数量统计与材料集合遍历保留为后续方向。`getSamplePetCardNumById`在9次详情响应中累计自身耗时约453ms，另有材料属性和Array.filter成本；不要与goto阶段重叠计时相加。

源码入口：`src/optimization/engine/frontend-utils/src/backends/navigator/aola_pet_patch.rs`、`core/src/pet_detail_profile.rs`、`core/src/avm2/function.rs`。原始SWF参考位于`resources/swf-reference`；修改前后快照及重建脚本在[历史修改证据](archive/历史修改证据.zip)的`evidence/pet-detail-20261106`中。

结果：[A/B分析](evidence/history/ab-results-20261106/)、[详情补丁交付记录](evidence/history/pet-detail-20261106/delivery.json)。旧分发包已清理，分析记录和资源原件保留。

## 同一背包原件的生命周期试验

2026-11-21 从历史修改证据中提取同版本官方原件，独立定位到皮肤视图切换的位移动画。方法级无修改回写在解压后与完整原件逐字节一致；提前关闭时能在隔离环境中复现旧控件继续移动。此次试验使用的控制件和结果见[背包视图切换试点](SWF生命周期试点.md)。

当日实机登录实际取得的背包版本为 `2026111953323155`。旧详情去重补丁仍绑定 `2026102936286521`。新版皮肤位移的生命周期试验独立构建，其结果不用于评价详情去重。

## 切换亚比时的实机停顿

11 月 21 日的 `lifecycle-27130-9074` 中，功能候选实际从网络命中。8 次详情响应依次耗时 853、795、1,170、1,345、1,875、2,233、2,215、2,438 毫秒，无记录丢弃。最后两次均在已缓存详情的派发路径上，说明至少这两次在客户端同步处理详情时就花了两秒以上。[逐次分析和原始日志路径](evidence/swf-lifecycle/switch-stall-20261121/response-analysis.json)

| 单次响应的计时与规模 | 第 1 次 | 第 8 次 |
| --- | ---: | ---: |
| 详情处理 | 853 ms | 2,438 ms |
| 外层 goto | 250 ms | 1,954 ms |
| 其中无父对象的构造遍历 | 48 ms | 810 ms |
| 其中无父对象的脚本遍历 | 35 ms | 640 ms |
| goto 次数 | 188 | 236 |
| goto 边界观察到的最大无父对象槽位数 | 537 | 1,862 |

执行界面控件的 `gotoAndStop` 时，播放器会做一轮嵌套帧处理，遍历舞台和已经离开显示树的对象。第 8 次响应中，仅无父对象的脚本阶段就访问 MovieClip 约 334 万次，该阶段直接执行的帧脚本为 0 次。弱引用槽位会包括仍被游戏持有、临时脱离父对象或等待 GC 的对象，单看槽数无法判断泄漏。构造、脚本遍历的时间均已包含在 goto 和详情总时间中。

模型与背景会随亚比变化。8 次响应内部记录的渲染资源创建、网格注册和提交耗时均为 0，响应前后的采样窗口仍有绘制成本。日志缺少从点击到新背景首帧的独立计时。之前一次官方采集有 9 次详情响应，中位数 593 ms；本次为 1,610 ms。两次的构建、对象规模和操作不同，不能由此判定海报补丁造成回退。

另一个可独立验证的热点是卡片库存计数。8 次详情共调用 `getSamplePetCardNumById` 88 次，卡片 `materialId` getter 被调用 809,600 次。本轮公共资源缓存未取得当前接口库，暂保留为独立候选。[卡片计数和资源版本范围](evidence/swf-lifecycle/switch-stall-20261121/card-count-resource.json)

### 新引擎候选与同包验证

候选只改变嵌套 goto 处理无父 MovieClip 子树时的叶节点路径。构造阶段要求对象已初始化、已有 AS 对象、子节点数为零且没有待处理的循环，仍照常更新待执行脚本标记。脚本阶段只在没有子节点、待执行脚本和排队跳转时提早返回。它保留无父对象列表、遍历顺序、舞台广播和其他显示类型的原路径。开关默认关闭。

以 1,780 个无父根、每批 236 次同步 goto（180 次同帧）做合成对照。使用同一 release 桌面引擎库，12 对交替运行，每个进程预热一批、测量五批。五批合计耗时的中位数为 A 84 ms、B 71 ms，下降 15.5%。12 对中 11 对 B 较快，1 对 B 较慢；全量累计 1,005→890 ms。两组其余遍历及广播计数逐项相同。在默认 GC 下，一个历史 RemoveObject 夹具与 Flash 参考输出有既有差异，A/B 输出一致，控制 GC 时该夹具通过。实际亚比详情处理还包含模型、素材和业务脚本，游戏内耗时另行测量。[逐对原值](evidence/swf-lifecycle/switch-stall-20261121/offline-goto/same-build-ab.json) · [行为与命中对照](evidence/swf-lifecycle/switch-stall-20261121/offline-goto/desktop-correctness.json)

先用 B 复现原先卡顿的亚比切换。同一地图和窗口中打开背包等 6 秒，再按固定顺序切换约 8 次，末次等 6 秒后正常退出。A 组重复相同操作即可生成对照。A/B 都用本次核对过的官方背包和工具库，采用轻量根方法计时；只有 B 开启叶节点优化。深度入口保留给需要拆分实际热点的轮次。[运行 B 组](../dist/aola-pet-switch-performance-20261121/run-B-optimized.cmd) · [运行 A 组](../dist/aola-pet-switch-performance-20261121/run-A-control.cmd) · [比较两组](../dist/aola-pet-switch-performance-20261121/compare-A-B.cmd) · [构建与计时口径](工程构建与迁移.md#亚比切换性能实验)

### 11 月 22 日复核

上轮 B 包的实机轻量日志有 13 次详情响应，末两次 `onViewSinglePet` 分别为 1,261 和 1,307 ms。另有 4 次已经缓存的详情在 Socket 处理之外同步派发，分别为 490、517、374、459 ms。新加入的 Socket 预算只能在独立事件之间让出时间，已经进入的详情回调仍会执行完毕。该轮缺同包 A；13 次耗时不能与另一轮的 8 次直接计算改善幅度。[原始性能日志](../dist/aola-pet-switch-performance-20261121/runs/B-25529-28024/diagnostics/performance-1795275358129217200-122816.jsonl)

新实验包各入口都保留 B 组的 goto 叶节点路径，使用官方背包和轻量计时。开关后台解压时可分别观察首次模型载入和重复打开同一详情。官方背包在独立解码器中少申请 2,197,569 字节；游戏主线程从点击到新模型首帧的收益仍待实测。[AolaFlux 实验及运行入口](WX_公告与基础移植.md)
