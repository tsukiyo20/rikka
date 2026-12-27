<div align="center">
  <img src="apps/desktop/Rikka.svg" width="88" height="88" alt="Rikka 图标">
  <h1>Rikka</h1>
  <p><strong>多台电脑，一个工作空间。</strong><br>
  在 Mac 和 Windows 之间共享键鼠与剪贴板，跨机传输文件，切换显示器输入源，恢复窗口布局。<br>
  免费开源 · 局域网加密直连 · 无需账号</p>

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
    <strong><a href="https://rikka.tsukiyooo.com/download/Rikka.dmg">下载 Mac 版</a></strong> ·
    <strong><a href="https://rikka.tsukiyooo.com/download/Rikka.msi">下载 Windows 版</a></strong> ·
    <a href="https://rikka.tsukiyooo.com/zh-CN/guide/">使用指南</a> ·
    <a href="https://rikka.tsukiyooo.com/zh-CN/privacy/">隐私政策</a>
  </p>
</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/desk-dark.webp">
  <img src="docs/media/desk-light.webp" alt="两台 Mac 和一台 Windows 电脑并排摆放的桌面示意">
</picture>

<p align="center">
  <a href="https://rikka.tsukiyooo.com/zh-CN/#demo">在浏览器里试一试</a>　·　
  <a href="#首次安装与安全提示">首次安装提示</a>　·　<a href="https://github.com/tsukiyolab/rikka/releases/latest">GitHub 备用下载</a>
</p>

https://github.com/user-attachments/assets/9b0f909d-d40e-4d50-8a3c-badc99383b09

