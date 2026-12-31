# WX 原生面板与亚比形态

## 发包脚本文件与完成轮数

12 月 31 日更新。[发包页](../src/optimization/engine/desktop/src/wx_panel/index.html)在轮数、间隔和执行按钮下方单独放置文件操作。

- 「从文件导入」用 TXT 内容替换文本框，清除旧校验结果，保留轮数和间隔。支持 UTF-8、带字节序标记的 UTF-16 和常见 GBK 中文文本。导入后不自动校验或发送，执行期间禁用导入。
- 「导出到文件」打开系统另存为窗口，默认文件名为 `发包脚本.txt`。按 UTF-8 保存文本框当前值，保留空行和首尾空格，不附加轮数、间隔或状态。
- 「仅校验」保留步骤预览。点击「发送执行」后隐藏步骤，运行时「停止」替换「仅校验」。单轮显示执行状态，多轮追加「已完成 X/Y 轮」。[执行器](../src/optimization/engine/desktop/src/wx_features/workshop.rs)用 `completedRounds` 表示已完整执行的轮数。轮间等待计入刚完成的一轮，中途停止不计未完成的轮次。
- 验证通过快速编译检查、9 项 Release 执行器单测和[离线面板回归](../src/tools/test_wx_tools_panel.py)。离线 Edge 用临时文件系统写入并读回中文多行文本，核对了 510、617、800 像素宽窗口的布局。未连接游戏或发送真实消息。

## 面板采集与直接打开

在「面板采集」开始采集，再从背包的「进阶培养 → 特性 → 猎取特性」进入「命运之门」。关闭活动后，选中记录并点「打开选中」即可再次请求打开。也可以复制或填入以下两项。

| 资源路径（url） | 类名（cls） |
| --- | --- |
| `pet/petcard2/petcard2manufactory` | `mmo.petcard2manufactory.Petcard2ManufactoryMain` |

本周 `ShowOtherPanelHelper.showPetCard2Manufactory` 调用 `SimpleCustomLoader.loadSingleResource`，回调中调用面板的 `showPanel()`，绕过了原来唯一的采集点 `Panel_Helper.loadResAndShow`。在 [swf_operation.rs](../src/optimization/engine/core/src/avm2/swf_operation.rs) 绑定上述入口以及 `ResScheduler.getResource/getTempResource`。[function.rs](../src/optimization/engine/core/src/avm2/function.rs) 在加载前报告路径和类名，覆盖缓存同步回调。在可无参调用的游戏实例方法 `showPanel` 成功返回后报告实际类名。[wx_services.rs](../src/optimization/engine/desktop/src/wx_services.rs) 按类名匹配最近的加载记录，缺失时尝试从官方 SWF 地址还原路径。仅加载图标不会新增记录。

[game_ui.rs](../src/optimization/engine/desktop/src/wx_features/game_ui.rs) 经 `onAolaNavigate` 向游戏提交路径和类名。预设 ID 仍兼容。保留游戏资源相对路径、类名校验和战斗中拦截。采集不会保存原入口的额外参数和上下文，受理请求不保证面板最终显示。

