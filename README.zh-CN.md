<div align="center">
  <img src="apps/desktop/Rikka.svg" width="76" height="76" alt="">
  <h1>Rikka</h1>
  <p><strong>一套键鼠，控制桌上的多台 Mac 和 Windows 电脑。</strong></p>
  <p>鼠标滑过屏幕边缘，键盘也跟着切换。<br>
  在 Mac 的访达里复制文件，直接粘贴到 Windows 的文件夹里。</p>
  <p>
    <a href="https://rikka.tsukiyooo.com/zh-CN/">官网</a> ·
    <strong><a href="https://rikka.tsukiyooo.com/zh-CN/#top">下载</a></strong> ·
    <a href="https://rikka.tsukiyooo.com/zh-CN/guide/">使用指南</a> ·
    <a href="https://rikka.tsukiyooo.com/zh-CN/privacy/">隐私政策</a>
  </p>
  <p><a href="README.md">English</a> · 简体中文</p>
</div>

[![操作示意动画：在 Mac 上复制图片，鼠标移到 Windows 后粘贴](docs/media/crossing.webp)](https://rikka.tsukiyooo.com/zh-CN/#demo)

<p align="center"><a href="https://rikka.tsukiyooo.com/zh-CN/#demo">试试交互演示</a> · <a href="docs/media/rikka.mp4">演示动画 · 7 秒 MP4</a></p>

Rikka 是一款开源的局域网软件 KVM。每台电脑各自运行应用，你可以拿起任意一台已配对电脑的键鼠来操作另一台。要加入第三台电脑，只需将它与连接键鼠的电脑直接配对。

## 第一次跨屏

1. **安装相同版本。** 从[官网下载](https://rikka.tsukiyooo.com/zh-CN/#top)安装包。Mac 用通用版 DMG（支持 Apple 芯片和 Intel），把 Rikka 拖进「应用程序」。Windows x64 用 MSI 安装，也可以从 [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest) 下载便携版 ZIP。
2. **在可信的局域网内配对。** 允许本地网络访问，Mac 还需开启「辅助功能」权限。打开「设备」，点击「配对」，核对两边的 6 位数字，完全一致再分别确认。以后打开 Rikka 就会自动重连。
3. **按桌面上的实际位置排列电脑。** 在「工作区」里拖动电脑，让相邻屏幕之间出现蓝线。把鼠标移过蓝线，点一下对面的输入框试着打字，再把鼠标移回来。

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/workspace-dark.png">
    <img width="600" src="docs/media/workspace.png" alt="Rikka 工作区截图，两台示例电脑之间的蓝线表示鼠标可以从这里穿过">
  </picture>
</p>

> [!IMPORTANT]
> 新配对的电脑默认可以互相控制键鼠、同步剪贴板。在「协同」里可以为每台电脑单独设置单向控制，或关闭剪贴板同步。
>
> 当前 Mac 版尚未通过苹果公证，Windows 版尚未进行代码签名。遇到系统安全提示，请先查看[安装指南](https://rikka.tsukiyooo.com/zh-CN/guide/)。找不到对方时，可以尝试通过 IP 地址连接，或查看[排障说明](docs/start.md#troubleshooting)。

## 日常怎么用

- **跨机复制粘贴。** 文字、富文本、图片、文件和文件夹都能跨机复制粘贴。两端版本兼容时，只有接收端应用请求读取文件，Rikka 才会传输文件内容。
- **把文件发到另一台电脑。** 拖到设备卡片上，或通过文件灵动岛发送整个文件夹。按住鼠标跨屏连续拖放仍是实验功能。
- **两台电脑共用一台显示器。** 如果显示器支持 DDC/CI 切源，绑定电脑和输入源并在两端授权后，就可以在 Rikka 里切换信号源。单独切换布局不会改变信号源。
- **笔记本接回工位，恢复常用布局。** 保存工作区和本机窗口位置。设备连接、显示器变化或指定应用切到前台时，都可以自动应用预设。

## 技术细节

- **局域网直连。** 通过 mDNS 发现设备，键鼠输入、剪贴板和文件通过加密的 QUIC 连接直接传输。无需注册账号，也无需云端中转。
- **鼠标发送频率可调。** 默认 500 Hz。自动模式会根据网络状况在 125 到 1000 Hz 之间调整。实验档位可选 2000、4000 或 8000 Hz。
- **原生桌面界面。** 使用 Rust 和 [NSH](https://nsh.dev/) 构建，不依赖 WebView。支持简体中文、繁體中文、English、日本語和 한국어。

[功能详解](apps/desktop/README.md) · [更新日志](CHANGELOG.md) · [反馈问题](https://github.com/tsukiyolab/rikka/issues) · [报告安全漏洞](SECURITY.md)

[参与贡献](CONTRIBUTING.md) · [构建与架构](DEVELOPMENT.md) · [发布流程](apps/desktop/release/README.md) · [GPL-3.0-only](LICENSE)
