# 原生额度账本接口

额度快照、显示描述和用户选择各有一份数据。采集保持现有 QuotaSnapshot v1。显示层使用单独版本的 [额度目录](contracts/display-catalog.v1.schema.json) 和 [显示配置](contracts/display-config.v1.schema.json)，SQLite 负责保存后者。

## 额度目录

一条显示项可以是一组时间额度、一个余额或一个其他指标。

| 类型 | 稳定 ID 示例 | 读数 |
| --- | --- | --- |
| 账号的主额度 | `display:codex-local:main` | 三个可空窗口 `5h / 1w / 1m` |
| 模型组 | `display:antigravity-local:gemini`、`display:antigravity-local:others` | 组内各自的时间窗口和重置时刻 |
| 余额 | `display:codex-local:balance:credits`、`display:deepseek-api:balance:balance-usd` | 原始十进制数值和单位 |
| 其他指标 | `display:external:other:fixed-30d` | 上游标签、额度类型和实际重置 |

`DisplayCatalog::validate` 校验 ID、标签和互斥绑定。同一账号的同一原始 Meter 只能绑定一次。窗口绑定可带已知的周期语义和秒数，自然周期不带固定秒数。未知属性省略。老快照中的标准窗口保持可读，自定义 Harness 可用标准窗口 ID 或任意合法的指标 ID。应用把未绑定的指标独立展示，避免固定 30 天混入自然月。

内置 Antigravity 在适配器中维护组描述。组和账号各有自己的稳定 ID，映射与观察都来自同一次采集。新增组通过描述进入通用显示层。凭据与轮询仍按连接账号保存。带重置窗口的积分按额度百分比显示，采集数据保留原始积分。独立余额显示原始数值和单位。暂无一手数据可声明额度不限额或余额到期时刻。

## 在界面消费

```rust
let snapshots = model.visible_accounts();
let catalog = model.display_catalog(&snapshots);
let config = model.active_display_config();
let items = quota_core::display::resolve_display_items(&snapshots, &catalog, config);
```

- `items` 的顺序由 `config.items` 唯一确定。总览和 TUI 取 `item.selection.enabled`。悬浮窗用 `item.visible_in_widget()`，选择器列出所有当前项目。按来源或状态筛选时保留得到的顺序。
- 通用行标题用 `item.label(compact)`。默认看完整短名称，340 逻辑像素可选用内置简称，用户别名优先。`item.item.id` 用于选择、拖拽和 UI ID。`item.snapshot.account.id` 用于账号详情、缓存和燃烧数据。
- 组内 `item.windows` 按 `WindowKey::ALL` 依次对应 5h、1w、1m。空格显示淡色短横线，已测得的 0% 仍显示空进度条和 0%。明确重置时间才生成倒计时，未知状态用简短文字。桌面两种账本共用 `Appearance.show_monthly` 的列开关，颜色按账号 ID 读取。
- `item.scalar` 用于余额或其他指标。余额使用一条独立全宽行，含数值和单位，保持中性且无比例进度条。其他指标保留原窗口名称。注意这两种行仍和时间额度共享顺序。
- 拖拽手柄独立于标题栏和右下角缩放区。拖动过程中将预览行插到目标位置，让其他行即时让开。松手后用开始拖动时的 revision 和目标的稳定 ID 提交 `DisplayEdit::Move { item, anchor, placement }`。选择项用 `DisplayEdit::SetEnabled`，悬浮窗选择器传 `DisplayScope::Widget`。
- 取消拖动、落在原位或无合法锚点时丢弃预览。事务成功后读取全局新顺序，保存失败或 revision 冲突时恢复已保存顺序并通过 `model.display_notice` 提示。演示使用进程内的显示配置。

## 保存与升级

SQLite 的 `display_config` 表为兼容性迁移，沿用 SQLite WAL 与同一份配置档。首次初始化从布局 v1 中读取 `widget.accounts` 和 `showBalances`。原 layout JSON、Theme v1、账号配置和快照继续按现有路径读写。

- 旧悬浮窗没有过滤列表时启用所有默认项。有限定列表则保留原账号范围，Antigravity 的两组继承同一初始勾选。
- 旧余额开关关闭时，余额初始化为隐藏。开关打开时，主余额按默认策略显示，Codex 备用 Credits 收起。显式启用后，值为零时仍显示。`enabled` 是总览与 TUI 的显示标志，`widgetEnabled` 可进一步缩小悬浮窗范围。
- 账号改名时身份不变。快照暂缺时保留已知组和曾发现的独立指标，数值为空并显示来源状态。新 ID 追加到末尾。账号删除后只保留其排序和选择记录，视图不含已删除的账号。重新连接同一个稳定 ID 会恢复原位置。
- 所有改动基于完整数组中的当前锚点，隐藏项相对顺序不变。SQLite 立即事务在修改前检查预期 revision。无变化时维持原 revision，写失败时回滚配置，预览不提交修改。

## 验收数据

[主场景](../crates/quota-adapters/tests/fixtures/display/ledger-snapshots.v1.json) 和 [边界场景](../crates/quota-adapters/tests/fixtures/display/ledger-edge-cases.v1.json) 是评审用合成快照。真实连接状态由所连接账号的实际观测验证。
