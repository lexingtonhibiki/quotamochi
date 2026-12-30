# QuotaMochi 形式化验证架构与 Lean 4 实施规划

> **文档状态：M0 + M1 已完成 / M2–M3 持续推进中**  
> 本文档沉淀了对 QuotaMochi 代码库（`crates/`、`apps/`、`docs/`、`installer/`、`formal/`）的第一性原理架构审计、**已锁定的 6 项核心产品决策（Q1–Q6）**、6 大核心子系统的 Lean 4 形式化证明体系，以及基于可执行差分预言机（`lake exe qm-oracle`）的离线 Rust / Node 一致性验证架构。  
> **当前已验证基线**：纯 Lean 4.16.0（零 Mathlib）`formal/` 工程已完成 **65 / 65 验收定理**机器证明（**0 `sorry`、0 自定义公理**），并已生成 4 份确定性离线黄金向量文件（`formal/vectors/*.v1.json`）接入 `quota-core` 离线差分一致性测试。

---

## 0. 本地 Lean 4 工具链就绪度与零 Mathlib 基线

### 0.1 已验证的离线工具链与构建指标

| 项目 | 已核验状态 | 实测指标与环境说明 |
| --- | --- | --- |
| **原生 Windows `elan`（主环境）** | **已安装并验证通过** | `<ELAN_HOME>` 部署 `elan 4.5.0`、`leanprover/lean4:v4.16.0`、`Lake 5.0.0`（官方预编译 x86_64 原生二进制，无需 WSL 跨文件系统 I/O，100% 离线可复现）。 |
| **纯净构建（`lake clean && lake build`）** | **PASS（0 错误 / 0 警告）** | **12.25s** 全量完成编译与全部内核类型检查。 |
| **增量构建（`lake build`）** | **PASS（0 错误 / 0 警告）** | **238ms**，适合日常开发与 PR 门禁高频执行。 |
| **公理审计（`QuotaMochi/AxiomAudit.lean`）** | **65 / 65 验收定理通过** | 全量 `#print axioms` 审计结果：**0 `sorryAx`、0 自定义公理**（仅为空集或标准 Lean 4 内核公理 `propext`、`Classical.choice`、`Quot.sound`）。 |
| **WSL2（Ubuntu 22.04）** | 可选备用 | 非必需；Windows 宿主工具链已可直接与 `cargo test --locked --offline` 及 `node` 测试套件协同。 |

### 0.2 零 Mathlib 架构与复现命令

- **零 Mathlib 架构（Pure Lean 4 `Init` / `Std`）**：QuotaMochi 的全部 6 个核心子系统均属于整数/基点、有理边界、有限状态机、生命周期安全与有界平面几何算术。仅依赖 Lean 4 内置库与 `omega` / `decide` / `simp` 策略，彻底省去约 2 GB 的 Mathlib 缓存，与仓库 `--locked --offline` 纪律保持 100% 一致。
- **本地环境启用与全量验真命令**：
  ```powershell
  $env:ELAN_HOME = '<ELAN_HOME>'
  $env:PATH = "<ELAN_HOME>\bin;$env:PATH"
  Set-Location '<REPO_ROOT>\formal'
  lake build
  lake exe qm-oracle
  ```

---

## 1. 根因审计：缺陷为何反复出现

将 `v1.4.0` 研发周期中的 6 类根因缺陷（`RC-1`–`RC-6`）、更新器与卸载器 4 项故障、桌面端 6 项 UI/WYSIWYG 缺陷，以及审计捕获的 4 处跨端对等漂移统一归因后，可以确认：反复出现的缺陷并非孤立笔误，而是源于代码库中长期缺失 **6 组显式代数不变量**。

