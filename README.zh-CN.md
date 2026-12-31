<div align="center">
  <img src="apps/desktop/Rikka.svg" width="88" height="88" alt="Rikka logo">
  <h1>Rikka</h1>
  <p><strong>多台电脑，融为一体。</strong><br>
  在 Mac 与 Windows 之间无缝共享键鼠、剪贴板、跨屏拖放文件、免驱动局域网音频转发、单屏多机显示器切换与灵动岛。<br>
  开源免费 · 局域网端到端加密 (QUIC) · 纯 Rust 原生界面 · 无需账号与云端</p>

  <p>
    <a href="https://github.com/tsukiyolab/rikka/releases/latest"><img src="https://img.shields.io/github/v/release/tsukiyolab/rikka?style=flat&logo=github&logoColor=white&labelColor=24292f&color=0969da" alt="Latest release"></a>
    <a href="DEVELOPMENT.md"><img src="docs/media/badges/rust.svg" alt="Rust Edition 2024"></a>
    <a href="https://nsh.dev/"><img src="docs/media/badges/nsh.svg" alt="NSH Native UI"></a>
    <a href="#快速开始"><img src="docs/media/badges/macos.svg" alt="macOS"></a>
    <a href="#快速开始"><img src="docs/media/badges/windows.svg" alt="Windows x64"></a>
    <a href="LICENSE"><img src="docs/media/badges/license.svg" alt="GPL-3.0-only"></a>
  </p>

  <p>
    <a href="README.md">English</a> · <strong>简体中文</strong>
    &nbsp;|&nbsp;
    <a href="https://rikka.tsukiyooo.com/">官方网站</a> ·
    <strong><a href="https://rikka.tsukiyooo.com/download/Rikka.dmg">下载 Mac 版</a></strong> ·
    <strong><a href="https://rikka.tsukiyooo.com/download/Rikka.msi">下载 Windows 版</a></strong> ·
    <a href="https://rikka.tsukiyooo.com/guide/">使用指南</a> ·
    <a href="https://rikka.tsukiyooo.com/privacy/">隐私说明</a>
  </p>
</div>

<p align="center">
  <a href="https://rikka.tsukiyooo.com/#demo">在线交互演示</a>　·　
  <a href="#首次安装提示说明">首次打开帮助</a>　·　<a href="https://github.com/tsukiyolab/rikka/releases/latest">GitHub Releases 下载</a>
</p>

https://github.com/user-attachments/assets/93f48941-886b-4676-b7a7-392930e31b1b

