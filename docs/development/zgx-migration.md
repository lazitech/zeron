# 个人功能迁移到 zgx 的计划

> 编写日期：2026-12-14。状态：实施中（见第 5 节）。
>
> 基线：
> - 本地 `main` = `0399f44b`（官方 v0.3.7 + 全部个人功能，旧 GPUI 桌面程序）。
> - 官方 `origin/main` = `83e15135`（v0.3.32-4）。
> - zgx 框架固定在 `zeronsh/zgx@72036e0f`（见 `apps/zgx/Cargo.toml`）。

## 0. 目标、范围与原则

**目标**：把官方之外实现的全部功能在 zgx 版 Zeron 上恢复，然后合并官方最新代码，停用旧的
`crates/ui`（GPUI）程序。

**"无损"的定义**：每项功能都按第 3 节的验收清单对照旧程序检查，包括：

- 行为：交互、快捷键、边界情况；
- 数据：同一份数据给出同样的结果，不破坏已有设置或数据；
- 视觉：截图对照。

不能完全一致的地方必须在本文件中列明，并经用户认可后才算完成。

**原则**

1. **后端照常合并，界面按行为重写。**
   - engine、harness、proto、doc、rpc、theme 在官方仍然存在，个人后端改动通过 Git merge 保留。
   - `crates/ui` 中约 1 万行个人界面代码（GPUI Rust）不能复用，要按行为重写为 Luau（`apps/zgx/ui/`）加少量宿主 Rust（`apps/zgx/src/`）。
   - 与界面无关的纯逻辑（PDF 渲染子进程、ASCII 地球渲染、选项列表解析）尽量原样搬进宿主。
2. **个人改动集中在独立文件。**
   - 新功能放在新的 Luau 模块和新的宿主 `.rs` 文件里。
   - 官方大文件只留最少的接线：`apps/zgx/src/chat.rs` 有 10,540 行，此外还有 `main.rs`、`screens/shell/*.luau`。
   - 这样以后合并官方更新时冲突最少。
3. **能做插件的做插件。**
   - zgx 有正式插件系统（`apps/zgx/docs/plugins.md`），提供侧栏页面、面板标签页、新会话壁纸、后台服务、数据库、网络、外部程序等能力。
   - 插件与官方代码互不冲突。
   - 但插件拿不到个人后端数据（统计、目标状态、Codex workers），也改不了会话记录的渲染，这些只能改 zgx 源码。
4. **旧程序在功能对齐前一直可用。**
   - 迁移在长期分支上进行，日常使用的 `main` 保持 v0.3.7 旧程序，直到第 6 阶段切换。
5. **不碰正式数据。**
   - zgx 开发版默认连官方 staging 服务器，数据放在 `~/.zeron-staging`。
   - 正式数据只有 `--features beta` 或 `ZERON_ZGX_ENV=production` 才会使用（`~/.zeron`，端口 `27654`，见 `apps/zgx/README.md`）。
   - 切换前不得让新版 engine 打开正式的 `~/.zeron`。新版可能迁移数据格式，之后旧程序可能读不了。
   - 对照测试一律使用正式数据的副本。

## 1. 现状盘点

### 1.1 个人界面代码（`crates/ui`，相对 v0.3.7 共 +10,251 / −360 行）

| 功能 | 主要文件（新增行数） |
|---|---|
| 统计仪表盘与热力图 | `statistics.rs`（1456） |
| Codex 选项问题 | `text_choice.rs`（634），`composer.rs` 一部分（751 中的一部分），示例 `text-choice-fixture.rs`（363） |
| Codex workers | `shell/session_lanes/codex_flow.rs`（626），`shell/session_lanes.rs`（340） |
| `/goal` 目标卡片 | `shell/goal_card.rs`（233）及测试（107），`composer.rs` 一部分，示例 `goal-panel-fixture.rs`（386） |
| PDF 预览 | `files/pdf_preview.rs`（650），`pdf_process.rs`（452），`pdf_worker.rs`（288），`media_preview.rs`（84），`files/client.rs`（206），`preview.rs` / `image_preview.rs` |
| ASCII 地球 | `ascii_earth.rs`（594），`ascii_earth_renderer.rs`（198），`assets/earth/`，示例（178） |
| 月球壁纸与全窗口构图 | `settings/wallpaper_library.rs`（485），`settings/appearance.rs`（358），`shell.rs`（620 中的大部分），`new_thread_background_effects.rs`（115），`new_thread_background_mask.rs`，示例（232） |
| 会话 Token 与上下文 | `context_usage.rs`（154），`state.rs`（128），`transcript.rs`（46） |
| 链接点击规则 | `markdown/link_interaction.rs`（77），`inline_code_links.rs`，`render.rs`，`links.rs`，测试（94） |
| 鼠标侧键导航 | `shell.rs` 一部分，`browser/mod.rs`（34），`browser/view.rs` |
| 零散改动 | 见下 |

