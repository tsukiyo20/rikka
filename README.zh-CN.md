<div align="center">
  <img src="apps/desktop/Rikka.svg" width="88" height="88" alt="Rikka logo">
  <h1>Rikka</h1>
  <p><strong>一套键鼠，操作多台 Mac 和 Windows 电脑。</strong><br>
  鼠标移到屏幕边缘，键盘跟着切换。共用一台显示器时，还能用快捷键一起切换信号源。</p>

  <p>
    <a href="https://github.com/tsukiyolab/rikka/releases/latest"><img src="https://img.shields.io/github/v/release/tsukiyolab/rikka?style=flat&logo=github&logoColor=white&labelColor=24292f&color=0969da" alt="Latest release"></a>
    <a href="DEVELOPMENT.md"><img src="docs/media/badges/rust.svg" alt="Rust Edition 2024"></a>
    <a href="https://nsh.dev/"><img src="docs/media/badges/nsh.svg" alt="NSH Native UI"></a>
    <a href="#快速开始"><img src="docs/media/badges/macos.svg" alt="macOS"></a>
    <a href="#快速开始"><img src="docs/media/badges/windows.svg" alt="Windows"></a>
    <a href="LICENSE"><img src="docs/media/badges/license.svg" alt="GPL-3.0-only"></a>
  </p>

  <p>
    <a href="README.md">English</a> · <strong>简体中文</strong>
    <br>
    <strong><a href="https://rikka.tsukiyooo.com/download/Rikka.dmg">下载 Mac 版</a></strong> ·
    <strong><a href="https://rikka.tsukiyooo.com/download/Rikka.msi">下载 Windows 版</a></strong> ·
    <a href="https://rikka.tsukiyooo.com/zh-CN/">官网</a> ·
    <a href="https://rikka.tsukiyooo.com/zh-CN/guide/">使用指南与演示</a>
  </p>
</div>

## 在同一张桌上协作

Rikka 免费开源，无需注册。电脑通过局域网直接连接，键鼠、文件和音频通过 QUIC 加密传输，无需云端中转。

| 场景 | 用法 |
| --- | --- |
| 跨屏操作 | 移动鼠标或用快捷键切到另一台电脑。可自定义按键映射，在全屏应用中锁定指针，或为游戏开启相对鼠标模式。 |
| 复制与拖放 | 在 Mac 上复制文字、截图或文件，到 Windows 上粘贴，反过来也一样。也可以把文件直接拖进另一台电脑的文件夹或聊天窗口。 |
| 临时存放文件 | 把不同窗口里的文件拖到 Rikka 灵动岛，凑齐后一起发给在线设备，随时查看传输进度。 |
| 共用一副耳机 | 将另一台电脑的系统声音转发到耳机所在的电脑，无需安装虚拟声卡。还能在灵动岛查看曲目、暂停或继续播放。 |
| 切换工作空间 | 保存屏幕布局和窗口位置，切换场景时恢复。支持 DDC/CI 输入源切换的显示器可随键鼠一起切换。 |
| 自动化 | 在通用设置中启用 [命令行接口](apps/cli/README.md)，通过 Raycast、Stream Deck 或脚本切换工作空间、暂停共享或锁定设备。 |

## 快速开始

1. **安装**　让每台电脑接入同一个可信局域网，安装并打开 Rikka。Mac 上请按提示允许访问本地网络和使用辅助功能。
2. **配对**　在「设备」中选择另一台电脑，核对两端的六位配对码。搜不到设备时，可以通过 IP 地址连接。
3. **排列屏幕**　在「工作空间」中按桌上的实际位置排列屏幕。把鼠标移过蓝色连接边，试着在另一台电脑上打字。

### 安装与首次启动

日常使用推荐正式版。可在 [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest) 获取 Windows 便携版和 SHA-256 校验值。仅在确认安装包来源可信后继续。

**macOS（Apple 芯片和 Intel）**　打开 DMG，将 Rikka 拖入「应用程序」。也可以通过 Homebrew 安装。

```sh
brew tap tsukiyolab/rikka https://github.com/tsukiyolab/rikka
brew install --cask rikka
```

Rikka 尚未通过 Apple 公证。若首次打开被拦截，可前往「系统设置 → 隐私与安全性」选择「仍要打开」，或仅移除 Rikka 的下载隔离标记。

```sh
xattr -d com.apple.quarantine /Applications/Rikka.app
```

**Windows**　运行 MSI 安装包。当前版本尚未签名，若 SmartScreen 提示风险，请先核实来源，再选择「更多信息 → 仍要运行」。仅在可信的专用网络上允许防火墙访问。

## 开发与反馈

Rikka 使用 Rust 和 [NSH](https://nsh.dev/) 构建原生界面，无需 WebView。支持简体中文、繁体中文、英语、日语和韩语。

显示器输入源切换取决于显示器、连接方式和系统支持。遇到问题，欢迎[反馈兼容性](https://github.com/tsukiyolab/rikka/issues/new?template=monitor.yml)、[提交 Issue](https://github.com/tsukiyolab/rikka/issues/new/choose) 或[参与贡献](CONTRIBUTING.md)。

[故障排查](docs/start.md) · [隐私与权限](https://rikka.tsukiyooo.com/zh-CN/privacy/) · [更新日志](CHANGELOG.md) · [构建与架构](DEVELOPMENT.md) · [安全策略](SECURITY.md)
