# Rust Sidecar 协议

Rust sidecar 是独立的常驻进程。Racket 通过 stdin 写入一个 JSON 请求、stdout 读取一个 JSON 响应，全部协议消息以换行分隔。stderr 仅用于日志，不得混入 stdout。

## 请求

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `id` | 整数 | 请求标识，由调用方递增分配 |
| `command` | 字符串 | `snapshot`、`diagnose`、`capabilities`、`repair`、`shutdown` |
| `dns` | 字符串，可选 | `diagnose` 使用的 DNS 服务器；缺省测量系统 DNS |
| `action` | 字符串 | `repair` 的动作名 |
| `allow_system_changes` | 布尔值 | 只有显式 `true` 才允许执行修复 |
| `interface` | 字符串，可选 | 明确指定网卡、设备或服务名；缺省使用默认路由接口 |
| `targets` | 字符串数组，可选 | `switch_dns` 的 1–3 个 DNS IP |
| `enabled` | 布尔值，可选 | `toggle_ipv6` 的目标状态 |

成功响应：

```json
{"id":1,"ok":true,"result":{}}
```

失败响应：

```json
{"id":2,"ok":false,"error":{"code":"unsupported","message":"当前平台不支持"}}
```

## 采集结果

`snapshot` 返回 `timestamp_ms`、`hostname`、`os`、`interfaces`、`default_gateway`、`traffic`、`connections`、`dns_servers`、`app_traffic` 和 `source`。`source` 记录各子系统的采集来源或不可用原因；缺失的可选能力使用空数组，不应把未观测的数据伪造为成功。

- `interfaces`：网卡名、显示名、IPv4/IPv6 列表、启用状态和回环标记。
- `traffic`：默认路由接口的 `rx_bytes` 与 `tx_bytes` 累计计数；无默认路由时保持零并在 `source` 中说明。
- `connections`：协议、本地/远端地址端口、连接状态、PID、进程名。
- `app_traffic`：进程维度的收发计数；系统不提供时为空数组。

## 诊断结果

`diagnose` 返回与 [诊断协议](protocol.md) 相同的四个 `checks`。Racket 仍负责聚合状态、过滤建议和排序，sidecar 不直接生成界面文案。

## 能力与修复

`capabilities` 返回 `platform`、`supported` 和 `reasons`。`supported` 是当前进程实际具备的动作集合，不是执行授权。

允许的修复动作：

- `flush_dns_cache`
- `switch_dns`
- `restore_auto_dns`
- `release_renew_ip`
- `toggle_ipv6`
- `reset_adapter`
- `reset_network_stack`

sidecar 必须独立校验动作名、接口名、DNS 字面量和布尔参数，禁止接收 shell 命令，不得自动提权。命令通过参数数组直接启动，不经过 shell。未设置确认、平台不支持、权限不足和系统命令失败都返回结构化错误。

修复示例：

```json
{"id":4,"command":"repair","action":"switch_dns","targets":["1.1.1.1"],"allow_system_changes":true}
```

`reset_network_stack` 具有破坏性，可能需要重启；无法安全跨平台实现时必须在 `capabilities.reasons` 中明确标记为不支持。

## 生命周期与失败

- 同一连接可处理多个请求；每条响应使用对应请求 ID。
- 请求超时由 Racket 执行；命令采集与网络探测在 sidecar 内也有各自超时。
- sidecar 意外退出时，Racket 将未完成请求标记为 `sidecar_unavailable`。
- `shutdown` 响应后进程退出；Racket 在退出时关闭进程与管道，超时则终止进程。
- 设置 `NETASSIST_SIDECAR` 可指定可执行文件；否则按 `build/` 与 Cargo 输出目录查找。