零散改动：

- `settings/search.rs`（60）：设置搜索收录个人设置项。
- `app_update.rs`：自编译版本不提示更新。
- `appshots.rs`：Wayland 下快捷键标题。
- `build.rs`：尊重 `PKG_CONFIG` 环境变量。
- `pickers.rs`、`session_info.rs`、`account_usage.rs`：小改动。
- 毛玻璃按钮组（`photo_backed` 时的 `glass_overlay`）。

### 1.2 个人后端代码（迁移后照常保留）

- **统计**：
  - `engine/src/usage_stats.rs`（1258）及 `usage_stats/claude_cache.rs`；
  - `native_usage_index.rs`（723）及 `native_usage_index/codex.rs`；
  - `native_token_usage/*`（claude、codex、openclaw、qoder、codebuddy 等）；
  - `proto/src/usage_stats.rs`；
  - RPC `USAGE_STATISTICS`。
- **Pi**：
  - `harness/src/acp/pi_usage.rs`（1063）、`pi_context.rs` / `pi_context.mjs`；
  - `pi/mod.rs` 的上下文桥接。
- **Codex `/goal` 与问题**：
  - `harness/src/codex/goal.rs`、`codex/mod.rs`、`normalize.rs`；
  - `engine/src/sessions.rs` 中的目标路由与 `take_confirmed_steer`；
  - `doc/src/schema.rs` 中的 `goal_snapshot` / `session_usage`；
  - `proto/src/agent.rs` 中的 `GoalSnapshot`、`NativeCommandResult`、`ASYNC_QUESTION_PREFIX`、`Steered.user_message_id`。
- **Codex workers**：
  - `engine/src/codex_flow.rs`、`codex_flow/transcript.rs`；
  - `proto/src/codex_flow.rs`、`codex_flow_command.rs`；
  - RPC `WATCH_CODEX_FLOW_CARDS` / `WATCH_CODEX_FLOW_TRANSCRIPT`。
- **PDF**：
  - `engine/src/workspace_files.rs`（PDF 类型、32 MiB 上限、Unix 下的 64 MiB 缓存）；
  - `proto/src/entities.rs`。
- **其他**：
  - `run_journal.rs` 中带时间戳的日志行；
  - opencode 的会话用量；
  - `theme/src/builtins.rs` 中的 Lunar Graphite。
- **构建与清理脚本**：
  - `scripts/setup-conda-dev.sh`、`bootstrap-conda-rust.sh`；
  - `cleanup-after-build.py` 及其测试；
  - `check-goal-panel-ui.py`、`check-text-choice-ui.py`。

### 1.3 试合并官方最新（`git merge-tree HEAD origin/main`，未改动工作区）

- 官方自 v0.3.7 起有 254 个提交，其中 85 个涉及后端 crate；后端合计 453 个文件，+110,580 / −41,960 行。
  - 包括 `#1645`"删除仓库中全部非指令性注释"，会与个人代码里的注释大量冲突。
- 后端会产生文本冲突的文件约 20 个：
  - `doc/src/{parts,schema,transcript_delta}.rs`；
  - `engine/src/{doc_host,lib,rpc,run_journal,sessions}.rs`；
  - `harness/src/{acp,codex,opencode,pi}/…`；
  - `proto/src/{agent,entities}.rs`、`rpc/src/lib.rs`、`theme/src/builtins.rs`；
  - `apps/zeron/src/main.rs`、`Cargo.toml`、`Cargo.lock`、`.gitignore`。