> **首次使用？** 在两台电脑上打开 Rikka，在「设备」页核对 6 位配对码完成配对，然后把鼠标移过「工作区」中的蓝色接缝即可跨屏控制。[查看快速上手指南 →](https://rikka.tsukiyooo.com/guide/#pair)

---

## 核心功能一览

| 模块 | 支持的能力 |
| :--- | :--- |
| **多机键鼠协同** | • 去中心化点对点共享键盘、鼠标与 MacBook 触控板手势，支持 **2 至 N 台** Mac / Windows 自由互联<br>• 自适应 **125–1000 Hz** 回报率（及实验性 **2000–8000 Hz**）、游戏模式、Ctrl↔Cmd 与自定义改键<br>• 支持快捷键一键跳机、全屏防误出、**一键锁定所有设备 / 自动同步锁屏**、**局域网唤醒 (WoL)** |
| **灵动岛（Rikka Island）** | • 曜石黑液态胶囊 + 弹簧形变动效，按住左滑或右滑即可优雅收起，平时零视觉噪音<br>• **临时文件中转架（暂存架）**：零拷贝暂存本地文件，直接渲染真实图片缩略图与文件类型卡片，按住即可拖进微信/浏览器等任意应用，或一键发给其他电脑<br>• **实时活动胶囊**：大文件传输进度、音频有声自动上岛（静音 10 秒自动隐藏）、跨机 **正在播放歌名/视频标题与封面** + 远端播放/暂停，展开即享音频/切屏/锁屏/暂停快捷控制 |
| **免驱动局域网音频转发** | • **无需安装任何虚拟声卡驱动**（macOS 原生 CoreAudio Process Tap + Windows WASAPI Loopback），直接把副机声音低延迟汇总到主力机耳机<br>• 双传输模式：纯 Rust **Opus（约 128 kbps）** 适合 Wi-Fi，**48 kHz 无损 PCM** 适合有线局域网<br>• 支持**每台设备独立路由**（单副耳机汇总或多副耳机各自监听），内置防爆音听力安全保护 |
| **跨屏文件与剪贴板** | • **跨屏边缘直拖**：≤ 50 MB 文件自动提前就绪，拖过屏幕边缘可直接松手放进聊天框、浏览器或桌面；大文件按需传输<br>• **共享剪贴板**：跨机秒贴文字、截图与批量文件（单批支持多达 1,024 项 / 256 MiB）<br>• 支持直发设备与可选接收确认 |
| **单屏多机与工作空间** | • **共享显示器切换**：一台显示器接了 2–4 台电脑时，在工作区关联各电脑接口并设置快捷键，一键同步切换显示器信号源与键鼠控制<br>• 支持无屏自动交接键鼠（普通无自带硬件切换器的显示器也能拥有无缝切换体验）<br>• 保存与恢复多套屏幕布局、窗口位置及自动触发规则 |
| **原生性能、隐私与自动化** | • 纯 **Rust + [NSH](https://nsh.dev/)** 原生桌面界面（无 Electron/WebView），内置 **5 国语言**（简体中文 / 繁體中文 / English / 日本語 / 한국어）<br>• 局域网直连 **QUIC 端到端加密**，不经任何云端服务器，无需注册登录<br>• 可选开启本地 **`rikka` CLI**，轻松接入 Raycast、Stream Deck、快捷指令或 Shell 脚本 |

---

## 三种跨机传文件方式

[体验共享剪贴板](https://rikka.tsukiyooo.com/?demo=clipboard#demo) · [体验文件拖放](https://rikka.tsukiyooo.com/?demo=files#demo)

| 使用场景 | 推荐方式 | 体验说明 |
| :--- | :--- | :--- |
| 传截图、文字片段或小文件 | **共享剪贴板** | 这边复制、那边粘贴，文件按需传输 |
| 直接拖进另一台电脑的微信/浏览器/文件夹 | **跨屏边缘直拖** | 按住文件拖过蓝色边界；≤ 50 MB 自动提前就绪，松手即达 |
| 多窗口间中转常用文件，或定向发给任意设备 | **灵动岛与暂存架** | 按 `⌃⌥⇧F` / `Ctrl+Alt+Shift+F` 呼出，拖入暂存或直接松手发送给指定设备 |

---

## 性能与隐私

- **高刷键鼠输入**：自适应 125–1000 Hz 回报率，Wi-Fi 波动时平滑退让、恢复后自动回升，并提供 2000–8000 Hz 实验档位。
- **自适应流量调度（QoS）**：后台传大文件与同步媒体封面时自动为实时键鼠与音频让路，高负载下操作依然跟手。
- **多路径智能择优**：同时连接有线网卡和 Wi-Fi 时，自动优先选择延迟更低、抖动更小的链路。
- **纯局域网加密互联**：通过本地 mDNS 自动发现（受限网络支持「通过 IP 连接」），核对一次 6 位配对码即可建立端到端加密信任网。

---

## 快速开始

| 平台 | 安装方式 |
| :--- | :--- |
| **macOS**（Apple Silicon &amp; Intel） | [下载通用 DMG](https://rikka.tsukiyooo.com/download/Rikka.dmg)，或使用 Homebrew 安装：<br>`brew tap tsukiyolab/rikka https://github.com/tsukiyolab/rikka && brew install --cask --no-quarantine rikka` |
| **Windows**（x64 &amp; ARM64） | [下载 MSI 安装包](https://rikka.tsukiyooo.com/download/Rikka.msi)、从 [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest) 获取便携版 ZIP，或使用 Scoop 安装：<br>`scoop bucket add rikka https://github.com/tsukiyolab/rikka && scoop install rikka/rikka` |

> [!IMPORTANT]
> **非必要请勿下载 Beta 版本或切换至 Beta 更新通道。**
> 作者在日常开发过程中本身就在使用 Rikka；由于同一台电脑同时运行两个 Rikka 实例容易产生系统钩子与状态冲突、不便直接本地并行测试，作者会通过发布 Beta 版本来给自己更新实测，以保持电脑上单一 Rikka 的运行环境。因此 **Beta 版本无法保障基础稳定性**，可能包含尚未完善或临时性的改动，日常使用请务必保持在 **正式版（Stable）** 通道。

### 首次安装提示说明

请务必从[官方网站](https://rikka.tsukiyooo.com/)或 [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest) 下载，并可核对 Release 中的 SHA-256 校验值。

- **macOS**：目前尚未进行 Apple 公证。首次打开若提示无法验证开发者，请前往 **系统设置 → 隐私与安全性** 点击[仍要打开](https://support.apple.com/zh-cn/102445)，或在终端移除隔离标记：
  ```sh
  xattr -d com.apple.quarantine /Applications/Rikka.app
  ```
- **Windows**：安装包目前未做商业代码签名，遇到 SmartScreen 提示时请点击 **更多信息 → 仍要运行**；防火墙弹窗仅勾选信任的专用网络。

### 3 步开始使用

1. **打开 Rikka**：确保电脑处于同一受信任局域网（macOS 首次按引导授予辅助功能权限）。
2. **完成配对**：在 **设备 → 配对** 中核对 6 位验证码确认（若局域网屏蔽广播，可使用「通过 IP 连接」）。
3. **跨屏畅用**：在 **工作区** 摆好屏幕位置，划过蓝色接缝即可开始使用。

---

## 路线图

- [x] 免驱动局域网音频转发（Opus &amp; 无损 PCM、多副耳机独立路由）
- [x] 全新曜石黑灵动岛（暂存架、缩略图文件卡片、实时活动与跨机媒体封面）
- [x] 单屏多机共享显示器切换（支持 2–4 台电脑与无屏自动交接键鼠）
- [x] 本地命令行 CLI（`rikka`）自动化接口
- [x] 支持通过 IP 直连配对
- [ ] Linux 桌面端支持（Wayland &amp; X11）
- [ ] 进一步优化 2000–8000 Hz 超高回报率在 Wi-Fi / 有线环境下的稳定性

---

## 文档与反馈

- **用户文档**：[快速入门与排障](docs/start.md) · [详细功能说明](apps/desktop/README.md) · [隐私与权限说明](docs/privacy.md) · [更新日志](CHANGELOG.md)
- **问题反馈**：[提交 Bug 反馈](https://github.com/tsukiyolab/rikka/issues/new?template=bug_report.yml) · [提出功能建议](https://github.com/tsukiyolab/rikka/issues/new?template=feature_request.yml) · [反馈显示器兼容性](https://github.com/tsukiyolab/rikka/issues/new?template=monitor.yml)
- **安全与贡献**：[安全策略](SECURITY.md) · [贡献指南](CONTRIBUTING.md) · [构建与架构说明](DEVELOPMENT.md)

基于 Rust 与 [NSH](https://nsh.dev/) 构建，采用 [GPL-3.0-only](LICENSE) 开源协议。