| 缺失的代数不变量 | 引发的历史缺陷与实时漂移（已核验仓内路径） |
| --- | --- |
| **I-1. 联合可用性与投影不变性** | `--strict-fresh` 曾忽略已过重置点的窗口（`crates/quota-core/src/query.rs`）；仅含余额的账号在 `main` 组为空时生成幽灵 `unknown` 订阅行；亚秒级未来解锁时间曾被误标为 `"passed"`（`apps/cli/src/query.rs`）。 |
| **I-2. 单一领域代数守恒模型** | **RC-1**：早期外挂于 `quota-core` 之外的 `OpenaiGrant` 丢失到期批次且对 CLI/TUI 不可见；跨单位区域切换（`trae-cn-credits` `scale=0` ↔ `trae-ai-credits` `scale=2`）曾只能依靠前端草稿防护；内置池硬编码导致用户与 Agent 无法以同一契约接入自定义积分池与 Harness。 |
| **I-3. 全定义状态机与副作用分层** | **RC-2**：无类型浏览器 IPC 将“关闭窗口取消”混同为错误；登录失效后每 15 分钟反复拉起 45s 后台 Chromium；冷启动并发 WebView2 风暴；阻塞式 `child.wait()`。**RC-6**：Antigravity 仅修改昵称/短名等元数据时错误触发异步 `agy usage --json` 探测（`apps/native/src/app/dashboard.rs`、`apps/web-host/ui/account-editor.js`）。**审计漂移（已在 Wave 2 修复）**：`Event::UpdateVerifying` 接线于 `apps/native/src/app.rs`，而 `crates/quota-adapters/src/releases.rs` 此前未在 SHA-256 校验前发射该事件；`crates/quota-adapters/src/scheduler.rs` 此前未强制每提供方最低轮询下限与 `Retry-After: 0` 冷却底线。 |
| **I-4. 进程生命周期隔离、显式授权与锁释放序** | **RC-3**：静默 WebView2 因 `wry` 默认 `focused: true` 与 `winit` 默认 `active: true` 抢占焦点；1s 自动抓取困住多组织用户。**RC-2**：演示模式下静默同步仍被触发。**RC-5 与卸载顺序故障**：仅按文件清单清理泄漏了 `openai-browser/` 与 `webview2/`；NSIS 曾将 `StopRunningInInstDir` 放在 `--uninstall-cleanup` 之后。**数据目录入口缺失**：`apps/web-host/ui/page-settings.js` 此前缺少校验重解析点安全的 `OpenDataDir` 动作。 |
| **I-5. 单一真源线协议函子与 DOM 状态保持** | **RC-4**：陈旧与到期逻辑在 `apps/native/src/model.rs` 与 `apps/web-host/ui/page-overview.js` 双写；后台状态推送打断输入框焦点。**更新状态重建漂移**：JS 端在 `apps/web-host/ui/api.js` 启发式回溯 `S.updateTag`，而非由 Rust 在 `UpdateStatus::Error` 中直接下发 `availableTag`；缺失的 `i18n` 映射导致非中文界面泄漏中文字符。**短名过载与滚动丢失**：`DisplayEntry.alias` 同时承载全名与紧凑短名，导致 `apps/web-host/ui/account-editor.js` 此前仅只读展示短名；`apps/web-host/ui/page-overview.js` 切换趋势窗口（`apps/web-host/ui/chart.js`）时全量重写 `el.innerHTML` 导致滚动条跳回顶部。**常量漂移**：`apps/web-host/ui/store.js`（`DEFAULTS.watch = 25`）与 `apps/web-host/ui/api.js`（限幅 `5..95`）偏离 Rust 真源 `apps/native/src/effects.rs`（`watch_at = 30`）与 `apps/native/src/appearance.rs`（`5..=99`）。 |
| **I-6. 悬停不变 WYSIWYG 几何与主题工坊函子对等** | **悬浮窗悬停跳变根因**：`apps/native/src/ui/widget_view.rs` 此前使 `pad_top + header_h` 依赖悬停工具栏显隐（产生 **14px 主体高度差**），鼠标进出时在展开/窄窗间翻跳并撕开积分池上方空白带。**悬浮球语义与边界矛盾**：`56×56` 区域裁剪在 Win11 DWM 下露出灰色方框，多账号分段圆环在单个账号 `0%` 时仍呈现大片绿色圆弧。**设置页与预览漂移**：`.slider-ticks` 布局挤叠、嵌套容器 `#hash` 跳转偏移、窄屏移除 `.theme-preview` 粘性（`apps/web-host/ui/pages.css`），以及 `apps/web-host/ui/preview.js` 硬编码 3 池上限（原生为 4）。 |

---

## 2. Part A — 产品本体论（这个项目究竟需要承载什么）

### 2.1 QuotaMochi 是什么（最小完备领域）

1. **本地优先的只读 AI 额度与积分批次账本（“大一统”资源模型）**  
   将三种正交的资源模型统一沉淀到本地单一真源（`SQLite WAL` + 原子 JSON 文件）：
   - **周期订阅窗口**：`5h` / `1w` / `1m` 重置型额度（含内置连接与 `QuotaSnapshot v1` Harness）；
   - **有效期积分池与批次**：内置池与用户/Agent 自定义池（`CustomCreditPoolDefinition` + 可选 `File`/`Http`/`Cli` Harness，统一遵循 `contracts/credit-pool-snapshot.v1.schema.json`）；
   - **标量按量余额**：保留原币种或单位的 `Balance`。
2. **面向人类与本地 Coding Agent 的联合可用性与路由预言机**  
   通过悬浮窗、悬浮球、桌面总览与 `aqd quota query` 精确回答且仅回答三个问题：
   - **此刻能不能用？** —— 在账号所有有效窗口与限制上取合取（AND），绝不被局部列隐藏的耗尽窗口误导；
   - **何时解锁、何时重置、哪批先到期？** —— 严格区分周期重置（`↻`）与积分失效（到期）；
   - **这份读数有多可信？** —— 明确标出采样年龄、时钟偏移、过期陈旧、认证状态与未知字段。
3. **超轻量常驻 Windows HUD + 按需隔离的 WebView2 控制面**  
   - 纯原生 `Rust + egui` 绘制托盘、悬浮窗与逐像素透明 SDF 悬浮球（常驻内存 `< 10 MB`，平衡态弹簧休眠实现 `0.000%` 静息 CPU，按 10 语言惰性映射 `%WINDIR%\Fonts` 零豆腐块）；
   - 主控制台与可选的只读网页同步均在独立 `WebView2` 宿主中按需启动、关闭即销毁（`HostJob` kill-on-close），不向子进程透传环境变量密钥，配合系统凭据管理器、SHA-256 校验自更新与重解析点安全卸载。

### 2.2 QuotaMochi 不是什么（硬架构边界）

1. **不是 API 代理、计费网关或自动签到脚本**：绝不拦截或转发 LLM 流量，绝不消耗模型对话轮次/Token 查询额度（`num_turns == 0 ∧ total_tokens == 0`），绝不代为签到、领取或消耗积分。
2. **不是私有接口逆向器、刷新令牌窃取者或主浏览器 Cookie 收割器**：绝不读取用户日常 Chrome/Edge 配置目录中的 Cookie；绝不触碰或轮换外部 CLI 的单次刷新令牌（避免将用户踢出原工具登录态）；绝不绕过 CAPTCHA / Cloudflare Turnstile。
3. **不是会虚构缺失事实的“猜测型”预测器**：缺失总额分母时绝不绘制百分比（`total_minor = None ⟹ pct = None`）；未知扣减顺序时不反推批次消耗；纯日期到期不伪造 UTC 午夜时刻；任意阻塞窗口重置时刻未知时不捏造 `unblockAt`。
4. **不是云端 SaaS 或多端同步服务**：严格限定为单机本地配置档（`%LOCALAPPDATA%\AIQuotaDashboardNative` 或 `AI_QUOTA_PROFILE_DIR`）。