- `crates/ui` 有 37 个"官方删除、个人修改"冲突。
- Git 的目录重命名检测会把若干个人新文件（PDF、ASCII 地球、统计、目标卡片等）错误地放到 `crates/mobile/src/layout/` 下，合并时必须撤销这些错误放置。

### 1.4 已确认的 zgx 能力

- 宿主（`apps/zgx/src/engine/rpc.rs`）有通用的 `Rpc::call(method, params)` 和 `Rpc::watch(...)`。个人 RPC 只需在宿主加一个 `host.action(...)` 桥接，交给 Luau 调用。
- 主题来自 `zeron_theme::catalog`（`apps/zgx/src/themes.rs`），调色板字段见 `apps/zgx/docs/themes.md`。
- 有壁纸系统：
  - `ui/screens/settings/wallpaper.luau`、`appearance.luau`，含图片选项；
  - 插件可替换 `#new-chat-background`；
  - 有背景模糊（`src/desktop_blur.rs`、`ui/demos/glass.luau`）。
- 框架把鼠标侧键映射为 `PointerButton::Other(4/5)`（`zgx-desktop/src/application.rs`），脚本路由器支持前进和后退（`zgx-script/src/router.rs`）。尚未确认侧键事件能否传到 Luau。
- 框架支持 canvas、shader（`zgx/src/shader_drive.rs`）和 3D 场景（`zgx-script` 的 `scene3d` 特性）。
- 已有的界面：
  - lanes 卡与面板标签页；
  - 上下文用量显示（`chat.rs` 的 `context_usage`）；
  - 原生 `request_user_input` 提问；
  - 图表组件（`chart_fixture.luau`）。
- 没有的：PDF 预览，以及任何个人后端事件（目标状态、累计用量、Codex workers）。
- zgx 是独立的 Cargo 工作区（`apps/zgx/Cargo.lock`），engine 仍在根工作区构建（`cargo build -p zeron --bin zeron-engine`）。框架源码浅克隆约 426 MB。

## 2. 分阶段路线

每个阶段都在分支 `feature/zgx-migration` 上进行。阶段结束时必须：

- 编译通过；
- 相关测试通过；
- 对照截图通过；
- 在本文件第 5 节记录进度。

### 阶段 0：环境与原型验证（只做验证，不写正式功能）

1. 在独立 worktree 中构建 zgx：
   - engine 用根工作区的 `zeron-engine`；
   - zgx 用 Conda 环境内的工具链；
   - 记录构建耗时和磁盘占用；
   - 使用 `~/.zeron` 的副本作为数据目录，绝不使用正式目录。
2. 原型验证以下最没把握的几项，每项写一个最小 Luau 演示：
   - **侧键**：鼠标侧键能否在 Luau 中收到事件。收不到就评估宿主补丁，不改框架。
   - **全窗口毛玻璃**：全窗口背景图之上，侧栏、标题栏、输入框能否共用同一个 16px 背景模糊，且互不重叠。
   - **ASCII 地球**：用宿主 Rust 计算字符网格、Luau 显示，看帧耗时；对比 canvas 或 shader 方案。
   - **图片**：宿主生成的 PNG 字节能否在图片节点中显示（PDF 依赖这一点）。
   - **新事件**：`chat.rs` 能否读出个人新增的 `sessionUsage` / `goalSnapshot` 字段。
3. 产出：一份能力结论表。原型结论如推翻某项的实现方式，先修订本文件再继续。

### 阶段 1：后端合并到官方最新

1. 从 `main` 开分支，按 AGENTS.md 的合并规则合并 `origin/main`：
   - 用 merge，不用 rebase；
   - 冲突逐项按功能意图解决；
   - 不能为通过编译删除个人功能。
2. 本分支接受官方删除 `crates/ui`；撤销误放到 `crates/mobile/src/layout/` 的个人文件。
3. 个人界面代码删除前打标签 `personal-gpui-ui-final`，作为重写时的行为参考。
4. 后端验证：
   - `cargo check --workspace --tests`；
   - `zeron-doc` / `zeron-engine` / `zeron-harness` / `zeron-proto` 的单元测试与集成测试；
   - Pi 上下文 Node 测试；
   - `codex_goals` 集成测试。
