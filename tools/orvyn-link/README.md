# Orvyn Link · 双向 QUIC 合成测试

仅用于受信任局域网内的短时测试。主机每次生成新的 TLS 证书，私钥只在内存中，客户端用随包的公开证书校验主机。主机只接受一次连接，不认证客户端身份。无系统级键鼠、剪贴板或屏幕访问，不用于真实控制。测试包仅供本次连接，不要公开分发。

## 运行

- 单机回环使用 `cargo run --locked --release -p orvyn-link -- loopback`。两个端点都向终端输出。
- 分开运行时，主机用 `orvyn-link host <本机IPv4>:0 <新目录>`。将本次生成的 address.txt、server.der 复制到客户端目录，在客户端运行 `orvyn-link join <目录>`。
- 在 Apple Silicon Mac 上用 `tools/orvyn-link/package-mac.sh /绝对路径/Orvyn-Link` 生成套件。需安装 x86_64-pc-windows-gnu Rust 目标和 MinGW-w64。输出目录放在仓库外。
- 双击套件中的 Start-Mac.command，默认使用主网络接口。多网卡时可在套件目录执行 `ORVYN_IP=本机局域网IPv4 ./Start-Mac.command`。仅在本机选定地址监听一个动态 UDP 端口，等待连接最多 10 分钟。
- 保持窗口开启。将自动选中的 Orvyn-Windows-x64.zip 通过可信渠道转到同一局域网的 Windows x64，完整解压到可写文件夹，双击 Start-Windows.cmd。客户端不需要安装 Rust 或管理员权限。测试构建未签名，若系统策略阻止运行，保留提示并停止。
- 完成后主机的 Session-*/Mac-results.txt 包含双向摘要，客户端的 Windows-results.txt 可用于排查连接失败。重新运行主机时必须重新传包。

## 测量口径

每向先做 100 次串行可靠流回显，再以目标 250 Hz 发送 1000 条累计位移数据报。可靠流另载 8 次按钮转换、8 次按键转换和停手后 25 ms 发送的终态。接收端只接受内置轨迹，验证按钮坐标、按键状态和终态，按方向回传数值。PASS 代表功能校验通过，不要求数据报全部到达。缺失计数可能包括终态之后才到达的数据报。

- stream_echo_rtt_ms 是独立回显阶段的应用层往返时间，不能当成移动数据报单程延迟。
- actual_hz 与 max_send_gap_ms 按发送端本地时钟计算。max_update_gap_ms 为接收端应用位置之间的最大间隔，包含调度等待。两端未校时，不应把最大值直接相减推算网络抖动。
- 本轮未测试 1000 Hz、原生输入、网络整形、休眠或自动重连。回环结果不代表 Windows 真机表现。