### 2.3 已锁定的 6 项核心业务决策（Q1–Q6，Locked for v2.0）

| 编号 | 业务问题 | 已锁定结论 | 已落地 / 形式化体现 |
| --- | --- | --- | --- |
| **Q1** | 遗留原生 egui 主界面去留 | **选项 A（已锁定）**：彻底退役 6 个遗留 egui 主界面视图，egui 仅保留悬浮窗、悬浮球、贴边把手与托盘；缺失 WebView2 Runtime 时弹 10 语言 Win32 引导框，同时保持悬浮窗、托盘、`aqd` 与 TUI 100% 可用。 | Wave 2A 退役 6 视图；`crates/quota-win/src/dialog.rs` 提供 `show_webview2_missing`。 |
| **Q2** | 积分池范围与自定义扩展 | **选项 B + 统一自定义池与 Harness（已锁定）**：v2.0 冻结 `(pool, lots[], total?, remaining?, expiry, source?, scope?)` 守恒与到期模型，同时扩展支持自定义积分池与 Harness 自动采集（共享池/分时段约束求解留作 v2.1）。 | `QuotaMochi/CreditPools.lean` 证明 `custom_pool_domain_safety`；`crates/quota-core/src/credits.rs` 落地 `CustomCreditPoolDefinition` 与 `ResolvedPoolSpec`；新增 `contracts/credit-pool-snapshot.v1.schema.json`。 |
| **Q3** | 悬浮窗拉高后积分池停靠语义 | **选项 A（已锁定）**：`credit_pool_rows` 紧贴最后一行订阅项下方，多余留白落于底部，彻底消灭卡片中部空洞。 | `QuotaMochi/WidgetGeometry.lean` 证明 `credit_footer_non_chasm_bound` 与 `credit_footer_exact_hug_when_tall`。 |
| **Q4** | 紧凑短名的领域归属 | **已锁定**：`DisplayEntry.short_alias`（按展示项独立编辑，用于悬浮窗与趋势图例）与 `Account.alias`（总览、账号页与 TUI 全称）严格正交，且纯元数据修改不触发外部 CLI 探测。 | `QuotaMochi/SnapshotScheduler.lean` 证明 `short_alias_orthogonal_to_account_alias` 与 `metadata_edit_zero_probes`；`crates/quota-core/src/display.rs` 落地 `short_alias` 与 `DisplayEdit::SetShortAlias`。 |
| **Q5** | 已耗尽且越过重置时刻的策略 | **已锁定（保守策略）**：`remaining = 0% ∧ reset_at ≤ now` 仍保持 `Exhausted`（`available = false`），直至收到上游新观测，杜绝 Agent 误路由。 | `QuotaMochi/QueryLattice.lean` 证明 `conservative_exhausted_past_reset`，并写入 `query-lattice.v1.json`。 |
| **Q6** | 形式化与一致性验证门禁 | **已锁定（强制门禁）**：`lake build`（0 `sorry` + `AxiomAudit.lean` 洁净）+ 离线黄金向量一致性测试（`cargo test --workspace --locked --offline` + Node 套件）作为改动核心模块的硬性门禁。 | `formal/QuotaMochi/AxiomAudit.lean`（65/65 定理）+ `crates/quota-core/tests/formal_conformance.rs` 已就位。 |

---

## 3. Part B — 6 大核心子系统代数模型与提供方安全不变量

### 子系统 1 — 额度可用性与路由格（`crates/quota-core/src/query.rs`、`display.rs`）

- **代数域定义**
  - `WindowKey := fiveH | oneW | oneM`，具备严格全序 `horizon : WindowKey → Fin 3`（`0 < 1 < 2`）。
  - `Capacity := ratio (bps : Fin 10001) | amount (rem used tot : Nat) (unit : Unit) | invalid`（以整数与万分比基点建模，消除证明层 IEEE-754 `NaN` / `±Inf`）。
  - `ResetSpec := at (t : Int) | unknown | none`；`TargetKind := subscription | balance | creditPool`（严格不相交和类型）。
- **联合可用性定律（Conjunctive Law）**
  $$\text{Available}(T, W_{\text{all}}, \text{now}, \text{strict}) \iff \text{enabled} \land \text{status} \in \{\text{Healthy}, \text{StaleCache}\} \land \text{observed} \neq \emptyset \land W_{\text{all}} \neq \emptyset \land (\forall w \in W_{\text{all}}, \text{valid}(w) \land \neg\text{exhausted}(w)) \land (\text{strict} \to \neg\text{stale})$$
  其中 $\text{stale} \iff \text{status} = \text{StaleCache} \lor (\exists w \in W_{\text{all}}, \text{reset}(w) = \text{at}\ t \land t \le \text{now})$。
- **已证不变量（`QuotaMochi/QueryLattice.lean`，13 项定理）**
  1. **投影不变性**：$\forall W_{\text{req}} \subseteq \{5\text{h}, 1\text{w}, 1\text{m}\},\; \text{eval}(T, W_{\text{req}}).\text{availability} = \text{eval}(T, \{5\text{h}, 1\text{w}, 1\text{m}\}).\text{availability}$。
  2. **阻塞上确界与零捏造**：阻塞集全部具备已知重置时刻时取最大时刻（同时刻按 `horizon` 破平）；只要任一阻塞窗口重置未知则 `unblockAt = none`。
  3. **Q5 保守重置**：`remaining = 0% ∧ reset_at ≤ now` 仍保持 `Exhausted` 与 `available = false`。
  4. **单调性**：降低余量或启用 `--strict-fresh` 永不将 `false` 翻转为 `true`。
  5. **积分/订阅正交与路由预序**：`Balance` 与 `CreditPool` 满足 `windows = ∅`；纯余额账号不生成幽灵订阅行；`Reset` / `Remaining` 排序下可用目标严格领先不可用目标，`recommended` 恒等于排序后首个可用目标。