5. 此时个人后端已在最新官方代码上运行，但 zgx 界面还看不到个人功能。

### 阶段 2：低风险项

依次完成：

1. Lunar Graphite 主题（F10）；
2. 鼠标侧键（F9）；
3. 链接点击规则（F8）；
4. Token 显示（F2）；
5. 零散项（F13–F16）。

### 阶段 3：面板与页面

依次完成：

1. Codex workers（F6）；
2. 统计页面与热力图（F1）；
3. PDF 预览（F7）。

### 阶段 4：会话核心交互

依次完成：

1. `/goal` 卡片与控制（F4）；
2. Codex 选项问题（F5）。

这两项改动 `chat.rs` 和输入框，冲突风险最高，放在框架熟悉之后做。

### 阶段 5：视觉

依次完成：

1. 月球壁纸图库与全窗口构图（F11）；
2. ASCII 地球（F12）。

### 阶段 6：切换

1. 完成构建与清理脚本（F14），更新 AGENTS.md 的工作流和个人功能清单，更新 `docs/development/*.md` 中各功能说明的落点。
2. 全量验收：第 3 节全部清单、正式数据副本的对照测试、Linux 桌面截图对照。
3. 切换前备份 `~/.zeron`，并记录旧程序可执行文件和 `personal-gpui-ui-final` 标签。
4. 合并到 `main`，推送到个人 fork。
5. 首次用正式数据启动后，检查统计、会话、设置是否完整。
6. 保留旧程序可执行文件和 `~/.zeron` 备份至少两周，作为回退。

## 3. 逐项迁移说明与验收清单

图例：**落点** 指 zgx 中修改或新增的位置；**做法** 指实现路线；**验收** 指必须对照旧程序通过的检查。

### F1 统计仪表盘与热力图

- **落点**：
  - 新建宿主 `src/statistics.rs`，提供 `stats.load` / `stats.refresh` 动作，内部调用 `UsageStatistics`；
  - 新建 Luau 页面 `ui/screens/statistics/`；
  - 在 `screens/shell/sidebar.luau` 与路由中加入口。
- **做法**：
  - 后端不变；界面按 `statistics.rs` 的行为重写。
  - 图表优先用 zgx 图表组件，热力图用格子节点绘制。
- **验收**：
  - 同一数据副本下，新旧程序拿到的 RPC JSON 一致，页面上的每个数字一致。
  - 热力图颜色按有日期 Token 用量的天数分四分位，最忙的一天最深。
  - 没有日期 Token 的天保持空白色，即使有交互。
  - 悬停显示 K/M/B 单位的 Token 和交互次数。
  - `—` 表示无法按日期统计（不是 0）。
  - `coverage.tokenParseFailures` 出现时显示部分覆盖。
  - 统计只在本机、不同步。

### F2 会话 Token 与上下文

- **落点**：
  - `src/chat.rs` 的会话记录帧解析加 `sessionUsage`（与 `contextUsage` 并列），放进独立的小模块，`chat.rs` 只调用；
  - 显示在现有上下文用量组件旁。
- **验收**：
  - 只有累计用量、没有上下文窗口时也显示（对应旧 `has_any_usage`）。
  - 切换模型提供方后清空旧用量。
  - 与旧程序在同一会话中数值一致。

### F3 原生历史统计读取、Pi 桥接与其他后端改动

- **落点**：后端，阶段 1 合并即可。
- **验收**：
  - 阶段 1 的测试全部通过；
  - 统计数据与 v0.3.7 一致；
  - Pi 会话的上下文和历史桥接在真实 Pi 会话中正常。

### F4 Codex `/goal`

- **落点**：
  - `chat.rs` 解析 `goalSnapshot`，同样放进独立模块；
  - 新建 Luau 目标卡片（`ui/screens/chat/goal_card.luau`）；
  - 修改输入框的发送路径。
