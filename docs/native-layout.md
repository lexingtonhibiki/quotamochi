# 原生布局接口 v1

布局文件使用 UTF-8 JSON。主题工作室的「导入布局」会将文件应用到当前进程并保存，也可以通过 CLI 应用。应用内的悬浮窗和背景设置可继续调整。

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
    "showBalances": false
  },
  "background": null
}
```

| 字段 | 约定 |
| --- | --- |
| `version` | 当前为 `1`。 |
| `dashboard` | 按数组顺序显示 `focus`（下一个瓶颈）和 `accounts`（额度账本）。至少保留一项，每项只写一次。 |
| `dashboardFooter`、`recentUsage`、`burnEffect` | 分别控制总览页脚、近期消耗斜纹和高消耗粒子。缺省均为 `true`。 |
| `showMonthly` | 在悬浮窗与总览中展开 1m 列。缺省 `true`。 |
| `accountColors` | 以账号 ID 为键的 sRGB 色值 `[R, G, B]`，每个分量 0–255。各模型组共享同账号颜色，预警色仍标识紧迫程度。缺省 `{}`。 |
| `widget.width`、`widget.height` | 逻辑像素。宽 340–720，高 66–360，缺省 428×195。 |
| `widget.opacity` | 不透明度 35–100，缺省 100。界面的透明度为 `100 - opacity`。 |
| `widget.accounts` | 填写账号页所列的账号 ID。`null` 显示所有启用账号，`[]` 隐藏所有账号。 |
| `widget.showReset`、`widget.showBalances` | 分别显示倒计时和余额，缺省均为 `true`。 |
| `background` | `null` 使用主题底色。`{"png":"paper.png","opacity":18}` 使用与 JSON 同目录的 PNG，浓度 0–35%。 |

导入接受至多 32 KiB 的 JSON。背景 PNG 至多 8 MiB，边长至多 2048 像素，总面积至多 200 万像素。应用用居中覆盖方式绘制背景，并保留文件引用。布局和图片可作为一组分享。外部编辑后可再次导入，应用会重新读取布局和图片。无效布局会保留当前设置。颜色、密度与数值显示偏好使用独立的 Theme v1 文件。
