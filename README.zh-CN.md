<div align="center">
  <img src="apps/desktop/Rikka.svg" width="88" height="88" alt="Rikka 图标">
  <h1>Rikka</h1>
  <p><strong>多台电脑，一个工作区。</strong><br>
  在 Mac 和 Windows 之间共享键鼠、复制文件，按工作需要切换显示器和窗口布局。</p>

  <p>
    <a href="https://github.com/tsukiyolab/rikka/releases/latest"><img src="https://img.shields.io/github/v/release/tsukiyolab/rikka?style=flat&logo=github&logoColor=white&labelColor=24292f&color=0969da" alt="最新版本"></a>
    <a href="DEVELOPMENT.md"><img src="docs/media/badges/rust.svg" alt="Rust Edition 2024"></a>
    <a href="https://nsh.dev/"><img src="docs/media/badges/nsh.svg" alt="NSH Native UI"></a>
    <a href="#快速开始"><img src="docs/media/badges/macos.svg" alt="macOS"></a>
    <a href="#快速开始"><img src="docs/media/badges/windows.svg" alt="Windows x64"></a>
    <a href="LICENSE"><img src="docs/media/badges/license.svg" alt="GPL-3.0-only"></a>
  </p>

  <p>
    <a href="README.md">English</a> · <strong>简体中文</strong>
    &nbsp;|&nbsp;
    <a href="https://rikka.tsukiyooo.com/zh-CN/">官网</a> ·
    <strong><a href="https://github.com/tsukiyolab/rikka/releases/latest">下载</a></strong> ·
    <a href="https://rikka.tsukiyooo.com/zh-CN/guide/">使用指南</a> ·
    <a href="https://rikka.tsukiyooo.com/zh-CN/privacy/">隐私政策</a>
  </p>
</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/desk-dark.webp">
  <img src="docs/media/desk-light.webp" alt="两台 Mac 和一台 Windows 电脑并排摆放的桌面示意">
</picture>

<p align="center">
  <a href="https://github.com/user-attachments/assets/9b0f909d-d40e-4d50-8a3c-badc99383b09">▶ 观看 30 秒演示</a>　·　
  <a href="https://rikka.tsukiyooo.com/zh-CN/#demo">在浏览器里试一试</a>　·　
  <a href="https://rikka.tsukiyooo.com/zh-CN/#top">从官网下载 Mac / Windows 版</a>
</p>

## 让桌上的电脑一起工作

Rikka 是一款面向 macOS 和 Windows 的开源多机协同工具。电脑通过局域网加密直连，各自运行自己的应用，无需注册账号。

- **一套键鼠，随时换机。** 鼠标移过屏幕边缘，键盘跟着切换。Rikka 的软件 KVM 采用对等连接，任何一台电脑都能发起控制。把连接键鼠的电脑与其他电脑逐一配对，就可以在多块屏幕之间连续移动。
- **文件跟着工作走。** 在 Mac 上截图，到 Windows 文档里粘贴。选好素材后，将整个文件夹拖到文件灵动岛，发给剪辑用的电脑。
- **同一张桌子，几种用法。** 平时 Mac 和 PC 各用一块屏幕。剪辑时，在 Mac 上切换显示器输入源并应用「剪辑」工作区，让两块屏幕都显示 Mac 的内容，预览和时间线窗口也回到保存的位置。

<details>
<summary>键鼠一直插在 PC 上，两块屏幕都切给 Mac 后还能用吗？</summary>

可以。先在 PC 的工作区里将 Mac 设为所有屏幕都切走后的键鼠转发目标。两端要保持连接、开启键鼠共享，PC 仍需能检测到这些显示器，且 Rikka 中的屏幕归属要与实际输入源相符。

