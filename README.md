# Orvyn

Orvyn（OR-vin）是一款面向多台电脑的桌面协同工具原型。首个目标场景是 Mac、Windows 和两台显示器。

## 本地运行

使用支持 Rust 2024 的稳定版工具链。桌面端采用 Native Shell（NSH），可直接用 Cargo 运行。首次构建需要下载依赖。

```sh
cargo run --locked -p nsh-app-orvyn
```

点击「各用一屏」「Mac 双屏」「Windows 双屏」预览两块屏幕的归属。预览只改变内存状态，退出后重置，不探测设备、不修改系统显示设置。

## 验证

```sh
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

界面测试使用 NSH 的 Rust 无窗口测试引擎，无需安装 JavaScript 运行时。Rust 核心可单独用 `cargo test -p orvyn-core` 测试。

## 当前边界

- [桌面界面](apps/desktop/src/lib.rs) 使用纯 Rust 组件。界面测试覆盖三种布局。
- [输入核心](crates/orvyn-core/src/lib.rs) 不依赖窗口、时钟或网络。每次焦点切换递增 epoch，返回旧设备需要释放的按键。按键流假定可靠有序。
- 连续移动段内采用累计位移，收到更新样本后可恢复净位移，不能还原中间轨迹。末包丢失还需要终态确认。点击、拖拽和跨屏需要明确的顺序边界。

下一步用相同轨迹对比有序流和最新状态传输，测量丢包与突发阻塞下的输入年龄、最长停顿和最终位置误差。当前没有网络传输、真实键鼠采集与注入或硬件切屏功能。