### 子系统 2 — 统一积分池、批次守恒与 Harness 安全（`crates/quota-core/src/credits.rs`、`crates/quota-adapters/src/{http,harness}.rs`、`docs/credit-pools.md`）

- **代数域定义**
  - `MinorAmount := { minor : Nat, scale : Fin 10, unit : Unit }`，精确整数编解码 `parseMinor` / `formatPlain`。
  - `LotExpiry := atSec (t : Int) | date (d : Int) (tzMin : Option Int) | perpetual | unknown`（`-840 ≤ tzMin ≤ 840`）。
  - **统一自定义积分池与 Harness 契约（Q2 扩展）**：`StoredCreditPool` 在保持 `credit-pools.json` `schemaVersion = 1` 零破坏兼容的前提下，新增可选 `definition: Option<CustomCreditPoolDefinition>`；`ResolvedPoolSpec` 统一封装内置池（`BUILTIN_CREDIT_POOLS`）与自定义池：
    - 强制拒绝与内置池 ID 冲突，强制 `valid_id`（拒绝 `..`、斜杠、盘符、ADS 等路径遍历危险字符）；
    - 强制 `scale ≤ 9`、`ttl_seconds > 0`，挂载 Harness（`File` / `Http` / `Cli`）时强制 `poll_seconds ≥ 30`；
    - 自定义池恒满足 `supports_web_sync = false`（绝不擅自启动 WebView2 网页抓取）；
    - 共享 `load_harness_bytes` + 硬化 `http::url` SSRF 防护（拒绝 `169.254.0.0/16`、`fe80::/10`、`0.0.0.0`、`[::]`、IPv4 映射保留地址、广播与多播，允许 `[::1]` 回环）；
    - 统一规范化协议 `contracts/credit-pool-snapshot.v1.schema.json` 同时兼容完整 `CreditPoolSnapshot v1` 与轻量 `CreditReaderOk` 载荷。
- **已证不变量（`QuotaMochi/CreditPools.lean`，14 项定理）**
  1. **精确编解码往返**：`∀ minor, scale ≤ 9, parseMinor (formatPlain minor scale) scale = ok minor`。
  2. **半开区间 `[effective, expiry)` 与 D1..D61 滑窗守恒**：完整机器证明 D1..D30 线性爬坡 `n * c`、D31−1s 半开边界 `30 * c`、D31 稳态 `30 * c`、**31 批错峰重叠 `31 * c`**（D1 22:00 + D2..D31 08:00 于 D31 10:00 评估）以及 D31..D61 衰减归零。
  3. **零捏造与官方余额优先**：`totalMinor = none → pct = none`；存在官方 `remainingMinor` 时绝不以批次之和静默覆盖，差异显式置 `lotSumMismatch = true`。
  4. **跨过期点强制陈旧不可用**：跨过任一非空批次到期时刻后强制 `freshness = stale_past_expiry ∧ stale = true ∧ available = false`。
  5. **跨单位草稿隔离与自定义池安全**：不同 `(unit, scale)` 区域切换（如 `trae-cn-credits` ↔ `trae-ai-credits`）强制清空输入草稿；自定义与 Harness 池全面继承零捏造与防遍历约束。

### 子系统 3 — 快照与调度器状态机（`crates/quota-core/src/state_machine.rs`、`crates/quota-adapters/src/scheduler.rs`）

- **已证不变量（`QuotaMochi/SnapshotScheduler.lean`，15 项定理）**
  1. **合法性保持**：`ValidSnapshot(prev) ∧ applyOutcome(prev, out) = ok next ⇒ ValidSnapshot(next)`。
  2. **未来时钟偏移与 TTL 终结性**：`observed - now > 300s`（无论 TTL 多大）或 `now - observed > ttl` 均强制转入 `StaleCache`（即便已达 `MAX_REVISION = 2^53 - 1` 亦成立）；`applyStaleness` 对非 `Healthy` 快照严格幂等返回 `none`。
  3. **事件驱动紧边界与静息零唤醒**：`obs + ttl` 仍为 `Healthy`，`obs + ttl + 1` 转入 `StaleCache`；全部账号无截止时间时 `computeSleep = none`（全天 0 次空转唤醒）。
  4. **`AuthExpired` 分类策略**：非外部登录账号暂停轮询直至凭据重置；外部 CLI 登录账号（如 Antigravity）不永久暂停，按 `60s → 120s → 240s → 480s → 900s` 有界单调退避自动恢复。
  5. **提供方轮询底线与冷却保护（`scheduler.rs`）**：调度器强制 `effective = shared_interval.max(min_poll_seconds(config))`（`antigravity ≥ 300s`、`codex ≥ 60s`、本地文件 Harness `≥ 10s`），并对 `Retry-After: 0` 或过期时间头的 `HTTP 429` 施加 `300s` 冷却底线。
  6. **副作用分层与 Q4 短名正交**：纯元数据编辑（`alias`、`short_alias`）与轮询状态可交换且触发 0 次外部探测；`DisplayEntry.short_alias` 与 `Account.alias` 严格正交。

