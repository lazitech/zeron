# Local Development Notes

## Development environment

- This machine has a Conda environment named `zeron-dev` at
  `/home/lazic/miniconda3/envs/zeron-dev`.
- From the repository root, activate it before running Rust commands:

  ```sh
  source /home/lazic/miniconda3/etc/profile.d/conda.sh
  conda activate zeron-dev
  ```

- The desktop app is the zgx app (`apps/zgx`, its own Cargo workspace: Luau UI
  in `ui/`, Rust host in `src/`) plus the root workspace's `zeron-engine`.
  The root `zeron` binary is now only the CLI ("this `zeron` has no window");
  the old GPUI app (`crates/ui`) was removed upstream, and its last personal
  state is tagged `personal-gpui-ui-final`.
- Development build and run (staging data `~/.zeron-staging`, port 27871; a
  development build never opens the production `~/.zeron`):

  ```sh
  export PATH=/home/lazic/.local/share/codex-flow-shims/zeron:$PATH
  export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=8
  unset CARGO_TARGET_DIR
  cargo build --locked -p zeron --bin zeron-engine
  (cd apps/zgx && cargo build --locked && ./target/debug/zeron-zgx)
  ```

- The personal release is packaged with `./scripts/build-zgx-personal.sh`
  (stage under `target/package/`); `--install [DIR]` copies it to
  `~/.local/share/zeron-app/<version>` and repoints `current`, and only
  `--link-launcher` repoints `~/.local/bin/zeron`. Previous installs stay for
  rollback. See `docs/development/conda.md` (build, install, rollback).
