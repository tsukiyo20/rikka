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

## 输入实验室

```sh
cargo run --release --locked -p orvyn-lab -- 42
```

[实验说明](tools/orvyn-lab/README.md) · [样本结果 CSV](tools/orvyn-lab/seed42.csv) · [鼠标状态机](crates/orvyn-core/src/pointer.rs)

- 每个控制会话使用独立的发送端与接收端。每次焦点切换递增 epoch，旧会话需释放按键。键盘事件假定可靠有序。
- 移动消息保留累计位移，接收端只有一个待处理位置。按下和释放消息携带动作时的位置，后续移动必须等到动作生效。停止时由调用方通过可靠通道发送终态。
- 另有独立的 [QUIC 双向实验工具](tools/orvyn-link/README.md)，只收发合成样本。桌面应用尚未接入网络、真实输入采集与注入或硬件切屏。模拟可以恢复净位移和按钮端点，不能还原丢失的绘画路径或测量物理显示延迟。
