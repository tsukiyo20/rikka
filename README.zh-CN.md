<div align="center">
  <img src="apps/desktop/Rikka.svg" width="88" height="88" alt="Rikka 图标">
  <h1>Rikka</h1>
  <p><strong>一套键鼠，同时操控你的 Mac 与 Windows 电脑。</strong><br>
  鼠标滑过屏幕边缘即可在另一台电脑上输入，滑回即返回本机。任意一台电脑都可以作为主控端。</p>

  <p>
    <a href="DEVELOPMENT.md"><img src="https://img.shields.io/badge/Rust-Edition%202024-orange?style=flat-square" alt="Rust Edition 2024"></a>
    <a href="apps/desktop/Cargo.toml"><img src="https://img.shields.io/badge/NSH-0.8.0-blue?style=flat-square" alt="NSH 0.8.0"></a>
    <a href="#快速开始"><img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-lightgrey?style=flat-square" alt="支持平台: macOS 与 Windows"></a>
  </p>

  <p>
    <a href="README.md">English</a> · <strong>简体中文</strong>
    &nbsp;|&nbsp;
    <a href="https://github.com/tsukiyo20/rikka/releases">下载版本</a> ·
    <a href="docs/start.md">快速上手</a> ·
    <a href="docs/privacy.md">隐私与权限</a> ·
    <a href="#30-秒演示视频">30 秒演示视频</a>
  </p>
</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/workspace-dark.png">
  <img src="docs/media/workspace.png" alt="Rikka 工作区界面，Mac 与 Windows 并排排列，蓝色边缘代表鼠标可穿越的共享边界。">
</picture>

## 30 秒演示视频

https://github.com/user-attachments/assets/52fd1cab-8134-41d2-a166-158b50acaee6

*30 秒演示视频使用原生应用录制，包含示例设备及键鼠/文件共享动画示意。*

## 核心功能

- **多机并排，触手可及。** 拖动屏幕卡片还原你的真实桌面布局；将第三台电脑直接与主控机配对，即可跨三台设备无缝移动。
- **高回报率与顺滑穿屏。** 支持自适应及最高 **1000 Hz** 稳定回报率，并提供实验性的 **2000 / 4000 / 8000 Hz** 超高回报率档位（适配高刷电竞鼠标），跨屏边缘保留移动动量，告别顿挫。
- **跨设备剪贴板同步。** 在选定设备间共享纯文本、富文本笔记与图片；仅在双方同时开启后才开始同步。
- **免共享盘传文件与文件夹。** 将文件或文件夹拖到设备卡片上即可发送，对端确认后接收；也可按需开启自动文件复制、边缘拖放，或体验实验性的跨屏连续拖拽。
- **工作区布局与自动化。** 保存多套命名工作区并记住本机窗口位置；支持在设备连接、显示器变化或特定应用切到前台时自动触发预设布局。
- **共享显示器信号源切换。** 在兼容 DDC/CI 的显示器上，将输入源与电脑绑定并在双方授权后即可联动切换；单独切换工作区布局不会误触硬件输入源。
- **细粒度双向权限控制。** 独立控制每个方向的键鼠接管权限；可从系统托盘一键暂停键鼠（不影响文件传输），或暂停全部共享而不丢失配对关系。

## 原生轻量与本地隐私

- **纯 Rust + 原生 UI，拒绝 Electron。** 基于 Rust 与 Native Shell (NSH) 构建，体积极小、冷启动快——包含 Apple silicon 与 Intel 双架构的 macOS 通用应用包仅约 **36 MB**；静置参考实测：macOS（Apple M4）约 **31 MB** 物理内存 / **~0% CPU**，Windows 约 **20+ MB** 内存 / **~0% CPU**。
- **局域网加密直连。** 通过 mDNS 在私有局域网内自动发现附近设备，核对 6 位配对码一次完成信任；已配对设备直接通过加密 QUIC 协议互联，无需账号，无云端中转。
- **系统级本机密钥保护。** 本机身份密钥在 Windows 上由 DPAPI 保护，在 macOS 上由独立本地密钥文件保护。详见 [隐私与权限说明](docs/privacy.md)。
- **内置 5 种界面语言。** 支持 English、简体中文、繁體中文、日本語、한국어，可在 **通用 → 语言** 中随时切换。

## 快速开始

| 平台 | [前往 Releases 下载](https://github.com/tsukiyo20/rikka/releases) |
| --- | --- |
| macOS · Apple silicon 与 Intel | 打开通用 DMG，将 Rikka 拖入「应用程序」，并授予「辅助功能」权限以启用键鼠控制。 |
| Windows x64 | 运行 MSI 安装包进行当前用户安装，或将便携版 ZIP 完整解压到独立文件夹运行。 |

> [!NOTE]
> **macOS 首次打开提示：** 如果系统提示应用「已损坏」或无法验证开发者，请先将 Rikka 拖入 **应用程序（Applications）**，然后在终端执行以下命令移除隔离属性：
> ```sh
> xattr -cr /Applications/Rikka.app
> ```
> 请在两台电脑上使用相同版本；如需在应用内接收测试版更新，请在两台设备上选择 **通用 → 更新通道 → Beta**。

1. 在同一私有局域网内的两台电脑上打开 Rikka。
2. 在 **设备** 页面点击 **配对**，确认两台屏幕上的 6 位数字完全一致后点击 **配对码一致**。
3. 在 **工作区** 页面将两台电脑拖到相邻位置，将鼠标移过蓝色共享边缘，点击文本框即可开始输入。

## 路线图（TODO）

- [ ] Linux 桌面端支持（Wayland 与 X11）
- [ ] 跨屏连续文件拖拽从实验性功能转正
- [ ] 持续优化 2000–8000 Hz 超高回报率在 Wi-Fi 与有线局域网下的表现
- [ ] 支持手动 IP / 跨子网配对（适配禁用 mDNS 的网络环境）
- [ ] 扩展更多工作区自动化触发器与多设备拓扑预设

## 文档与社区

- **用户文档：** [首次连接与排障指南](docs/start.md) · [详细功能说明](apps/desktop/README.md) · [隐私与权限说明](docs/privacy.md) · [更新日志](CHANGELOG.md)
- **安全反馈：** [安全漏洞报告流程](SECURITY.md)
- **参与贡献：** [贡献指南](CONTRIBUTING.md) · [构建与代码架构](DEVELOPMENT.md) · [发布指南](apps/desktop/release/README.md)

基于 Rust 与 NSH 构建，采用 [GPL-3.0-only](LICENSE) 许可证开源。