**第一次使用？** 在两台电脑上打开 Rikka，在「设备」里核对配对码，再把鼠标移过「工作空间」中的蓝线。[跟着指南试一次](https://rikka.tsukiyooo.com/zh-CN/guide/#pair)

## 让桌上的电脑一起工作

每台电脑继续运行自己的应用。即使各用一块屏幕，也能共享键鼠、复制粘贴和传文件。只有切换实体显示器输入源时，才需要兼容的显示器。

- **一套键鼠，随时换机。** 鼠标移过屏幕边缘，键盘跟着切换。Rikka 采用对等连接，任何一台电脑都能发起控制。把连接键鼠的电脑与其他电脑逐一配对，就可以在多块屏幕之间连续移动。
- **文件跟着工作走。** 在 Mac 上截图，到 Windows 文档里粘贴。选好素材后，将整个文件夹拖到文件灵动岛，发给剪辑用的电脑。
- **同一张桌子，几种用法。** 平时 Mac 和 PC 各用一块屏幕。剪辑时，在 Mac 上切换显示器输入源并应用「剪辑」工作空间，让两块屏幕都显示 Mac 的内容，预览和时间线窗口也回到保存的位置。

<details>
<summary>键鼠一直插在 PC 上，两块屏幕都切给 Mac 后还能用吗？</summary>

可以。先在 PC 的工作空间里将 Mac 设为所有屏幕都切走后的键鼠转发目标。两端要保持连接、开启键鼠共享，PC 仍需能检测到这些显示器，且 Rikka 中的屏幕归属要与实际输入源相符。

显示器切源需要兼容 DDC/CI、绑定输入端口并在两端授权。如果显示器自带硬件 KVM，切换输入时也可能一起切走 USB 键鼠。[查看配置步骤](apps/desktop/README.md#forward-input-when-all-local-displays-show-other-computers)

</details>

## 你的桌面，你来排列

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/workspace-dark.png">
  <img width="680" src="docs/media/workspace.png" alt="Rikka 工作空间界面，Mac 与 Windows 并排排列，蓝色边缘代表鼠标可穿越的共享边界。">
</picture>
</p>

在工作空间里拖动电脑，让对应的屏幕边缘相接。**蓝线就是鼠标可以穿过的位置。** 同一台电脑上的多块显示器作为一组移动，组内位置跟随系统显示设置。

### 保存和切换工作空间

从工作空间名称菜单保存「办公」「剪辑」等布局。还可以为每套布局记住本机已打开的窗口位置。笔记本重新连接、显示器恢复到指定排列，或某个应用切到前台时，场景自动化可以帮你应用预设。

**单独应用布局不会切换显示器信号源。** 需要改变屏幕归属时，选择切换输入源并应用布局，确认变更后再执行。显示器切源、窗口位置恢复和场景自动化目前均为 Beta 功能。 [试试切换显示器输入源](https://rikka.tsukiyooo.com/zh-CN/#displays)

### 文件怎么传？

[体验复制粘贴](https://rikka.tsukiyooo.com/zh-CN/?demo=clipboard#demo) · [试试拖放文件](https://rikka.tsukiyooo.com/zh-CN/?demo=files#demo)

| 你想做什么 | 用哪个功能 | 操作方式 |
| --- | --- | --- |
| 把截图、富文本或小文件放进正在编辑的内容 | 剪贴板同步 | 在一台电脑复制，去另一台粘贴。兼容版本按需读取文件内容 |
| 把一整个项目交给另一台电脑 | 文件灵动岛 / 设备卡片 | 拖入文件或文件夹，选择接收设备，按提示确认 |
| 直接放进对面的文件夹或应用 | 跨屏拖放 | 拖到共享边缘，按提示选择落点。连续拖放仍在实验阶段 |

剪贴板文件每批最多 1,024 项、合计 256 MiB。更大的项目建议通过「文件传输」发送。

剪贴板管理器也可能在你粘贴前请求文件。接收前确认适用于设备直发和边缘松手发送，剪贴板文件与连续拖放不会再次询问。[查看传输与权限说明](https://rikka.tsukiyooo.com/zh-CN/privacy/#files)

<details>
<summary>日常技巧 · 设备快捷键、触控板、全屏保护、同步锁屏和网络唤醒</summary>

| 场景 | 在 Rikka 中怎么做 |
| --- | --- |
| 用 MacBook 控制 PC | 开启触控板手势转发，用双指缩放或多指轻扫 |
| 用 Windows 键盘操作 Mac | 开启 Mac 键盘自动映射，让 Ctrl 对应 ⌘，或自定义改键 |
| 全屏演示或游戏 | 开启全屏锁定，防止鼠标误入另一台电脑 |
| 不想把鼠标移到边缘 | 设置设备切换快捷键，再按一次返回本机 |
| 离开工位 | 从托盘选择「锁定全部设备」。想在本机锁屏时自动锁定其他电脑，可开启「自动同步锁屏」。在共享设置中可逐台关闭「允许远程锁屏」。未确认的设备请直接检查。 |
| 另一台电脑休眠了 | 在「设备」里选择「唤醒」，需硬件和网络支持 Wake-on-LAN |

</details>

## 原生界面与输入性能

- **Rust + [NSH](https://nsh.dev/)** 构建原生桌面界面，不依赖 WebView。支持简体中文、繁體中文、English、日本語和 한국어。
- **默认发送上限为 500 Hz。** 穿过边缘时保留越过边界的移动距离。选择自动模式后，可在 125、250、500、1000 Hz 之间调整，遇到丢包或延迟升高时降档，网络稳定后逐步恢复。
- **高回报率鼠标**可尝试实验性的 2000、4000、8000 Hz 档位。这些数字表示配置的发送上限，实际到达频率取决于设备、系统与网络。
- **同时连着网线和 Wi-Fi？** 配对和重连时，Rikka 会比较可用路径的握手时间、往返延迟、丢包和近期稳定性，选择连接路径。

查看 [传输策略模拟](tools/rikka-lab/README.md) 和 [局域网测试方法](tools/rikka-link/README.md)。模拟结果不能代表真实的端到端输入延迟。

## 本地连接与隐私

通过 mDNS 发现附近电脑，首次直接配对时核对 6 位数字。已与两台电脑配对的设备也可以引荐它们直接配对，免去再次核码。配对后使用加密 QUIC 直连。键鼠、剪贴板和文件直接在设备间传输，无需账号或云端中转。

**新配对默认允许双向键鼠控制和剪贴板同步。** 只与信任的电脑配对。你可以在「协同」里逐台调整权限，也可以从托盘暂停键鼠，让文件继续传输。

Windows 使用 DPAPI 保护本机身份密钥，macOS 使用独立的本地密钥文件。[了解数据处理与系统权限](https://rikka.tsukiyooo.com/zh-CN/privacy/)

## 快速开始

| 平台 | 安装方式 |
| --- | --- |
| macOS · Apple 芯片和 Intel | [下载通用版 DMG](https://rikka.tsukiyooo.com/download/Rikka.dmg)，将 Rikka 拖入「应用程序」 |
| Windows x64 | [下载 MSI](https://rikka.tsukiyooo.com/download/Rikka.msi) 安装，或从 [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest) 下载并完整解压便携版 ZIP。ARM64 尚未验证 |

### 首次安装与安全提示

请从 [Rikka 官网](https://rikka.tsukiyooo.com/zh-CN/) 或 [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest) 下载。请核对版本和来源，也可对照 GitHub 对应版本 Assets 下的 SHA-256 校验安装包。仅在确认可信后继续。

**macOS** · 当前版本尚未通过 Apple 公证。将 Rikka 拖入「应用程序」并尝试打开。如果提示无法验证开发者，请前往「系统设置 → 隐私与安全性」，找到 Rikka，点击[仍要打开](https://support.apple.com/zh-cn/102445)。

如果仅因下载隔离而无法打开，也可以在「终端」运行以下命令，移除 Rikka 的隔离标记后再启动：

```sh
xattr -d com.apple.quarantine /Applications/Rikka.app
```

**Windows** · 当前安装包和便携版尚未进行代码签名。如果 [SmartScreen](https://learn.microsoft.com/windows/apps/package-and-deploy/publish-first-app) 提示「Windows 已保护你的电脑」，请点击「更多信息」，核对文件名和来源后选择「仍要运行」。如果防火墙询问网络访问权限，请仅允许可信的专用网络。

> 如果系统提示文件已损坏或检测到恶意软件，请停止安装，并从官方渠道重新下载。

### 配对与跨屏

1. **打开应用。** 将电脑连接到同一个可信局域网。只要通信协议兼容，不同版本的 Rikka 也能互连。允许访问本地网络，Mac 还需要「辅助功能」权限。
2. **配对一次。** 在「设备」里点击「配对」，确认两边显示的 6 位数字完全一致，再分别确认。配对后自动重连。搜不到时可以尝试通过 IP 地址连接。
3. **试一次跨屏。** 在「工作空间」里排好电脑，把鼠标移过蓝线，点击对面的输入框，打几个字，再滑回来。

如需体验测试版，在各台电脑的「通用 → 更新通道」选择 Beta。[查看安装与排障指南](https://rikka.tsukiyooo.com/zh-CN/guide/)

## 兼容性与反馈

显示器切源和窗口恢复的效果会因系统、硬件、扩展坞和接线方式而异。[查看兼容性清单](https://rikka.tsukiyooo.com/zh-CN/compatibility/) · [分享显示器实测结果](https://github.com/tsukiyolab/rikka/issues/new?template=monitor.yml)

如果在你的设备上遇到问题，欢迎[提交 Issue](https://github.com/tsukiyolab/rikka/issues/new?template=bug_report.yml)，附上两端的系统版本、Rikka 版本和复现步骤。涉及显示器时，也请注明型号和连接方式。欢迎通过 [Pull Request](CONTRIBUTING.md) 贡献修复、补充测试或完善文档。

## 路线图

- [ ] Linux 桌面端支持（Wayland 与 X11）
- [ ] 跨屏连续文件拖拽从实验性功能转正
- [ ] 持续优化 2000–8000 Hz 超高回报率在 Wi-Fi 与有线局域网下的表现
- [x] 支持通过 IP 地址配对（适用于禁用 mDNS 但设备可以直连的网络）
- [ ] 扩展更多工作空间自动化触发器与多设备拓扑预设

## 文档与社区

- **用户文档：** [首次连接与排障指南](docs/start.md) · [详细功能说明](apps/desktop/README.md) · [隐私与权限说明](docs/privacy.md) · [更新日志](CHANGELOG.md)
- **安全反馈：** [安全漏洞报告流程](SECURITY.md)
- **参与贡献：** [贡献指南](CONTRIBUTING.md) · [构建与代码架构](DEVELOPMENT.md) · [发布指南](apps/desktop/release/README.md)

基于 Rust 与 [NSH](https://nsh.dev/) 构建，采用 [GPL-3.0-only](LICENSE) 许可证开源。