- **做法**：
  - 原生命令的结果已写成普通会话条目，zgx 应能直接显示；阶段 0 确认。
  - `/goal pause`、`/goal clear` 等控制在回合进行中必须立即发送，不能排队到回合结束。要在 zgx 输入框的"排队 / 插话"逻辑中加入例外。
- **验收**：逐条对照 `docs/development/codex-goals.md`：
  - 创建、查看、暂停、继续、清除；
  - Codex 自主续跑；
  - 回合中立即控制；
  - 独立的命令结果条目保留进行中的工具输出；
  - 先暂停目标再停止运行；
  - 目标命令不能带附件；
  - `scripts/check-goal-panel-ui.py` 要改写成针对 zgx 的检查。

### F5 Codex 选项问题

- **落点**：
  - 复用 zgx 现有的原生 `request_user_input` 面板；
  - 新增异步问题（`ASYNC_QUESTION_PREFIX`）和"回复末尾选项列表"识别。
- **做法**：
  - 选项识别是纯函数，从 `text_choice.rs` 原样搬进宿主 Rust，带原有测试；
  - 面板用 Luau 实现；
  - 回答作为普通后续消息发送，保留草稿和已暂存文件。
- **验收**：
  - 逐条对照 `docs/development/codex-questions.md`：原生请求保留原响应协议；异步问题在回合中（包括 `/goal` 下）立即弹出，回答插话进正在进行的回合；可自定义回答。
  - `scripts/check-text-choice-ui.py` 改写成针对 zgx 的检查。

### F6 右侧栏 Codex workers

- **落点**：
  - zgx 的 lanes 卡（Luau 面板）加 "Codex workers" 区块；
  - 实时记录用面板标签页（类似插件的 `panel.tabs`，但这里直接改源码）；
  - 宿主加 `codex_flow.watch_cards` / `watch_transcript` 动作，对应 `WatchCodexFlowCards` / `WatchCodexFlowTranscript`。
- **验收**：逐条对照 `docs/development/codex-workers.md`：
  - 统计条；
  - 运行中、需要处理、已通过（折叠）三组；
  - 悬停提示；
  - 实时记录标签页；
  - 只读且有上限；
  - `codex-flow:` 文档 id 检查保留。

### F7 PDF 预览

- **落点**：
  - zgx 文件页面（`ui/screens/files/`）与宿主 `src/previews.rs` / `src/files.rs`；
  - zgx 可执行文件新增隐藏的 `--pdf-render-worker` 模式；
  - `apps/zgx/Cargo.toml` 加 `hayro`。
- **做法（推荐）**：
  - 把 `pdf_process.rs`、`pdf_worker.rs` 及 PDF 渲染部分原样搬进宿主（它们与 GPUI 无关）；
  - 渲染结果以 PNG 字节交给 zgx 图片节点；
  - 引擎的 PDF 读取与缓存不变。
- **备选**：插件加网页视图加 pdf.js。实现快，但内存上限和离线、安全行为都与现有设计不同，不推荐。
- **验收**：
  - 子进程 1 GiB 内存上限（Linux 用 RLIMIT_AS）；
  - 全局最多 2 个渲染子进程，按最近使用淘汰，被淘汰的子进程悄悄重启、不报错；
  - 传输上限 32 MiB，传输超时 180 秒，渲染超时 30 秒；
  - 链接过来的绝对路径能用解析出的 checkout 重试；
  - 缩放和窗口尺寸变化时重新渲染；
  - 对照截图。

### F8 链接点击规则

- **落点**：`src/links.rs` 与 zgx 的 Markdown 点击处理。
- **验收**：
  - 会话记录中的链接：普通点击在 Zeron 内打开，Ctrl+点击用系统方式打开；
  - 右键菜单没有"默认打开位置"项；
  - 其他界面（预览等）仍按设置；
  - 官方测试 `transcript_pull_request_links_open_where_settings_send_them` 与此规则冲突，需在 zgx 对应测试中按个人规则修改。

### F9 鼠标侧键导航

- **落点**：
  - zgx 外壳的路由历史；
  - 内置浏览器页面中，侧键走网页自身的历史并停止事件继续传递。
