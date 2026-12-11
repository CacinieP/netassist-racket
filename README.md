# NetAssist Racket 重写

NetAssist Racket 重写是一个独立仓库，目标是以 Racket 重建 NetAssist 的诊断与编排逻辑，并把跨平台系统访问留给未来的 Rust sidecar。项目来源为 [CacinieP/NetAssist](https://github.com/CacinieP/NetAssist) v0.3.10，提交 `4f71ce4`；本仓库继承其 AGPL-3.0 许可要求。

## 仓库定位

- **Racket**：诊断规则、结果编排、命令行协议，以及未来的 Racket GUI。
- **Rust sidecar（规划中）**：跨平台网络采集、系统能力探测和需要特权的修复操作。
- **当前阶段**：纯诊断规则内核。它接收一份已经采集好的网络诊断 JSON，输出整体状态、问题检查项、修复建议和提示，不自行访问网络或修改系统。

本项目当前不是已完成的桌面应用，也尚未实现采集、特权修复、sidecar 通信、GUI 或安装包。

## 当前完成范围

第一阶段覆盖：

- 接收版本化的 JSON 诊断请求；
- 按检查项状态计算整体状态并识别问题检查项；
- 根据请求中的 `supported` 能力列表过滤修复建议；
- 输出结构化建议与提示；
- 提供 `--demo` 示例模式和脚本化测试入口。

第一阶段明确不覆盖：

- 网卡、DNS、连通性等信息的真实采集；
- 刷新 DNS 缓存或其他会修改系统的操作；
- 特权提升、Rust sidecar 进程管理或 GUI；
- 跨平台安装与打包。

## 运行

需要先安装 Racket。在仓库根目录运行：

```sh
racket lib/main.rkt < request.json
```

请求必须符合 [命令行协议](docs/protocol.md)。成功时进程退出码为 `0`，stdout 输出一个 JSON 响应；请求无效时退出码为 `2`，stdout 输出 `invalid_request` 错误对象。

运行内置示例：

```sh
racket lib/main.rkt --demo
```

`--demo` 只演示规则内核的输入输出，不代表执行了真实网络诊断或修复。

## 测试

```sh
RACKET=/path/to/racket ./scripts/test.sh
```

如果未设置 `RACKET`，脚本会尝试从 `PATH` 中查找 `racket`。测试围绕规则与 JSON 协议展开，不应依赖真实网络、管理员权限或宿主系统状态。

## 路线图

1. **采集 sidecar**：用 Rust 实现跨平台采集与能力报告，并定义 sidecar 与 Racket 之间的进程协议。
2. **规则**：在纯诊断内核上扩充检查规则、建议映射和可测试的边界情况。
3. **GUI**：使用 Racket GUI 调用同一规则/编排层，不把系统操作散落在界面代码中。
4. **打包**：分别为 Racket、Rust sidecar 和最终应用制定跨平台打包与分发流程。

路线图顺序表明后续方向，不表示这些阶段已经实现。设计决策见 [架构文档](docs/architecture.md)。

## 协议与安全边界

命令行协议只接受 JSON 诊断数据，不接收 shell 命令，也不执行请求方提供的任意动作名。`supported` 仅用于过滤建议；未来的 sidecar 在执行任何特权操作前仍必须独立核验平台能力、权限和操作白名单。