### 子系统 4 — 浏览器宿主、更新器与卸载进程生命周期（`apps/web-host/src/credits.rs`、`crates/quota-adapters/src/releases.rs`、`apps/native/src/updates.rs`、`apps/native/src/app.rs`、`apps/cli/src/uninstall.rs`、`installer/ai-quota-native.nsi`）

- **已证不变量（`QuotaMochi/Lifecycle.lean`，9 项定理）**
  1. **Silent 模式零抢焦点**：`interactive = false ⇒ ¬visible ∧ ¬active ∧ ¬focused ∧ skipTaskbar ∧ ¬autoplay`；Interactive 模式关闭窗口恒映射为 `Cancelled`。
  2. **演示模式零副作用**：`isDemo = true` 时全部变更动作不修改本地存储与后台任务集。
  3. **代数单调与取消保留健康态**：更新器取消严格递增 `generation`、丢弃全部过期异步事件，并将 `Downloading(r) | Verifying(r)` 恢复为 `Checked(r)`（保留可重试版本）；`crates/quota-adapters/src/releases.rs` 已补齐 `DownloadEvent::Verifying` 发射。
  4. **密码学执行前门禁**：启动安装包前必须通过 SemVer 校验、SHA-256 精确匹配与体积上界检验。
  5. **卸载时序与重解析点安全**：`StopRunningInInstDir` 严格先于文件清理；预检整棵应用自建目录树（`webview2/`、`openai-browser/`、`credit-browsers/`、`updates/`）若发现任意符号链接或联接点立即中止、零部分删除，并严格保留非应用用户文件。

### 子系统 5 — 单一真源线协议投影与 10 语言本地化（Rust ↔ WebView2 ↔ CLI）

- **关键不变量（计划于 M2/M3 完善 `WireProjection.lean` 与 Node 离线对等测试）**
  1. **10 语言单一真源**：`quota_core::config::Language` 统一全部 10 种 BCP-47 语言（`zh-CN`、`zh-TW`、`en`、`ja`、`ko`、`ru`、`de`、`fr`、`es`、`pt-BR`），`UiLanguage` 退化为类型别名，兼容历史别名（`chinese`、`english` 等）；回退链严格为 `target → en`，非 CJK 语言保证 0 CJK 泄漏。
  2. **共享常量清单**：通过 `formal/vectors/spec-constants.v1.json` 统一 Rust 与 JS 端边界值，消除 `watch_at`、积分池上限（`4`）与窗口尺寸（`[140, 44]..[720, 640]`）漂移。
  3. **只写密钥零暴露与 DOM 状态保持**：编辑器响应不回传密钥原文；WebView2 宿主进程不继承服务商密钥环境变量；后台状态更新与前端局部状态（焦点、草稿、滚动位置）解耦。

### 子系统 6 — 原生悬浮窗/悬浮球 WYSIWYG 几何与弹簧物理（`apps/native/src/ui/{widget_view,orb,spring,burn}.rs`、`apps/native/src/appearance.rs`、`apps/web-host/ui/preview.js`）

- **已证不变量（`QuotaMochi/WidgetGeometry.lean`，14 项定理）**
  1. **严格悬停不变性**：`∀ w h cols rows, widgetGrid w h false cols rows = widgetGrid w h true cols rows`，并满足纵向边界包含与滚动时整行视口裁剪。
  2. **Q3 积分池零空洞贴合**：`credit_footer_hover_invariant`、`credit_footer_non_chasm_bound`（`footer_top ≤ body_top + used_h` 且 `footer_bottom ≤ total_h`）与高窗精确贴合定理 `credit_footer_exact_hug_when_tall`。
  3. **悬浮球视觉语义统一**：圆弧占比严格等于中心百分比（`ballArcFraction bps = (min bps 10000, 10000)`），证明 `0% ⇒ 0` 弧（彻底消除 `0%` 红字配大片绿色圆弧的视觉矛盾）、`100% ⇒ 满弧` 且单调递增；原生端通过 Win32 逐像素透明 `UpdateLayeredWindow` + 解析 SDF 渲染消除 DWM 方框。
  4. **弹簧物理静息收敛（0.000% 静息 CPU）**：在 60Hz 临界阻尼离散步进下严格证明 Lyapunov 能量每帧收缩（收缩因子 `≤ 0.701`）、有限步必然进入 `settled = true` 吸收态（归零空转唤醒），且中途更改目标（`springRetarget`）严格保持速度连续性（可打断物理）。

### 3.7 主流订阅提供方接入架构与安全不变量（Claude Code / Google AI / ChatGPT）

基于只读协议与合规审计，三类主流订阅提供方严格遵循第 2.2 节硬架构边界，不引入任何逆向抓包、Token 窃取或 Turnstile 绕过：

| 用户诉求 | 内部 `provider` 标识 | 合规认证与传输路径 | 规范化指标 | 最低轮询底线 | 显式诚实边界 |
| --- | --- | --- | --- | --- | --- |
| **Claude Code（Claude Pro / Max）** | `claude-code`（目录一等公民 + `local.rs` 自动发现 + `aqd claude-code install`） | 官方文档化的 `statusLine` 钩子写入本地 File Harness（`~/.quotamochi/claude-code/<id>.json`，自动 `--forward` 保留原有状态栏） | `5h`（Rolling Ratio）、`1w`（Periodic Ratio） | **`10s`**（本地文件，0 网络请求） | 仅在 Claude Code 对话轮次后推送更新；明确拒绝复用 `claude.ai` OAuth 令牌、轮换单次刷新令牌或伪造 UA 轮询易 429 的未公开端点。 |
| **Google AI Pro / Ultra** | `antigravity`（目录清晰标示 + 展示 AI Credits） | 官方只读 `agy usage --json`（`num_turns = 0, total_tokens = 0`） | `Agy-Gemini`（`5h`/`1w`）、`Agy-Others`（`5h`/`1w`）、`ai-credits`（Balance） | **`300s`**（5 分钟） | 消费级 Gemini CLI 路径已收敛至官方 Antigravity；明确拒绝脆弱的 `cloudcode-pa` OAuth 抓取或硬编码客户端密钥。 |
| **ChatGPT Plus / Pro / Team** | `codex`（目录统一标示为 `ChatGPT / Codex`，零重复建账） | 官方 `codex app-server` RPC（`account/rateLimits/read`），支持本机登录与多账号 `CODEX_HOME`；补齐 Windows 原生 `.exe` 发现与 `f64` 安全解析 | `5h`（Plus / Biz Std）、`1w`（Plus / Pro / Biz）、`credits`（Balance） | **`60s`**（1 分钟） | 需安装轻量官方 `codex` CLI；避免被 Cloudflare Turnstile 阻断的 `chatgpt.com` 静默网页抓取；OpenAI Platform API 预付赠金继续独立归属 `openai-credits`。 |