- **做法**：阶段 0 确认事件能传到 Luau。传不到时只改 `apps/zgx` 宿主，不 fork zgx 框架。
- **验收**：
  - 侧键在页面间前进和后退；
  - 在内置浏览器上只走网页历史，不同时触发外壳的后退。

### F10 Lunar Graphite 主题

- **落点**：`crates/theme` 的 `catalog` 内置主题（zgx 通过 `zeron_theme::catalog` 读取）。
- **做法**：把现有颜色映射到 zgx 调色板字段：
  - `background`、`raised`；
  - `text` / `muted` / `faint`；
  - `accent`；
  - `danger` / `warning` / `success`；
  - 12 个语法颜色；
  - `shell`、`card`。
- **验收**：
  - 深色和浅色都可在 Appearance 中选择；
  - 中性石墨和银色表面、可读的中性文字、海玻璃强调色与旧版一致；
  - 终端配色若 zgx 调色板没有对应字段，记为"近似"并截图请用户确认。

### F11 月球壁纸图库与全窗口构图

- **落点**：
  - `ui/screens/settings/wallpaper.luau` / `appearance.luau`：六张图库和来源署名；
  - `ui/screens/shell/view.luau`、`sidebar.luau`、`title_bar.luau`：全窗口构图；
  - `src/desktop_blur.rs`：背景模糊。
- **做法**：
  - 图库可以做成插件的壁纸设置，或直接改源码；
  - 全窗口铺满（图片在侧栏和标题栏下方）必须改外壳布局；
  - 原图存放在 `~/Pictures/Zeron-Wallpapers/NASA-Moon/`，不变。
- **验收**：逐条对照 `docs/development/lunar-wallpaper.md`：
  - 六张 NASA LRO / Apollo 16 照片，4K 或 5760×3240 裁切，不放大；
  - 原图最高按 4096 像素渲染，2048 像素用于滤镜处理；
  - 缓存考虑分辨率；
  - 侧栏、标题栏与输入框共用 16px 模糊、填充和细边框；
  - 两块区域不重叠；
  - 离开主页照片后不残留模糊；
  - 毛玻璃按钮组；
  - 对照截图。

### F12 ASCII 地球

- **落点**：
  - 宿主新模块 `src/ascii_earth.rs`：搬入 `ascii_earth_renderer.rs` 与数据加载；
  - Luau 背景层，或者做成壁纸插件，由阶段 0 原型决定。
- **验收**：逐条对照 `docs/development/ascii-earth.md`：
  - 真实 NASA 陆地与海洋影像，EUMETSAT 云图（经 Live Cloud Maps）每三小时刷新；
  - 有缓存和内置离线快照；
  - 浅色和深色墨色；
  - 减少动态效果时、窗口在后台时暂停；
  - 帧耗时不高于旧程序；
  - 默认保持关闭（用户本地设置已关闭）。

### F13 设置搜索

在 zgx 设置搜索中收录全部个人设置项：壁纸图库、ASCII 地球、统计入口等。

### F14 构建与清理脚本

- zgx 是独立的 Cargo 工作区，依赖 Git 上固定版本的框架。脚本需要：
  - 在 Conda 环境中同时构建根工作区的 `zeron-engine` 和 `apps/zgx`；
  - 使用正式构建（`--features beta`），否则会连到 staging；
  - 保留 zgx 可执行文件和 `zeron-engine`，清理两个工作区的中间文件以及 Git 依赖缓存；
  - 保留 `PKG_CONFIG` 支持（系统 `pkg-config` 修复）。
- 修改 `scripts/test-cleanup-after-build.py` 并通过。
- 预估磁盘占用：根据阶段 0 的实测写进 `docs/development/conda.md`。

### F15 图标

把像素月亮图标（`dist/zeron.png`）换进 zgx 的打包资源与窗口图标。

### F16 零散行为

- 自编译版本不提示更新：对应 zgx 的 `src/updates.rs`。
- Wayland 下 Appshots 快捷键标题：对应 zgx 的 `src/appshots/`。
- 其余小改动按 `personal-gpui-ui-final` 标签的差异逐条核对；确认不再需要的，在第 4 节列出并经用户认可。