12 月 31 日在开发目录完成快速检查、4 项核心和 6 项桌面定向测试。离线对照使用本周背包的入口脚本和模拟加载服务。[原版](../build/panel-hunt-20261231/pre-control.log)只捕获面板助手调用，[新版](../build/panel-hunt-20261231/runtime.log)捕获命运之门、调度器加载、原面板助手和直接显示四种样本，重复打开未增加行数，图标未入表。[工具窗](../build/panel-hunt-20261231/ui.log)与[本地启动补丁](../build/panel-hunt-20261231/avm.log)分别验证按钮提交和游戏桥接。未登录实服。 备份分支补齐了开发目录已有的启动回调，恢复构建时需按[源码备份](工程构建与迁移.md#源码备份)重新生成校验表。

## 保留日志与 TCP 原始收包

进入游戏后、开战前点「保留日志」，战斗结束后点「停止保留日志」。同一轮记录在 `aola-data/logs/` 下共用时间和 PID 后缀。

- `aola-recv-*.jsonl` 仍保存解析后的收发消息，沿用原有命令过滤和字段脱敏。
- `aola-tcp-recv-*.jsonl` 只保存游戏 Socket 的接收字节。每行是一个采集块，最大 4096 字节，保留应用层长度头，不含 IP/TCP 首部。Base64 可以还原全部内容，**原始文件未脱敏，可能包含登录信息或聊天内容，请勿上传或分享**。
- `aola-audit-*.jsonl` 首行的 `tcpRecvFile` 指向原始文件。正常停止后核对末行 `writtenTcpChunks`、`writtenTcpBytes` 与原始行数、解码字节总数，检查 `droppedTcpChunks` 为 0、`writeError` 为空，另查首尾 `droppedChunks`、`gaps`、`droppedLogRows` 增量和 `disabledDirections`。

`desktop/src/wx_features/network.rs` 在当前会话的接收事件进入连接查找和分帧前交给 `packet_log.rs` 异步写入。按 `socket` 分组，按文件顺序解码 `base64`，检查长度与 `length` 相同，下一块的 `offset` 应等于上一块的 `offset + length`。中途开启时首块偏移可非零，首尾可能只有半帧。按字节流重组消息，同一块可能含多帧。用最后一块的 `elapsedUs` 和 `timeLocal` 对照解析日志，保留同一时间内的原顺序。采集队列在原始记录之前，若队列发生丢弃，不可断言收包完整。

离线测试覆盖拆帧、合帧、系统包、忽略的命令、解码停用后的字节、开关和会话重置。真实对局的逐帧对照待新日志采集。

## 通用阵容保存和预览

新包见[按品种搜索与推荐](跨账号阵容实施方案.md#按品种搜索与推荐)。预览合并当前背包，只查普通仓，不查询展示区。每个不同品种只取首页，若有多页则停止并提示。普通装备类型一致优先，同组看战力。旧模板可继续按战力比较。全仓检查仍可手动运行。

原版使用[Phase 2 测试入口](跨账号阵容实施方案.md#phase-2-实测入口)。在「阵容」上方填方案名称，点「保存通用阵容」。同一运行包切号后选本机模板，点「跨账号匹配预览」。同品种多只时下拉选择，每次选择都在本轮快照中重新核算全队资源。修改装备后需重新预览。个人方案的「恢复选中项目」仍走原来的角色归属检查，不能用于通用模板。

## 跨账号阵容只读检查

战外打开自己的背包，在「阵容 → 只读检查」选择「只查魂器」或「检查仓库和魂器」。可停止、按视图筛选、搜索名称或编号。关闭背包会清空结果。现有保存仍按角色隔离，未启用跨账号写入。[实测步骤与限制](跨账号阵容实施方案.md#phase-1-实测入口) · [首轮实机核对](跨账号阵容实施方案.md#首轮实机核对)

## 5862 战斗骨骼翻转

2026 年 12 月 13 日。用本机 `h5-spine-cache/fight-5862/pet5862` 的 Spine 3.7.89 原件复现正面待机 `1_1` 的靴子向上折、袖子抬起及衣摆翻卷。正面 `zhengmian` 的 XY 缩放为 −0.18 和 0.183，背面 `beimian` 的 X 缩放为 −1。背包为另一套骨架，正面使用正缩放。相同战斗数据在本地 Spine 3.7 运行库求姿正确。

[pose.rs](../src/optimization/engine/core/src/aola_spine/pose.rs) 的 `SpineAsset::apply_ik` 原先用世界方向减去父骨骼旋转角，无法正确表示镜像及非均匀缩放。现在将骨骼至目标的向量用父骨骼矩阵的逆变换映射回局部坐标，再校正 X 轴剪切和自身负缩放。父矩阵不可逆时保留当前姿态。范围限于单骨骼 IK 方向计算，双骨骼算法、战斗站位、纹理和缓存均未改动。

- [回归用例](../src/optimization/engine/core/src/aola_spine/tests.rs) 检查普通、镜像、非均匀缩放、负缩放叠加剪切以及零缩放。旧算法在父缩放为 −1 时失败。快速检查、Release 构建和 33 项定向核心测试通过，含 6044 实际顶点对照。
- 5862 战斗原件按每秒 60 次并含动作末帧比较两个朝向共 8 个动作。543 个采样点中有 6 个在双方都没有可见顶点。其余共 1,040,024 个顶点，UV 一致，最大单轴坐标偏差由 188.69983 降至 0.00159 以内。正面待机偏差由 157.90424 降至 0.00046 以内。背包 121 个姿态核对骨骼，另抽查 3 帧顶点，最大坐标偏差修复前后均约 0.00021。
- 另抽查 4840、4846、5021、5402、5468、6113 的 130 个战斗画面，最大误差均未增大。部分模型与参考运行库仍有少量偏差，未做全模型或实服战斗验证。

[本机正面待机对照](../build/fix-5862/pet5862/idle-front.png) 从左到右依次为修复前、修复后、Spine 3.7 参考求姿，三者均用相同的离线绘制程序。[双朝向对照](../build/fix-5862/pet5862/comparison.png) · [统计结果](../build/fix-5862/results.json) · [原版程序备份](../build/fix-5862/rollback/aola-native-test.exe)

## 战斗模型尺寸与回位

2026 年 12 月 12 日。修改范围限于原生 Spine 战斗显示。保留原版 Flash 事件、技能结算、场地移动、用户设置的缩放与偏移，以及背包和海报的定位规则。

- [pose.rs](../src/optimization/engine/core/src/aola_spine/pose.rs)、[asset.rs](../src/optimization/engine/core/src/aola_spine/asset.rs) 和 [registration.rs](../src/optimization/engine/core/src/aola_spine/registration.rs) 在解码阶段按朝向保留完整待机框。少数模型将特效或另一朝向的附件放在很远的位置，把完整待机框撑大。仅当主骨骼分支至少有 8 个可见附件、占比不低于 80%，且与其余分支间隔至少为自身长边的一半时，才另测主体框。实际绘制始终保留全部附件。
- 只有同 ID 的官方模型在有待机首帧参照时才比较两种框。宽高缩放系数中较小值与较大值之比代表匹配程度。完整框匹配度低于 92%、主体框达到 96%，且原缩放不足新缩放的 70% 时才采用主体框。异 ID 替换和自制场景继续使用原完整框。
- [bitmap.rs](../src/optimization/engine/core/src/display_object/bitmap.rs) 和 [battle.rs](../src/optimization/engine/core/src/aola_spine/battle.rs) 从当前应用域或父域的已加载资源查找同一亚比、同一朝向的 `Pet<ID>Config_<朝向>_MovieConfig` 与 `pet<ID>_<朝向>_1_0`。中途接管时只读待机首帧偏移和可见框，已在该帧时直接使用当前位图。若攻击分包先到，待机分包首次出现时再取一次。信息不足则沿用原来的首帧优先级。
- [aola_spine.rs](../src/optimization/engine/core/src/aola_spine.rs) 按显示容器和朝向记录站位，同时校验原始模型与替换目标。纹理淘汰后重新上传仍沿用同一战斗的站位，进出战斗或关闭原生模型时清除。自制模型的受击和攻击动作（2、4、6）按 Flash 帧号除以末帧号再乘以 Spine 动作时长。有重复、跳号、单帧或缺失配置时保留原采样方式。

### 离线回归

- [tests.rs](../src/optimization/engine/core/src/aola_spine/tests.rs) 覆盖远端附件、真实场景、原始批次、首帧中途接管、攻击与换宠复用容器、分包延迟、GPU 淘汰重传、战斗边界清理和不连续帧回退。
- 本机 `dist/aola-wx` 缓存共 80 份官方战斗骨骼。160 个朝向的完整框与原算法逐项相同。119 个有原版 Flash 待机首帧可对照，其中 113 个的缩放和 X/Y 偏移完全一致。另 41 个没有对应首帧，均未生成备用主体框。20 份自制战斗变体的 40 个朝向完整框全部一致。当前 5512 的自制替换仍使用 7543 的完整框。
- 从 301 份原版动作配置中选取 13 个战斗 SWF，在独立测试副本补入主游戏提供的 `mx.core.ByteArrayAsset` 基类后，用 Ruffle 离线加载。从待机第 9 帧查出的首帧可见框均与直接读取原始位图的结果一致。5819 第二朝向的首帧为 259 × 310，固定该帧可避免中途用宽 655 的第 9 帧定位置。
- 6053 替换为 6462 时，双方攻击动作 4、6 的第 29 帧从 1.160 秒对齐到 1.833 秒。5819 替换为 7614 时，动作 6 的第 21 帧从 0.840 秒对齐到 1.800 秒。原版计时不变。

| 官方模型 | 朝向 | 原缩放 | 校正后缩放 |
| --- | --- | ---: | ---: |
| 4975 | 1 / 2 | 0.185 / 0.194 | 0.599 / 0.599 |
| 5948 | 1 / 2 | 0.056 / 0.064 | 0.598 / 0.597 |
| 5512 | 2 | 0.353 | 0.599 |
| 5516 | 1 | 0.204 | 0.600 |
| 5914 | 2 | 0.599 | 0.599，保留远端附件在参考框内 |

`build.ps1 -Action check -Fast -Jobs 6` 通过。使用 Release 核心测试程序分别设置 `AOLA_SUBTREE_SCRIPT_SLEEP=0` 和 `1`，每组 95 项通过。原始对照记录见本机 `build/battle-registration-20261212/test4.log`，最终回归记录为同目录的 `core-sleep0.log` 和 `core-sleep1.log`。上述结果来自离线验证，未登录实战。

## FSR EASU 精修、Spine 隔离与呈现 RCAS（阶段 B）

2026 年 12 月 11 日完成画面优化阶段 B，针对 Flash 位图超分、Spine 网格隔离和最终呈现锐化做了定向精修与面板热切换接入：

- **EASU 消除冗余采样**：[bitmap.wgsl](../src/optimization/engine/render/wgpu/shaders/bitmap.wgsl) 取消放大判断前的无条件 `textureSample`（EASU 路径由 13 次采样降至 12 次，小图整数像素保护由 2 次降至 1 次），非放大分支使用 `textureSampleGrad(texture, texture_sampler, in.uv, dx, dy)`，在满足 WGSL 统一控制流校验的前提下完整保留硬件 Mipmap LOD 与 4× 各向异性过滤。
- **Spine 网格屏蔽 EASU 与管线精简**：为 `bitmap.wgsl` 新增 `override allow_upscale: bool = true;`；[pipelines.rs](../src/optimization/engine/render/wgpu/src/pipelines.rs) 为 Spine `RenderTexturedMesh` 建立独立 `SpineMeshBlend`（覆盖 `Normal`、`Add`、`Multiply`、`Screen`）且固定 `allow_upscale = false`，杜绝 Spine 局部放大时 EASU 越过 2px 图集 padding 渗入邻近部件；普通位图管线移除不可达的 `SpineAdd`/`SpineMultiply` 变体（每组采样数与格式少建 10 条管线），并统一 `bitmap_opaque` 与 `bitmap_opaque_dummy_stencil` 的 `late_saturate = 1.0` + `allow_upscale = 0.0` 常量。
- **最终 Blit 可选 AMD FSR 1 RCAS 锐化**：[blit.wgsl](../src/optimization/engine/desktop/src/gui/blit.wgsl) 通过 16 字节 uniform（`BlitParams`）接入 5-tap 对比度自适应锐化（`off=0.0` / `low=0.25` / `medium=0.50`，默认 `off`）。在已解析的 `MovieView` 纹理上仅执行一次（sRGB 帧缓冲先锐化再转线性）；当五点 Alpha 覆盖率不一致时自动旁路避免半透明边黑晕，一致时在直通 RGB 空间锐化再回乘 Alpha，且对平坦单色通道免除约束（保证纯红等单通道阶跃与灰阶同等锐化）。
- **WX 面板热切换与缓存失效**：[wx_host.rs](../src/optimization/engine/desktop/src/wx_host.rs) 与 [index.html](../src/optimization/engine/desktop/src/wx_panel/index.html) 新增「设置 → 画面增强」卡片及 `render.upscale.set`、`render.rcas.set` IPC，原子持久化至 `player-bitmap-upscale.txt`（默认回退 `AOQI_BITMAP_UPSCALE`）与 `player-rcas-sharpness.txt`（默认回退 `AOLA_BLIT_RCAS` 或 `off`）。切换位图超分时，[backend.rs](../src/optimization/engine/render/wgpu/src/backend.rs) 自动失效 [bitmap_cache.rs](../src/optimization/engine/render/wgpu/src/bitmap_cache.rs) 中的已有显示对象缓存并触发当前电影重绘，暂停态和 `cacheAsBitmap` 精灵均即时生效；`aoqi_host` 仍保持位图超分关闭与 RCAS `0.0`。

修改文件：
- [render/wgpu/shaders/bitmap.wgsl](../src/optimization/engine/render/wgpu/shaders/bitmap.wgsl)
- [render/wgpu/src/aoqi.rs](../src/optimization/engine/render/wgpu/src/aoqi.rs)
- [render/wgpu/src/backend.rs](../src/optimization/engine/render/wgpu/src/backend.rs)
- [render/wgpu/src/bitmap_cache.rs](../src/optimization/engine/render/wgpu/src/bitmap_cache.rs)
- [render/wgpu/src/blend.rs](../src/optimization/engine/render/wgpu/src/blend.rs)
- [render/wgpu/src/lib.rs](../src/optimization/engine/render/wgpu/src/lib.rs)
- [render/wgpu/src/pipelines.rs](../src/optimization/engine/render/wgpu/src/pipelines.rs)
- [render/wgpu/src/surface/commands.rs](../src/optimization/engine/render/wgpu/src/surface/commands.rs)
- [render/wgpu/src/easu_isolation_tests.rs](../src/optimization/engine/render/wgpu/src/easu_isolation_tests.rs)（新增）
- [desktop/src/gui/blit.wgsl](../src/optimization/engine/desktop/src/gui/blit.wgsl)
- [desktop/src/gui/movie.rs](../src/optimization/engine/desktop/src/gui/movie.rs)
- [desktop/src/gui/controller.rs](../src/optimization/engine/desktop/src/gui/controller.rs)
- [desktop/src/player.rs](../src/optimization/engine/desktop/src/player.rs)
- [desktop/src/app.rs](../src/optimization/engine/desktop/src/app.rs)
- [desktop/src/wx_host.rs](../src/optimization/engine/desktop/src/wx_host.rs)
- [desktop/src/wx_panel/index.html](../src/optimization/engine/desktop/src/wx_panel/index.html)
- [src/tools/test_wx_tools_panel.py](../src/tools/test_wx_tools_panel.py)

验证方式：两轮独立 GPT 复审（第 2 轮零 Critical/High/Medium 问题）；宿主机独立复跑 Release 回归，`ruffle_render_wgpu` **49 项通过（0 失败）**（覆盖 Spine 图集 2× 放大无渗色、EASU 热切换与缓存失效重建、小图整数像素保护、Spine `Screen` 叠加及 Stage3D 遮罩一致性）、`ruffle_core aola_spine` **28 项通过（0 失败）**、`ruffle_desktop` **161 项通过（0 失败）**（含 `blit.wgsl` 完整 Naga 校验、线性/sRGB 帧缓冲 RCAS 阶跃/单通道/半透明边缘 DX12 读回及持久化回滚），`python src/tools/test_wx_tools_panel.py` 离线面板回归通过；正式 Release 播放器（`45,748,224` 字节）已部署至 `dist/aola-wx/aola-native-test.exe`。

## Spine 纹理 GPU Mipmap 与三线性采样（阶段 A）

2026 年 12 月 11 日在 Spine 图集纹理上传链路接入 GPU 端自动 Mipmap 生成与三线性／4× 各向异性采样，用于消除 2048／4096 高清骨骼图集在背包和战斗中缩小显示时的闪烁、噪点与断线：

- **专用上传接口与层级上限**：在 `RenderBackend` 新增带默认回退的 `register_bitmap_mipmapped` 与 `mipmapped_bitmap_bytes`，`aola_spine.rs` 按 `AOLA_SPINE_MIP_LEVELS`（默认 `4`，限制 `1..=16`，`1` 可关闭做对照）上传静态预乘 Alpha（PMA）图集页；默认限制 4 级以兼顾缩小清晰度并避免跨过 Spine 常见的 2px 附件 padding 产生图集渗色。
- **GPU 面积加权生成与旧 Mip 刷新**：新增全屏三角形着色器 [mipmap.wgsl](../src/optimization/engine/render/wgpu/shaders/mipmap.wgsl)，偶尺寸或 1px 轴走单次硬件线性 `textureSampleLevel` 精确 2×2 盒滤波，奇数非二次幂轴按覆盖比例做精确整数面积加权，避免 `3×1 → 1×1` 等奇数缩减丢弃边缘纹素。同时修复 `clamp_bitmap` 对极端细长图集（如 `8192×1` 在 4096 上限下）将短边算成 0 的隐患，并在 `update_texture` 写入多级纹理后自动重建下级 mip。
- **三线性 + 4× 各向异性采样与预算一致**：修复 [bitmaps.rs](../src/optimization/engine/render/wgpu/src/bitmaps.rs) 中 `create_sampler` 硬编码 `anisotropy_clamp: 1` 的问题，对 `mip_level_count > 1` 且平滑不重复的纹理自动绑定 `clamp_trilinear_aniso`（三线性 + 4× 各向异性）。`aola_spine.rs` 的准入、上传与驱逐统一向后端查询裁剪后的实际 mip 链字节数，保证 `reserved_bytes`／`resident_bytes` 与 `ResourceLease` 记账一致。

修改文件：
- [render/src/backend.rs](../src/optimization/engine/render/src/backend.rs)
- [render/wgpu/src/backend.rs](../src/optimization/engine/render/wgpu/src/backend.rs)
- [render/wgpu/src/bitmaps.rs](../src/optimization/engine/render/wgpu/src/bitmaps.rs)
- [render/wgpu/src/descriptors.rs](../src/optimization/engine/render/wgpu/src/descriptors.rs)
- [render/wgpu/src/lib.rs](../src/optimization/engine/render/wgpu/src/lib.rs)
- [render/wgpu/shaders/mipmap.wgsl](../src/optimization/engine/render/wgpu/shaders/mipmap.wgsl)（新增）
- [render/wgpu/src/spine_mipmap_tests.rs](../src/optimization/engine/render/wgpu/src/spine_mipmap_tests.rs)（新增）
- [core/src/aola_h5_pet.rs](../src/optimization/engine/core/src/aola_h5_pet.rs)
- [core/src/aola_spine.rs](../src/optimization/engine/core/src/aola_spine.rs)
- [core/src/aola_spine/tests.rs](../src/optimization/engine/core/src/aola_spine/tests.rs)

验证方式：宿主机独立复跑 Release 回归，`ruffle_render_wgpu` **43 项通过（0 失败）**（含 6 项 DX12 实机读回：64×64 棋盘 0.25× 缩小均匀中灰、上红下蓝 1/2 级方向直读、`3×1 → 1×1` 白黑白精确均值 `[170,170,170,255]`、`101×53` NPOT 预乘透明边缘无黑边、`8192×1 / 1×8192` 4096 裁剪与预算核对、`update_texture` 红转蓝 0.25× 刷新）、`ruffle_core aola_spine` **28 项通过（0 失败）**。

## 7588 高清战斗星环

`7588/battle@hd/model-2.png` 的 16 张 `fx_ring` 特效帧含黑底。加法混合把不透明黑像素的 Alpha 累加进模型的透明层，随后该层覆盖战场。对星环重算 Alpha，并反算 RGB，使每个像素经引擎预乘后的 RGB 与原图逐通道相等。图集中完全不透明的纯黑像素由 1,059,858 降为 0。重新打包此模型时应使用修正过的星环分图。[运行包图集](../dist/aola-wx/aola-data/models/aoqi/7588/battle@hd/model-2.png)

以 Ruffle 原生求姿和 WGPU DX12 离屏渲染对比原图、修正图及隐藏星环的对照图。动作 `1_7` 和 `2_7` 各取 18 个时刻，均覆盖 16 张星环帧。在对照图显示蓝色底色的区域，原图两侧各有 9 帧出现近黑像素（所有 RGB 通道均小于 4），修正后均为 0 帧。该验证覆盖本地图集和离屏合成，实战画面由玩家重新载入模型后复核。

## 12 月 11 日第四轮审查修正

JPEG 海报先验证首个 SOS 的分量数与段长度。SOF2 和首个 SOS 只含部分分量的 SOF0／SOF1 都需要整图 i16 系数。所有路径均计入 MCU 行、上采样与色彩转换所用的堆缓冲，包括水平上采样目的缓冲可能发生的扩容。顺序分扫描还要同时保留外层扫描和最终 IDCT 的两份 scratch。窄行颜色转换的固定数组在栈上。[预检与边界测试](../src/optimization/engine/core/src/aola_spine/decode.rs)

下表是同一组 17×9、4:2:0 图像系数的共享 CPU 预留上界，单位为字节。每份夹具都在边界解码成功，预算少 1 字节时返回 `ExceedsCpuBudget`。

| 同时存活的解码分配 | 渐进式 | 顺序分扫描 | 顺序单扫描 |
| --- | ---: | ---: | ---: |
| RGB 输出 | 459 | 459 | 459 |
| 整图 i16 系数 | 1,536 | 1,536 | 0 |
| IDCT 的 MCU 行 | 1,536 | 1,536 | 1,536 |
| 上采样行与目的缓冲 | 3,328 | 3,328 | 3,328 |
| 上采样 scratch | 64 | 576 | 512 |
| 三个分量记录的预留上界 | 1,920 | 1,920 | 1,920 |
| `image` 持有的压缩输入副本 | 523 | 651 | 636 |
| **预留峰值** | **9,366** | **10,006** | **8,391** |

像素对照发现一项既有解码差异。当前 `image`／`zune-jpeg` 对这张顺序分扫描夹具的第 9 行输出 RGB `(0, 6, 48)`，同系数单扫描版本为 `(42, 79, 121)`。Pillow 对两份夹具均输出后者。分扫描回归逐字节对照同一文件直接调用 `image` 的结果，覆盖预算改动前后的像素一致性。

4096×4096、4:4:4 的头部测试在 RGB 输出和整图系数外，还计入 MCU 行、分量记录与输入副本，合计 151,193,995 字节。压缩副本和元数据只计入解码阶段。`read_image` 返回后解码器已释放，随后按 RGB 转 RGBA 与缩放阶段的用量取最大值。`decode_jpeg` 在创建解码器前调用 `CpuReservation::acquire(layout.peak)`。[image 的输入副本与生命周期](../deps/vendor/image-0.25.10/src/codecs/jpeg/decoder.rs) · [顺序路径](../deps/vendor/zune-jpeg-0.5.15/src/mcu.rs) · [渐进路径](../deps/vendor/zune-jpeg-0.5.15/src/mcu_prog.rs)

预检也检查扫描之间的 APP 段。APP1、APP2、APP13 按保留数据、扩展 XMP 重组、分段记录和读取暂存的保守上界预留。给渐进夹具加入 16,384 字节负载，COM 的预留边界为 25,754 字节，APP1 为 107,930 字节。APP1 放在首个 SOS 前或两次扫描之间均有解码回归。[元数据读取](../deps/vendor/zune-jpeg-0.5.15/src/headers.rs) · [读取暂存](../deps/vendor/zune-core-0.5.3/src/bytestream/reader.rs)

索引 PNG 必须在首个 IDAT 前具有非空、长度为 3 的倍数且不超过 768 字节的 PLTE。零预算下，核心将缺失和非法长度均判为 `InvalidAsset`。前端以 CRC 正确、仅缺调色板的磁盘缓存验证 `prepare` 进入重新获取，离线返回 `Fetch`。[核心预检](../src/optimization/engine/core/src/aola_spine/decode.rs) · [前端回归](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_spine.rs)

背包挂台重载方法改名为 `reloadOnStageHead`。周更与运行时的 8 个必需标记顺序一致。两份真实 r3 候选都只缺此标记。两张 Rust 差分表各 165 项，逐字节回放得到 supplied 的 2,220,767 字节和 archived 的 2,220,802 字节。[周更校验与差分回放](../build/review5-r5-candidates.log) · [候选生成](../build/review5-r5-backpack.log)

Python 探针读取 `AOLA_OLD_BACKPACK_DIR` 中的同名候选。Rust 的实物回归读取该变量和 `AOLA_NEW_BACKPACK_DIR`，用与各候选匹配的清单调用 `Selection::external`。本轮分别指向 `build/review5-backpack-r3/swf-backpack` 与 `build/review5-backpack-r5/swf-backpack`。两种校验均拒绝两份 r3、接受两份 r5。两份 r5 的 FFDec 回读与独立 AVM2 探针均通过。[Rust 实物回归](../build/review5-r5-real-candidates.log) · [supplied 回读](../build/review5-r5-ffdec-supplied.log) · [archived 回读](../build/review5-r5-ffdec-archived.log) · [supplied 探针](../build/review5-probe-r5-final-supplied/runner.log) · [archived 探针](../build/review5-probe-r5-final-archived/runner.log)

| Rust 1.99.1 离线 Release 回归 | 通过项次 |
| --- | ---: |
| [核心 aola_spine，默认长边 4096](../build/review5-r5-core-final.log) | 27 |
| [核心 aola_spine，长边 2](../build/review5-r5-edge2.log) | 27 |
| [前端 aola_spine](../build/review5-r5-aola_spine.log) | 5 |
| [前端 aola_morph_intercept](../build/review5-r5-aola_morph_intercept.log) | 7 |
| [前端 custom_model](../build/review5-r5-custom_model.log) | 4 |
| [前端 aola_weekly_patch](../build/review5-r5-aola_weekly_patch.log) | 7 |
| [提供实物目录后以 `--ignored` 单独运行的周更回归](../build/review5-r5-real-candidates.log) | 1 |
| [桌面 aola_memory_governor](../build/review5-r5-governor.log) | 2 |

以上 80 项次全部通过。快速检查和使用 `--release --locked --offline` 的桌面构建均成功。桌面产物为 45,965,312 字节，`--version` 返回 `Ruffle 0.8.0-nightly.2026.10.17-local`。宿主机已独立复跑全部离线 Release 测试及 AVM2 背包探针（全部通过，`AOLA_SPINE_MAX_TEX_DIM` 默认值保持 `4096`，`Cargo.lock` 未改动），已将播放器原地部署至 `dist/aola-wx/aola-native-test.exe`，并通过 `sync-weekly-swfs.ps1` 将新版 `newpetpackage~2026111953323155` 校验发布至 `dist/aola-wx/aola-data/patches/manifest.json`（其余 4 个周更资源保持 `keep`）。[快速检查](../build/review5-r5-fast-check.log) · [桌面构建](../build/review5-r5-desktop.log) · [Release 可执行文件](../build/optimization-target/release/ruffle_desktop.exe) · [周更报告](../build/weekly-sync-report.json)

## 12 月 11 日第三轮审查修正

1. **PNG 解码预算。** 背包图集和静态海报共用同一预检。预检按块长度跳过辅助数据，统计签名和像素块的切片数量。取得当页预留后，`FilteredPng` 仅向解码器提供签名、IHDR、PLTE、tRNS、IDAT 和 IEND 的原始切片。解码阶段计入展开像素、切片表、反滤波窗口、行缓冲、调色板和 DEFLATE 解码表。与 RGBA 转换及缩放阶段取最大值后，该值同时用于 `CpuReservation` 和 `limits.max_alloc`。多页还要计入前页留存的 RGBA。1×1 回归同时放入 9 MiB 文本和解压后 9 MiB 的配置，验证过滤后的字节与干净 PNG 完全相同，并在相同预留下解码成功。低于预检峰值一个字节时，预留回调调用次数为零。[实现与回归](../src/optimization/engine/core/src/aola_spine/decode.rs)
2. **渐进式 JPEG。** 本轮加入按 MCU 对齐的整图系数预检。含输入副本、元数据和 MCU 行缓冲的完整预算边界见[第四轮修正](#12-月-11-日第四轮审查修正)。
3. **损坏缓存。** 读取尺寸前验证 IHDR 的 CRC、压缩方法、过滤方法和隔行标记。零预算下，完整缓存仍可返回永久超限。翻转缓存宽度高位后，核心返回 `InvalidAsset`，前端 `prepare` 进入重新获取分支，离线时返回 `Fetch`。[缓存路径与离线回归](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_spine.rs)
4. **头像回填。** `updateSlotEffects` 检查加载状态、可见性与实际挂台状态。面板已挂台时，头像在台下刷新、台下同 ID 回填、首次挂台、挂台后同 ID 回填四个时点的加载／释放计数依次为 `1/1 → 1/1 → 2/1 → 2/1`。[生命周期实现](../src/tools/swf-patches/WxBackpackMorph.as) · [AVM2 场景](../src/tools/swf-patches/harness/WxBackpackProbe.as)
5. **候选校验。** Rust 运行时和 Python 周更脚本均要求背包具备 `aolaWxCustomPosterTarget`。两端的回归各构造仅缺少该标记的候选并验证拒绝。背包探针使用公共必填参数解析，调用者必须显式指定 `--candidate`。[运行时](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_weekly_patch.rs) · [周更](../src/tools/swf-patches/sync_weekly.py) · [探针入口](../src/tools/swf-patches/test_wx_backpack.py)

两张差分表各 165 项。从对应基线回放后，与 supplied（2,220,768 字节）和 archived（2,220,803 字节）候选分别逐字节相等。两份候选均通过 FFDec 回读与 Release AVM2 探针。[差分回放](../build/review5-r4-overlay.log) · [supplied 探针](../build/review5-probe-r4-supplied/runner.log) · [archived 探针](../build/review5-probe-r4-archived/runner.log)

| Rust 1.99.1 离线 Release 回归 | 通过次数 |
| --- | ---: |
| [核心 aola_spine，默认长边 4096](../build/review5-r4-core-final.log) | 24 |
| [核心 aola_spine，进程长边设为 2](../build/review5-r4-edge2.log) | 24 |
| [前端 aola_spine](../build/review5-r4-frontend-spine-final.log) | 5 |
| [前端 aola_morph_intercept](../build/review5-r4-aola_morph_intercept.log) | 7 |
| [前端 custom_model](../build/review5-r4-custom_model.log) | 4 |
| [前端 aola_weekly_patch](../build/review5-r4-aola_weekly_patch.log) | 7 |
| [桌面 aola_memory_governor](../build/review5-r4-governor.log) | 2 |

`AOLA_SPINE_MAX_TEX_DIM=2` 时复跑了整个核心筛选。GPU 驻留测试显式使用每页 32 字节的夹具，6044 轮廓校准使用生成参照数据时的 4096 长边。静态海报测试按进程配置断言缩放尺寸，渐进式 JPEG 用例另在长边 2 和 4096 验证同一解码峰值。两侧背包标记的 8 个值及顺序已逐项比对，无参调用探针按预期退出。[候选入口与标记核对](../build/review5-r4-candidate-check.log)

指定的 Cargo 回归共通过 73 项次。前端 Spine 首次编译遇到磁盘空间不足，压缩本地构建缓存后复跑通过。快速检查与离线 Release 构建通过，桌面产物为 45,948,928 字节，运行 `--version` 返回 `Ruffle 0.8.0-nightly.2026.10.17-local`。[快速检查](../build/review5-r4-fast-check.log) · [桌面构建](../build/review5-r4-desktop.log) · [可执行文件](../build/optimization-target/release/ruffle_desktop.exe)

## 12 月 11 日第二轮审查修正

1. **背包头像。** `WxBackpackMorph.refreshView` 释放旧加载器。对尚未首次挂台的头像，保留记录和一次性监听；对已离台的旧头像，移除监听和记录。首次挂台时，若视图在台上且槽位可见，`headAddedToStage` 会重载已释放的头像。同一 `viewId` 回填、可见槽位刷新与首次挂台共用 `reloadDisposedHead`，该方法也是周更候选的新标记。关闭视图仍逐项移除监听并释放加载器。[头像生命周期](../src/tools/swf-patches/WxBackpackMorph.as) · [AVM2 场景](../src/tools/swf-patches/harness/WxBackpackProbe.as)
2. **PNG 解码。** `png_header` 读取签名、IHDR 和 IDAT 前的块头，根据位深、色彩类型及 tRNS 推算展开后的像素格式。预检只跳过元数据，不解压。整组页面按顺序累计已保留的输出与下一页峰值，单页 PNG 海报复用此计算。预检通过且取得当页预留后，只构造一次解码器，`max_alloc` 设为该页像素峰值加 8 MiB 元数据及工作区余量。像素超预算返回 `ExceedsCpuBudget`，暂时无法预留返回 `CpuBudget`，解码器向上传递的限额错误返回 `InvalidAsset`。当前 PNG 库会丢弃超过解压上限的可选 iCCP 配置，仍可正常读取像素。[实现与色彩、iCCP 回归](../src/optimization/engine/core/src/aola_spine/decode.rs)
3. **分帧上传。** 测试每帧先将慢条目上次使用时间回拨 60 秒，上传一页后同时断言帧号和时间刷新。以 45 秒 TTL、容量 4 清理，第三帧确认刚完成的条目仍在、一个旧条目被淘汰。[上传回归](../src/optimization/engine/core/src/aola_spine/tests.rs)
4. **自制模型并发。** 测试在首次资源组校验和后续改写缓存未命中两条阻塞路径分别暂停。测试持有一个许可，回调暂停时第三次获取失败，回调放行且请求结束后获取成功。缓存命中仍能在两个许可均被占用时完成。[阻塞回调与信号量测试](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_morph_intercept.rs)

两个背包差分表各含 165 项修改，从各自优化基线逐字节还原 supplied（2,220,742 字节）和 archived（2,220,777 字节）候选。两份上一轮候选均被周更检查拒绝。两份新候选各通过 1 项 Release AVM2 探针。在面板已挂台、头像台下注册的场景，加载／释放计数在刷新后为 `1/1`，首次挂台后为 `2/1`，同一 ID 回填后仍为 `2/1`。关闭后再挂入待挂台头像，探针确认监听已移除。[重建日志](../build/review5-r3-backpack.log) · [差分回放](../build/review5-r3-overlay.log) · [supplied 探针](../build/review5-probe-r3-supplied/runner.log) · [archived 探针](../build/review5-probe-r3-archived/runner.log)

| 离线 Release 测试 | 通过次数 |
| --- | ---: |
| [核心 aola_spine](../build/review5-r3-core-final.log) | 22 |
| [长边设为 2 的累计峰值复测](../build/review5-r3-edge2-final.log) | 1 |
| [前端 aola_spine](../build/review5-r3-frontend-spine-final.log) | 5 |
| [前端 aola_morph_intercept](../build/review5-r3-aola_morph_intercept.log) | 7 |
| [前端 custom_model](../build/review5-r3-custom_model.log) | 4 |
| [前端 aola_weekly_patch](../build/review5-r3-aola_weekly_patch.log) | 7 |
| [桌面 aola_memory_governor](../build/review5-r3-governor.log) | 2 |

指定筛选及小长边复测共执行 48 次，失败 0 次，含重复执行的用例。工作区 Fast 检查和桌面离线 Release 构建通过。播放器输出到 `build`，本轮验收范围为离线测试与构建。[Fast 检查](../build/review5-r3-fast-check.log) · [Release 构建日志](../build/review5-r3-desktop.log) · [播放器](../build/optimization-target/release/ruffle_desktop.exe)

## 12 月 11 日回归修复

1. **背包头像生命周期。** 台下注册的头像用一次性弱引用 `ADDED_TO_STAGE` 监听记录首次挂台。即使随即摘除，下一项注册时也会释放旧加载器。替换记录和关闭视图会移除监听，台下初始化期间的刷新行为见上方第二轮修正。空槽在刷新中释放头像后，原版 `setData` 即使因相同 `viewId` 跳过加载，随后的 `updateSlotEffects` 也会为恢复显示的槽位重载一次。刷新循环和回填入口共用 `loaded` 标记。周更同步与运行时增加 `headAddedToStage` 校验，用于淘汰同一官方版本的旧补丁。[背包实现](../src/tools/swf-patches/WxBackpackMorph.as) · [原版注入位置](../src/tools/swf-patches/WxBackpackVisualPatch.java) · [周更同步](../src/tools/swf-patches/sync_weekly.py) · [运行时校验](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_weekly_patch.rs)
2. **Spine 混合。** 仅当所有批次均为 Normal 且父级 Alpha 乘数为 1、加数为 0 时直接提交网格。Add、Multiply、Screen 或父级 Alpha 变化时，先在透明 Layer 中合成，避免半透明边缘直接与游戏背景混合。[绘制条件](../src/optimization/engine/core/src/aola_spine.rs) · [渲染命令断言](../src/optimization/engine/core/src/aola_spine/tests.rs)
3. **分帧上传。** 每页成功上传后，管理器同时更新最近使用帧和时间。三页模型跨三帧上传时，即使另外四个非战斗模型已占满保留名额，完成帧的清理也会保留刚就绪的模型。[上传与淘汰](../src/optimization/engine/core/src/aola_spine.rs) · [容量回归](../src/optimization/engine/core/src/aola_spine/tests.rs)
4. **CPU 解码预算。** 解码首张图之前逐页读取头部，按解码顺序计算先前保留的 RGBA 字节与当前页转换或缩放峰值之和。模型自身超过预算或计算溢出时，当前代直接进入 `ExceedsBudget`。静态海报使用相同的单页计算。只有能放入预算、但预留空间暂被占用的资产才在一秒后重试。官方磁盘缓存命中时，`prepare` 原样返回两种预算错误，避免固有超限触发下载或 30 秒重试。离线回归在独立进程将预算设为零，用完整缓存走真实的 `prepare`。核心测试用两张 1×1 图验证累计峰值 11 字节及其 10 字节失败边界。CPU 默认预算为 192 MiB，贴图长边默认为 4096。[磁盘缓存与测试](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_spine.rs) · [预算来源](../src/optimization/engine/core/src/aola_h5_pet.rs) · [预检与争用测试](../src/optimization/engine/core/src/aola_spine/decode.rs)
5. **自制 SWF 并发。** 请求持有资源组锁，在阻塞线程中探查分片元数据。无文件或缺片立即固定为官方资源。完整自制候选的首次校验和后续改写缓存未命中才等待共享的两个许可之一。缓存命中继续核对同组分片。测试注入独立的双许可信号量，分别观察许可获取实际返回 `Pending` 和进入校验或改写的时刻。[资源组与回归测试](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_morph_intercept.rs) · [生产共享信号量](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_morph_transform.rs)

**首轮审查修正后的离线验收。** 重新生成 supplied（2,220,648 字节）和 archived（2,220,683 字节）候选，两个差分表均从各自基线逐字节还原候选。两份上一轮真实候选在周更检查中均被拒绝。两份新候选各通过 1 项 Release AVM2 探针。在面板先挂台和后挂台两种初始化顺序下，首次挂台后直接摘除头像，下一项注册时的释放计数均为 `1,0,0`。空槽刷新后回填同一 `viewId` 两次，总加载次数由 1 变为 2，释放次数保持 1。[重建日志](../build/review5-r2-backpack.log) · [差分表回放](../build/review5-r2-overlay.log) · [supplied 探针](../build/review5-probe-r2/runner.log) · [archived 探针](../build/review5-probe-r2-archived/runner.log)

| 离线 Release 测试 | 通过 | 失败 |
| --- | ---: | ---: |
| [核心 aola_spine](../build/review5-r2-core-spine.log) | 20 | 0 |
| [贴图长边为 2 的 CPU 峰值复测](../build/review5-r2-core-edge2.log) | 1 | 0 |
| [前端 aola_spine](../build/review5-r2-frontend-spine.log) | 5 | 0 |
| [前端 aola_morph_intercept](../build/review5-r2-morph.log) | 7 | 0 |
| [前端 custom_model](../build/review5-r2-custom.log) | 4 | 0 |
| [前端 aola_weekly_patch](../build/review5-r2-weekly.log) | 7 | 0 |
| [桌面 aola_memory_governor](../build/review5-r2-governor.log) | 2 | 0 |

指定筛选共执行 46 次测试，其中两项并发用例在两个筛选中执行，CPU 峰值用例在两个环境下执行。三个 crate 的完整单元套件合计 601 项通过，0 项失败，12 项依测试标记忽略。[核心 253 项](../build/review5-r2-core-all.log) · [前端 201 项](../build/review5-r2-frontend-all.log) · [桌面 147 项](../build/review5-r2-desktop-all.log)。桌面 Release 检查与构建通过。产物位于 `build`，登录后的背包与战斗画面尚待实机验证。[检查日志](../build/review5-r2-desktop-check.log) · [构建日志](../build/review5-r2-desktop.log) · [Release 播放器](../build/optimization-target/release/ruffle_desktop.exe)

## 12 月 10 日背包回收与模型绘制

背包模型与海报过去要等显存预算不足才会淘汰。现在渲染线程按空闲时间和最近使用帧回收已上传的非战斗模型，同时扣减驻留字节。战斗模型继续沿用进退场保留策略。该版本曾允许没有 Multiply 的批次直接提交网格，12 月 11 日进一步将直绘条件收紧到全 Normal 且父级 Alpha 保持恒等。[预算](../src/optimization/engine/core/src/aola_h5_pet.rs) · [淘汰与绘制](../src/optimization/engine/core/src/aola_spine.rs) · [命令与字节回归](../src/optimization/engine/core/src/aola_spine/tests.rs)

背包头像表曾强引用列表项，离屏后仍持有更新闭包和加载器。刷新还会先销毁 `PET_VIEW_DOMAIN`，使旧图标跨域存活。现在 `registerHead` 使用弱键，清理离屏项和被替换的加载器。`refreshView` 先停语音、重置大图标并释放头像加载器，再销毁旧域，最后重建图标、控件、可见头像和视图。关闭视图时释放剩余头像。周更同步和运行时识别新辅助方法，避免同一官方版本继续使用旧补丁。[背包实现](../src/tools/swf-patches/WxBackpackMorph.as) · [AVM2 探针](../src/tools/swf-patches/harness/WxBackpackProbe.as) · [预期调用顺序](../src/tools/swf-patches/test_wx_backpack.py) · [周更同步](../src/tools/swf-patches/sync_weekly.py) · [运行时检查](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_weekly_patch.rs) · [supplied 表](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_wx_supplied.rs) · [archived 表](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_wx_archived.rs)

自制 SWF 分组按来源、目标和资源组独立加锁。首次请求验证整组，其它组可同时读取。再次请求先核对所有分片的文件长度和修改时间，命中后复用改写结果。缓存最多保留 16 项、合计 32 MiB。超大结果仅供本次请求使用。任一分片校验或读取失败，该导航器内的整组回退到官方资源。[分组、缓存与单测](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_morph_intercept.rs)

### Release 验证命令

两份官方背包均通过字节码校验与差分表重建。supplied 候选为 2,220,235 字节，archived 为 2,220,270 字节。supplied 候选在 Release AVM2 runner 中通过 1 项探针，实际顺序为重置大图标、释放活动头像、销毁域、更新大图标、重载头像。探针另检查离屏淘汰、替换和关闭时的释放次数。[重建日志](../build/perf-fix-backpack-build.log) · [探针日志](../build/perf-fix-probe/runner.log)

Rust 定向回归共通过 34 项，0 失败。Spine 18 项包含战斗站位和颜色变换，模型拦截 5 项包含缓存复用、分组隔离及失效，原有自制模型集成测试 2 项，周更候选 7 项，桌面内存策略 2 项。最终 EXE 为 45,915,648 字节的 Windows x64 Release 产物；宿主机已完成独立复测，原地更新 `dist/aola-wx/aola-native-test.exe` 及 4 个 `run-*.cmd` 预算默认值（`384 / 192 MiB`，保持 `AOLA_SPINE_MAX_TEX_DIM=4096`），并通过 `sync-weekly-swfs.ps1` 校验发布新版 `newpetpackage` 与 `petfightnew~2026121050380262`。部署后待同场景采样实机帧间隔和内存曲线。[Spine](../build/perf-fix-spine.log) · [模型拦截](../build/perf-fix-morph.log) · [原有集成测试](../build/perf-fix-custom-model.log) · [周更](../build/perf-fix-weekly.log) · [内存策略](../build/perf-fix-governor.log) · [周更同步报告](../build/weekly-sync-report.json) · [EXE](../dist/aola-wx/aola-native-test.exe)

在仓库根目录运行。背包脚本要求两个输出目录都是新目录。本次补建的探针 runner 为 `tests-75647bf7c6a9cb14.exe`。

```powershell
$env:PATH = "D:\game\aola_ruffle\toolchain\rust-1.99.1\bin;D:\game\aola_ruffle\toolchain\jdk-21.0.12.1+1\bin;$env:PATH"
$env:CARGO_HOME = 'D:\game\aola_ruffle\build\cargo-home'
$env:CARGO_TARGET_DIR = 'D:\game\aola_ruffle\build\optimization-target'
$opts = @('--manifest-path','D:\game\aola_ruffle\src\optimization\engine\Cargo.toml',
          '--release','--locked','--offline',
          '--config','D:\game\aola_ruffle\src\optimization\engine\.cargo\vendor.toml',
          '--config',"source.vendored-sources.directory='D:/game/aola_ruffle/deps/vendor'")
python src/tools/swf-patches/patch_wx_backpack.py --output-dir build/perf-fix-backpack --emit-table
cargo test @opts -p tests --test tests --no-run
$runner = (Get-ChildItem build/optimization-target/release/deps/tests-*.exe | Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
python src/tools/swf-patches/test_wx_backpack.py --candidate build/perf-fix-backpack/swf-backpack/supplied-wx.swf --runner $runner --work build/perf-fix-probe
$env:CARGO_BUILD_JOBS = '4'
$env:RUST_MIN_STACK = '8388608'
cargo test @opts -p ruffle_core --lib aola_spine
cargo test @opts -p ruffle_frontend_utils --features fs,navigator --lib aola_morph_intercept
cargo test @opts -p ruffle_frontend_utils --features fs,navigator --lib custom_model
cargo test @opts -p ruffle_frontend_utils --features fs,navigator --lib aola_weekly_patch
cargo test @opts -p ruffle_desktop --bin ruffle_desktop aola_memory_governor
cargo build @opts -p ruffle_desktop --bin ruffle_desktop
cargo check @opts -j 4 -p ruffle_desktop --bin ruffle_desktop
```

## PID 110416 双槽实机验收

11 月 26 日的性能日志记录了两场战斗，保留日志从第一场退场后开始，完整覆盖第二场。关窗到进程退出 5.803 秒。录制段收到 284 条、发出 24 条，序号从 680 增至 988。文件实际含 308 条收发和 59 条战况审计，采集、队列、写盘丢弃与写盘错误均为零。59 条战况可按收发序号、时间及连接逐一对应。[关窗记录](../dist/aola-ruf-pve-dual-20261126/aola-data/diagnostics/close-timing-1795667417919-110416-1647f912976c49f69203aeb4efc4ba51.json)

两次己方换宠见收发文件第 73、104 行。53 个有效战况包共核对 106 份敌方槽位状态，其中 59 份与当前包的字段一致，47 份保留该槽上一次有效值。第 75 行只有 10 槽「余烬之伪印」由 99/99 降到 98/99，第 76 行才轮到 11 槽。第 242 行，10、11 槽各剩 14,611,807 和 14,354,968 HP，该技能均为 90/99，另一技能 270013 均为 99/99。此次全程观察到的 CD 均为 0。两槽装备为空，晶钥明确为 0_0，魂卡、魂器字段未下发。第 280 行退场后两槽清空。这里核对的是每包到达后的状态，屏幕刷新时间另由面板轮询决定。[收发记录](../dist/aola-ruf-pve-dual-20261126/aola-data/logs/aola-recv-20261126-122831-043224000-110416.jsonl) · [战况审计](../dist/aola-ruf-pve-dual-20261126/aola-data/logs/aola-audit-20261126-122831-043224000-110416.jsonl)

两次换宠时的战况如下。两槽最大 HP 均为 16,020,690。整段共观察到 10 槽 HP 改变 11 次、11 槽改变 14 次，两槽各有 9 次技能数据变化。

| 收发文件行号 | 10 槽 HP | 11 槽 HP | 10 槽「余烬之伪印」PP | 11 槽同技能 PP |
| --- | ---: | ---: | ---: | ---: |
| 73，第一次己方换宠 | 16,015,727 | 16,014,841 | 99/99 | 99/99 |
| 75 | 16,015,727 | 16,014,841 | 98/99 | 99/99 |
| 104，第二次己方换宠 | 16,015,727 | 16,014,821 | 98/99 | 98/99 |
| 242，最后一次有效 HP 更新 | 14,611,807 | 14,354,968 | 90/99 | 90/99 |

## 功能面板重组

本轮已生成[运行包](../dist/aola-panel-reorg-20261126/run-game.cmd)，源码已推送至独立备份仓库的 `rust原生前端` 分支。[源码 7b8f6c90](https://github.com/weixinzqwq/ruf/commit/7b8f6c90e3963fbda2a9d228db935949d7fbd95d)

开始[面板采集](#面板采集与直接打开)后，选中记录可直接打开、复制或填入打开面板表单。暂停保留列表，清空同时重置加载记录。

「形态」按备注、源 ID 或目标 ID 搜索规则，可选一行编辑或删除。底部录入行可加入草稿，保存后才发布规则。可以导入 JSON 数组或含 `skins` 的旧配置。恢复官方会关闭启用并保留规则，原有战斗边界和背包修订刷新仍生效。

「消息 → 抓包」默认停止，开启后只在表格显示发送方向，可将选中行追加到「发包」文本。保留日志是独立开关，从启用后同时记录发送和接收方向。表格清空不会影响日志或战况。抓包内容仍遵循协议解码和脱敏规则。发包页沿用本地文本演练及既有的自身背包读取入口。[网络观察](../src/optimization/engine/desktop/src/wx_features/network.rs)

「战况」页在本地运行包中的导航标签为「透视」，支持[切换敌方和己方](#透视阵营切换)。[当前排版与高亮](#敌方阵容六列布局)

两版官方 Play 影片均核对到相同的 `loadResAndShow` 原生绑定。Edge 离线回归覆盖路径复制和填入、规则搜索及导入、发送记录插入、旧会话隔离、战况、表现与阵容。Core 204 项、桌面 130 项、前端 181 项测试通过。网络回归实读测试 JSONL，验证双向记录在停止拦截和清空表格后仍可写入。正式服的面板触发与显示待实机核对。[原生绑定记录](../build/mypro-panel-capture/binding.log) · [离线界面日志](../build/mypro-panel-reorg-browser-final.log) · [桌面测试日志](../build/mypro-panel-reorg-desktop.log)

### 透视阵营切换

2026 年 12 月 17 日新增。打开「透视」默认查看敌方。点击「己方」查看当前登录角色的出战阵容及其召唤单位。左右两组按钮独立，切换阵营保留属性或配置视图，双攻和双防高亮只比较当前阵容。数据缺失时显示对应阵营的等待提示，切换游戏会话清空两边并恢复默认敌方。

[战况快照](../src/optimization/engine/desktop/src/wx_features/battle_state.rs)按连接角色 ID 生成 `details.own`，与 `details.enemy` 共用属性、技能、配置和召唤单位的合并逻辑。[面板](../src/optimization/engine/desktop/src/wx_panel/index.html)直接从同一次快照切换，无需额外请求游戏服务器。只展示本场已收到的数据。

回放 PID 21332 的普通 PVE 日志，16 个战中检查点均保留己方六只亚比，核对了出场位置、血量和两次换宠（5856 → 5317 → 5564）。退场后两边清空。Edge 离线回归覆盖己方等待、召唤退场、血量刷新、配置视图切换及换会话复位。

### 战斗六维字段

2026 年 12 月 18 日的接收日志中，`2303` 加入战斗回包在 `param.pmmList[].battleView.pmList[].pmSView` 携带六维字符串。官方 `petfightnew~2026121050380262.swf` 的 `mmo.petfightnew.PetFightService.onJoinBattle` 把 `pmmList` 条目交给接口库的 `PlayerBattleInfo.parseInfo`。后者逐个调用 `PetBriefInfo.parseInfo`，取出 `pmSView` 交给 `parseSubInfo`。

真正拆分 `ea` 的方法位于官方 `library/interfaces`（本地原件 `interfaces~2026121050380262.swf`）的 `mmo.interfaces.pet.data.PetBriefInfo.parseAbilities`。方法按 `ABILITY_KEYS` 读取 `ea0` 生命、`ea1` 攻击、`ea2` 防御、`ea3` 特攻、`ea4` 特防、`ea5` 速度。每项按 `#` 拆成以下 11 段，并累加到对应的 `_max` 属性。

| 段位 | 代码字段 | 含义 |
| --- | --- | --- |
| 1 | `_base` | 基础能力 |
| 2 | `_apend` | 附加能力，背包「装备」栏读取此段 |
| 3 | `_geniusExtraAppend` | 天赋加成 |
| 4 | `_studyExtraAppend` | 学习力加成 |
| 5 | `_eqpExtraAppend` | 装备额外加成 |
| 6 | `_characterExtraAppend` | 性格加成 |
| 7 | `_astralSpiritExtraAppend` | 星灵加成 |
| 8 | `_xinghuiPetExtraAppend` | 星辉亚比额外加成 |
| 9 | `_godcardExtraAppend` | 神兵加成 |
| 10 | `_hkAppend` | 魂卡加成，光启亚比的界面显示为「光启」 |
| 11 | `_toteAppend` | 魂器加成 |

第 2、7、9、10、11 段的界面取值可对照官方 `newpetpackage~2026111953323155.swf` 的 `mmo.petpackage.panel.inclusion.petdetailinfo.PetDetailAbility`。额外装备字段和「装备」栏分别对应第 5 段和第 2 段，解析器会分别计入。

「星冕-愚者」样本的六维合计依次为 61,346、2,813、5,048、34,479、5,075、6,708。战斗血量由 `c0`（当前）及 `s0`（上限）提供。该 `2303` 样本两者均为 67,509，后续 `2413` 换宠包中两者均为 72,009，`ea0` 的分段值保持一致。[本地面板取值](../src/optimization/engine/desktop/src/wx_features/battle_state.rs)

### 战中新增单位与退场

2026 年 12 月 17 日修复「透视」在技能召唤后整页回到等待状态的问题。原先未处理 `2432`、`2437`，后续技能或结算包里额外的 `pmmId` 又被当成新参战者，导致单人对战无法确定唯一对手。现在[战况合并](../src/optimization/engine/desktop/src/wx_features/battle_state.rs)和[收包审计](../src/optimization/engine/desktop/src/wx_features/network.rs)共用战斗消息清单。

本地战斗脚本中，`FightData.isSummonedPlayer` 在 6v6 调用 `PlayerBattleInfo.isSummoned()`，以非零 `battleView.mmId` 标记召唤者。面板优先按该字段归属，增量缺失时沿用同槽同一单位的记录。已识别对手后，战中出现的新归属若没有召唤标记，仅在该侧有唯一已知归属时按槽位推断。0–5 和 12 同侧，6–11 和 13 同侧。无法归属的临时单位不加入敌方阵容。

敌方临时单位按槽位排在原阵容之后。复用槽位时核对单位归属和实例号，避免继承上一只的技能或配置。HP 归零或 `2422` 的 `ss`、`xx` 指明退场槽位时移除临时卡片。未出现在某一条增量里的单位继续保留。战斗结束或重新开场清空旧记录。

离线验证覆盖敌我位置互换、敌方一只增至两只再增至三只、双方同时召唤、相同实例号、同槽替换和连续战局。[Edge 面板回归](../src/tools/test_wx_tools_panel.py)在 624 × 760 视口验证六张卡扩至八张、配置切换及退场恢复。回放 12 月 4 日 PID 21332 的普通 PVE 收包，18 个检查点的状态、槽位、HP 和技能 PP/CD 与原审计一致。6v6 使用模拟消息，仍需实战对照召唤包和退场时机。

### 敌方阵容六列布局

功能面板默认外窗为 800 × 1000 物理像素，包含 Windows 标题栏和边框。WebView2 页面仍随显示缩放调整。属性页在同一排显示六只亚比，卡片包含方形头像、可换行的名称、等级、槽位、HP 和技能 PP/CD。下方按亚比汇总普攻、特攻、普防、特防和速度。[面板样式与渲染](../src/optimization/engine/desktop/src/wx_panel/index.html) · [窗口尺寸](../src/optimization/engine/desktop/src/wx_host/panel_ui.rs)

普攻与特攻之和最高时显示红框，普防与特防之和最高时显示蓝框。并列者全部高亮，双项最高同时显示外红框和内蓝框。只收到一项时按已收到的数值计算该组总和，两项均缺失时该组跳过排名。配置页保留卡片高亮，已知配置的非空图标在每张卡片内自动顺排，悬停可见类别、名称和详情。

初版以逻辑像素指定客户区大小，在 125% 显示缩放下，外窗实测为 1018 × 1222 物理像素。修正后的正式构建在同一缩放实测外窗为 800 × 1000，内部为 782 × 953 物理像素，网页视口约为 626 × 762 CSS 像素。Edge 离线回归在 800 × 1000 和 624 × 760 CSS 视口验证六列等宽同排，属性与配置均无横向溢出。快速检查通过，已安装包使用本地影片验证开启、隐藏、重开及退出。更新仅替换 EXE，并核对数据和配置等 1571 个条目的文件元数据。六宠实战画面待登录核对。[窗口验证](../build/wx-panel-physical-20261204/installed-panel.log) · [安装记录](../build/wx-panel-physical-20261204/install.log)

## T4 工坊、阵容和外观

[启动 T4 测试包](../dist/aola-ruf-t4-20261126/run-game.cmd) · [正常关窗并保存诊断](../dist/aola-ruf-t4-20261126/measure-game-close.ps1)

| 入口 | 操作 | 游戏端依据 |
| --- | --- | --- |
| 打开游戏面板 | 选中采集记录直接打开，或手填路径和类名。是否显示以游戏画面为准 | 由游戏调用 `Panel_Helper.loadResAndShow` |
| 表现 → 游戏主题 | 选择主题 1～10 或恢复游戏默认，点击「切换主题」即保存。战斗结束、控制栏就绪后自动应用。界面分别展示已选主题、请求状态和游戏当前主题 | 固定入口 `onAolaThemeApply` 对接 `ControlBarSkinHandler`，皮肤取自包内 Live 版本 |
| 阵容 | 在战外打开自己的亚比背包，输入名称保存；选中方案后可分别恢复背包顺序、魂卡、魂器、晶钥。已有同名方案会提示另起名称 | `PetPackagePanel.setData` 提供当前背包，真实个体 ID 和角色 ID 用于归属校验。顺序调用 PetClient，其他项目走游戏 HKClient、ToteClient、CrystalKeyClient 的对应操作，再回读确认 |
| 形态 → 海报目标 ID | 按原展示 ID 或原皮肤 ID 匹配规则。海报留空时，使用皮肤表中已登记的背包目标 | 两份已知版本背包通过原生皮肤服务查询整片背景、粒子、过场和语音 |

阵容方案存放在测试包的 `aola-data/wx/lineups/`。保存前核对两次游戏背包读数；背包关闭、角色改变或中途进入战斗会终止后续操作。方案内的空魂器槽跳过；配置字段未下发时显示「未提供」。恢复期间如报告失败，可重新读取背包核对已完成的项目。

背包补丁仅在 `PetPackagePanel.setData` 和 `disposeEvent` 绑定、解绑阵容桥。顺序走 `PetClient.viewAllPM / viewSinglePM / setPmBattleList`；魂卡走 `HKClient.getMyHKData / saveCard`；魂器走 `ToteClient.getMyData / putOn`；晶钥走 `CrystalKeyClient.getBindData / equipBindKey`。未找到可核实的卸下单个晶钥入口，因此方案要求清零而当前槽非空时会提示并停止该项。[游戏侧恢复与回读](../src/tools/swf-patches/WxLineup.as) · [本地方案存取](../src/optimization/engine/desktop/src/wx_features/lineups.rs)

已在 Ruffle 离线运行以下用例。

- 工坊固定面板接口跨越启动影片与控制栏的子域，逐项核对了两个资源名、入口类和战中限制。顺序载入包内 10 份 Live 皮肤，能构造对应的 MovieClip，并找到实际地图按钮。主题状态覆盖战中延后、退场后切至 10、恢复默认。[跨域与皮肤回归](../build/t4-game-ui-accept/runner.log)
- 两份生产背包均用本地归档的真实海报素材验证了冷加载。完成时显示 `mmo.petskin.view::Background1029`，对象宽度大于零。切走后旧结果被丢弃，现有 6044 四片背包模型继续通过回归。[无版本号背包](../build/t4-final-poster-supplied.log) · [版本化背包](../build/t4-final-poster-archived.log) · [6044 模型](../build/t4-backpack-6044.log)
- 阵容恢复覆盖库存不足、跨角色、空槽、未绑定晶钥、战斗中断以及游戏先应答、随后回读值仍不一致的失败路径。测试中的游戏服务使用本地夹具，在线验收以当次服务器回读和真实游戏面板为准。[阵容字节码回归](../build/t4-lineup-avm2.log)

最终测试包通过 128 项桌面测试。PID 124828 在真实独立功能窗操作本地背包影片，重新读取后魂卡从缓存值 7 更新为 11，随后完成保存及四项分开恢复。PID 86376 重启后重新载入同一角色的方案。工坊只演练时调用次数为 0，手动点击自身背包读取后恰好回读两次，面板显示已核对两只。PID 128264 在普通本地影片上确认了未就绪状态、混合脚本的执行边界、抓包审计收尾与最终性能采样。正式发布包的战斗 SWF 与启动参数已与 T3 包逐字节对照。[阵容与工坊真实窗口记录](../build/t4-lineup-smoke/report-final.json) · [普通影片与关窗记录](../build/t4-validation/native-packaged-report.json)

「消息 → 发包」读取与抓包日志导出相同的文本格式。`|` 分隔步骤，保留 JSON 字符串内的 `|`，独占一行的 `//` 可作注释。「仅校验」检查整段脚本并预览步骤。连接就绪后，「发送执行」通过已连接的 `SocketClient.instance.sendXtMsg` 发送 `#send` 步骤，序号由游戏连接分配。抓包附带的序号字段会从发送参数移除。「已发送」表示游戏发送接口已正常返回，可在「抓包」中核对收发方向。[解析器与执行器](../src/optimization/engine/desktop/src/wx_features/workshop.rs) · [AS3 桥接](../src/tools/swf-patches/WxGameUi.as)

脚本以至少 200 毫秒间隔发送。`#time` 设置下次推进时间，`#wait` 等待当前战斗结束。「停止」、换会话和关窗都会取消余下步骤，发送失败后显示原因。仅校验识别到单条空参数的自身背包读取时，仍可用专用按钮读取并核对原生背包数据。

功能面板窗口和 WebView2 归独立 Win32 UI 线程管理。项目使用的 Winit 0.30.13 限制同进程只能创建一个 Winit 事件循环，面板线程使用原生消息泵。文本输入只更新相关按钮，形态搜索间隔 120 毫秒后重绘。焦点位于输入框且最近 1.5 秒内有输入时跳过自动刷新。游戏命令仍在游戏线程处理，面板按会话和页面代数丢弃旧应答。[面板线程](../src/optimization/engine/desktop/src/wx_host/panel_ui.rs)

2026-12-03 的回归通过 138 项桌面测试、191 项前端组件测试和两个调度模式下的 55 项核心测试。离线 Edge 覆盖脚本开始、停止、进度读取和输入时的抓包列表操作次数。离线 AVM2 用模拟游戏 Socket 核对发送参数、连接状态和失败返回，同时验证正式启动补丁与控制栏、主题资源共存。[Rust 回归](../build/workshop-panel-20261203/frontend-tests.log) · [AVM2 回归](../build/workshop-panel-20261203/bridge-validation/release-bundle-probe.log)

已用正式版更新 [现有运行包](../dist/aola-wx-rebuild-20261129-151618/run-game.cmd) 的播放器和 `swf-game-ui/start-ui.swf`，沿用原数据目录。离线测试对该运行包模拟游戏线程阻塞，游戏窗口的消息探测在约 94 毫秒超时，面板窗口仍然应答。面板可关闭后重开，面板打开时关闭主窗口约耗时 0.22 秒，观察到的 6 个 WebView2 子进程全部退出。实服回包、游戏内操作结果和高特效战斗中的按键手感仍待登录验证。[已安装包的窗口记录](../build/workshop-panel-20261203/installed-panel-smoke.log)

### 控制栏主题保存

主题保存在运行包的 `aola-data/wx/theme.txt`。点击「切换主题」后，播放器先写入编号，再请求应用。`0` 表示用户选择游戏默认。加载主题或等待退战时，功能面板仍显示保存的选择，游戏当前显示由控制栏单独报告。播放器重启后，即使功能面板关闭，也会等待控制栏就绪并应用保存的主题。[桌面主题管理](../src/optimization/engine/desktop/src/wx_features/game_ui.rs)

2026-12-05 的快速检查、正式构建、139 项桌面测试和 Edge 面板回归均通过。正式播放器在同一临时数据目录内连续冷启动两次，面板保持关闭，离线 AVM2 夹具两次先返回未就绪，随后确认主题 10。现有 `dist/aola-wx` 已替换播放器，补存用户上次选择的主题 10，并核对其余 2219 个条目的元数据。[重启验证](../build/wx-theme-persistence-20261205/installed-restart.log) · [安装记录](../build/wx-theme-persistence-20261205/install.log)

## T3 战斗表现

原版 [T3 测试包](../dist/aola-ruf-t3-presentation-20261126/run-game.cmd) 支持独立的伤害浮字、治疗浮字和战斗演出设置。现行面板见[出手与替换演出](#出手与替换演出)。选择 JPEG 后按中心裁成 960×560，恢复游戏背景可在战斗中操作。「原生自动战斗」读取当前游戏按钮的实际状态，禁用、回放、强制自动和退场时会按场景限制操作。

| 功能 | 生产文件与接入点 | 离线验收 |
| --- | --- | --- |
| 独立浮字与战斗演出 | `petfightnew` 的 `MCPetContainer`、`SwitchPm`、`BattlePmDying`、`BattleNextTurn`、`UseSkill`、`FightController` 等 20 个方法接入 21 处分支。精确方法名与指令锚点见[补丁实现](../src/tools/swf-patches/WxBattleEffectsPatch.java) | 回读目标方法、原分支及其余 5,600 个方法体。用实际指令测试浮字开关独立、零净变化、换宠单次完成、技能状态刷新、回合完成、无宿主回退 |
| 自定义背景 | [宿主选图与缓存](../src/optimization/engine/desktop/src/wx_features/background.rs)保存 `aola-data/wx/battle-background.jpg`，战斗背景容器建立时绑定，销毁时解绑，图片版本改变时刷新。[生产补丁](../src/tools/swf-patches/WxBattleBackgroundPatch.java) | 宽图裁切、坏图、恢复官方、场景切换均通过。第一场在解码中结束，第二场复用解码，JPEG 总共取一次 |
| 原生自动战斗 | `NewSkillPanel.initAutoUseSkillMC` 和 `dispose` 随原按钮注册、注销 `getNativeAutoBattle` 和 `setNativeAutoBattle`。[游戏按钮桥接](../src/tools/swf-patches/WxNativeAuto.as) | 19 项本地断言，开启与关闭各走一次原生点击，重复设置、禁用、强制自动、回放、已结束与解绑均有覆盖 |

成品播放器 PID 146372 使用本地影片和真实独立功能窗，共开关三项设置六次。面板发出请求至宿主答复为 10.8–14.4 毫秒，至设置文件实际发布为 15.536–18.723 毫秒，首次从宿主读回保存完成为 44.9–46.8 毫秒。文件版本从 0 递增到 6，六次落盘与读回均一致。战外自动按钮显示不可用，初始背景为官方背景，正常关窗写出最终性能采样。123 项桌面回归通过，离线 Edge 面板覆盖开关独立、背景选择与恢复。[成品测量](../build/t3-battle-effects/native-packaged-report.json)

2026-11-26 用户反馈 T3 实战测试通过。本轮按用户反馈收口；六次开关延迟来自前述离线测量。关窗仍可使用[包内脚本](../dist/aola-ruf-t3-presentation-20261126/measure-game-close.ps1)。

### 出手与替换演出

「功能面板 → 表现 → 游戏表现」现在可以分别开关「跳过出手动画」和「跳过替换动画及替换特效」。出手开关管理攻击、爆发、倒地和原有回合演出分支。替换开关管理普通换宠、首次及换宠登场、变身换模，保留模型挂载和对应完成回调。新版保存 `display.json` v4，可读取 v1–v3 的有效设置。原 `skipBattleAnimations` 的值沿用到出手开关，新替换开关默认关闭，可用 `AOLA_SKIP_PET_SWITCH_ANIMATIONS=1` 修改缺省值。旧公告与万域之潮独立开关从面板和保存文件移除。[设置定义](../src/optimization/engine/desktop/src/wx_features.rs) · [战斗补丁](../src/tools/swf-patches/WxBattleEffectsPatch.java)

具备国庆爆发演出的出手分支，在 `MCPetContainer.showGQKillBigMovie()` 调用原加载器前查询战斗模型规则。源 ID 按战斗模型的实际资源 ID 取值，己方以模型资源的背面标记为准。目标过场沿用游戏选定的全特效、简化或通用途径，并由原生 `ResScheduler` 按版本表构建官方请求。目标 ID 的任何路径都可以用游戏返回的默认版本 `1210`。[目标查询与加载](../src/tools/swf-patches/WxBattleEffects.as) · [战斗回调](../src/tools/swf-patches/WxBattleEffectsPatch.java)

映射后的位图过场等齐四个分片，并检查配置引用的所有位图类。通用过场检查共享影片、目标皮肤及挂载点，简化过场检查目标影片类。任一必需资源缺失、加载或解析失败，或目标等待超过 15 秒时，按原演出的 ID、种族、朝向及技能变体重试。退战销毁加载器会取消本次等待。只有成功加载目标演出时，播放和每日首次播放回调才使用目标 ID。

11 月 29 日统一了战斗模型与爆发过场的规则生效时机。两条加载链都读取本场冻结的映射，战中关闭总开关要等本场退出后生效。目标过场的分片加载到本次专用子域，回退仍使用原过场的域。位图配置允许夹在有效帧之间的负数空帧，至少需要一帧有对应位图。原生渲染器若拒绝构造，仍按原参数回退。

内置版与周更版的离线回归覆盖任意默认版本目标、乱序分片、缺少分片或导出、加载异常、超时及迟到回调。真实素材夹具验证了 6044 四片完整时可实例化位图。用重复分片替换末片后，帧检查触发了回退。[两版回归日志](../build/gq-1210-audit) · [真实分片验证](../build/gq-genuine-helper-probe/runner.log)

11 月 28 日实战中，`5336 → 6044` 的三个背面模型分片均已替换。6044 的全特效过场是四个独立 SWF，官方提供 `allgqkillbig6044_0~1210.swf` 至 `allgqkillbig6044_3~1210.swf`。四个素材的配置合计引用 110 帧，均有对应位图。当周 `loginpetfightnew~2026112610403723.swf` 的通用演出列表确认 6044 使用分片路径。通用修复待登录后用 `5336 → 6044` 以及另一条默认版本映射实战复测。[本场日志](../dist/aola-battle-animations-20261128/aola-data/diagnostics/startup-1795878361133-19816.jsonl) · [官方验证素材](../build/gq-6044-audit/official-burst) · [新运行包](../dist/aola-gq-burst-1210-20261128/run-game.cmd)

Windows 奥拉星宿主的设备字形回退先尝试宋体，再尝试微软雅黑。通用 `_serif` 和 `_sans` 各自以宋体为首选，再按原顺序尝试各自候选。[设备字体回退](../src/optimization/engine/desktop/src/backends/ui.rs) · [通用字体设置](../src/optimization/engine/desktop/src/player.rs)

Windows 发行版已编译，11 项设置与宿主测试、6 项周更资源选择测试以及离线 Edge 面板自动化通过。周更版 `2026112610403723` 和配方版 `261112849126071` 都重建通过。演出探针覆盖两个开关的四种组合和完成回调，共 20 个原有表现方法继续通过回读。第 21 个方法接入爆发目标选择，两版各通过 15 种离线资源与宿主条件的验证。实战仍需用 A→B 规则检查敌我演出、两项开关分别开启及宋体显示。[新运行包](../dist/aola-battle-animations-20261128/run-game.cmd) · [周更验证报告](../build/battle-animations-weekly-sync.json)

### 战斗选招帧率

「功能面板 → 表现 → 游戏表现」中的「选技能时恢复原版帧率（防回合倒计时过快）」默认开启，点选时立即生效，设置保存在 `aola-data/wx/display.json`。旧设置文件保留已有选项，新开关默认开启。

实收战斗 SWF 的 `FightPanel.countDown` 调用 `CountMovie.startCount` 后打开选招。`CountMovie` 用时间轴最后一帧的 `onOneLoop` 推进倒计时，`FightFrameRateManager` 的默认值是 25 FPS。

AVM2 加载 ABC 时按 `mmo.petfightnew.common.FightPanel` 的类和方法名绑定。原生无参 `enableClick()` 成功返回后进入选招等待，带布尔参数的版本使用传入值。`disableClick`、构造和退场用于恢复基准帧率，回放初始化按基准继续播放。设置开启时，等待选招且基准高于 25 FPS 才限制到 25 FPS；设置关闭或使用原生自动战斗时沿用基准。宿主直接使用原生自动按钮回执，选招期间每 250 毫秒也读取一次游戏内按钮的实际状态。面板显示和保存用户选定的基准帧率，玩家可在等待中改速，离开等待后应用新的基准。[AVM2 绑定](../src/optimization/engine/core/src/avm2/swf_operation.rs) · [桌面设置](../src/optimization/engine/desktop/src/wx_features.rs)

Core 221 项、桌面 132 项、前端 182 项回归通过，12 项按原套件标记忽略。两份实收战斗 SWF 通过名称绑定核对，离线 Edge 验证了开关默认值、即时修改和回读。发行版 Core 和桌面 EXE 分别通过 15 个 AVM2 夹具检查点，覆盖 `Stage.frameRate` 的 120 → 25 → 120、回放、错误返回、构造和退场。实服倒计时仍需用登录后的战斗实测。[Core 回归](../build/battle-input-fps-core-test.log) · [面板回归](../build/battle-input-fps-panel-edge.log) · [桌面 EXE 运行记录](../build/battle-input-fps-fixture/desktop-dynamic.stdout.log)

### 离线适配新的战斗 SWF

准备带官方数字版本名的 `petfightnew~<版本号>.swf`。仓库根目录运行以下命令，替换路径及版本号，输出目录须为新目录。

```powershell
python src/tools/swf-patches/patch_wx_battle.py --weekly-source 'D:\新原件\petfightnew~123456.swf' --output-dir 'build/weekly-123456'
```

会生成新版叠加后的战斗文件和 `aola_battle_profile.rs`，同时核对既有优化、模型选择器、浮字与演出、背景和原生按钮的生产方法及重建结果。要用于随后的打包，在同一命令中追加 `--install-weekly`，选择另一空输出目录。安装步骤在验证完成后归档原件并切换本地构建配置，再用以下命令生成播放器。若新版更换了受检方法、指令结构或压缩格式，先根据生成日志调整对应补丁；旧配置可继续构建。运行时按官方域名、版本和完整原件字节核对后才选用候选，缺失或不匹配时继续使用可用的原资源。

```powershell
.\src\tools\build.ps1 -Component optimization -Action wx-build -WxTools -OutputDirectory 'dist/aola-t3-123456'
```

离线演练使用同内容、不同数字版本名的官方原件。独立重放 26 项基础修改和 85 项表现与模型修改，分别与 6,574,345 字节基线、6,585,856 字节成品完全一致。成品保留全部非 ABC 标签。非数字版本名和截断原件均被拒绝。实际新周官方文件仍需单独运行上述验证。

### 周更资源回退

`petfightnew`、`newpetpackage`、`messagesendservice`、`controlv2` 和 `start` 的版本化官方 GET 响应先检查外置清单。请求路径、版本及官方响应 SHA-256 匹配时，播放器校验候选的 SHA-256 和 FWS 结构后使用候选。随后可按既有版本使用内置配方。较新的官方资源回退原版时，「概览」会显示受影响的资源和版本。

活动面板、换宠和背包观测在加载 ABC 时按包、类和方法名绑定，活动入口还校验静态六参数签名。这些钩子无需随方法编号更新。外置补丁的生成命令和失败报告详见[周更 SWF 同步](工程构建与迁移.md#周更-swf-同步)。

同一个成品 EXE 使用同一个离线官方缓存跑完五组启动。有效清单命中外置候选，缺清单、官方摘要不符、版本过旧或候选摘要不符时均播放原版并记录版本漂移。概览横幅单独通过离线 Edge 的显示和清除回归。[桌面验证](../build/weekly-sync-runtime-release.log) · [概览回归](../build/weekly-sync-panel-edge.log)

## 播放基线与接入位置

本轮从 `src/optimization` 的实际工作树构建。仓库 HEAD 为 `ab6a544952e64a9c0ac5fe5b05810b069bf0f806`，工作树还包含已通过实战验证的换宠优化。参考包为 `dist/aola-battle-glow-reuse-20261125`。PID 31300 在 1200×700 下完成三场战斗，最低换宠窗口为 21.91 FPS，第二场第三次换宠后的两个完整窗口为 40.79、51.23 FPS。[实战记录](回收与纹理复用.md#发光复用包三场实战)

| 部件 | 所有者与职责 |
| --- | --- |
| 原生窗口和 Player | `desktop/src/app.rs` 的 winit 事件循环创建游戏窗口；`desktop/src/player.rs` 继续组装原 Player、输入、音频、存储和渲染后端。使用本地锁定的 Ruffle 0.8.0-nightly.2026.10.17、winit 0.30.13、wgpu 30.0.1、egui 0.36.2 |
| 播放器与功能面板 | `desktop/src/wx_host.rs` 建播放器主窗，上方的「功能面板」按钮打开第二个 Windows 顶层窗口，下方嵌入原生游戏窗口。功能窗的 Wry 0.53.5 和 WebView2 运行在独立 UI 线程，官方登录 WebView 由 `aola_host.rs` 管理 |
| 游戏调用和资源 | `AolaInterface::call_method` 处理展示查询，游戏资源由 `frontend-utils/src/backends/navigator.rs` 读取。观察、资源内容替换和游戏原有加载是三个独立步骤 |
| 游戏与面板寿命 | 工具页的每次加载有自己的代数，Player 有独立会话标识。设置、形态和记录的文件操作在后台执行。关窗时先释放引用游戏子窗的 surface，再释放父窗 |

入口 `AOLA_WX_TOOLS` 选择是否加载工具。两种入口均沿用固定 60 FPS、战中 GC、弱键回收、无父对象优化、发光融合、纹理池、发光写回、换宠分段计时和分段退出计时。普通播放器使用原来的启动路径。现有实战参数和本轮窗口代码见[包生成器](../src/tools/swf-patches/wx_package.py)与[原生宿主](../src/optimization/engine/desktop/src/wx_host.rs)。

游戏区默认使用 1200×700 物理像素。工具窗可以单独移动、调整尺寸、最小化或关闭，其位置不参与游戏视口计算。系统 DPI 用于原生控件布局；按用户要求，百分比缩放控件不列入开发范围。

## 工具合同和数据来源

工具页向宿主发送 `protocolVersion`、`bridgeGeneration`、`requestId`、`sessionId`、`command` 和 `payload`。宿主处理具名命令并使用固定回调返回结果。页面刷新重新获取快照。切换游戏会话时清除采集视图和战况，旧请求不能修改新会话。[本地工具页](../src/optimization/engine/desktop/src/wx_panel/index.html)

| 能力 | 来源与边界 |
| --- | --- |
| 暂停、继续、显示或隐藏工具窗 | 暂停和继续操作当前 Player。关闭工具窗只隐藏该窗，主窗工具栏按钮可再次调出 |
| 面板采集 | 记录原面板助手及加载后显示的面板。按路径和类名去重，最多保留 512 条 |
| 消息 | 播放器自身 TCP 的实际收发由后台分帧、解码并脱敏。可独立开启发送列表或双向 JSONL 日志 |
| 战况 | SWF 提供战斗边界和换宠次数。已识别的单人战斗消息提供敌方六维、HP、技能 PP/CD 及四组配置，字段缺失时保留未知状态 |
| 表现 | 浮字、变身立绘、战斗背景、出手和替换演出可分别设置。设置应用于后续相应的表现调用。[出手与替换演出](#出手与替换演出) |
| 亚比形态 | 五字段规则支持素材 ID、三个独立目标和备注。战中保存或恢复官方时，本场继续使用入场时的规则 |

## 使用形态规则

1. 在「功能面板 → 形态」底部填入对应通道的素材 ID。种族号、皮肤号和战斗素材号可能不同。背包展示优先按原展示 ID 查海报规则，也兼容以原皮肤 ID 为源的海报规则。
2. 点击「加入列表」，勾选「启用形态规则」并「保存规则」。多个通道的原 ID 不同时分别建规则。也可导入旧版规则数组或含 `skins` 的对象。
3. 游戏按官方路径与优先级请求各片。敌方主体开关控制朝向 1，己方对应朝向 2。背包与进战头像共用一条规则，优先使用战斗目标，留空时使用背包目标。
4. 「恢复官方」关闭映射并保留规则。背包打开时刷新当前展示，战斗内保留入场时的规则，退场后应用最新修订。

## HTTP 形态替换

WX 的规则文件为 `aola-data/wx/morph.json`，修订和旧版字段保持原格式。后台写盘成功后发布只读快照，战斗入场和退场更新独立战斗快照。配置发布无网络调用。[规则实现](../src/optimization/engine/desktop/src/wx_features/morph.rs)

| 通道 | HTTP 处理 | 游戏补丁 |
| --- | --- | --- |
| 背包大图 | `/play/peticon/movie/type0/petmovie<ID>/petmovie<ID>_<0-3>~<版本>.swf`。把目标分片的导出类改成对应原 ID | 两版 `newpetpackage` 在 `PetBigIconDetail.updatePetIcon` 查询 `aolaWxMorphRevision`，非战斗状态下修订变化时调用 `SubDomain.disposeDomain(SubDomain.PET_VIEW_DOMAIN)` 并让原模型入口重新加载。背包与战斗共用这个游戏域，因此战中延后到退场后的首次详情。[构建器](../src/tools/swf-patches/patch_wx_backpack.py) |
| 战斗主体 | `/play/fightassets/bitmap/pet<ID>/pet<ID>_<朝向>_<0-2>~<版本>.swf`。首片同时改写配置类 | `petfightnew` 沿用游戏原生主体、头像和退场资源域逻辑。[构建器](../src/tools/swf-patches/patch_wx_battle.py) |
| 背包头像与进战头像 | 匹配 `/play/peticon/petfighticon/peticon<ID>~<版本>.swf` 和旧版 `/play/peticon/peticon<ID>~<版本>.swf`。改写 `peticon<ID>_F` 及同一素材中的相关导出类和 ABC 类名。两条路径分别保存改写成品。 | 沿用原生头像加载路径及原亚比请求 ID。目标素材没有可用头像导出时回退官方。 |
| 背包整片背景与其他皮肤展示 | 由游戏原生皮肤服务按展示皮肤 ID 请求官方素材，海报路径仍可使用官方缓存。 | `newpetpackage` 将展示皮肤 ID 传给背景、海报与粒子、过场和语音的展示查询。 |

官方资源写入 `cache/v1/`，改写成品写入独立的 `cache/morph-adapted/`，两者共用 `AOLA_DISK_CACHE_BUDGET_MB` 的 LRU 预算。成品键包含原 ID、目标 ID、通道分片和目标版本。命中成品时从盘读取；冷请求复用官方目标缓存，按全局两个许可解压和改写。引擎在结构化解析后仅修改 `SymbolClass` 和 ABC 字符串池，原样交付其他 Tag。拦截故障会在启动诊断中记录 `morph-http` 并重走原 URL。[拦截](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_morph_intercept.rs) · [改写](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_morph_transform.rs)

目标版本从游戏正常加载的官方版本目录解析。本地反编译的 `VersManager.getVersion` 在版本目录已初始化、条目未单独标版时使用 `1210`，代码沿用这个默认值。版本目录无法解析、无法安全确定路径或分片处理失败时走官方原请求。两个样本 ID 同属当前游戏的四片背包、每个朝向三片战斗布局。游戏继续按原 ID 选择缩放等展示参数，因此高清素材在真实背景和站位中的显示还需实测。

登录 Cookie 与形态静态资源分开处理。`navigator.rs` 按公开路径捕获版本目录和选择形态资源。版本化模型和 `versiondata` 的缓存未命中时，使用沿用播放器代理配置的匿名客户端。目标 SWF 冷下载复用这个客户端，HTTP 请求不携带登录 Cookie。显式认证请求继续走原有会话路径。

6044 官方样本保存在本地 `6044/`。Flash 背包四片，战斗正、背面各三片，均使用 `~1210.swf`。H5 背包和战斗各配一份 Spine 3.7.89 JSON、一个 atlas 和一张 4096 × 4096 PNG。战斗 JSON 内有 `1_*` 和 `2_*` 两个朝向的动作。[文件清单与来源](../6044/资源清单.md)

### 背包展示皮肤映射

`aolaWxVisualSkinId` 优先返回规则中的官方数字海报目标。外部海报由 `aolaWxCustomPosterTarget` 返回模型引用，此时数字皮肤查询返回 0。海报留空时，背包用原生 `PetSkinDataService.getPetSkinInfoBySkinId` 查背包目标，宿主复核已确认的 ID 是否仍为当前背包目标。若背包目标已替换为外部模型（`aoqi:*`／`custom:*` 且全局 H5 Spine 开关开启）或无皮肤记录的官方普通亚比，且未指定自定义／官方海报，`aolaWxHasBackpackMorph` 返回 `true`：`WxBackpackMorph.suppressSourceVisual` 在 `SimpleViewController.changeBg` 清理 `_bg`、`_packageBG` 中 `skin*` 层与 `commonLiZiMv` 粒子后直接返回，同时清掉皮肤标签、跳过原出场动画、屏蔽 `useDIYBgId` 与原海报／幻动／彩蛋／互动按钮，并在 `PetBigIconDetail.updatePetIcon` 中保持替换模型可见（不再受原亚比海报态或 `showPet == false` 隐藏）。规则关闭、仅替换战斗或关闭 H5 Spine 时自动恢复原背景，且宿主机在形态修订或 H5 Spine 开关代数变化时主动触发 `onAolaWxVisualRefresh` 实时刷新打开的背包。映射仅用于展示，原亚比的个体 ID、穿戴状态和原生操作参数沿用真实数据。[宿主查询](../src/optimization/engine/desktop/src/aola_host.rs) · [实时刷新](../src/optimization/engine/desktop/src/wx_host.rs) · [背包助手](../src/tools/swf-patches/WxBackpackMorph.as) · [背包展示补丁](../src/tools/swf-patches/WxBackpackVisualPatch.java)

12 月 10 日针对「原背包模型自带大片背景未撤下」完成回归验收：重编 `supplied`／`archived` 两份背包补丁及嵌入式补丁表，AVM2 离线探针 `test_wx_backpack.py`、Release 测试（`aola_weekly_patch` 7 项、`aola_has_backpack_morph` 与 `aola_visual_skin` 2 项）及 `sync-weekly-swfs.ps1` 校验均通过，已将最新 Release 播放器与新版 `newpetpackage` 补丁发布至 `dist/aola-wx`。[周更同步报告](../build/weekly-sync-report.json) · [背包探针](../src/tools/swf-patches/test_wx_backpack.py)

非战斗状态收到新修订时，宿主通知打开的背包清理 `PET_VIEW_DOMAIN` 并刷新当前详情和已有头像。切换亚比和关闭面板时回收上一展示的背景、粒子及语音，过期加载回调按展示代数丢弃。战斗使用进入时冻结的头像映射，退场后背包应用待处理修订。

普通语音使用皮肤表的 `talkRes` 和游戏版本查询，背包持有这一播放通道，便于切换或关闭时停止。特殊解锁语音保留真实皮肤对应的原生活动入口，映射目标的特殊活动按钮不显示。

#### 6045 与 6046 海报样本

两款皮肤分别使用背景素材 ID `1041` 和 `1042`。Flash 原件已校验 SWF 结构和 `mmo.petskin.view.Background1041`、`Background1042` 导出类。H5 下载的是 1600 × 934 的完整背景。

| 皮肤 | 本地 Flash SWF | 本地 H5 PNG |
| --- | --- | --- |
| 6045 栖于星澜深处（昼） | `6045/flash/poster/petskinbackground1041~1210.swf` · [官方 SWF](https://aola.100bt.com/play/pet/petskin/background/petskinbackground1041~1210.swf) | `6045/h5/poster/img_petskinbackground_1041.png` · [官方 PNG](https://aola.100bt.com/h5/pet/petskin/background/bg/img_petskinbackground_1041.png) |
| 6046 栖于星澜深处（夜） | `6046/flash/poster/petskinbackground1042~1210.swf` · [官方 SWF](https://aola.100bt.com/play/pet/petskin/background/petskinbackground1042~1210.swf) | `6046/h5/poster/img_petskinbackground_1042.png` · [官方 PNG](https://aola.100bt.com/h5/pet/petskin/background/bg/img_petskinbackground_1042.png) |

### H5 Spine 转高清 SWF 与本地挂载

转换工具使用 Spine 3.7 WebGL 离屏采样，按预乘 Alpha 做 Lanczos 缩图，再将帧裁剪到可见范围并保留 1 px 透明边。默认生成 32 位预乘 ARGB8888 的 `DefineBitsLossless2`。`--ssaa 4` 在画布超过单个 WebGL 绘制缓冲区限制时分块渲染，仍按同一像素网格下采样。背包可以用 `--backpack-jpeg3-444` 换取更小的 SWF，战斗沿用无损格式。[离屏渲染器](../src/tools/spine-swf/render_spine.py) · [SWF 打包器](../src/tools/spine-swf/pack_swf.py)

准备 Python、Pillow、NumPy、Edge 或 Chrome，以及本地 Spine 3.7 WebGL bundle。通过 `--runtime` 或 `SPINE_WEBGL_37` 指定 `spine-webgl.js`，转换全程在本机运行。本机验证使用 `build/spine-swf/runtime/spine-webgl-3.7.js`，运行时按 Esoteric Software 的许可单独提供。[官方 Spine 3.7 运行时及用法](https://github.com/EsotericSoftware/spine-runtimes/tree/3.7/spine-ts) · [运行时许可](https://github.com/EsotericSoftware/spine-runtimes/blob/3.7/LICENSE)

```powershell
python .\src\tools\spine-swf\convert_spine_to_swf.py --pet-id 6044 `
    --backpack-spine .\6044\h5\backpack --battle-spine .\6044\h5\battle `
    --runtime 'D:\path\to\spine-webgl.js' --ssaa 2 `
    --output .\dist\aola-wx-spine-hd-20261129\aola-data\custom-models
```

背包输入使用 `petmovie<ID>.json`、同名 atlas 与 atlas 引用的所有 PNG。战斗输入使用 `pet<ID>.json` 和对应纹理。背包、正面、背面分别预检和发布。参数留空、缺少纹理或缺少对应朝向动作时跳过相应组。6044 的样本共 400 帧，背包 50 帧，两个战斗朝向各 175 帧。10 个无损 SWF 合计约 387 MiB。原生消费者通过 `new Config().MovieConfig` 读取首片配置，战斗事件按 H5 帧时刻映射。

预设以 Flash 首帧和 H5 首帧的可见包围盒配准。6044 三组最大边缘偏差 0.5 px，最大宽高偏差 1 px。其他素材可以通过 `--scale`、`--offset-x`、`--offset-y` 或 `--presets` 提供自己的标定参数。离线对照图左侧为官方原帧，右侧为转换首帧。[标定脚本](../src/tools/spine-swf/calibrate_6044.py) · [测量结果](../build/spine-swf/calibration-6044/report.json)

播放器默认扫描同一数据目录下的 `custom-models`，`AOLA_CUSTOM_MODEL_DIR` 可覆盖位置。转换器把完整分片写入一份独立目录，用 `.current` 文件原子发布整组。播放器首次请求时固定本次使用的版本，重新启动后读到最新发布。已有 SWF 也可按 `petmovie<ID>_<part>.swf` 或 `pet<ID>_<face>_<part>.swf` 平铺，条件是对应组没有 `.current`。更新期间保留前一版分片，直到使用它的播放器退出。

背包四片和战斗每面三片各自校验。命中本地时直接交付给原生加载器，官方缓存仍保存官方响应。幻化先查目标的本地完整组，再沿用官方目标回退。找不到本地组、组内缺片或校验失败时走原有的官方加载，诊断中记录 `custom-model-hit` 或 `custom-model-fallback`。[加载入口](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_morph_intercept.rs)

Windows `ci` 编译通过，Python 7 项测试包含真实 6044 产物对照。前端 Rust 套件 191 项通过，8 项沿用套件忽略标记。播放器探针用断网代理成功加载全部 10 个本地分片，并实例化位图与首片配置。启用 `5336 → 6044` 幻化后，10 个分片仍全部命中本地且能按 5336 的导出类名实例化。两次本地加载的官方与改写缓存均无新增文件。另一个隔离目录缺少战斗正面的中间片，重启后成功加载官方正面三片，诊断记录一次组回退。实服账号中的背包切换、技能表现及长战斗内存仍待复测。[构建日志](../build/spine-swf/desktop-build.log) · [前端测试](../build/spine-swf/frontend-tests.log) · [独立测试包](../dist/aola-wx-spine-hd-20261129/run-game.cmd)

### 通用背包与战斗原生 Spine

在「功能面板 → 表现」开启「启用 H5 原生高清模型 (Spine)」。设置默认关闭，`AOLA_NO_H5_PET=1` 强制关闭。官方背包位图类 `PetMovie<ID>_*` 播放动画 `0`，战斗类 `pet<ID>_<act>_<dir>[_<frame>]` 绑定动作 `<act>_<dir>`，按零起始的 Flash 帧号与素材帧率取样。没有帧号的战斗类在容器切换动作时重新计时。位图类、导出它的影片 URL（兼容直接加载的资源 URL 与实机 `URLLoader` + `Loader.loadBytes` 生成的 `aola.100bt.com/.../[[DYNAMIC]]/...` URL，按 `(spine_key, face)` 分组核对最近一次 SWF 来源）和该次 SWF 加载结果共同决定接管资格。本地 `custom-models` 命中时继续绘制该 SWF。背包跟随当前幻化映射，战斗读取会话冻结的映射及敌方朝向开关。[位图入口](../src/optimization/engine/core/src/display_object/bitmap.rs) · [战斗规则发布](../src/optimization/engine/desktop/src/wx_features/morph.rs)

素材组按来源键和幻化目标隔离。例：`h5-spine-cache/petmovie-5336/petmovie6044/` 保存 5336 幻化到 6044 的背包资源，`h5-spine-cache/fight-5336/pet6044/` 保存对应战斗资源。缓存不完整时匿名读取官方 HTTPS 下同名 JSON、atlas 和 atlas 指定的各页 PNG。后台解码保留原图的 UV 坐标空间，逐页预乘并按比例缩图。渲染线程复核开关与对应的幻化或战斗代际，通过后才接纳模型。[导航与磁盘缓存](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_spine.rs) · [图集解码](../src/optimization/engine/core/src/aola_spine/decode.rs)

| 环境变量 | 默认值 | 作用 |
| --- | ---: | --- |
| `AOLA_SPINE_GPU_BUDGET_MIB` | 384 | 接纳时预留整组，逐页上传成功后把对应字节转入驻留量。空间不足时淘汰近期未绘制且已完成上传的模型 |
| `AOLA_SPINE_CPU_PENDING_BUDGET_MIB` | 192 | 所有解码任务共享的原子字节预算，丢弃过期任务、上传或取消时释放 |
| `AOLA_SPINE_NON_BATTLE_IDLE_SECS` | 45 | 背包与海报完成上传后，按最后使用时间回收空闲模型。0 关闭超时回收 |
| `AOLA_SPINE_RETAINED_NON_BATTLE_MODELS` | 4 | 限制已上传非战斗模型总数，优先淘汰最久未用者。当前帧及上一帧使用的条目受保护，可暂时超限。0 关闭数量限制 |
| `AOLA_SPINE_MAX_TEX_DIM` | 4096 | 贴图长边上限。4096 × 4096 RGBA 页占 64 MiB，可按需调低 |
| `AOLA_SPINE_UPLOADS_PER_FRAME` | 2 | 每个渲染帧所有模型合计可上传的页数。两页模型在本帧额度充足时可一次传完 |
| `AOLA_SPINE_PENDING_HIDE_MS` | 1500 | 跨模型替换等待期间隐藏原位图的最长毫秒数。0 表示等待期间显示 Flash |
| `AOLA_SPINE_RETAINED_BATTLE_MODELS` | 6 | 跨战斗保留和背包定向预热的战斗模型数上限。0 表示进退场清理战斗组并关闭预热 |

稀疏的 4096 图集即使大部分透明，缩到 2048 时脸部每个方向的像素仍会减半。新默认值保留原始细节，三个环境变量均可覆盖。战斗 URL 现在同时接受 `pet5681_2~20210513.swf` 和带分片号的 `pet5681_2_0~1210.swf`，可省略版本号，也可置于同名 `pet5681/` 子目录。两者均保留朝向以匹配素材来源。[预算默认值](../src/optimization/engine/core/src/aola_h5_pet.rs) · [URL 解析](../src/optimization/engine/core/src/aola_spine.rs)

战斗或 UI 设置染色、淡出时，每一批网格使用父级累计的 `ColorTransform × 槽位颜色`。Alpha 乘数为零且加数不大于零时，记一次原生接管并跳过求姿和绘制命令。正 Alpha 加数仍进入绘制。绘制遮罩或存在透视投影时仍回退。Release 测试检查实际提交的网格颜色、透明时的空命令列表和接管计数。[绘制与回退](../src/optimization/engine/core/src/aola_spine.rs) · [回归测试](../src/optimization/engine/core/src/aola_spine/tests.rs)

解码线程利用图集 Alpha 和首帧网格求可见范围。播放器首次绑定容器时读取可直接访问的 Flash 像素，去掉透明留白；需要 GPU 回读时使用位图尺寸。背包在目标范围内居中等比缩放，战斗以同侧基础姿态和目标底部为基准。相邻同页、同混合模式、同量化颜色的槽位合批。引擎在提交前检查所有批次的顶点和索引数，并在透明 `Layer` 内合成 Multiply。找不到战斗动作或批次超限时绘制 Flash。关闭 H5 模型开关释放背包与战斗原生贴图，自定义海报由独立开关条件控制。桌面诊断 `gpu.nativeSpine` 提供驻留与预留字节、模型与页数、整体回退原因、滤镜缓存重画次数，以及切换后两秒的呈现间隔。[模型与 GPU 缓存](../src/optimization/engine/core/src/aola_spine.rs) · [控制与预算](../src/optimization/engine/core/src/aola_h5_pet.rs) · [桌面诊断](../src/optimization/engine/desktop/src/aola_diagnostics.rs)

离线验收包括跨帧整组预留、LRU 淘汰、原子 CPU 预算释放、过期结果拒收、关闭及退战清理、多代 Spine JSON、旋转裁剪图集和多页上传。6044 背包以本地 WebGL 记录的九组顶点和 UV 对照，共比较 75,517 个顶点，最大骨骼空间坐标误差为 0.000206。使用归档的官方首帧和 WebGL 轮廓计算摆放边缘偏差，背包最大 1.50 Flash 像素，两侧战斗分别为 1.19 和 1.31 像素。另以实际战斗 JSON 验证两个朝向的四个动作。[首帧配准](../src/optimization/engine/core/src/aola_spine/registration.rs) · [官方首帧参照](../build/spine-swf/calibration-6044/report.json)

线上宠物素材覆盖、实机合成效果和切换帧时仍需单独测量。下节保留原型 Release 的历史数据。[核心回归](../src/optimization/engine/core/src/aola_spine/tests.rs) · [离线核心验收日志](../build/native-spine-aola_spine.log) · [导航验收日志](../build/native-spine-navigator.log)

#### 跨模型冷加载与战斗保留

原先，加载、等待显存和分批上传都会让 `Bitmap::render_self` 继续绘制原位图。现在，已确认来源且目标不同的请求（包括外部模型、自定义海报和跨 ID 官方模型）在等待窗口内返回空绘制命令。同 ID 官方高清升级在等待时继续显示 Flash。超时、加载失败、等待重试或整组超出预算时恢复 Flash。

被接管的位图仍登记在 `native_spine_hosts`。渲染前按可见宿主处理缓存，等待期间可绕过普通 `cacheAsBitmap` 祖先，带滤镜的祖先保留离屏合成。最后一页上传完成会使 `begin_render` 报告变化，播放器在本帧绘制前使位图和祖先缓存失效。失败和超时也会触发缓存刷新，以便恢复原位图。[位图登记](../src/optimization/engine/core/src/display_object/bitmap.rs) · [渲染前检查](../src/optimization/engine/core/src/player.rs) · [祖先缓存处理](../src/optimization/engine/core/src/display_object.rs)

进退场时，渲染线程按最后使用帧保留仍匹配战斗规则、同一开关代际且已经传完的模型，并清空其上一场的宿主绑定。默认最多 6 个，共用 384 MiB GPU 预算。背包只查询当前可见宠物的本地战斗映射。当驻留与预留合计低于预算的 70%，且已登记和排队的战斗模型总数低于上限时，才会预热该目标。已上传且仍保留的模型可以在下一场首次绘制时直接提交网格。[模型管理](../src/optimization/engine/core/src/aola_spine.rs) · [环境变量](../src/optimization/engine/core/src/aola_h5_pet.rs)

12 月 10 日工作区快速检查通过。四组 Release 测试共通过 28 项，失败与忽略均为 0。核心渲染回归使用 500 条映射，验证空闲时战斗条目数为 0、预热封顶、8 个已上传映射保留最近 6 个，以及规则删除或更换后的淘汰。保留模型在新战斗首次绘制时产生网格命令，上传页数增量为 0。关闭 H5 模型后，测试中的战斗贴图驻留与预留字节均为 0。[快速检查](../build/anti-flash-verification/check.log) · [核心 Spine 17 项](../build/anti-flash-verification/spine.log) · [规则快照 2 项](../build/anti-flash-verification/observer.log) · [前端加载器 4 项](../build/anti-flash-verification/frontend.log) · [桌面形态 5 项](../build/anti-flash-verification/morph.log)

Release 构建通过，暂存 EXE 与构建产物一致（45,662,720 字节），运行 `--version` 成功。宿主机已将最新 Release 播放器部署为 `dist/aola-wx/aola-native-test.exe`，并将四个 `run-*.cmd` 启动脚本中的 `AOLA_SPINE_UPLOADS_PER_FRAME` 更新为 `2`，待登录实机核验首次开背包、首次进战与连续两场战斗的冷切画面及 RAM／VRAM 峰值。[暂存播放器](../build/anti-flash-release/ruffle_desktop.exe) · [构建日志](../build/anti-flash-verification/build.log) · [启动入口](../dist/aola-wx/run-game.cmd)

12 月 10 日修复战斗替换模型在攻击后向左偏移、放大或不回原位的问题（实测 `5819` 欲望的权杖-祈 → `aoqi:7614@hd`）：
- **根因**：官方战斗影片 `BitmapPetMovieStrategy` 为每个动作独立缓存 `BitmapMovieClip`（`2_1` 待机、`2_4` 攻击等），而 `aola_spine.rs` 原先以 `Bitmap.parent` 为键且仅在连续 1 帧内保留 `FlashTarget`。当宠物攻击或过场离场超过 1 帧后，旧锚点被清空；复出时若落在 `pet5819` 攻击尾帧（`f45` 偏移 `-813.6, -617`）或带左侧粒子的待机帧（`f07..f16` 偏移 `-524.6, -287`），`FlashTarget` 会把该偏移坐标与巨型特效包围盒永久锁死为基准位置。
- **改动**：[bitmap.rs](../src/optimization/engine/core/src/display_object/bitmap.rs) 在战斗场景改用 `parent.parent().unwrap_or(parent)`（即持久的 `MCPetContainer`）作为宿主键，使同一槽位的待机、受击、攻击、必杀共用同一基准；[aola_spine.rs](../src/optimization/engine/core/src/aola_spine.rs) 取消战斗锚点的 1 帧淘汰（随 `on_battle_exit` 统一清理），新增 `anchor_rank`（待机第 0 帧 `3` > 待机其它帧 `2` > 非待机第 0 帧 `1` > 非待机中后帧 `0`），允许从低优先级临时帧自动升级至待机第 0 帧并锁稳。
- **验证**：[tests.rs](../src/optimization/engine/core/src/aola_spine/tests.rs) 新增 `check_battle_anchor_stability` 覆盖跨 20 帧过场、偏移攻击帧（`-813.6, -617`）、带粒子待机帧（`-524.6, -287`）与冷切升级，Release `ruffle_core --lib aola_spine` 17 项全部通过；已重新构建 Release 播放器并原地部署至 `dist/aola-wx/aola-native-test.exe`（45,852,672 字节）。

### 6044 背包原生 Spine Phase 1

在「功能面板 → 表现」开启「启用 H5 原生高清模型（6044 背包原型）」。`display.json` 保存为 schema 6，读取 schema 4 和 5 时新选项默认关闭。`AOLA_NO_H5_PET=1` 强制关闭生效态。诊断对照可用 `AOLA_ENABLE_H5_NATIVE_SPINE=1` 设置初始值。[设置与迁移](../src/optimization/engine/desktop/src/wx_features.rs) · [独立启动入口](../dist/aola-spine-phase1-20261208/run-game.cmd)

播放器由版本化官方背包 SWF 的 `PetMovie6044_*` 位图类和导出来源识别显示目标。它保留 Flash 帧和 `MovieConfig`，优先采用已挂载的完整本地 SWF。默认读取 `aola-data/h5-spine-cache/6044` 中同名 JSON、atlas 和 PNG，缺失时通过匿名客户端请求官方 H5 静态资源。校验、预乘 Alpha 和缩图在后台完成。渲染线程在一次提交内接纳和上传唯一一页，开关、素材来源和渲染情况决定接管或回退。[素材加载与接管](../src/optimization/engine/frontend-utils/src/backends/navigator/aola_spine.rs) · [渲染线程实现](../src/optimization/engine/core/src/aola_spine.rs)

此原型测量时的默认长边为 2048，GPU／CPU 预算为 256／128 MiB。2048 方页占 16 MiB，4096 方页占 64 MiB。CPU 预算覆盖解码像素和缩图缓冲的峰值，缩图后只为待上传像素保留额度。终止、切换来源和失败时回收对应资源。网格超限会整模回退。诊断字段 `gpu.backpackSpine6044` 记录上传页数、接管、回退和 CPU 耗时。[当前默认值](#通用背包与战斗原生-spine) · [日志字段](../src/optimization/engine/desktop/src/aola_diagnostics.rs)

Rust 在每个渲染帧求值 502 根骨骼及加权网格，按槽位顺序拼接相邻同混合状态的网格，继承背包容器变换并应用已有 6044 标定。相邻网格用 WGPU 池化缓冲提交。`Add` 的颜色和 Alpha 按 Spine 3.7 规则相加，`Multiply` 使用保持目标 Alpha 的预乘合成，整个模型在一个可裁剪的透明层中合成。原生接管时绕过无滤镜且无不透明背景的 `cacheAsBitmap`，带滤镜的父级保留缓存流程并单独统计重画。[骨骼求值](../src/optimization/engine/core/src/aola_spine/pose.rs) · [WGPU 绘制](../src/optimization/engine/render/wgpu/src/surface/commands.rs)

**离线 Release 对照**

同一 EXE 以 60 FPS 目标播放同一离线背包影片。四组分别启动进程，各用单独数据目录，预置相同的官方缓存。B 组额外挂载已转换的 6044 背包四片。冷切记录 `AOLA_SPINE_PROFILE=1` 下 6044 首次可见后 2 秒内实测的最大呈现间隔，热态数据取缓存已热的 5 秒采样段。P95 和 P99 为帧时桶上界。客户端逻辑帧率与呈现帧率分开采样。[四组原始报告](../build/spine-native-phase1-20261208/abcd.log)

| 路径 | 热态呈现 FPS | 热态 P95 / P99 | 冷切最大呈现间隔 | 原生图集 | 原生接管绘制 |
| --- | ---: | ---: | ---: | ---: | ---: |
| A 官方 Flash | 59.2 | 25 / 50 ms | 59.3 ms | 0 | 0 |
| B 离线 SWF | 58.3 | 25 / 67 ms | 115.6 ms | 0 | 0，命中 4 片本地 SWF |
| C 原生 2048 | 60.0 | 20 / 50 ms | 539.3 ms | 16 MiB | 944 |
| D 原生 4096 | 58.8 | 20 / 50 ms | 105.2 ms | 64 MiB | 942 |

C 和 D 各上传一次，CPU 侧上传调用分别用时 4.5 ms 和 18.9 ms，骨骼与网格求值平均约 0.40 ms 和 0.43 ms。C 的 299 次、D 的 294 次模型合成均裁剪到模型区域，累计分配像素为各自全屏参照的 63.6%。换新进程和隔离数据目录复测 C、D，冷切最大间隔分别为 53.0 ms 和 48.6 ms，热态分别为 58.9 FPS 和 58.2 FPS。首次 C 的长间隔所在采样段含逻辑帧和 WGPU 提交开销，仍待定位。实服背包切宠性能、带滤镜缓存的开销和冷切稳定性继续待测。[四组对照](../build/spine-native-phase1-20261208/abcd.log) · [两档复测](../build/spine-native-phase1-20261208/cold-repeat.log)

9 个骨骼姿态与本地 Spine 3.7 逐顶点参考的最大坐标差为 0.000206，UV 一致。另用 WGPU 对比 5 个姿态，包括 `Multiply` 可见的第 17 和第 19 帧。两档首帧与官方 Flash 的可见包围盒边缘差均为 1 px。与离线转换帧比对时，2048 档以 Alpha ≥ 16 判定的轮廓交并比约 99.18%–99.20%，4096 档约 99.76%–99.78%。2048 档在部分低透明度光效边缘偏差最多 17 px。[像素统计](../build/spine-native-phase1-20261208/pixel-summary.json) · [姿态对照图，依次为离线 SWF、2048、4096](../build/spine-native-phase1-20261208/pose-comparison.png)

独立 Release 对照还覆盖了静止 `cacheAsBitmap` 父级的接管、环境变量强制关闭、本地 SWF 优先、CPU 和 GPU 各 1 MiB 的预算拒绝，以及离线缺失 PNG。五种回退均完成 Flash 播放且原生接管计数为零。实际 WX 窗口关闭开关后原生图集驻留降为零，同一静止模型重新开启时再次上传并持续接管。[回退日志](../build/spine-native-phase1-20261208/fallback.log) · [实际面板切换](../build/spine-native-phase1-20261208/live-toggle-kr0ig7gt/toggle.json)

桌面 `ci` 检查、正式 Release 构建、2 项核心定向、42 项桌面定向、7 项混合边界、DX12 混合像素和 WX 面板离线回归均通过。Windows 全工作区检查停在 WebCodecs 导入与 Canvas 参数类型错误。[桌面定向测试](../build/spine-native-phase1-20261208/desktop-test.log) · [WGPU 像素测试](../build/spine-native-phase1-20261208/wgpu-test.log) · [全工作区日志](../build/spine-native-phase1-20261208/workspace-check.log#L156)

### 背包高清比例补偿

两版 `newpetpackage` 在 `PetBigIconDetail.afterOtherOperate` 给原生 `PetIconHandler.setIcon` 增加完成回调。游戏完成模型缩放和位置对齐后，回调通过 `aolaWxBackpackTarget(sourceId)` 读取启用的背包规则。它用原生 `PetIconConfig.getPetMovieHDScale` 计算目标比例除以源比例，并把结果乘到模型包装对象的两个轴上。外层详情容器和模型的平移保持游戏原值，同一挂载只执行一次。未配置映射时，查询返回 `0`。[宿主查询](../src/optimization/engine/desktop/src/aola_host.rs) · [背包补丁](../src/tools/swf-patches/WxBackpackPatch.java)

展示皮肤映射接入后，模型加载仍由 `afterOtherOperate` 用原 `viewId` 请求，游戏按原 ID 应用高清比例。补偿仍在挂载结束后执行一次。

比例补偿依据加载完成时的规则快照。网络层回退到源素材时，规则仍可能命中，加载回调可能按目标比例缩放回退素材。

### 本地验收

| 项目 | 观测 |
| --- | --- |
| 头像与展示皮肤 | Core 204 项、桌面 131 项、前端 182 项通过，12 项按原套件标记忽略。两版背包成品通过字节码回读和 Ruffle 离线回归，覆盖海报优先级、皮肤表确认、原版回退、刷新与关闭、语音路由和高清比例。新旧官方头像样本核对了 `SymbolClass` 和 ABC 的类名一致性。[前端测试](../build/morph-visual-frontend-combined-test.log) · [供应版](../build/mypro-backpack-morph/visual-v3-test-supplied/runner.log) · [归档版](../build/mypro-backpack-morph/visual-v3-test-archived/runner.log) |
| 背包高清缩放 | 运行包内的两版 SWF 均在 Ruffle 离线测试中加载了游戏原生比例函数。129 项桌面测试通过。覆盖完整的 0.3 和 0.4 分组、普通与高清互换、跨组替换、重复回调、重新挂载及无映射。逐例核对了双轴缩放、模型尺寸、非零位置偏移和全局锚点。[供应版日志](../build/morph-hd-tests/package-supplied/runner.log) · [归档版日志](../build/morph-hd-tests/package-archived/runner.log) · [远端源码](https://github.com/weixinzqwq/ruf/commit/4b0f6bf761e6124bafaf18517b5cf2e17f5f9486) |
| Cookie 回归 | 注入适用于源、目标和版本目录的 `.100bt.com` 模拟登录 Cookie，验证目录捕获、替换命中、磁盘复用、关闭恢复和事件上报。本地代理确认目标冷请求没有 `Cookie` 请求头，收到的 SWF 可落盘。前端通过 181 项，桌面通过 128 项，SWF 通过 97 项。[前端测试日志](../build/morph-cookie-frontend-test.log) · [远端源码提交](https://github.com/weixinzqwq/ruf/commit/4bceca222b84b254e93d800331f28d8d96af32ef) |
| Rust 回归 | Core 204 项、桌面 128 项、前端 180 项、SWF 97 项通过。Core 和前端分别有 4 项和 8 项按套件标记忽略。6 个本机回环用例在沙箱里超时，单独在沙箱外重跑的 9 个 TCP 用例均通过。离线 navigator 用例覆盖无目录时回退、目标官方缓存改写、成品读盘及关闭规则后返回原件。 |
| 500 条规则保存和恢复 | 用当前 Rust 宿主命令离线测得两次保存与一次恢复的接受响应为 0.162、1.255、1.141 ms。后台持久化到读回新修订为 319.414、299.914、325.213 ms，包含磁盘同步、后台线程及轮询等待。战中恢复后，冻结的 500 条战斗映射在退场才清空。 |
| 实收分片和 AVM2 | 四片 6044 背包与三片 6044 朝向 1 战斗素材均改写为 5336。离线 Ruffle 用游戏的位图配置解析器读出两种配置，确认所有配置中的帧类均可找到，并实例化了有尺寸的位图。七片共 264 个其他 Tag 逐字节一致。[AVM2 回归](../build/morph-transform-check/runtime/runner.log) |
| 解压和改写 | 四片 6044 原始 FWS 背包素材的独立改写为 0.078–0.224 ms；三片 6044 朝向 1 素材含任务调度为 0.308–0.347 ms。另一个真实样本 5336 朝向 2 的 ZWS 首片冷处理约 375 ms，超过单片 5 ms。 |
| 原生模型域 | 两版背包 SWF 均通过实际补丁字节码和 Ruffle 离线检验，覆盖修订变化、重复修订、恢复及宿主暂时不报修订后的恢复。战斗主体和头像两个原生方法与基线字节码一致。 |

仍需在已登录会话里验收 5336 映射到 6044 的己方实收、连续切换 20 次、关开背包、五只亚比的私有内存与显存峰值，以及恢复官方前后连续两场的显示。分片失败按单个 HTTP 请求退回官方资源，同一组素材存在分片部分成功的情况。

## 历史分片方案

以下记录对应 2026-11-25 的 AS3 预取版本。当时战斗预取 15 秒，背包整队列 20 秒。该版本的分片修复给战斗每片 15 秒、背包每片 20 秒。准备完成后，游戏在下次展示时重新检查并选择。

## 5336 映射到 6044 的分片回退

在双窗初版的 PID 120684 中，战斗和背包都载入了对应的形态补丁。规则在 23:25:34 保存为启用，随后在 23:26:05、23:27:20 和 23:29:28 开战。界面上的两条「5336 → 6044」说明源键已命中。该版只向宿主传一个就绪布尔值，没有记录分片进度、失败原因或 HTTP 结果。本地游戏图鉴将 6044 登记为「万澜梦星海-银河」，可穿戴种族列表包含 5336。[初版启动日志](../dist/aola-mypro-window-20261125/aola-data/diagnostics/startup-1795620179934-120684.jsonl)

| 显示入口 | 原因与修复 |
| --- | --- |
| 己方战斗主体 | 官方 `FightResConfig` 将 6044 的每个朝向拆为三片。`PetAssetsLoader` 加载主片；`PreloadListManager.preloadComplementaryMovieFile` 按游戏原宠 ID 补其余两片。初版在替换时只对目标预取第 0 片，完整性检查又要求所有帧已就绪。修复后冷启动按所需朝向为目标取齐三片；有主配置但缺帧时也会补取目标的后两片。`93dab9a4` 中的 `MyProBattleModel.as` |
| 背包大图 | 本地保存的 6044 四份背包素材合计 37,159,371 字节。初版串行下载且四片共用 20 秒，期间查看未映射亚比会取消任务并进入 30 秒冷却。修复后按单片计时，查看无规则亚比时允许已开始的有效目标继续准备，仍校验游戏会话、素材域与规则。原进程没有记录哪一次触发了超时或取消。`93dab9a4` 中的 `MyProBackpackMorph.as` |

使用[分片修复包](../dist/aola-mypro-model-parts-20261125/run-game.cmd)后，在「形态 → 最近的素材 ID」可以看到缺资料、缺配置、缺帧图、类型错误、分片加载失败或超时；分片进度是本次请求队列中的序号。看到「已返回，下次展示重新检查」后，再打开背包详情或下一次换上该亚比。`startup-时间-PID.jsonl` 里 `model-display` 是本次显示的选择，`model-preload` 是后台分片结果。

离线验证使用本机存档的 6044 素材。战斗正面配置引用 175 个不同位图类，三片分别提供 60、58、57 个；仅主片入域时选择 5336，三片入域后选择 6044。己方背面的用例验证了 `6044_2_0`、`_2_1`、`_2_2` 的请求和完整后的选择；当前线上背面文件仍待实战确认。背包用真实四片和游戏的命名、配置解析器验证 50 帧，每片人为延后 6.5 秒，中途查看无规则的 5337，最终仍完成 4/4 并选中 6044。[真实战斗正面](../build/mypro-6044-battle/real/tests/swfs/real_parts_6044/output.txt) · [背面请求夹具](../build/mypro-6044-battle/runtime-final/runner.log) · [真实背包四片](../build/mypro-backpack-6044/real-test3/runner.log)

成品另用本地测试影片跑通了显示调用、功能窗中文提示和同一 PID 的日志，覆盖缺帧、加载、超时、全部返回、选用目标和旧五参数接口。此次发布仅从旧包复制了形态规则文件，保留当时修订 7 的两条规则及关闭状态。要实测需在「形态」勾选「启用形态规则」并保存。[PID 88448 验收记录](../build/mypro-display-6044/model-reason-40ghbn5r/acceptance.json)

## 独立窗口实测

最终包在 Windows 单屏、系统 DPI 120 下运行本地影片。PID 140132 启动时只显示播放器主窗，客户区 1200×745，其中原生工具栏 45 像素、游戏区 1200×700。点击按钮后出现 850×725 的独立工具窗。移动工具窗、最小化、点 ×、再从主窗按钮或 F8 调出，游戏视口的物理位置和尺寸一致。最小化和点 × 后各观测了一个完整五秒区间，游戏分别以 60.04、59.98 逻辑 FPS 继续推进。八次采样均为同一影片代数。暂停／继续、中文输入、刷新工具页和防止旧页面操作新会话也通过。[验收数据](evidence/mypro-tools-20261125/offline-acceptance.json)

PID 59964 使用两个可区分的本地示例素材，从游戏子窗读取到「官方红色 → 目标 29 蓝色 → 缺失目标 87 回退红色 → 目标 29 蓝色 → 恢复官方红色」。采样点每次都属于当前进程的游戏窗口。真实亚比的显示与服务器素材可达性要在游戏中确认。[最终功能窗截图](evidence/mypro-tools-20261125/morph-panel.png)

性能采集结束后，可用本包的 [measure-game-close.ps1](../dist/aola-mypro-window-20261125/measure-game-close.ps1) 退出并写入同 PID 的最终性能记录。已验证功能窗置前时仍会关闭正确的游戏进程。[双窗关窗验收](游戏关闭耗时.md#独立功能窗的关窗入口)

另在 1200×700 下交错执行同一段 100 帧固定发光影片，每种模式两次。六轮均重绘 3,800 个缓存表面，执行 5,500 次融合发光、7,700 次模糊和 1,700 次直接写回；六轮的战中 GC 追赶开关均开启。旧包按原离线方法直接播放同一影片，新包两组都使用真实游戏宿主。两次耗时有波动，这组六次样本不能给出实战帧率或稳定的窗口开销。

| 运行模式 | 新建临时纹理／轮 | 两次累计渲染调用耗时 |
| --- | ---: | --- |
| 发光复用旧包 | 10,762 | 9.86、9.55 秒 |
| 双窗包，功能窗未打开 | 10,760 | 11.60、8.74 秒 |
| 双窗包，功能窗打开 | 10,760 | 10.44、9.31 秒 |

## 抓包日志与对战助手

### 精简封包日志

当前 `dist/aola-wx` 的 `aola-data/logs/aola-recv-*.jsonl` 每行包含秒级本地时间 `timeLocal`（`YYYY-MM-DDTHH:MM:SS`）和收发方向 `direction`。有值时写入 `cmd`、`extensionId`、`type` 和 `param`。登录消息的 `param` 固定显示 `<登录帧已脱敏>`。`honorMsgDispatch` 与 `MA240628_talk` 由 `IGNORED_LOG_CMDS` 控制，收发时均跳过落盘。[封包日志实现](../src/optimization/engine/desktop/src/wx_features/packet_log.rs)

战况检查点继续保存在独立的 `aola-audit-*.jsonl`。`observedRows` 和检查点的 `observedRow` 按可写日志的消息计数。正常收尾且无写入错误时，`observedRows` 的增量仍等于 `writtenRows` 加上 `droppedLogRows` 的增量。桌面回归覆盖字段白名单、秒级时间和登录脱敏，并实读 JSONL 核对过滤结果与连续战况检查点。[落盘及战况回归](../src/optimization/engine/desktop/src/wx_features/network.rs)

### 历史抓包与验收

使用[双槽 PVE 修复包](../dist/aola-ruf-pve-dual-20261126/run-game.cmd)，在「功能面板 → 抓包日志」勾选「保留日志」，等页面显示文件名后再开始战斗。面板按新到旧分页，勾选「仅看可导出发送记录」可以选中一条已观察的记录并导出文本。JSONL 保存在本包的 `aola-data/logs/aola-recv-*.jsonl`。可以隐藏工具窗，继续对战，最后用[包内关窗脚本](../dist/aola-ruf-pve-dual-20261126/measure-game-close.ps1)正常退出。

| 环节 | 处理和验收 |
| --- | --- |
| 连接和收发 | `core/src/socket_tap.rs` 复用观察回调模式，`frontend-utils/src/backends/navigator.rs` 只上报成功读写的部分。队列最多 2,048 个事件、8 MiB 数据。容量为 1 的本机 TCP 夹具验证队满时原连接完整双向收发，并按字节偏移识别缺口。后台跟踪连接和其剩余队列项的寿命，即使关连接的通知丢失，也能在最后一段已接受的数据处理后释放该连接。 |
| 分帧与日志 | `desktop/src/wx_features/network.rs` 按会话、连接和方向处理片段。失去边界的方向停止解码，新连接重新开始。默认只保留有界摘要，勾选保留后后台分批落盘。JSONL 沿用原登录器的时间、方向、进程、连接、帧长、命令与解码参数字段。登录只留脱敏摘要，普通包不保存原始十六进制字节。 |
| 敌方属性与配置 | `battle_state.rs` 用连接登录时识别的角色与参战者归属确定对手，按 UQI、槽位合并换宠和增量。属性展示与配置图标见[敌方阵容六列布局](#敌方阵容六列布局)。切换会话清空旧阵容。 |
| 本地素材 | 播放器内嵌 371 张原对战助手 PNG 和 32,651 个配置名称。工具页只接受固定本地资源路径，未收录的图标显示物品 ID。离线 Edge 已验证样例宠物、装备的图片解码与名称显示。 |

历史回放使用原对战助手的两份已解码接收记录，共 26 条、4 场单人 PVP。样本缺少连接角色字段，使用原验证器给定的己方身份。按每场每只敌宠计，24 只次都有六维、HP、技能 PP 和 CD，样本 CD 均为 0。有正物品 ID 的覆盖为装备 16、魂卡 9、魂器 8、晶钥 12 只次。另用合成 PVE 和 PVP 测过非零 CD、换位、空槽、身份未知与会话切换。离线面板回归可运行 `python src/tools/test_wx_tools_panel.py`。

首次实机测试包的 release 桌面套件 115 项全部通过，覆盖已解码收发、日志落盘和断线通知丢失后的连接释放。另在 Edge 验证了上一会话的迟到响应不会覆盖当前界面。用测试包 EXE 播放本地影片，实测能从播放器打开独立工具窗、正常关窗并写出最终性能采样，采样中战中 GC 配置已开启。

### PID 34988 单场 PVE 换宠验收

原测试包记录了 1 次入场、1 次退场和 12 次完成呈现的换宠。抓包有 12 条换宠通知（`2413`，己方 2 次、敌方 10 次）和 19 条带战况的结算通知（`2423`）。原版面板两种都未处理，即使此前已识别对手，换宠也可能要等后续技能消息才刷新。留存文件从战中第一回合操作之前开始有数据，未收录 `2303/2304/2401` 开场通知。开启保留之前，后台仍在处理收发，因此单凭该文件无法还原当时屏幕上的每一次刷新。[同 PID 抓包](../dist/aola-ruf-battle-tools-20261126/aola-data/logs/aola-recv-20261126-105454-919647100-34988.jsonl)

| 抓包行 | 敌方在场亚比 | 当前／最大 HP | 技能与配置核对 |
| --- | --- | --- | --- |
| 87 → 89 | 拉莱耶（5379）→ 愚者（5552） | 0／182076 → 184038／184038 | 换出前「虚空疾影」PP 4/6、CD 0；换入后「湮星引潮」PP 6/6、CD 0。四件装备从 21331、21339、21327、21335 换为 24195、24203、24191、24199，晶钥由 17 换为 13。 |
| 149 → 152 → 154 | 阿比斯（5512）首次上场、用技、结算 | 190266／190266 → 189315／190266 | 「支配逻辑」上场时 PP 2/2、CD 0，用技后 PP 1/2、CD 1，结算后这两个值维持。 |
| 379 → 380 | 阿比斯（5512）换回后紧接结算 | 34436／190266 → 10706／190266 | 两包相隔 35 毫秒。「支配逻辑」PP 维持 1/2，CD 从 1 降到 0，四件装备一致。到第 398 行才再次收到带该结果的 `2411`，已过去 8.813 秒。 |
| 421 → 422 | 战斗结束 | — | 同在 10:57:52.333 收到 `2404`、`2309`。本进程只打了一场，无法实测下一场的阵容。 |

同一 Socket 共留存 450 条记录，其中 417 条接收、33 条发送，全部解码成功。旧包只在面板显示旁路队列、失同步和日志丢行计数，缺少本次关窗时的持久记录，无法判定采集全程零丢失。脚本记录窗口在 12.591 秒后消失，进程在 12.735 秒后退出；最终采样与关窗记录的 PID 和时间戳吻合。[关窗记录](../dist/aola-ruf-battle-tools-20261126/aola-data/diagnostics/close-timing-1795661892182-34988-f58a3f2d960947e68adaa78860a4582d.json)

修复包从该场第 37 行首次同时提供己方和唯一敌方的有效在场宠物时识别战局。换宠先按实例保存换下亚比的最终状态，再更新新宠及其槽位。用真实收包顺序回放，71 条带敌方快照的消息均与面板数据一致，覆盖六只敌宠的 HP、技能 PP/CD、装备、魂卡、魂器和晶钥。10 条敌方换宠消息中的旧宠均正确退出当前槽位。在同一次会话的实际面板页面离线回放第 87、89、379、380、421、422 行，已核实属性、配置和退场清屏。另用离线连续战局验证下一场只显示新阵容。

修复包勾选保留后，会在同目录新增时间和 PID 后缀相同的 `aola-audit-*.jsonl`。首行记录开启时已有的战况，战斗记录中的 `applied` 表示该消息是否被面板采用。正常收尾的 `end` 行记录写盘结果。可将首尾的 `observedRows` 差值，与实际抓包行数及 `droppedLogRows` 增量核对；当 `writeError` 为空时，`writtenRows` 应等于实际抓包行数。`droppedChunks`、`gaps` 增量分别表示本地采集队列丢弃和连接处理发现的缺口；还应确认开始、结束时 `disabledDirections` 均为 0。`evictedUiRows` 只统计面板为腾出空间移出的旧行。复测连续两场时，两场共用一次保留，第二场结束后再关窗，可同时核对退场清空和下一场入场。

修复包的桌面回归 119 项通过，包含失步、关窗排空、写盘失败后重开和阻止旧连接恢复阵容。本机 TCP 回环验证了观察队列打满后游戏收发仍正常。在隔离的本地影片中实际打开新 EXE 的独立功能窗、勾选保留并正常关窗，抓包与审计文件的后缀和 PID 一致，首尾计数、实际行数和最终性能采样均已核实。该次打包验证使用本地影片，真实对战的完整性计数待新包复测。

### PID 129828 连续两场 PVE 验收

同一次日志保留覆盖两次入场、两次退场及六次己方换宠。第一场面对一只木人桩，第二场由同一个玩家占己方 0、1 槽，对面 10、11 槽各有一只独立的木人桩。第一场退场（第 258 行）和第二场开始（第 325 行）敌方列表均为空。第二场两个敌方实例及归属都与第一场不同。第 326 行的新木桩从满血、满 PP 开始，没有继承第一场的残局。[原始收发](../dist/aola-ruf-pve-state-20261126/aola-data/logs/aola-recv-20261126-120103-913292200-129828.jsonl) · [当场面板状态审计](../dist/aola-ruf-pve-state-20261126/aola-data/logs/aola-audit-20261126-120103-913292200-129828.jsonl)

| 核对点 | 实机日志 | 修复后回放 |
| --- | --- | --- |
| 第一场，单敌 | 31 次带敌方槽值的更新均在同条审计中吻合。第 207 行己方换宠时，敌方 HP 为 15,728,501，「余烬之伪印」PP 91/99。第 249 行为 15,264,732、88/99 | 31 次均吻合 |
| 第二场，两个敌槽 | 第 327 行第二个 NPC 加入后，状态处理器遇到第三个归属方，整队敌宠变为空。17 条带敌方数据的消息共有 21 个槽值，只显示了第 326 行的第一个 | 分别保存两份预备名册，第 330 行明确给出 PVE、己方双槽和两个敌方归属，距第 327 行约 104 毫秒。确认后同时显示两槽，HP 分别为 16,015,727 和 16,020,690 |
| 第二场，换宠随后 | 两次都是己方换宠（第 384、418 行），审计均没有敌宠。原包第 419 行只扣了 10 槽的 PP，第 420 行再扣 11 槽 | 第 419 行两槽分别为 97/99、98/99，第 420 行均为 97/99。到第 460 行，10 槽 HP 15,939,686，11 槽 HP 15,790,061，「余烬之伪印」均为 96/99 |

本次两场敌方技能 CD 均为 0。敌方装备明确为空，晶钥明确发了两个空槽，魂卡、魂器未下发。本包没有敌方主动换宠或非零 CD 的现场样本，前一场 PID 34988 的回放覆盖了这两项。审计时间是后台处理消息的时刻；可见的战况页按 2.2 秒间隔轮询，实机原日志没有屏幕刷新时间戳。

本次保留共收到 464 条、发出 53 条，517 条全部解码。审计首尾 `observedRows` 从 487 到 1004，差值与 `writtenRows` 和抓包文件实际行数均为 517。采集队列丢弃、失同步、日志丢行均为 0，首尾均无停用的解码方向，写盘成功。492 条被移出的旧记录来自面板的滚动列表。关窗到最终采样为 65 毫秒，脚本观测窗口消失用时 12.806 秒，进程退出用时 12.895 秒。[同 PID 关窗记录](../dist/aola-ruf-pve-state-20261126/aola-data/diagnostics/close-timing-1795665857565-129828-63b760d37d444fd6afd8f332f8e55b48.json)

双槽修复只在开场消息能够确认同一玩家的两个槽与两个不同的 NPC 对手时合并展示，按归属和实例分别处理增量。回放本次两场，第一场 31 次敌方槽值均当包吻合。第二场 21 次中，1 次预备值等待正式开场确认，其余 20 次均当包吻合。实际面板页面的离线回放分别核对了两张同名亚比卡片的 HP、PP 和四类配置，也核对了两次退场后的空列表。配置页按服务器给出的空状态显示「空」，避免把空槽编号 0 显示成物品。用 PID 34988 的日志另行对照，前一版和本版的 82 个战况快照一致，覆盖敌方换宠、非零 CD 和不同配置。后续[双槽实机验收](#pid-110416-双槽实机验收)已逐包核对两只木人桩的 HP 和 PP。

新包通过 122 项桌面回归和本机 TCP 回环测试。用成品 EXE 打开隔离的本地影片，实测功能面板勾选保留日志后，正常关窗写出了同 PID 的抓包、审计首尾和最终性能采样。

双槽包首次复测（PID 19872）的 30 条性能采样记录了 1 次入场、1 次退场和 2 次完成呈现的换宠。关窗后 52 毫秒写出最终采样，进程退出用时 4.223 秒。该次没有保存抓包和审计，无法作为槽位或完整性的实机证据。[关窗记录](../dist/aola-ruf-pve-dual-20261126/aola-data/diagnostics/close-timing-1795666881670-19872-fee4fa4af21d477496030992084d9b6e.json)

开战前可在原包目录运行 `./measure-game-close.ps1 -Check`，它会核对正在运行的游戏进程，保留游戏窗口。`packetCapture.status` 为 `awaiting-end` 表示本次录制已建立配对文件，`packetBytes` 是当前已写入的抓包字节数；`not-found` 表示没有本进程的录制。关窗后的 `recorded` 表示完整段中的实际文件行数与计数吻合，`empty` 表示该段没有写入包。多段录制按文件列出，可按开战和退场时间检查覆盖范围。

## 对应指南的交付范围

| 指南阶段 | 当前交付 |
| --- | --- |
| P0／P1 基线与宿主 | 播放器内嵌原生游戏子窗，独立顶层功能窗、有焦点的工具栏按钮、暂停／恢复、页代数与会话隔离、F8、同包纯播放器 |
| P2 只读记录 | 记录资源请求、已识别面板调用及战斗与背包事件；有分页、缺口提示和本地导出／只读导入。没有已验证来源的战斗数据不填充 |
| P3 亚比形态 | 背包大图、普通战斗主体和战斗头像接入真实显示函数。保留海报字段，供旧规则往返 |
| 指南其余功能 | 工坊演练、阵容应用、背包海报、主题和固定面板入口见 [T4](#t4-工坊阵容和外观)。活动目录、H5／Spine 和 FSR 属后续功能 |


## action6592 背身部件与双页组装

2026-12-09 在 `build/spine-backview/6592/` 生成 5512 离线结构样包。正面沿用源动画，背面在原有 root 上镜像，保留 267 根骨骼、64 个加权网格及原始骨骼索引。待机图按每模型单位 1 px 生成，原点位于图中 (102, 193)，图像大小为 198 × 195。逐槽报告给出像素外框、独立覆盖面积和遮挡后的可见面积。未激活的特效槽面积为 0。[部件报告](../build/spine-backview/6592/parts_report.json) · [待机结构对照](../build/spine-backview/6592/structural_preview.png)

源动画 3 的 0.1667 秒和 0.2333 秒分别切换至官方 `texiao/dz/dz0003`、`dz0004`，两图均为 214 × 212。眼睛在 `nsk_30`，鼻口画在脸底 `nsk_91`。背面初稿隐藏这两个槽和胸前红饰 `nsk_41/42/43`，当时胸衣沿用正面画法。15 组分类和 10 个候选的实际图集名、原图尺寸与重绘部位均列在配方中。[配方](../src/tools/spine-backview/recipe_6592.json) · [头部与衣装图册](../build/spine-backview/6592/contact_head_torso.png) · [源动作参照](../build/spine-backview/6592/source_action_frames.png)

从仓库根目录运行以下命令，需要 Python、Pillow、NumPy 和 SciPy。

```powershell
$src6592 = 'D:\game\aoqi_test\models\action6592'
$tools6592 = 'src/tools/spine-backview'
$out6592 = 'build/spine-backview/6592'
python "$tools6592/inspect_parts.py" --src $src6592 --out $out6592
python "$tools6592/prepare_repaints.py"
python "$tools6592/build_backview_spine.py" --src $src6592 --recipe "$tools6592/recipe_6592.json" --out "$out6592/fight-5512/pet5512" --stem pet5512 --preview "$out6592/final_preview.png"
python "$tools6592/build_backview_spine.py" --src $src6592 --recipe "$tools6592/recipe_6592.json" --out "$out6592/fight-5512/pet5547" --stem pet5547
python "$tools6592/test_backview_pipeline.py"
```

重绘模板位于 `extracted/`。将同原尺寸的重绘 PNG 填入 `replace_slots`，其路径相对配方文件解析，例如 `"nsk_112": "paint/nsk1_112.png"`。启用脸底替换时，将 `nsk_91` 从 `hide_slots` 移出。编译器保留原网格、UV、绑定和裁边信息，复制附件并显式设置 `path` 指向第二页，用附件时间线保留技能中途隐藏和恢复的时机。空替换表生成单页模型。动作后缀共用一张映射表，按两个朝向展开；0–15 中的复用项属于原型映射。

原生 `asset.rs` 按 setup 索引读 offsets，把移动项放进绝对目标位置，再以原顺序回填余项。工具对每个源关键帧独立解码，在未改变特效槽位置的前提下按背身层排序，层内保留该帧的相对顺序。动作 2 的 0.0333 秒含 17 个移动项，背身层级优先，近臂组中的 `nsk_110` 和 `nsk_111` 仍会换序。动作 4 的 6.3 秒复位到背身层序，该帧已无可见附件。

验收时 8 项 Python 测试通过，结构包 JSON 为 2,842,040 字节。使用已有 Release 核心库调用 `decode_spine`，单页结构包与装入全部 10 个候选模板的双页测试包均解码成功。对两包各取 10 个时刻，与仓库 `asset.rs`、`pose.rs` 实际解析、求姿所得槽序和顶点逐项对照，槽序完全一致，最大坐标偏差小于 0.00006 模型单位。本轮验收范围为离线资产、解码和求姿。软件渲染器适用默认皮肤、普通继承及 region/mesh；本模型无 IK、路径约束或 FFD 时间线。

### 第二阶段重绘与部署

上背 `nsk_112`、腰带 `nsk_113`、金发 `nsk_146` 和后脑 `nsk_91` 使用第二页重绘，各自保留模板的逐像素透明度。深底检查中，四片的半透明边缘和透明区均无白底残色。背身隐藏眼睛、胸前红饰及叠在肩背和腰带上的三处金饰，最终隐藏槽为 `30/41/42/43/52/54/55`。后脑位于金发下层，沿用第一阶段的背身绘制顺序。[部件深底对照](../build/spine-backview/6592/repainted_check.png) · [待机与接缝放大](../build/spine-backview/6592/final_preview.png) · [受击、技能与必杀](../build/spine-backview/6592/final_preview_actions.png)

两份暂存包均通过 11 项 Python 测试。Release 核心库成功解码两页，验证程序直接编译仓库的私有求姿模块，检查了三角索引和有限顶点。待机 0.00 秒、受击 0.10 秒、技能 0.50 秒、必杀 0.10 秒的背身批次数（第一页 / 第二页）依次为 6/3、4/3、7/3、6/3。正面四帧均只使用第一页。每套 JSON 为 2,854,172 字节，图集描述为 15,401 字节，两个 PNG 分别为 1,461,442 和 10,937 字节。[原生验收日志](../build/spine-backview/6592/release_check.log)

已验证的八个文件已从 `build/spine-backview/6592/fight-5512/{pet5512,pet5547}/` 复制部署至 `dist/aola-wx/aola-data/h5-spine-cache/fight-5512/{pet5512,pet5547}/`，并在运行包目标目录完成 Release 原生双页解码与求姿回读验收。如需重新部署并复验，可运行以下 PowerShell：

```powershell
$stage = 'build/spine-backview/6592'
$cache = 'dist/aola-wx/aola-data/h5-spine-cache/fight-5512'
foreach ($stem in 'pet5512', 'pet5547') {
    foreach ($suffix in '.png', '_back.png', '.atlas', '.json') {
        $name = "$stem$suffix"
        Copy-Item -LiteralPath "$stage/fight-5512/$stem/$name" -Destination "$cache/$stem/$name" -ErrorAction Stop
    }
    $env:ACTION6592_BUNDLE = "$cache/$stem/$stem.json"
    try {
        python src/tools/spine-backview/test_backview_pipeline.py
        if ($LASTEXITCODE) { throw "Python checks failed for $stem" }
        & "$stage/release_check.exe" $env:ACTION6592_BUNDLE
        if ($LASTEXITCODE) { throw "Release checks failed for $stem" }
    } finally {
        Remove-Item Env:ACTION6592_BUNDLE
    }
}
```

### Plan A 单页原画侧背

Plan A 使用 action6592 原图，双侧共用一张 PNG。`1_*` 完整沿用源动画。`2_*` 镜像原有 root，并在每个绘制顺序关键帧把裙摆、袖带、浮球及其光效排在胸衣、脸底和眼睛后。原作的表情、发饰、动作换图以及必杀消失时机均保留。两侧继续用后缀 1、2、4、11 分别绑定源动作 1 待机、2 受击、3 技能、4 必杀。`side_transform` 可按侧设置原点等比缩放及镜像后的水平、垂直位移，当前取 1、0、0，保留原站位。[Plan A 配方](../src/tools/spine-backview/recipe_6592_plan_a.json) · [双侧待机](../build/spine-backview/6592/plan_a_preview.png) · [双侧动作](../build/spine-backview/6592/plan_a_preview_actions.png)

`plan_a/fight-5512/` 和 `fight-5512/` 分别暂存 Plan A 和 Plan B，各含 `pet5512`、`pet5547`。从仓库根目录运行以下命令选择 Plan A，恢复双页重绘版时将参数改为 `plan-b`。脚本先检查两套源文件，再安装到 WX 战斗缓存。切回单页时清理两个模型各自的 `_back.png`。[切换脚本](../src/tools/spine-backview/switch_5512_mode.ps1)

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\src\tools\spine-backview\switch_5512_mode.ps1 -Mode plan-a
```

两份 Plan A JSON 各 2,828,093 字节。Release 检查器对每套解码一页，并在两个朝向各验证四个动作的顶点、三角索引和非空绘制批次。Python 13 项通过，覆盖已有 11 项及新增的原画槽序、按侧变换。已由宿主机将 Release 播放器部署为 `dist/aola-wx/aola-native-test.exe`，同步更新 `run-game.cmd`、`run-120fps.cmd`、`run-120fps-no-jit.cmd` 与 `run-player-only.cmd` 的默认值，并通过 `switch_5512_mode.ps1 -Mode plan-a` 将 Plan A 安装到 `dist/aola-wx/aola-data/h5-spine-cache/fight-5512/`（自动清理旧 `_back.png`），目标目录两份文件均已通过 `plan_a_release_check.exe` 原生回读验收，待登录实机体验。[原生检查记录](../build/spine-backview/6592/plan_a_release_check.log) · [Release 播放器](../build/optimization-target/release/ruffle_desktop.exe)

12 月 9 日部署的四个启动脚本写入了以下值。脚本显式设置的预算优先于引擎默认值，12 月 10 日构建的启动脚本更新由宿主机完成。

```bat
if not defined AOLA_SPINE_MAX_TEX_DIM set "AOLA_SPINE_MAX_TEX_DIM=4096"
if not defined AOLA_SPINE_GPU_BUDGET_MIB set "AOLA_SPINE_GPU_BUDGET_MIB=512"
if not defined AOLA_SPINE_CPU_PENDING_BUDGET_MIB set "AOLA_SPINE_CPU_PENDING_BUDGET_MIB=256"
```

### Plan A 完整场景与高清回填

`build_scene_battle_spine.py` 将 `peticon6592` 的 55 个场景槽位（金龙、三折屏风、水波与飞燕）与 87 根新骨骼合并进 `action6592`（共 355 根骨骼、196 个槽位）。两者在 `all` 骨骼下共享完全一致的局部坐标系和 2.667 秒待机周期；脚本创建静态同级锚点 `scene_all` 挂接景物，使受击击退（动作 2）时场景保持原地稳定。由于 `peticon6592.png`（`4048 × 3106`）已作为第二页 `<stem>_scene.png` 加载且 131 个人物网格的 UV 误差为 `0.000000`，人物本体拆件同步改指第二页 `nsk_*` 区域获得约 2.8× 清晰度提升。默认 `--fit-mode full-scene` 在 `1_0`／`2_0` 保留完整场景，使 `registration::pose_bounds` 按完整场景外框（`313.9 × 323.7`、`314.9 × 323.7`）缩放进战斗站位框，与官方 `5507` 保持一致（如需人物满框溢出可改传 `--fit-mode character-only`）；普攻期间场景按透明度平滑淡出再淡入，必杀在 `0.1667` 秒随人物同步隐藏。[合并脚本](../src/tools/spine-backview/build_scene_battle_spine.py) · [完整场景待机预览](../build/spine-backview/6592/plan_a_scene_preview.png) · [动作与淡出预览](../build/spine-backview/6592/plan_a_scene_preview_actions.png)

两份成品 `pet5512` 与 `pet5547` 各 3,402,702 字节，暂存于 `build/spine-backview/6592/plan_a_scene/fight-5512/`，已通过 `switch_5512_mode.ps1 -Mode plan-a-scene` 部署到 `dist/aola-wx/aola-data/h5-spine-cache/fight-5512/`。目标目录经 Release 检查器完成双页原生解码（`2596×524` + `4048×3106`，约 53.2 MiB 显存）与全部动作求姿回读，最大单批顶点数 2,911、索引数 10,065。可在 `plan-a`（纯人物单页）、`plan-a-scene`（完整场景 + 2.8× 高清）与 `plan-b`（双页重绘背身）之间一键切换。[原生检查日志](../build/spine-backview/6592/plan_a_scene_release_check.log) · [切换脚本](../src/tools/spine-backview/switch_5512_mode.ps1)

## 本地 Spine 模型库

在「播放」开启 H5 原生高清模型，然后在「形态」通过「打开模型目录」进入 `aola-data/models/`。例如，把 5512 的背包目标填为 `aoqi:6592`、战斗目标填为 `aoqi:6592@scene`。刷新模型库后，两栏各自列出可用目标。海报栏继续填写数字或 `/`。

```text
models/aoqi/6592/
  meta.json
  backpack/model.json
  backpack/model.atlas
  backpack/model.png
  battle@scene/model.json
  battle@scene/model.atlas
  battle@scene/model.png
  battle@scene/model-2.png
```

裸引用优先读取对应的 `backpack/` 或 `battle/`。缺少该目录时，使用根 `meta.json` 的 `defaultBackpackVariant` 或 `defaultBattleVariant`。显式 `@scene` 直接选择对应目录。图集引用的所有 PNG 都放在同一层。文件可以保留原名，只要加载器能定位唯一的骨架 JSON 和配对图集。单个 JSON、图集、PNG 的大小上限分别为 8 MiB、512 KiB 和 32 MiB，本地整组上限为 128 MiB。

```json
{"name":"逆时空女皮","defaultBattleVariant":"scene","backpackAnimation":"1","battleScale":1.0}
```

槽位目录也可以放 `meta.json`。同一属性优先使用槽位文件中的值。在每层文件中，`backpackScale`、`battleOffsetX` 等槽位专用字段优先于 `scale`、`offsetX`、`offsetY`。背包依次尝试有效的指定动画、绑定动画和默认动画。默认动画按 `0`、`animation`、`1`、`idle`、其余名称字典序选择。背包围绕中心缩放，战斗围绕底边中点缩放，最后加上目标坐标系的偏移。

以下 PowerShell 示例使用独立的暂存目录。换成实际模型库路径即可安装。重复执行会替换目标槽位内的模型文件，并保留该槽位的 `meta.json`。未指定的根元数据沿用已有值。

```powershell
$tool = 'src/tools/spine-backview/stage_model_library.py'
$library = 'build/model-library-example/models'
python $tool --models-root $library --source aoqi --id 6592 --slot backpack --input D:/game/aoqi_test/models/peticon6592 --name 逆时空女皮
python $tool --models-root $library --source aoqi --id 6592 --slot battle --variant scene --default --input build/spine-backview/6592/plan_a_scene/fight-5512/pet5512
python $tool --models-root $library --source aoqi --id 7600 --slot battle --input D:/game/aoqi_test/models/action7600 --hd-peticon D:/game/aoqi_test/models/peticon7600
```

暂存工具给图集重写页名。高清模式从 peticon 图集匹配 `2_N ↔ jd_N` 和 `nsk1_N ↔ nsk_N`，保留战斗骨架的顶点和时间线。对于奥奇原始四动作骨架，沿用现有 Plan A 的动作对照表和第二侧镜像方法生成 32 个战斗动作。已制作的双侧动作与场景变体直接沿用。

实现入口为 `core/src/wx_observer.rs` 的模型引用和快照、`desktop/src/wx_features/morph.rs` 的规则持久化和发现、`frontend-utils/src/backends/navigator/aola_spine.rs` 的本地加载，以及 `core/src/aola_spine.rs` 的绘制。以上路径均相对于 `src/optimization/engine/`。旧版 v1 文件可直接读取，下一次保存写入 v2。数字与 `aola:数字` 均保存为十进制数字字符串。外部引用只进入原生 Spine 映射，战斗沿用进战时的规则快照。

离线验收使用仓库工具链、锁定依赖和 Release Rust 测试。核心引用测试通过 2 项，核心 Spine 通过 16 项，加载器通过 4 项，桌面形态通过 4 项。另用磁盘缓存中的官方 SWF 样例验证目标改写、缓存读取和恢复原型，1 项通过。Edge 面板回归验证了命名空间规则的保存、非法输入、模型库按钮，以及 800 × 1000 窗口的表格与表单宽度。Python 背身和暂存管线通过 14 项。宿主机已将 Release 播放器部署为 `dist/aola-wx/aola-native-test.exe`，将真实 `aoqi:6592`（`backpack`、`battle@scene`［默认］、`battle@plan-a`、`battle@back`）与 `aoqi:7600`（`backpack`、`battle@hd`［默认，114 个高清附件］、`battle@orig`）共 7 个槽位安装至 `dist/aola-wx/aola-data/models/aoqi/`，并清理了旧的 `h5-spine-cache/{fight-5512,petmovie-5512}` 手工覆写。全部 7 个已安装槽位均通过原生 Release 解码与全动作求姿回读（6592 背包自动命中 `"1"`、7600 背包自动命中 `"animation"`，7600 `@hd` 双页外框 `186.6×200.9` 与 `@orig` 一致），待登录实机核验。[已部署 7 槽原生回读日志](../build/spine-backview/step1_models_check.log)

12 月 10 日新增批量打包并安装 16 个奥奇模型至 `dist/aola-wx/aola-data/models/aoqi/`：`7682`、`7662`、`7614`、`7387`、`7260`、`7212`、`6462`、`7588`、`7381`、`7008`、`6680`、`7108`、`7548` 安装 `backpack` + `battle@hd`（默认，复用 `peticon` 图集页 + 特效图集页，双侧 32 动作、必杀复用 `3`，其中 10 个无损、`7212` 轻度共线化压至 `7.17 MiB`、`7008` 与 `7548` 清理静止默认骨骼轨道并压至 `5.05 MiB`／`5.46 MiB`）；`7530` 安装 `backpack` + `battle@orig`（默认，来自 `models/action7530` 的 Plan A 双侧 32 动作）；`7738` 与 `6617` 安装 `backpack`（无 `Spine_remake` 高清目录且 `models/action*` 为非 Spine 帧表）。30 个槽位全部通过 Release 原生解码与顶点／索引／外框回读。[打包报告](../build/spine-backview/batch_12_pack_report.json) · [22 槽原生回读日志](../build/spine-backview/batch_12_release_check.log) · [7008 回读日志](../build/spine-backview/7008_release_check.log) · [6680／7108／7548 回读日志](../build/spine-backview/batch_3_6680_7108_7548_check.log)

[Release 播放器](../build/optimization-target/release/ruffle_desktop.exe) · [Release 构建](../build/step1-release.log) · [快速编译](../build/step1-fast.log) · [引用解析](../build/step1-core-observer.log) · [核心 Spine](../build/step1-core-spine.log) · [加载器](../build/step1-navigator.log) · [官方 SWF 回归](../build/step1-official-swf.log) · [桌面规则](../build/step1-desktop.log) · [面板](../build/step1-panel.log) · [Python 管线](../build/step1-backview.log)

## 背包自定义海报

在「亚比形态」中启用规则，把原型序号填为要换海报的宠物，把「目标序号（海报）」填为模型引用，加入列表后保存。海报字段仍叫 `spskiId`。`6045` 与 `aola:6045` 均保存为 `6045`，继续使用官方皮肤表。`aoqi:7600` 或 `custom:my_bg` 只从本机模型目录加载；先匹配宠物的 `viewId`，其次匹配其皮肤 ID。原宠物没有官方海报时同样可以显示自定义海报。首次默认打开，同次打开背包期间保留对应映射的按钮状态。

| 模型库中的路径示例 | 海报字段 | 用途 |
| --- | --- | --- |
| `models/aoqi/7600/poster/model.json`、`model.atlas` 及图集 PNG | `aoqi:7600` | 动态海报 |
| `models/aoqi/7600/poster@static.png` | `aoqi:7600@static` | 静态变体 |
| `models/custom/my_bg/poster.jpg` | `custom:my_bg` | 只有海报的模型条目 |

同名槽位依次查找 Spine 目录、模型根目录下的 PNG／JPG／JPEG、槽位目录中的图片。目录中的标准名为 `poster.png`、`poster.jpg` 或 `poster.jpeg`，也可以放一张名称不同的图片。裸引用优先选择裸槽位，缺失时读取根 `meta.json` 的 `defaultPosterVariant`。目录槽的 `meta.json` 或同名图片的 `poster[@变体].meta.json` 可覆盖根设置，例如：

```json
{"posterFit":"contain","posterScale":1,"posterOffsetX":0,"posterOffsetY":0,"posterAnimation":"animation"}
```

默认 `cover` 居中铺满 960 × 560 的海报区域，`contain` 居中显示全图。缩放围绕目标中心，随后应用偏移。动态海报依次尝试有效的指定动作、`0` 和骨架的默认背包动作，后者支持 `animation`、`1` 等。海报独立于「H5 原生高清模型」开关，仍服从环境变量 `AOLA_NO_H5_PET=1` 和渲染后端网格能力。

「导入海报图」可选择 PNG、JPEG 或 WebP。WebView2 将解码后的像素输出为 PNG，宿主检查 PNG 数据、每边 8192 像素和 24 MiB 上限，然后安装并刷新下拉列表。相同引用若已有 Spine 海报，可给新图片指定单独变体。暂存工具同样支持图片和 Spine 目录，例如：

```powershell
python src/tools/spine-backview/stage_model_library.py --models-root <模型库目录> --source aoqi --id 7600 --slot poster --input <Spine目录>
python src/tools/spine-backview/stage_model_library.py --models-root <模型库目录> --source aoqi --id 7600 --slot poster --variant static --input <图片.webp> --poster-fit contain
```

**背包 SWF 改动。** 两份原件的 `SimpleViewController.isHasBg/isOpenHaiBao/needShowBtn/changeLabel/changeBg/clearBg` 与 `PetBigIconDetail.updatePetIcon/afterOtherOperate` 已对照 FFDec 字节码。真正的海报开关在 `PackageControlBar.updateHaiBaoState/tryOpenHaibao/tryCloseHaibao`，布局按钮由 `SimpleViewController.setButtonsState` 控制。补丁由 `src/tools/swf-patches/WxBackpackVisualPatch.java` 注入。外部目标用原按钮发出本地开关事件，`changeBg` 清理原背景后在 `_bg` 挂载透明 Bitmap 并提前返回，跳过官方皮肤背景、入场动画与粒子加载。关闭海报通过原生 `updatePetIcon` 恢复模型；切换和销毁时 `WxBackpackMorph` 移除占位对象并释放 BitmapData。

周更脚本的背包标记包含 `aolaWxCustomPosterTarget`。同一官方版本的旧候选文件缺少该钩子时，常规同步会重新构建背包。

**引擎改动。** 相对于 `src/optimization/engine/`，`core/src/wx_observer.rs` 单独发布外部海报映射；`core/src/aola_h5_pet.rs` 与 `core/src/aola_spine.rs` 用规则版本淘汰过时的海报请求。`core/src/display_object/bitmap.rs` 按实例名绑定海报，`core/src/player.rs` 跟踪位图和缓存祖先以刷新动画。`core/src/aola_spine/{decode,asset,registration}.rs` 让静态图使用单四边形、图集预乘与同一纹理预算。磁盘解析和桌面导入分别位于 `frontend-utils/src/backends/navigator/aola_spine.rs` 与 `desktop/src/wx_features/morph.rs`。

**验收范围。** 工作区以两份 SWF 校验注入位置和差分表重建，以离线 AVM2 探针检查按钮帧、开关事件、模型显隐、占位图挂载与像素释放。Rust 测试覆盖关闭全局 H5 开关时的海报绘制、PNG/JPEG 解码、配准、无 HTTP 客户端的加载、规则优先级和图片安装。Edge 使用模拟 IPC 验证 800 × 1000 工具面板及真实 WebP 转 PNG，桌面 Rust 测试独立验证落盘。宿主机已完成独立回归复测，将 Release 播放器部署为 `dist/aola-wx/aola-native-test.exe`，通过 `sync-weekly-swfs.ps1` 自动重打并发布最新背包周更补丁，同时将真实 `aoqi:7600` 动态 Spine 海报（`poster/` ← `peticon7600_3`）与静态海报（`poster@static.png` ← `peticon7600~20211126.webp`）安装到 `dist/aola-wx/aola-data/models/aoqi/7600/` 并通过 Release 原生解码回读，待登录实机核验构图、声音与切换效果。[周更同步报告](../build/weekly-sync-report.json) · [真实 7600 海报解码回读](../build/spine-backview/step2_posters_check.log)

| 工作区检查 | 结果与记录 |
| --- | --- |
| FFDec 校验原件对应的两份候选、重放差分表 | [双版本构建日志](../build/step2-backpack.log) |
| AVM2 背包回归 | supplied、archived 各 1 项。[supplied](../build/step2-avm2.log) · [archived](../build/step2-archived-avm2.log) |
| Cargo 快速检查 | [check -Fast](../build/step2-check-final.log) |
| Cargo Release 定向回归 | 规则快照 2 项、核心 Spine 17 项、加载器 4 项、桌面形态 5 项、宿主接口 11 项。[快照](../build/step2-verified-observer.log) · [Spine](../build/step2-verified-spine.log) · [加载器](../build/step2-verified-navigator.log) · [形态](../build/step2-default-morph.log) · [宿主](../build/step2-default-host.log) |
| 工具面板与素材暂存 | [Edge 离线面板](../build/step2-panel.log) · [Python 管线 15 项](../build/step2-staging.log) |
| 交付用 Release EXE | [播放器](../build/step2-release/aola-native-test.exe) · [构建日志](../build/step2-release-exe-final.log) · [改动文件清单](../build/step2-project-files.txt) |

当前工作区缺少构建脚本的旧启动脚本模板 `dist/aola-subtree-scripts-test-20261109`。Release EXE 使用 `build.ps1 -Action build -Jobs 6 -UpdateDist <工作区内的 build/step2-release>` 输出到独立目录。

### 奥奇静态海报超分

2026-12-12，`dist/aola-wx/aola-data/models/aoqi` 下共 19 张 `poster@static.png`，均为 960 × 480，其中 9 张含透明或半透明像素。选取 7108、7543、7600，使用 [Real-ESRGAN Windows 便携包](https://github.com/xinntao/Real-ESRGAN/releases/tag/v0.2.5.0) 分别以 `realesrgan-x4plus-anime` 和 `realesrgan-x4plus` 放大 RGB 至 3840 × 1920，再用 Lanczos 缩至 1920 × 960。透明度从原图单独做双线性插值。等比放大沿用已有 `cover` 和 `contain` 布局。

[局部对比](../build/aoqi-poster-sr-20261212/preview/compare-3.png)从左至右为原图插值、动漫模型和通用模型。动漫模型的轮廓更锐利，部分细小花纹会简化。7543 通用模型首次运行出现 `vkQueueSubmit failed -4`，工具仍输出空图，分块改为 120 后重跑成功。[六张样图检查记录](../build/aoqi-poster-sr-20261212/checks.txt)

选用中列动漫模型处理全部 19 张，沿用三张已验证的动漫样图，其余 16 张以 160 像素分块在 Intel Iris Xe 上运行。替换前逐个比对原图和备份。恢复单张时，将 `dist/backups/aoqi-posters-20261212-960x480/<编号>/poster@static.png` 复制回 `dist/aola-wx/aola-data/models/aoqi/<编号>/`。动态海报、动作图集和模型配置未改动。

19 张均保留原 RGB 或 RGBA 类型。逐张对照原图插值后的透明度，缩回原尺寸检查颜色差异和局部异常。安装前后均调用本机 Release 构建的 `decode_static_poster_with_meta` 解码成功。尚未登录游戏检查背包显示。以下文件仅保存在本机。[前后对比](../build/aoqi-poster-sr-20261212/compare.html) · [像素检查](../build/aoqi-poster-sr-20261212/pixels.csv) · [运行包解码记录](../build/aoqi-poster-sr-20261212/installed-check.txt)
