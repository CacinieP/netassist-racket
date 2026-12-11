# 原 NetAssist 功能迁移对照

基线：`CacinieP/NetAssist` v0.3.10，提交 `4f71ce4f3bf22d6a66981d676b0170d8dc58d55c`。

| 原项目能力 | Racket 重写位置 | 说明 |
| --- | --- | --- |
| 仪表盘与网卡信息 | `gui/main.rkt`、Rust `collector` | 默认路由、IPv4/IPv6、系统 DNS、连接与会话速率 |
| 网络诊断 | `lib/diagnostics.rkt`、Rust `diagnostics` | 保持四项检查与建议排序/过滤语义 |
| 断网急救 | GUI 急救页、`lib/orchestrator.rkt`、Rust `repair` | 七种动作白名单；平台不支持时明确报告 |
| 流量监控 | `lib/traffic-store.rkt`、GUI 流量页 | 默认接口累计、会话速率、日/周/月历史 |
| 连接管理 | Rust `collector`、GUI 连接页 | TCP/UDP、本地/远端地址、状态、PID/进程名（受系统权限限制） |
| 应用流量 | Rust `collector` | 平台提供时采集，否则空数组与来源说明 |
| DNS/网络质量检查 | Rust `diagnostics` | DNS/连通性使用 Rust 套接字探测；ICMP 指标通过固定 `ping` 参数采集并解析 |
| 设置持久化 | `lib/settings.rkt` | 刷新间隔、DNS、自动诊断；原子保存与损坏恢复 |
| 报告/导出 | `lib/reports.rkt` | 诊断 JSON 与流量 CSV/JSON |
| 公网 IP/GeoIP | `lib/probe.rkt` | 独立 HTTPS 请求，带超时和输入校验 |

## 有意保留的架构变化

- 原 Tauri/React 前端替换为 Racket GUI，规则与历史逻辑可在无窗口环境测试；
- Rust 从应用核心变为 sidecar：不负责渲染，只提供窄系统接口；
- 系统命令全部使用参数数组，不经过 shell；修复能力由 sidecar 在运行时报告；
- 历史流量只累计真实观测区间，不把休眠或未运行时间外推为流量。

## 尚未对等的包装层能力

- 系统托盘与开机自启；
- 平台安装器、签名、公证、自动更新；
- 无法安全跨发行版实现的网络栈重置会在 macOS/Linux 明确标记为不支持。

这些限制在界面/能力报告和 [平台验证清单](platform-verification.md) 中说明，不用伪造成功掩盖。