显示器切源需要兼容 DDC/CI、绑定输入端口并在两端授权。如果显示器自带硬件 KVM，切换输入时也可能一起切走 USB 键鼠。[查看配置步骤](apps/desktop/README.md#forward-input-when-all-local-displays-show-other-computers)

</details>

## 你的桌面，你来排列

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/workspace-dark.png">
  <img width="680" src="docs/media/workspace.png" alt="Rikka 工作区界面，Mac 与 Windows 并排排列，蓝色边缘代表鼠标可穿越的共享边界。">
</picture>
</p>

在工作区里拖动电脑，让对应的屏幕边缘相接。**蓝线就是鼠标可以穿过的位置。** 同一台电脑上的多块显示器作为一组移动，组内位置跟随系统显示设置。

### 保存和切换工作区

从工作区名称菜单保存「办公」「剪辑」等布局。还可以为每套布局记住本机已打开的窗口位置。笔记本重新连接、显示器恢复到指定排列，或某个应用切到前台时，场景自动化可以帮你应用预设。

**单独应用布局不会切换显示器信号源。** 需要改变屏幕归属时，选择切换输入源并应用布局，确认变更后再执行。显示器切源、窗口位置恢复和场景自动化目前均为 Beta 功能。

### 文件怎么传？

| 你想做什么 | 用哪个功能 | 操作方式 |
| --- | --- | --- |
| 把截图、富文本或小文件放进正在编辑的内容 | 剪贴板同步 | 在一台电脑复制，去另一台粘贴。兼容版本按需读取文件内容 |
| 把一整个项目交给另一台电脑 | 文件灵动岛 / 设备卡片 | 拖入文件或文件夹，选择接收设备，按提示确认 |
| 直接放进对面的文件夹或应用 | 跨屏拖放 | 拖到共享边缘，按提示选择落点。连续拖放仍在实验阶段 |

剪贴板文件每批最多 1,024 项、合计 256 MiB。更大的项目建议通过「文件传输」发送。

## 原生界面与输入性能

- **Rust + [NSH](https://nsh.dev/)** 构建原生桌面界面，不依赖 WebView。支持简体中文、繁體中文、English、日本語和 한국어。
- **鼠标默认以 500 Hz 发送。** 穿过边缘时保留越过边界的移动距离。自动模式可在 125、250、500、1000 Hz 之间调整，遇到丢包或延迟升高时降档，网络稳定后逐步恢复。
- **高回报率鼠标**可尝试实验性的 2000、4000、8000 Hz 档位。这些数字表示配置的发送上限，实际到达频率取决于设备、系统与网络。
- **同时连着网线和 Wi-Fi？** 配对和重连时，Rikka 会比较可用路径的握手时间、往返延迟、丢包和近期稳定性，选择连接路径。

<details>
<summary>查看安装体积与空闲资源占用参考</summary>

| 项目 | 早期本机测量值 |
| --- | --- |
| macOS 通用应用包（Apple 芯片与 Intel） | 约 36 MB |
| macOS 空闲物理内存（Apple M4） | 约 31 MB |
| Windows 空闲内存 | 20 多 MB |

这些数据来自早期版本的单机测量。版本、连接设备数量和运行状态都会影响占用。

</details>

## 本地连接与隐私

通过 mDNS 发现附近电脑，核对 6 位配对码后使用加密 QUIC 直连。键鼠、剪贴板和文件直接在设备间传输，无需账号或云端中转。

**新配对默认允许双向键鼠控制和剪贴板同步。** 只与信任的电脑配对。你可以在「协同」里逐台调整权限，也可以从托盘暂停键鼠，让文件继续传输。

Windows 使用 DPAPI 保护本机身份密钥，macOS 使用独立的本地密钥文件。[了解数据处理与系统权限](https://rikka.tsukiyooo.com/zh-CN/privacy/)

## 快速开始

| 平台 | 安装方式 |
| --- | --- |
| macOS · Apple 芯片和 Intel | [下载通用版 DMG](https://rikka.tsukiyooo.com/zh-CN/#top)，将 Rikka 拖入「应用程序」 |
| Windows x64 | [下载 MSI](https://rikka.tsukiyooo.com/zh-CN/#top) 安装，或从 [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest) 下载并完整解压便携版 ZIP。ARM64 尚未验证 |

### 首次安装与安全提示

请从 [Rikka 官网](https://rikka.tsukiyooo.com/zh-CN/) 或 [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest) 下载。只有在确认来源可信时，才继续以下操作。

**macOS** · 当前版本尚未通过 Apple 公证。将 Rikka 拖入「应用程序」并尝试打开。如果提示无法验证开发者，请前往「系统设置 → 隐私与安全性」，找到 Rikka，点击[仍要打开](https://support.apple.com/zh-cn/102445)。

如果仅因下载隔离而无法打开，也可以在「终端」运行以下命令，移除 Rikka 的隔离标记后再启动：

```sh
xattr -d com.apple.quarantine /Applications/Rikka.app
```

**Windows** · 当前安装包和便携版尚未进行代码签名。如果 [SmartScreen](https://learn.microsoft.com/windows/apps/package-and-deploy/publish-first-app) 提示「Windows 已保护你的电脑」，请点击「更多信息」，核对文件名和来源后选择「仍要运行」。如果防火墙询问网络访问权限，请仅允许可信的专用网络。

> 如果系统提示文件已损坏或检测到恶意软件，请停止安装，并从官方渠道重新下载。

### 配对与跨屏

1. **打开应用。** 在同一可信局域网内的电脑上安装相同版本。允许访问本地网络，Mac 还需要「辅助功能」权限。
2. **配对一次。** 在「设备」里点击「配对」，确认两边显示的 6 位数字完全一致，再分别确认。配对后自动重连。搜不到时可以尝试通过 IP 地址连接。
3. **试一次跨屏。** 在「工作区」里排好电脑，把鼠标移过蓝线，点击对面的输入框，打几个字，再滑回来。

如需体验测试版，在各台电脑的「通用 → 更新通道」选择 Beta。[查看安装与排障指南](https://rikka.tsukiyooo.com/zh-CN/guide/)

## 兼容性与反馈

受系统版本、显示器型号和连接方式影响，部分功能可能在某些设备上受到限制，尤其是显示器切源和窗口位置恢复。

如果在你的设备上遇到问题，欢迎[提交 Issue](https://github.com/tsukiyolab/rikka/issues/new?template=bug_report.yml)，附上两端的系统版本、Rikka 版本和复现步骤。涉及显示器时，也请注明型号和连接方式。欢迎通过 [Pull Request](CONTRIBUTING.md) 贡献修复、补充测试或完善文档。

## 路线图

- [ ] Linux 桌面端支持（Wayland 与 X11）
- [ ] 跨屏连续文件拖拽从实验性功能转正
- [ ] 持续优化 2000–8000 Hz 超高回报率在 Wi-Fi 与有线局域网下的表现
- [x] 支持通过 IP 地址配对（适用于禁用 mDNS 但设备可以直连的网络）
- [ ] 扩展更多工作区自动化触发器与多设备拓扑预设

## 文档与社区

- **用户文档：** [首次连接与排障指南](docs/start.md) · [详细功能说明](apps/desktop/README.md) · [隐私与权限说明](docs/privacy.md) · [更新日志](CHANGELOG.md)
- **安全反馈：** [安全漏洞报告流程](SECURITY.md)
- **参与贡献：** [贡献指南](CONTRIBUTING.md) · [构建与代码架构](DEVELOPMENT.md) · [发布指南](apps/desktop/release/README.md)

基于 Rust 与 [NSH](https://nsh.dev/) 构建，采用 [GPL-3.0-only](LICENSE) 许可证开源。
