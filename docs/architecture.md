# NetAssist Racket 重写架构

## 1. 范围

NetAssist 的桌面重写采用 **Racket 交互/规则/编排 + Rust 系统 sidecar** 的分层架构。Racket 负责中文界面、纯诊断规则、流量历史、导出和协议；Rust 负责跨平台采集、真实网络探测及受控修复。

规则内核仍可完全脱离操作系统运行，实时模式则必须连接 sidecar。任何系统修改都要求用户明确确认，不能由规则或界面绕过 sidecar 的白名单。

## 2. 组件

```text
Racket GUI / 实时 CLI
        │
        ├── traffic-store：本地采样、日历统计、CSV/JSON
        ├── settings：持久化配置与损坏恢复
        ├── reports：诊断报告导出
        ├── probe：公网 IP / GeoIP（独立、有超时）
        └── orchestrator
               │  JSON Lines
               ▼
       Rust sidecar ── collector：接口、路由、DNS、连接、流量
               │       diagnostics：TCP、DNS、丢包/延迟
               └────── repair：能力检测、白名单、受控系统命令
```

| 模块 | 职责 | 不承担 |
| --- | --- | --- |
| `lib/diagnostics.rkt` | 纯规则、聚合、建议过滤 | 系统访问、命令执行 |
| `lib/sidecar.rkt` | 持久子进程、请求 ID、超时、清理 | 修复白名单判断 |
| `lib/orchestrator.rkt` | 规则与 sidecar 的组合 | 直接 shell 调用 |
| `lib/live-main.rkt` | snapshot/diagnose/capabilities/repair CLI | 隐式授权修改 |
| `lib/traffic-store.rkt` | 原子持久化、基线、日/周/月统计 | 伪造未观测数据 |
| `gui/main.rkt` | 页面、定时采样、交互、导出 | 平台系统调用 |
| `sidecar/src/*` | 系统能力、采集、诊断、修复 | 任意 shell/动作执行 |

## 3. 关键决策

### ADR-001：规则保持纯函数

`process-request` 只接收 JSON 可表达的快照与能力列表，返回确定性结果。这样可以固定样本回归、排除真实网络和权限干扰，并让 GUI/CLI 共享相同语义。`supported` 只过滤建议，不构成执行授权。

### ADR-002：Rust 作为唯一系统边界

平台差异集中在 sidecar：macOS 使用 `route`、`netstat`、`scutil`、`networksetup` 等；Windows 使用 PowerShell/系统命令；Linux 使用 `/proc`、`ip`、`nmcli` 等。Racket 不拼装 shell 字符串。sidecar 只接受固定命令与参数结构，并验证动作、接口、DNS、IPv6 开关值。

### ADR-003：持久 JSON Lines 协议

规则 CLI 保留单请求 stdin/stdout 的 v1 协议；实时 CLI 和 GUI 使用长连接 sidecar。每条请求有独立 ID，响应顺序可并发或交错；stdout 只输出 JSON，stderr 仅记录日志。请求有超时，关闭时会发送 `shutdown`，必要时终止子进程。

协议字段和错误码见 [sidecar 协议](sidecar-protocol.md)。

### ADR-004：实时诊断必须独立测量

网络连通性、IP 配置、DNS、网络质量四项检查分别返回 `status` 与 `details`。DNS 测试目标服务器时，另测公网 DNS 控制延迟；否则系统 DNS 故障时无法正确建议切换 DNS。默认使用系统 DNS，也允许用户指定 DNS。

### ADR-005：流量历史基于真实采样

每个接口独立维护最近基线；接口切换或计数器重置时不产生负速率，不跨未观测区间外推。日、周、月统计使用本地时区，周从周一开始。历史与设置使用同目录临时文件和原子替换；损坏文件会备份并恢复默认值。

### ADR-006：界面不直接执行系统操作

GUI 通过 orchestrator 请求修复。危险操作先由 GUI 确认，再由 orchestrator 添加明确授权字段，最后由 sidecar 独立检查白名单、权限和平台能力。失败以可读错误显示，不静默重试。

## 4. 数据流

### 实时采样

1. GUI/CLI 启动 orchestrator；
2. sidecar 采集接口、路由、流量、连接、DNS 与可用进程信息；
3. GUI 记录样本并计算速率；
4. 诊断规则接收四项检查与能力列表，输出问题检查项和最多三条建议。

### 修复

1. 用户选择建议动作并确认；
2. Racket 仅传递允许动作及结构化参数；
3. sidecar 再次验证授权、动作名、接口/DNS 输入和平台支持；
4. 返回成功或结构化错误，并保留可诊断信息。

### 导出

诊断 JSON 使用与界面一致的结果结构；流量 CSV/JSON 使用真实样本及明确字段。文件由用户通过保存对话框选择，不自动上传。

## 5. 测试策略

- 纯规则：固定 golden JSON、状态聚合、排序、去重、能力过滤；
- 协议：模拟 sidecar、错误码、超时、关闭、修复参数透传；
- 历史：基线、重置、日历边界、原子写入、损坏恢复；
- 设置：持久化、DNS 默认值、损坏备份；
- Rust：平台输出解析、DNS 包边界、输入拒绝、进程参数不经过 shell；
- 冒烟：GUI 初始化、真实 sidecar snapshot/capabilities、打包可执行文件。

自动化测试不执行真实修复。macOS、Windows、Linux 的权限、命令可用性、驱动差异仍应按 [平台验证清单](platform-verification.md) 在目标系统验证。

## 6. 分发与限制

`scripts/build.sh` 构建 release sidecar，尽可能用 `raco exe` 生成 GUI，并打包源码/文档与启动器。正式安装器、签名、公证、自动更新、系统托盘和开机自启需要额外平台包装层；当前版本不以这些能力冒充已完成。