---

## 4. Part C — 已落地的 Lean 4 工程与离线一致性桥接

### 4.1 架构全景：Lean 4 形式化规范 → 差分预言机 → 离线一致性测试 → 三端交付

```mermaid
flowchart TD
    subgraph LEAN["Lean 4.16.0 形式化规范层 (formal/, 纯 Init/Std, 零 Mathlib)"]
        M1["QueryLattice.lean (13 定理)"]
        M2["CreditPools.lean (14 定理)"]
        M3["SnapshotScheduler.lean (15 定理)"]
        M4["Lifecycle.lean (9 定理)"]
        M5["WidgetGeometry.lean (14 定理)"]
        GATE["AxiomAudit.lean (65/65 定理 #print axioms 零 sorry 门禁)"]
        M1 --> GATE
        M2 --> GATE
        M3 --> GATE
        M4 --> GATE
        M5 --> GATE
    end

    ORACLE["可执行差分预言机 (formal/Main.lean -> lake exe qm-oracle)"]
    VECTORS["已提交离线黄金向量 (formal/vectors/*.v1.json)"]
    FUZZ["可选 Dev/CI 随机差分模糊测试"]

    subgraph TESTS["离线一致性验证套件 (--locked --offline, 零新增 Cargo 依赖)"]
        T1["Rust quota-core 差分测试 (crates/quota-core/tests/formal_conformance.rs)"]
        T2["Rust 调度与几何一致性测试 (quota-adapters / apps/native, M2-M3)"]
        T3["Node Web UI 常量与预览对等测试 (apps/web-host/tests/, M3)"]
    end

    subgraph PROD["生产交付产物"]
        P1["Native 悬浮窗、SDF 悬浮球与托盘 (ai-quota-native.exe)"]
        P2["按需隔离 WebView2 主控台 (quotamochi-web-host.exe)"]
        P3["本地 Agent CLI 调度器与终端看板 (aqd / ai-quota-tui)"]
    end

    GATE --> ORACLE
    ORACLE --> VECTORS
    ORACLE -.-> FUZZ
    VECTORS --> T1
    VECTORS --> T2
    VECTORS --> T3
    FUZZ -.-> T1
    T1 --> P3
    T1 --> P1
    T2 --> P1
    T3 --> P2
```

### 4.2 已落地的 `formal/` 目录结构

```text
formal/
├── lean-toolchain                  # leanprover/lean4:v4.16.0 (pinned)
├── lakefile.toml                   # lib QuotaMochi + exe qm-oracle (zero external deps)
├── lake-manifest.json              # 空依赖锁定清单
├── QuotaMochi.lean                 # 根模块聚合导入
├── Main.lean                       # qm-oracle 确定性 JSON 黄金向量生成器
├── QuotaMochi/
│   ├── QueryLattice.lean           # 子系统 1：13 项验收定理
│   ├── CreditPools.lean            # 子系统 2：14 项验收定理
│   ├── SnapshotScheduler.lean      # 子系统 3：15 项验收定理
│   ├── Lifecycle.lean              # 子系统 4：9 项验收定理
│   ├── WidgetGeometry.lean         # 子系统 6：14 项验收定理
│   └── AxiomAudit.lean             # 集中 #print axioms 门禁（65/65 定理，0 sorryAx）
└── vectors/                        # 已提交的离线黄金向量（供 cargo test / node 消费）
    ├── spec-constants.v1.json      # 共享数值边界、退避表与弹簧参数常量清单
    ├── query-lattice.v1.json       # 10 组订阅可用性案例 + 正交性 + 路由排序向量
    ├── credit-pools.v1.json        # 8 组编解码 + D1..D61 + 31 批重叠 + 零捏造/过期/自定义安全
    └── widget-geometry.v1.json     # 9 组悬停不变网格 + Q3 零空洞 + 8 组悬浮球 + 弹簧收敛轨迹
```

### 4.3 已验证的 65 项旗舰定理清单（`formal/QuotaMochi/AxiomAudit.lean`）