## 4. 风险与对策

| 风险 | 对策 |
|---|---|
| 新版 engine 迁移数据格式，旧程序无法回退 | 切换前只用正式数据副本；切换前完整备份 `~/.zeron`；先在副本上验证两个方向 |
| zgx 开发版连到 staging | 所有对照测试显式设置环境变量；脚本固定使用正式构建 |
| `chat.rs` 等官方大文件频繁变动，个人接线反复冲突 | 个人逻辑放独立模块，大文件只留调用点；每次合并官方更新后跑 F2、F4、F5 验收 |
| 侧键或背景模糊等框架能力不足 | 阶段 0 原型验证；只在 `apps/zgx` 宿主打补丁，不 fork 框架；实在做不到时列入"有损项"请用户决定 |
| 毛玻璃、ASCII 地球的视觉和性能不一致 | 每项保留旧程序截图作基准；ASCII 地球设帧耗时上限 |
| 后端合并量大（85 个后端提交，大量删注释） | 阶段 1 单独完成并测试，再开始界面工作 |
| 迁移周期长，官方继续更新 | 每个阶段结束时可合并一次官方更新；按"保留双方"处理 |
| 磁盘空间（本次合并中曾写满） | 构建前检查剩余空间；集成测试逐个运行并删除测试二进制；阶段 0 记录实测占用 |

## 5. 进度记录