- The zgx app builds against a local zgx copy with personal patches:
  `apps/zgx/.cargo/config.toml` patches every zgx crate to
  `~/.local/share/zgx-personal` (a config patch wins over `Cargo.toml`, which
  stays as upstream has it), and `./scripts/zgx-personal-fork.sh` rebuilds
  that copy from the rev `apps/zgx/Cargo.toml` pins plus
  `patches/zgx/*.patch`. The only patch so far makes a GNOME wheel notch
  scroll as GTK does (page^(2/3), about 100 points, instead of a browser's 40).
  After an upstream merge changes the zgx rev, run the script, then
  `cargo update --offline` inside `apps/zgx` if `--locked` complains.
- Build with at most eight jobs and run Cargo builds and test suites one at a
  time: parallel heavy builds froze this machine. Never share one
  `CARGO_TARGET_DIR` between worktrees of this repository.
- To recreate the environment on this Linux machine, run
  `./scripts/setup-conda-dev.sh`. It uses `environment.yml` and installs the
  Rust toolchain selected by `rust-toolchain.toml` inside the Conda prefix.
- Cargo's registry and Rust toolchains are kept inside the Conda environment
  (`CARGO_HOME` and `RUSTUP_HOME`). Keep this isolation; do not mix the
  environment with a separate system Cargo installation.
- `./scripts/cleanup-after-build.py` keeps the installed zgx package (or,
  without an install, the staged one) and removes both workspaces' build
  intermediates (`target/`, `apps/zgx/target/`), Cargo downloads and the Conda
  Rust toolchain by default. It refuses to run while `~/.local/bin/zeron` (or
  any link on its way) points into something it would delete, so preserve the
  old executable and repoint the launcher first. Before running Cargo again,
  activate `zeron-dev` and run `./scripts/bootstrap-conda-rust.sh` to restore
  Rust and the zgx CLI. See `docs/development/conda.md` for preview and
  optional retention flags.
- Linux desktop development also needs Ubuntu system headers and libraries.
  Follow the package list and `pkg-config` notes in
  [`docs/development/conda.md`](docs/development/conda.md). In particular,
  the Linux browser helper needs `/usr/bin/pkg-config` (the shim directory
  above provides it) to discover the system WebKit/GLib libraries; Conda's
  `pkg-config` can return incompatible paths.

## Personal usage statistics branch

- This checkout is the user's personal version. The statistics dashboard is
  intended for local use; do not open an upstream PR or push commits to the
  upstream repository unless the user explicitly asks.
- The `feature/statistics-dashboard` branch was previously pushed to the
  user's fork. Future requested upstream updates include pushing the verified
  result to that fork under the workflow below.
- Statistics are assembled from local native-agent histories and local Zeron
  journals. Native histories are read-only; the SQLite index stores compact
  metadata and summaries, not transcript bodies. Statistics are not synced
  between devices.
- Heatmap color intensity represents daily date-attributed Token usage, in
  quartile levels over the days that have dated usage (the busiest day is
  always darkest). A day without dated token data stays at the empty shade
  even if it had interactions. Hovering a day shows its Token usage in K/M/B
  units and its interaction count.
- Daily and weekly token totals need timestamped token-usage events. Some
  agents do not expose those events, so `—` means the source could not provide
  a date-specific total; it does not mean zero usage.
- Token totals mean model-processed tokens: input (including cache reads and
  writes) plus output. Claude Code repeats one response's `usage` on each
  split assistant row, so its parser counts each `(message.id, requestId)`
  once. In Zeron journals, Pi `Usage` events are per API call and are summed;
  other harnesses report per-turn snapshots, where the latest report wins.
- If a native file's dated token events cannot be parsed, its lifetime total
  still counts, and the session is recorded in
  `coverage.tokenParseFailures` (coverage becomes partial).
- Official `main` through `9e1a1115` (v0.2.102 plus subsequent updates) was
  merged on 2026-10-03 while preserving personal changes. The pre-merge state
  is saved as `backup/personal-before-upstream-20261003-f6bd1ac5`.
- Official `main` through `59182488` (v0.2.113, 66 commits past the prior
  merge) was merged on 2026-10-17 while preserving personal changes. The
  pre-merge state is saved as
  `backup/personal-before-upstream-20261017-c9f9efa2`. The merge pulled in the
  pull request board/detail tabs, the unified fff/content/cmd+K search
  palette, voice input, and journal tail-read performance work; conflicts were
  resolved by keeping both sides where additive and adopting upstream's
  refactors where they superseded personal code without loss of behavior
  (notably `run_journal.rs`'s tail reader, kept alongside the personal
  skipped-line counter for usage-stats coverage). The merge also exposed one
  genuinely dead personal dependency (`nucleo-matcher`, superseded by
  upstream's `fff-search`), now removed.
- Official `main` through `a7947b72` (v0.2.132, 115 commits past the prior
  merge) was merged on 2026-11-02 while preserving personal changes. The
  pre-merge state is saved as
  `backup/personal-before-upstream-20261102-a13b8517`. This update includes
  provider switching and access/plan modes, background process management,
  Linux WPE browser support with WebKitGTK fallback, smooth scrolling,
  Markdown/math/image rendering, and synchronization fixes. Personal statistics,
  session token/context snapshots, native history readers, Pi context/history
  bridges, full-window backgrounds, mouse navigation, and the isolated Conda
  build/cleanup workflow are retained. Provider switches clear outgoing usage
  snapshots, and statistics attribute journal usage to each native provider
  session so switched chats can be deduplicated against native histories.
  Validation also fixed upstream's Wayland Appshots search-label mismatch
  and isolated Markdown tests that share process-wide selection state. The
  workspace build, 3,645 core/integration tests, Pi context Node tests, and
  isolated desktop checks passed; default cleanup freed about 11.12 GiB and
  retained the runnable v0.2.132 executable (349 MiB target directory).
  Later upstream updates must follow the requested workflow below, preserving
  personal changes and inspecting the resulting diff. Do not start an upstream
  update without a user request.
- Official `main` through `b0e62255` (v0.3.7, 1,365 commits past the prior
  merge) was merged on 2026-12-14 while preserving personal changes. The
  pre-merge state (local `main` at `c552ee46`, which already contained
  `feature/statistics-dashboard` and the PDF preview) is saved as
  `backup/personal-before-upstream-20261214-c552ee46`. The merge deliberately
  stopped before `fee8cfa1`, where upstream deletes the GPUI app (`crates/ui`)
  in favor of the Luau-based zgx app; the user later chose to port every
  personal UI feature to zgx (next entry). Personal behavior moved onto upstream's new interfaces: usage/goal
  snapshot writes go through `SessionDoc::commit`, the buffered run journal
  keeps timestamped lines and flushes before statistics reads, the ACP
  prewarm/`run_spawned` path still prepares the Pi context bridge, Codex
  `/goal` probing uses `launch_executable`, Pi passes `extra_mcp`, registry
  agents get statistics labels, and windowed/since transcript streams carry
  session usage and goal snapshots. Validation: workspace build and
  `cargo check --tests`, about 4,300 core library tests, 1,261 harness/engine
  integration tests, and the Pi context Node test passed, plus an isolated
  headless desktop launch. The known failures also fail on pristine
  v0.3.7 or predate this merge:
  - Four tests are environment-dependent: Antigravity command updates,
    two Claude skill tests, and stale-journal chip recovery.
  - `a_steer_sent_before_stop_is_cancelled_with_it` is racy upstream.
  - `transcript_pull_request_links_open_where_settings_send_them` conflicts
    with the personal rule that transcript clicks open in Zeron and
    Ctrl+click opens externally.

  Default cleanup freed about 40.45 GiB and retained the runnable v0.3.7
  executable (394 MiB target directory).
- Official `main` through `83e15135` (v0.3.32-4, 254 commits past the prior
  merge, past upstream's removal of the GPUI app) was merged on 2026-12-16,
  with every personal UI feature rebuilt on the zgx app. The work ran on
  `feature/zgx-migration` (official merge `51aa12e3`; plan and progress in
  `docs/development/zgx-migration.md`) and reached `main` as `030774e6`. The
  pre-merge `main` is saved as `backup/personal-before-zgx-20261216-0399f44b`,
  and the old GPUI app's last personal state is the tag
  `personal-gpui-ui-final` (behaviour reference for the port). Ported:
  statistics page and heatmap (`src/statistics.rs`, `ui/screens/statistics/`),
  session tokens beside the context ring (`src/session_usage.rs`), Codex
  `/goal` (`src/goal_snapshot.rs`), Codex choice questions
  (`src/text_choice.rs`, `src/codex_questions.rs`), the Codex workers section
  (`src/codex_flow*.rs`), PDF preview (`src/pdf/`, `src/pdf_preview.rs`,
  rendered in a child process), the lunar wallpaper library and full-window
  glass homepage (`src/wallpaper_library.rs`), ASCII Earth
  (`src/ascii_earth*.rs`), Lunar Graphite, transcript link rules, mouse
  back/forward, the moon icon, update/Appshots behaviour, personal settings in
  settings search, and the zgx build/install/cleanup scripts. Backend personal
  changes (native history statistics, Pi context/history bridges, provider
  switch usage clearing) carried over in the official merge. Personal
  features target the default (v3) template only; the legacy Zeron v2
  template copies under `apps/zgx/ui/templates/zeron-v2/` are deliberately not
  ported. Validation: root library tests, zgx host unit and integration tests,
  the full Luau UI suite, the script tests, and two full integration reviews
  whose findings were fixed. Known failures that also occur on the base or
  only in a sandboxed/parallel run:
  - zgx `plugins::official::tests::zeron_v2_is_in_step_with_the_default`
    (upstream never re-blessed v2), `a_reload_keeps_the_project_editor_open`,
    and the composer typing-cost tests fail on the base on this machine;
  - six Luau tests fail on the base (mention launcher `@` insertion, command
    row height, long-message fold, markdown window height);
  - engine `commands::...it_runs_where_it_is_asked...`,
    `device_stats::...collecting_on_this_machine...` and
    `spaces::...only_changed_git_inputs_run_git` pass alone but fail inside a
    sandbox or under a parallel run; zgx `cli.rs`
    `the_engine_s_subcommands_run_in_the_helper_beside_the_app` can hit
    ETXTBSY in parallel and passes alone.

  At the time of the merge the user still launched the old GPUI executable
  (`~/.local/bin/zeron` -> `target/debug/zeron`); switching the launcher to an
  installed zgx package, after backing up `~/.zeron`, is the user's call.
- Personal homepage appearance also includes an optional native ASCII Earth:
  real NASA land/ocean imagery with EUMETSAT clouds from Live Cloud Maps,
  three-hour cloud refreshes, a cached/bundled offline snapshot, light/dark ink,
  and reduced-motion/background pause support. Keep its Appearance controls,
  source attribution, cache behavior, and original-wallpaper fallback through
  later upstream merges. See `docs/development/ascii-earth.md`.
- The current preferred homepage uses full-window lunar photography, including
  beneath sidebar and title-bar glass that shares the composer's 16px backdrop
  blur, fill, and subtle border. The two regions must not overlap or retain blur
  after the homepage photograph leaves. The Appearance wallpaper
  library provides six selectable NASA LRO and Apollo 16 photographs, cropped
  without upscaling at 4K or 5760×3240. ASCII Earth remains optional and is
  disabled in the user's local settings. Preserve the gallery, source credits,
  full-window composition, original-wallpaper rendering at up to 4096 pixels,
  resolution-aware cache, and existing 2048-pixel filtered treatments. Source
  photos and wallpapers are device-local in
  `~/Pictures/Zeron-Wallpapers/NASA-Moon/`; see
  `docs/development/lunar-wallpaper.md`.
- The personal palette includes the original **Lunar Graphite** family, with
  `lunar-graphite-dark` and `lunar-graphite-light` variants in the built-in
  registry. Keep its neutral graphite/silver surfaces, readable neutral text,
  sea-glass accent, and coordinated syntax/terminal colors selectable through
  Appearance. See `docs/development/lunar-graphite.md`.
- The personal Codex integration supports native `/goal` creation, status,
  pause, resume, and clear. Preserve Codex-owned automatic continuation,
  immediate controls during a turn, independent command-result entries that
  retain in-flight tool output, and pausing the goal before stopping its
  runtime. See `docs/development/codex-goals.md`.
- Codex choice questions use the interactive question panel. Native requests
  retain their response protocol; non-blocking `request_user_input_async`
  questions open the panel immediately, even mid-turn under `/goal`, and the
  answer steers into the running turn; explicit choice lists ending a completed
  Codex reply also offer selection and custom answers, sent as normal follow-up
  messages while preserving drafts and staged files. See
  `docs/development/codex-questions.md`.
- The right sidebar's lanes card has a personal **Codex workers** section. It
  appears for chats that dispatch Codex cards with `codex-flow-lite` (the
  gongtou workflow) and shows:
  - a tally, plus rows for running cards, cards needing attention, and a
    passed fold;
  - tooltips;
  - a live worker transcript tab.

  The host only reads codex-flow-lite state, through `WatchCodexFlowCards`
  and `WatchCodexFlowTranscript`. Preserve the section, the `codex-flow:`
  doc-id guards, and the read-only, bounded host through upstream merges. See
  `docs/development/codex-workers.md`.

## 以后检查官方更新的完整流程

用户已授权：以后提出“检查更新”“更新官方版本”或“合并官方更新”时，默认完成
**检查更新 → 保留本地全部功能并合并 → 编译验证 → 运行脚本清理空间 → 推送到个人 GitHub fork**。
此授权包括必要的本地保存提交、合并提交、实际运行清理脚本和推送个人分支，
无需逐步再次确认。当次请求若明确限定“只检查”等范围，则遵循当次请求。
没有更新请求时，不自行启动这套流程。

### 1. 检查仓库状态与官方更新

- 在 `/home/lazic/zeron` 操作，先查看当前分支、工作区状态和远程地址。
  当前个人开发在本地 `main`（已包含 `feature/statistics-dashboard`），
  推送目标仍为 fork 的 `feature/statistics-dashboard`（快进）。
- 官方远程 `origin`：`https://github.com/zeronsh/zeron.git`。
  个人远程 `fork`：`git@github.com:lazitech/zeron.git`，对应
  [lazitech/zeron](https://github.com/lazitech/zeron)。确认实际地址仍匹配后再操作。
- 获取官方 `main`、标签和个人远程分支，并比较官方提交与本地 `HEAD`：

  ```sh
  git status --short
  git branch --show-current
  git remote -v
  git fetch origin --tags
  git fetch origin main:refs/remotes/origin/main
  git fetch fork
  git log --oneline HEAD..origin/main
  git rev-list --count HEAD..origin/main
  ```

- 记录本轮官方目标提交、版本、新增提交数和主要变更。
  若官方提交已经全部包含在本地，报告“无新更新”，结束更新流程。
- 合并前妥善保存所有未提交、未跟踪的本地开发改动，按明确文件范围创建本地保存提交；
  不适合提交的文件另行备份并在合并后恢复。不要丢弃或覆盖用户改动。
- 以保存后的个人分支创建带日期和提交号的 `backup/personal-before-upstream-*`
  本地备份分支，记录合并前的提交和功能清单。

### 2. 合并到本地，保留全部个人功能

- 使用 Git merge 合并 `origin/main`，保留个人分支历史，不用 rebase 重写它。
  如个人 fork 有本地尚未包含的提交，也先检查并合并，保留双方改动。
  备份完成、工作区妥善保存后，合并官方目标：

  ```sh
  git merge --no-ff origin/main
  ```

- 合并前检查上次官方基线到本地的差异，以及本轮官方变更，逐项识别个人功能。
  必须保留**全部本地开发功能**，不能只保留统计页面或仅处理发生冲突的文件。
  已知个人功能（界面在 `apps/zgx`）包括：统计页与热力图、会话 Token 计数、
  Codex `/goal`、Codex 选项问题、右侧栏 Codex workers、PDF 预览、月球壁纸图库与
  全窗口玻璃首页、ASCII 地球、Lunar Graphite、链接点击规则、鼠标侧键导航、
  月亮图标、更新与 Appshots 行为、设置搜索中的个人设置项、zgx 构建/安装/清理脚本；
  后端有原生历史统计读取、Pi 历史与上下文桥接、切换 provider 时清空用量。
  这份列表不替代实际差异检查。官方改动 `apps/zgx` 的大文件（`src/chat.rs`、
  `main.rs`、shell 与 composer 的 Luau）时，个人代码应留在独立模块，只在大文件里保留调用点。
  个人功能只做默认（v3）模板，不移植 `apps/zgx/ui/templates/zeron-v2/`。
- 冲突按功能意图逐项整合，官方重构后将个人行为迁移到新接口。
  不要对整批冲突直接选 `ours` / `theirs`，也不要为通过编译而删除个人功能。
- 检查合并结果，包含没有文本冲突的行为变化；保留本地设置、数据兼容性和
  Conda 构建配置。修复回归后再继续，不能将功能缺失的版本作为完成结果。

### 3. 恢复开发环境、编译并验证

- 激活隔离的 `zeron-dev` 环境。如果上次清理删除了工具链，或新依赖需要更新
  Rust，先运行 bootstrap；环境缺失时才运行完整 setup。始终使用 Conda 内的
  Cargo/Rust，避免再次用系统工具链触发 `cold_path` 等版本错误。

  ```sh
  source /home/lazic/miniconda3/etc/profile.d/conda.sh
  conda activate zeron-dev
  ./scripts/bootstrap-conda-rust.sh
  export PATH=/home/lazic/.local/share/codex-flow-shims/zeron:$PATH
  export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=8
  unset CARGO_TARGET_DIR
  ./scripts/zgx-personal-fork.sh
  cargo build --locked -p zeron --bin zeron-engine
  (cd apps/zgx && cargo build --locked)
  ```

- 官方更新改了 `apps/zgx/Cargo.toml` 里的 zgx rev 时，先运行
  `./scripts/zgx-personal-fork.sh` 在新 rev 上重放 `patches/zgx/*.patch`（补丁冲突时
  按意图更新补丁），再在 `apps/zgx` 里 `cargo update --offline` 让 `Cargo.lock` 指向本地副本。
- 核对实际 `cargo` / `rustc` 路径和版本，以及系统 `pkg-config`、OpenSSL 配置。
  编译失败时修复根因并重新编译，不跳过失败继续清理或推送。
  所有构建和测试逐个串行运行，不同时跑多套。
- 在清理前运行与本轮改动和个人功能相关的测试（Luau 与 zgx 测试必须用英文 locale，
  本机是中文环境，会改变测试匹配的标签）：

  ```sh
  cargo test --locked -p zeron-proto -p zeron-doc -p zeron-theme -p zeron-rpc -p zeron-engine --lib
  cd apps/zgx
  export LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 LANGUAGE=en
  cargo test --locked --bin zeron-zgx
  cargo test --locked --no-fail-fast --test '*'
  ~/.local/share/zgx-cli/bin/zgx test ui
  ```

  已知在基线或并行/沙箱下失败、单独运行通过的测试见上面 v0.3.32 合并记录；
  新出现的失败需调查，不能直接归为已知。
- 原生 agent / Pi 桥接改动还需执行对应集成测试；界面行为改动需启动开发版
  （staging 数据）检查相关个人功能。脚本改动时运行
  `python3 scripts/test-cleanup-after-build.py` 和 `python3 scripts/test-build-zgx-personal.py`。
  根据实际变更选择必要检查；测试失败需调查、修复或有证据地确认环境原因。
- 用 `./scripts/build-zgx-personal.sh` 打包并核对包内 `zeron` / `zeron-engine`
  输出本轮预期版本，检查最终差异和 `git diff --check`，确保个人功能保留完整。
  只有用户已切换到 zgx 安装版时才加 `--install`（与 `--link-launcher`）。

### 4. 编译验证成功后，实际清理空间

- 等所有 Cargo/Rust 构建和测试进程退出，先预览，再实际执行：

  ```sh
  ./scripts/cleanup-after-build.py --dry-run
  ./scripts/cleanup-after-build.py
  ~/.local/bin/zeron --version
  ```

- 使用脚本默认范围：保留已安装（或已暂存）的 zgx 包，去掉调试信息，删除两个
  工作区的编译中间文件、Cargo 下载缓存和 Conda 内的 Rust 工具链。保留 Rustup
  安装入口、Conda 基础环境和 Zeron 用户数据。不要运行 `cargo clean`。
- 启动器仍指向将被删除的旧程序时脚本会拒绝清理：这时先按
  `docs/development/conda.md` 保存旧程序并改好启动器，不要绕过这个检查。
- 核对清理成功、程序仍能运行，并记录释放空间和剩余 `target` 大小。
  清理后使用 `zeron` 直接启动；下次构建前重新激活环境并运行 bootstrap。
  若旧程序仍在运行，退出并重新启动后，其旧可执行文件占用的空间才会释放。

### 5. 提交并推送到个人 GitHub fork

- 更新本文件的最近官方合并记录（提交、版本、日期、备份分支），将需要保留的
  个人开发改动、合并修复、脚本和说明整理成明确范围的提交。
- 检查提交内容和工作区，确认本轮变更已提交，然后显式推送到个人远程：

  ```sh
  git push fork HEAD:refs/heads/feature/statistics-dashboard
  ```

- 上述目标适用于当前个人分支。若用户以后改变个人开发分支，核实对应 fork
  分支后调整目标。不要推送到官方 `origin`，不要开上游 PR，也不要 force push。
- 推送若被远程新提交拒绝，获取并检查这些提交，合并、重新编译验证和清理后
  再推送。不要覆盖远程历史。
- 核对 fork 目标分支的远程提交号与本地 `HEAD` 一致，再报告完成：官方版本与
  合并提交、个人功能保留情况、编译测试结果、实际清理结果、fork 分支和提交。
  任一步失败时先处理失败；无法解决时说明具体原因和未完成步骤，不宣称全流程完成。

## Verification

- Automated builds and relevant tests are required during the requested update
  workflow above, as well as when the user separately asks for verification.
- Ubuntu's OpenSSL development files are extracted under
  `$CONDA_PREFIX/share/ubuntu-openssl`; environment-scoped `OPENSSL_*`
  variables select these headers and the system OpenSSL runtime libraries.
  See the administrator-free setup in `docs/development/conda.md`.
- For a requested visual check, activate `zeron-dev`, build the engine and the
  zgx app as in "Development environment", and run
  `apps/zgx/target/debug/zeron-zgx` (staging data, never `~/.zeron`). Copying
  `~/.zeron` into the staging directory would duplicate the device identity,
  cloud session and agent credentials; do not do it without the user's say.
- Personal glass rules (keep through upstream merges):
  - `ui/ds/desktop_glass.luau`: on Linux, when the desktop reports no blur
    behind windows (`window.blur` is nil, as on GNOME; only Hyprland reports
    one), the window's own base token `background` is opaque, so the desktop
    never shows through; menus, popovers, dialogs and cards keep their glass,
    which blurs the app's own pixels. Hooked in `ds/look.luau`'s window theme.
  - `ui/ds/photo_glass.luau`: glass over the homepage photograph (title bar,
    sidebar, composer and its tray) stays frosted even with "毛玻璃" off; only
    reduced transparency makes it solid.
  - With these, "毛玻璃" can stay on under GNOME.
- `src/carried_look.rs` carries the old app's look once (beside upstream's
  `carried_settings`): the theme per scheme from `themeSelection` into
  `theme-choice.json` when it is missing, the scheme, the code font family
  (`installed:` ones), the sizes (interface 16-based pixels scaled to this
  app's 13-based sizes, rounded down: 18 becomes 14), and the interface font
  the user chose after comparing, Noto Sans CJK SC (Source Han Sans), instead
  of the old Sarasa Gothic. Anything already set here stays. (HarmonyOS Sans
  SC, MiSans, OPPO Sans 3.0 and LXGW Neo XiHei were compared and removed.)
- Personal sidebar order (activity view, `ui/ds/sidebar.luau`): Working
  leads the list and starts open (only a fold the user makes is kept), then
  Activity, then Asleep and Archived.
- A new chat with no project offers `/` and `$` from the agent's user-level
  commands and skills: the composer's target is `{ home = true, device }`,
  and `src/completion.rs` then sends no place, so the engine lists from the
  device's home (a projectless chat runs in a fresh scratch folder).
- Personal locale choice: the rotating "working" words shown while an agent
  thinks (`ds.working.words.*`) stay English in `zh-Hans.json` (Thinking,
  Pondering, …); keep them English through upstream merges.
- Upstream's "毛玻璃" (frosted glass) material showed the desktop through the
  window without blur on Ubuntu GNOME; the personal `desktop_glass` rule above
  keeps the window base opaque there, so the setting can stay on.

## 使用用户的 Chrome 浏览器

### 触发条件
- 用户说“使用我的浏览器”“使用我的 Chrome”“用已登录的浏览器”
  或明确指定 chrome-devtools 时，直接使用 chrome-devtools MCP。
- 其他网页读取方式因登录要求、401/403、验证码、空白页面、
  正文缺失等原因无法取得任务所需内容时，自动尝试
  chrome-devtools，利用用户现有 Chrome 的登录状态继续读取。
- 为完成当前任务而切换到用户浏览器读取，无需再次征求确认。
- 用户明确限制访问方式时，遵循用户的限制。

### 工具优先级
- 上述条件成立时，优先使用 chrome-devtools；
  此规则优先于 agent-browser、agent-reach 等技能的默认工具偏好。
- 使用用户现有 Chrome 会话，复用其登录状态。

### 操作流程
- 先调用 list_pages，优先使用与任务相关的现有标签页；
  没有合适标签页时再用 new_page 打开目标网址。
- 优先通过 take_snapshot 读取页面，按需点击、导航或截图。
- 遇到 No page found 等标签页失效错误时，重新 list_pages 后重试。
- 如果工具未出现在当前列表中，先尝试发现或加载
  chrome-devtools 工具，再判断其是否不可用。
- 如果连接失败，或浏览器仍要求人工登录、完成验证码，
  说明具体阻塞点和需要用户完成的操作。