```lean
-- Subsystem 1: QuotaMochi.QueryLattice (13 theorems)
#print axioms QuotaMochi.QueryLattice.projection_invariance
#print axioms QuotaMochi.QueryLattice.conjunctive_availability_iff
#print axioms QuotaMochi.QueryLattice.hidden_exhausted_window_still_blocks
#print axioms QuotaMochi.QueryLattice.conservative_exhausted_past_reset
#print axioms QuotaMochi.QueryLattice.blocker_supremum_sound
#print axioms QuotaMochi.QueryLattice.blocker_unknown_no_fabrication
#print axioms QuotaMochi.QueryLattice.strict_fresh_monotone
#print axioms QuotaMochi.QueryLattice.decreasing_remaining_monotone
#print axioms QuotaMochi.QueryLattice.non_subscription_targets_have_empty_windows
#print axioms QuotaMochi.QueryLattice.balance_only_skips_ghost_subscription
#print axioms QuotaMochi.QueryLattice.routing_available_strictly_precedes_unavailable
#print axioms QuotaMochi.QueryLattice.sorted_available_prefix
#print axioms QuotaMochi.QueryLattice.recommended_is_available_head

-- Subsystem 2: QuotaMochi.CreditPools (14 theorems)
#print axioms QuotaMochi.CreditPools.parseMinor_formatPlain_roundtrip
#print axioms QuotaMochi.CreditPools.half_open_boundary
#print axioms QuotaMochi.CreditPools.checkin_d1_to_d30_ramp
#print axioms QuotaMochi.CreditPools.checkin_d31_minus_1s_half_open
#print axioms QuotaMochi.CreditPools.checkin_d31_steady
#print axioms QuotaMochi.CreditPools.checkin_31_lot_staggered_overlap
#print axioms QuotaMochi.CreditPools.checkin_d31_to_d61_decay
#print axioms QuotaMochi.CreditPools.checkin_d61_zero
#print axioms QuotaMochi.CreditPools.no_total_no_pct
#print axioms QuotaMochi.CreditPools.official_remaining_preserved_and_mismatch_flagged
#print axioms QuotaMochi.CreditPools.past_expiry_forces_stale_and_unavailable
#print axioms QuotaMochi.CreditPools.cross_unit_switch_isolates_draft
#print axioms QuotaMochi.CreditPools.custom_pool_domain_safety
#print axioms QuotaMochi.CreditPools.custom_and_harness_pools_preserve_zero_fabrication

-- Subsystem 3: QuotaMochi.SnapshotScheduler (15 theorems)
#print axioms QuotaMochi.SnapshotScheduler.applyOutcome_preserves_valid
#print axioms QuotaMochi.SnapshotScheduler.future_skew_forces_stale_regardless_of_ttl
#print axioms QuotaMochi.SnapshotScheduler.ttl_expiry_forces_stale_even_at_max_revision
#print axioms QuotaMochi.SnapshotScheduler.applyStaleness_non_healthy_none
#print axioms QuotaMochi.SnapshotScheduler.applyStaleness_idempotent
#print axioms QuotaMochi.SnapshotScheduler.event_driven_tight_stale_boundary
#print axioms QuotaMochi.SnapshotScheduler.extBackoffSecs_bounds_and_cap
#print axioms QuotaMochi.SnapshotScheduler.extBackoffSecs_monotone
#print axioms QuotaMochi.SnapshotScheduler.auth_expired_non_external_pauses
#print axioms QuotaMochi.SnapshotScheduler.auth_expired_external_backoff_bounded
#print axioms QuotaMochi.SnapshotScheduler.reset_credential_unpauses
#print axioms QuotaMochi.SnapshotScheduler.idle_scheduler_zero_wakeups
#print axioms QuotaMochi.SnapshotScheduler.metadata_edit_zero_probes
#print axioms QuotaMochi.SnapshotScheduler.metadata_edit_commutes_with_poll_step
#print axioms QuotaMochi.SnapshotScheduler.short_alias_orthogonal_to_account_alias

-- Subsystem 4: QuotaMochi.Lifecycle (9 theorems)
#print axioms QuotaMochi.Lifecycle.silent_reader_window_safe
#print axioms QuotaMochi.Lifecycle.interactive_close_is_cancelled
#print axioms QuotaMochi.Lifecycle.demo_mode_zero_side_effects
#print axioms QuotaMochi.Lifecycle.stale_generation_event_rejected
#print axioms QuotaMochi.Lifecycle.cancel_updater_preserves_checked
#print axioms QuotaMochi.Lifecycle.cancel_invalidates_inflight_events
#print axioms QuotaMochi.Lifecycle.uninstall_stop_before_cleanup
#print axioms QuotaMochi.Lifecycle.reparse_point_aborts_before_mutation
#print axioms QuotaMochi.Lifecycle.uninstall_preserves_user_files

-- Subsystem 6: QuotaMochi.WidgetGeometry (14 theorems)
#print axioms QuotaMochi.WidgetGeometry.widget_grid_hover_invariant
#print axioms QuotaMochi.WidgetGeometry.widget_grid_vertical_bounds
#print axioms QuotaMochi.WidgetGeometry.widget_grid_whole_row_viewport
#print axioms QuotaMochi.WidgetGeometry.credit_footer_hover_invariant
#print axioms QuotaMochi.WidgetGeometry.credit_footer_non_chasm_bound
#print axioms QuotaMochi.WidgetGeometry.credit_footer_exact_hug_when_tall
#print axioms QuotaMochi.WidgetGeometry.ball_visual_semantic_unity
#print axioms QuotaMochi.WidgetGeometry.ball_zero_percent_zero_arc
#print axioms QuotaMochi.WidgetGeometry.ball_full_percent_full_arc
#print axioms QuotaMochi.WidgetGeometry.ball_arc_monotone
#print axioms QuotaMochi.WidgetGeometry.spring_energy_strict_contraction
#print axioms QuotaMochi.WidgetGeometry.spring_settled_absorbing_zero_wakeups
#print axioms QuotaMochi.WidgetGeometry.spring_terminates_finite_steps
#print axioms QuotaMochi.WidgetGeometry.spring_interruptible_preserves_velocity
```

### 4.4 已生成的 4 份离线黄金向量清单（`formal/vectors/*.v1.json`）

