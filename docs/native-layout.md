# 原生布局接口 v1

布局文件使用 UTF-8 JSON。在「外观与设置 → 外观」导入布局后，会应用并保存文件，也可以通过 CLI 应用。应用内的悬浮窗和背景设置可继续调整。

```powershell
.\ai-quota-native.exe --import-layout 'C:\MyLayouts\quota-layout.json'
```

```json
{
  "version": 1,
  "dashboard": ["accounts", "focus"],
  "dashboardFooter": false,
  "recentUsage": true,
  "burnEffect": true,
  "showMonthly": false,
  "accountColors": {
    "opencode-go-app": [36, 100, 187]
  },
  "widget": {
    "width": 428,
    "height": 108,
    "opacity": 88,
    "accounts": ["opencode-go-app", "opendesign-local"],
    "showReset": true,
    "showBalances": false,
    "showMonthly": false,
    "scale": 100
  },
  "background": null
}
```

| 字段 | 约定 |
| --- | --- |
| `version` | 当前为 `1`。 |
| `dashboard` | 按数组顺序显示 `focus`（下一个瓶颈）和 `accounts`（额度账本）。至少保留一项，每项只写一次。 |
| `dashboardFooter`、`recentUsage`、`burnEffect` | 分别控制总览页脚、近期消耗斜纹和高消耗粒子。缺省均为 `true`。 |
| `sampleIntervalSeconds` | 桌面端自动查询额度的全局周期，允许 10–60 秒，缺省 60 秒。额度消耗动效使用同一个周期。 |
| `showMonthly` | 在总览中展开 1m 列。缺省 `true`。 |
| `accountColors` | 以账号 ID 为键的 sRGB 色值 `[R, G, B]`，每个分量 0–255。各模型组共享同账号颜色，预警色仍标识紧迫程度。缺省 `{}`。 |
| `widget.width`、`widget.height` | 双列、100% 缩放时的逻辑尺寸。缺省 224×88，列数变化会自动调整宽度。 |
| `widget.opacity` | 不透明度 35–100，缺省 100。界面的透明度为 `100 - opacity`。 |
| `widget.accounts` | 填写账号页所列的账号 ID。`null` 显示所有启用账号，`[]` 隐藏所有账号。 |
| `widget.showReset`、`widget.showBalances` | 分别显示倒计时和余额，缺省均为 `true`。 |
| `widget.showMonthly`、`widget.scale` | 悬浮窗独立月列开关和缩放。默认隐藏月列，缩放支持 90、100 和 115。 |
| `widget.compactBall` | 是否收成悬浮球。缺省 `false`。展开时恢复保存的悬浮窗尺寸。 |
| `background` | `null` 使用主题底色。`{"png":"paper.png","opacity":18}` 使用与 JSON 同目录的 PNG，浓度 0–35%。 |

导入接受至多 32 KiB 的 JSON。背景 PNG 至多 8 MiB，边长至多 2048 像素，总面积至多 200 万像素。应用用居中覆盖方式绘制背景，并保留文件引用。布局和图片可作为一组分享。外部编辑后可再次导入，应用会重新读取布局和图片。无效布局会保留当前设置。颜色、密度与数值显示偏好使用独立的 Theme v1 文件。
