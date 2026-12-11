# 平台验证清单

自动化测试验证协议、解析器和纯规则；系统采集与修复仍应在目标系统上人工验证。所有修复都可能中断网络，只应在有恢复手段的环境中执行。

## 本次实现验证记录（2026-12-11）

环境：macOS ARM64、Racket 9.3、Rust 1.100.1。

- Racket 规则/集成/探针/设置/流量共 149 项检查通过（含 sidecar 重复启动/请求/关闭回归）；可选真实公网 IPv4、IPv6 与 GeoIP 探针通过。
- Rust sidecar 30 项测试通过（Linux/Windows 地址解析器也纳入跨平台测试）；Windows 与 Linux 目标的 `cargo check --all-targets` 通过（仅平台条件编译产生的未使用代码警告）。
- 源码 GUI 编译冒烟、真实桌面工作线程到 UI 的回调冒烟通过；完整 GUI 连接真实 macOS sidecar 启动并采样，无运行错误后手动关闭。
- 打包 GUI/独立 CLI 的编译冒烟、GUI 回调冒烟、实时四项诊断与能力查询通过；真实诊断为 `pass`，macOS 返回六项受支持修复。
- `NetAssist.app` 打包脚本通过 `codesign --verify --deep --strict`；`.app` 编译冒烟、真实桌面回调冒烟与 sidecar 能力查询通过；ZIP 解压到其他目录后仍可独立运行。该签名仅为 ad-hoc，不代表 Developer ID 签名或公证。
- 未授权修复在 CLI 层被拒绝且未修改系统；所有测试均未执行真实系统修复。
- Windows/Linux 的运行时采集与修复仍需在对应目标系统验证；不能把交叉编译通过等同于目标平台实测。

## 通用检查

1. 启动 sidecar，发送 `capabilities`，确认平台名与能力列表符合预期。
2. 发送 `snapshot`，确认默认路由接口、收发计数、监听/活动连接和 DNS 列表不是伪造数据。
3. 运行实时诊断，确认四项检查都有 `status` 和 `details`；失败原因可读。
4. 不传 `allow_system_changes` 调用 `repair`，必须返回 `confirmation_required` 且系统配置不变。
5. 传入未知动作，必须返回错误，不能执行任何命令。
6. 在 GUI 中切换五个页面、修改刷新间隔和 DNS、保存设置并重启，确认设置持久化。
7. 记录两次流量采样，确认速率为正且接口切换/计数器重置不会产生负数。
8. 导出诊断 JSON、流量 CSV/JSON，确认文件可由 JSON/表格工具读取。

## macOS


- 确认接口名与 `networksetup -listallnetworkservices` 中的服务能对应。
- 确认 `nettop` 不可用时应用流量为空，而整机流量仍可显示。
- 在管理员权限下验证清 DNS 缓存；切换 DNS 后确认持久配置，恢复自动 DNS 后确认撤销。
- 验证重新获取 IP、IPv6 开关、适配器重置与网络栈重置的失败提示。

## Windows


- 确认 PowerShell 不可用或执行策略受限时返回结构化错误，不崩溃。
- 验证适配器名称含空格、中文时刷新 DNS 和切换 DNS 仍安全。
- 在管理员终端中验证 DNS、IP 释放/更新和适配器重置。
- 未实现的能力必须出现在 `reasons` 中，不能显示为可用。

## Linux


- 验证 `/proc/net` 不可读、NetworkManager 未安装、systemd-resolved 未运行时的降级路径。
- DNS/适配器修复仅通过 `nmcli`/NetworkManager 执行；未安装 NetworkManager 时必须明确返回不支持，不直接改写 `/etc/resolv.conf`。
- 刷新 DNS 缓存依次尝试 `resolvectl`、`systemd-resolve`、`systemd-resolved` 服务。
- 验证恢复自动 DNS 使用对应 NetworkManager 连接，不遗留错误配置。

## 已知边界

- 进程级流量并非所有平台都可提供。
- 普通用户可能无法读取其他进程的连接或执行修复；这应显示为权限/能力限制。
- Racket GUI 不提供 Tauri 那样的系统托盘与安装器；这些能力如需完整对等，需要后续平台包装层。
- 打包脚本生成可执行文件与 sidecar 的归档；正式签名、公证和平台安装器不在当前自动化验证范围内。