| 向量文件 | 核心内容与覆盖边界 | 离线消费测试套件 |
| --- | --- | --- |
| `formal/vectors/spec-constants.v1.json` | `maxRevision`（`2^53 - 1`）、`maxClockSkewSecs`（`300`）、`creditStaleAgeSecs`（`1800`）、`lotValiditySecs`（`2592000`）、`maxWidgetCreditPools`（`4`）、`widgetMin/Max`（`[140, 44]` / `[720, 640]`）、`externalLoginBackoffSecs`（`[60, 120, 240, 480, 900, 900]`）与 60Hz 弹簧参数。 | `crates/quota-core/tests/formal_conformance.rs`（已接入）；M2–M3 扩展至 `apps/native` 与 `apps/web-host`。 |
| `formal/vectors/query-lattice.v1.json` | 10 组订阅联合可用性案例（含隐藏 `1m` 耗尽投影不变性、多阻塞上确界、同时刻按 `horizon` 破平、未知重置零捏造、Q5 保守过重置、`strictFresh` 切换、禁用账号与 `NaN` 无效限额）+ 余额/积分池正交性 + `Reset`/`Remaining` 路由排序与 `recommended`。 | `crates/quota-core/tests/formal_conformance.rs`（已接入，100% 匹配）。 |
| `formal/vectors/credit-pools.v1.json` | 8 组 `scale 0..9` 整数编解码往返、D1..D61（含 `D31-1s` 半开边界）滑窗检查点、31 批错峰重叠、无总额零百分比捏造、Harness 过到期点强制 `stale_past_expiry`、跨单位区域切换隔离及自定义池防遍历安全校验。 | `crates/quota-core/tests/formal_conformance.rs`（已接入，100% 匹配）。 |
| `formal/vectors/widget-geometry.v1.json` | 9 组 `[140..720] × [44..360]` 悬停不变网格、3 组 Q3 零空洞积分池停靠（含 6 池收敛至 4 池上限）、8 组悬浮球视觉语义统一（含 `0% ⇒ 0` 弧与越界钳位）及 2 组弹簧平衡态收敛/中途打断轨迹。 | M2–M3 接入 `apps/native/tests/lean_geometry_conformance.rs` 与 `apps/web-host/tests/lean_wire_parity_test.cjs`。 |

### 4.5 务实的 Lean ↔ Rust / Node 差分预言机桥接

跳过高维护成本的 Aeneas / hax 自动抽取，坚持 **已证规范 + 确定性可执行差分预言机**：
1. 每次修改 `formal/QuotaMochi/*.lean` 后运行 `lake build && lake exe qm-oracle` 重新导出 `formal/vectors/*.v1.json` 并提交入库；
2. 离线 Rust 测试通过 `include_str!` 直接内嵌黄金向量，无需安装 Lean 即可在任意机器运行 `cargo test --workspace --release --locked --offline` 验证 100% 行为等价；
3. Node 端对等测试消费同一份 `spec-constants.v1.json` 与 `widget-geometry.v1.json`，将 Rust、Web UI 与 Lean 锁定在唯一真源上。

---

## 5. 分阶段实施路线图与当前进度（M0 → M3）

| 阶段 | 状态 | 工作范围与交付物 | 硬性退出门禁 |
| --- | --- | --- | --- |
| **M0**：工具链、Q1–Q6 签核与可用性证明 | **已完成 ✅** | 锁定 Q1–Q6；部署原生 Windows Lean 4.16.0 离线工具链（`<ELAN_HOME>`）；建成 `formal/` 零 Mathlib 工程；完成 `QueryLattice.lean`（13 定理）并导出 `spec-constants.v1.json` 与 `query-lattice.v1.json`。 | `lake build` 238ms 增量 / 12.25s 全量，**0 `sorry`**；`quota-core` 通过全部可用性黄金向量。 |
| **M1**：积分池守恒、状态机、生命周期与几何核心证明 | **已完成 ✅** | 提前闭环 `CreditPools.lean`（14 定理，含 Q2 自定义与 Harness 安全）、`SnapshotScheduler.lean`（15 定理）、`Lifecycle.lean`（9 定理）、`WidgetGeometry.lean`（14 定理，含 Q3、悬浮球语义统一与弹簧收敛）与 `AxiomAudit.lean`（**65/65 定理通过**）；导出 `credit-pools.v1.json` 与 `widget-geometry.v1.json`；落地 `crates/quota-core/tests/formal_conformance.rs`。 | **65/65 定理 0 `sorry`、0 自定义公理**；`cargo test -p quota-core --test formal_conformance --locked --offline` **100% 通过**。 |
| **M2**：线协议投影证明与扩展向量导出 | **进行中** | 补齐 `WireProjection.lean`（10 语言枚举双射、只写密钥隐藏、非 CJK 语言零 CJK 定律）；扩展导出 `state-machine.v1.json` 与 `lifecycle.v1.json` 黄金向量；落地 `quota-adapters` 调度器一致性测试。 | `lake build` 0 `sorry` + 新增定理全部进入 `AxiomAudit.lean` 门禁。 |
| **M3**：全端一致性门禁与零漂移收口 | **待收口** | 接入 `apps/native/tests/lean_geometry_conformance.rs` 与 `apps/web-host/tests/lean_wire_parity_test.cjs`；验证 Wave 2 全部重构（Q1 退役、SDF 悬浮球与弹簧引擎、`preview.js` 4 池对齐、`store.js`/`api.js` 常量对齐、10 语言本地化与主流提供方底线）与预言机 0 漂移；启用 CI 合并门禁。 | `lake build`（0 `sorry`）+ `cargo test --workspace --release --locked --offline` + Node 套件 **100% 通过**，跨端漂移数为 0。 |