| 阶段 | 状态 | 分支 / 提交 | 备注 |
|---|---|---|---|
| 0 环境与原型 | 进行中 | `feature/zgx-migration` | zgx debug 构建 3 分 24 秒、`apps/zgx/target` 4.8 GiB；engine 构建 1 分 12 秒。Luau UI 测试须在英文 locale 下运行（中文 locale 下 402 个因按钮名不匹配而失败），英文下 1524 通过、6 个本机基线失败。侧键：框架路由已内置 Back/Forward。|
| 1 后端合并 | 完成 | `51aa12e3` | 合并官方 `83e15135`（v0.3.32-4）。库测试全过；集成测试 941 通过，余下失败在原版官方代码上同样失败或为环境/计时问题；修复合并引起的 Codex 插话确认回归。|
| 2 低风险项 | 完成 | F2 `02850587`；F8–F10、F15、F16 `ba538c2f` | F2 会话 Token：宿主解析 `sessionUsage` 快照（缺省保留、`null` 清空，切换 provider 时清零），输入框旁显示会话总量，上下文卡保持官方原样，有快照时在同卡追加输入/输出/缓存命中率。个人功能只做默认模板，Zeron v2 旧模板不改。因整机曾在多卡并行时死机，改为逐张串行（`CARGO_BUILD_JOBS=8`）。小项：transcript 文件/网页链接在 Zeron 内打开（Ctrl+点击外部打开），支持绝对路径和侧边聊天自己的检出，拖拽附件与最近文件保留来源；鼠标侧键导航；Lunar Graphite 调色板（终端前景/ANSI 按终端背景校正对比度，`crates/theme` 随之修改）；Linux 月亮图标；更新与 Appshots 行为。卡片沙箱中 3 个读取真实文件系统布局的 engine 测试在 gate 中跳过，整合时在普通 shell 中运行。|
| 3 面板与页面 | 完成 | F1 `910856d3`；F6 `ff4ecb8c`；F7 `11c3fa7e` | F1 统计页：侧栏入口与 `/statistics` 路由，宿主异步调用引擎 `UsageStatistics`；四分位热力图、各统计分区、覆盖不完整提示；60 秒缓存，每次回到该页（包括从设置返回）时检查缓存，过期则重新加载；脚本重载不会让“加载中”卡住。F6 Codex workers：右侧栏 lanes 卡片中的统计、进行中/需处理/已通过折叠行（状态值已本地化）与 worker 实时转录标签页；宿主只读监视引擎的 codex-flow 状态，每个聊天一个监视，`codex-flow:` 文档 id 不会触发标记已读或主机解析。F7 PDF 预览：宿主用 hayro 在子进程中渲染（沙箱化、只渲染可见页、缓存有上限），渲染会话由宿主按视图持有，关闭、删除文件或脚本重载时都会释放；图片缓存写入改为后台线程并使用唯一临时文件。|
| 4 会话核心交互 | 完成 | F4 `17c1a203`；F5 `ab29ebc2` | F4 Codex `/goal`：目标快照持久化，目标卡片与暂停/继续/清除控件，回合进行中可立即执行（只在 Codex 运行时插队，切换 provider 的命令照常排队），`/goal` 不会被当作待答问题的回答，新对话中暂存的文件与引用会带入新建会话；命令结果独立成条目，仍在输出的回复不会被收进历史折叠。F5 Codex 选择题：原生请求保留原响应协议；非阻塞 `request_user_input_async` 问题立即打开面板，回答可插入运行中的回合；已完成回复末尾的明确选项列表也会提供选择与自定义回答，并作为普通后续消息发送，同时保留草稿和暂存文件。识别器直接读取 transcript JSON，不让 zgx 依赖 `zeron-doc`。数字键只在对应已有选项时作为快捷键，Escape 沿用面板原有规则，发送失败时恢复问题。|
| 5 视觉 | 完成 | F11 `610a37f3`；F12 `2768c190` | F11 月球壁纸：外观设置中的壁纸文件夹与缩略图画廊（读取 `wallpapers.json` 的标题与来源，24 MiB 导入上限，托管副本与缓存预览，后台线程处理文件）；所有显示与解码都走有尺寸上限的渲染（原图 4096 px，滤镜 2048 px，分辨率纳入缓存键，不放大），在上限内的 GIF/WebP 动图保留动画，已导入的旧壁纸仍可显示；全窗口照片铺到侧栏和标题栏下方，二者使用与输入框相同的玻璃材质且不重叠；从旧版设置迁移壁纸，异步结果按选择版本作废，脚本重载不会卡住。F12 ASCII 地球：默认关闭；NASA 陆地/海洋图像叠加 Live Cloud Maps 云图，每 3 小时在后台线程刷新，带缓存与内置离线快照；有界渲染（每帧约 2.7 ms，旧版约 15.3 ms），浅色/深色墨色，减少动态效果与后台时暂停；外观设置中有开关，关闭后恢复原壁纸。|
| 6 切换 | 进行中 | F14、F13 `76cd6e67` | F14：`scripts/build-zgx-personal.sh` 构建 release 引擎并用官方 `package-linux.sh` 打包，只在显式 `--install` / `--link-launcher` 时安装或改启动器，保留旧版本以便回滚；`cleanup-after-build.py` 改为保留已安装（或已暂存）的 zgx 包，清理两个工作区的构建产物、Cargo 缓存与 Conda Rust 工具链，并逐跳检查启动器符号链接，任何一跳会被删除就拒绝清理。F13：个人设置项（壁纸图库、ASCII 地球、Lunar Graphite、统计入口、更新/Appshots）可用中英文在设置搜索中找到。全部 10 张卡已合并；两轮整合审查的问题已修复（`c51644c3`、`e3e0cb4d`、`de579aad`），2026-12-16 合并到 `main`（`030774e6`，合并前备份 `backup/personal-before-zgx-20261216-0399f44b`），AGENTS.md 已更新。尚未切换：启动器仍指向旧 GPUI 程序，待用户试用开发版/正式包后再备份 `~/.zeron` 并安装切换。|

## 6. 需要用户决定的事项

1. **迁移期间日常用哪个版本**：推荐 `main` 保持 v0.3.7 旧程序，迁移在 `feature/zgx-migration` 上进行，第 6 阶段一次性切换。另一种做法是在新分支中保留 `crates/ui` 并让它跟上后端变化，代价高，不推荐。
2. **PDF 的实现**：推荐把子进程渲染搬进宿主，而不是用插件加 pdf.js。
3. **壁纸与 ASCII 地球是否做成插件**：推荐由阶段 0 原型结果决定；能做成插件的就做插件，以减少将来的合并冲突。
4. **实施方式**：各阶段是否用 gongtou 的 Codex card 并行开发。阶段 2–5 的大部分功能互相独立，适合按功能拆 card。
