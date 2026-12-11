# NetAssist Racket 重写

以 **Racket + Rust** 重建的跨平台网络诊断与修复桌面应用。界面、诊断规则、流量历史和报告编排使用 Racket；平台采集、真实网络探测和受控修复由 Rust sidecar 承担。

本仓库独立于原项目 [CacinieP/NetAssist](https://github.com/CacinieP/NetAssist) v0.3.10（`4f71ce4`），并继承其 **AGPL-3.0** 许可要求。

## 功能

- 中文桌面界面：仪表盘、流量监控、连接管理、断网急救、设置；
- 网卡/IPv4/IPv6、默认网关、系统 DNS、活动连接、整机与进程流量的真实采集；
- 网络连通性、IP 配置、DNS 解析、网络质量四项诊断；
- 独立公网 DNS 控制测量，避免系统 DNS 故障时漏掉切换建议；
- 修复动作白名单：刷新 DNS、切换/恢复 DNS、释放更新 IP、IPv6 开关、重置适配器、重置网络栈；实际可用性由平台能力报告决定；
- 本地流量历史与日/周/月累计、会话速率图、计数器重置与接口切换处理；
- 诊断 JSON、流量 CSV/JSON 导出；
- 公网 IPv4/IPv6 与 GeoIP 查询、可持久化设置；
- 纯规则 CLI、实时 sidecar CLI、桌面启动器和构建脚本。

系统修复可能中断网络。GUI 要求二次确认，CLI 要求 `--allow-system-changes`，sidecar 仍会独立校验动作、参数、权限和平台支持。自动测试不执行真实修复。

## 环境

- Racket 9.3；最小安装的 GUI 环境需要 `gui-lib`，构建可执行文件需要 `compiler-lib`；
- Rust 1.74 或更新版本；
- macOS、Windows 或 Linux。不同平台的可采集字段与修复能力可能不同，应用会返回明确限制，不伪造数据。

标准 Racket 安装可执行：

```sh
raco pkg install gui-lib compiler-lib
```

## 构建与运行

```sh
# 构建 release sidecar，并尽可能生成 Racket GUI 可执行文件
./scripts/build.sh

# 从构建目录启动 GUI；子命令自动路由到独立 CLI 可执行文件
./build/run.sh
./build/run.sh capabilities
# 仅构建 CLI 归档（不会保留上一次的 GUI 产物）
./scripts/build.sh --cli-only
# macOS：生成可拖入「应用程序」文件夹的 NetAssist.app
./scripts/package-macos.sh
open dist/NetAssist.app
# 或：RACKET=/path/to/racket ./scripts/run.sh
```

构建产物位于 `build/`，归档位于 `dist/netassist-racket-<os>-<arch>.tar.gz`。脚本支持通过 `CARGO`、`RACKET`、`RACO` 指定本地工具链。归档包含 sidecar、GUI/CLI 启动器和必要源码。macOS 的 `.app` 使用本地 ad-hoc 签名，可由 Actions 构建并下载；它**不是** Developer ID 签名/公证安装包。正式签名、公证、自动更新、托盘与开机自启仍属于后续包装层。

## 安装与 Actions 构建

1. 打开本仓库的 GitHub **Releases → Nightly builds**（每次 `main` 推送自动更新）。
2. 下载 `NetAssist-macOS-<架构>.zip`；也可在 **Actions → Build** 查看日志和临时 Artifacts。
3. 解压 ZIP，将 `NetAssist.app` 拖入「应用程序」。
4. 首次打开若被 Gatekeeper 阻止，在 Finder 中右键 `NetAssist.app` →“打开”。

Nightly 构建同时发布到 Release Assets；当账户的 Actions Artifact 存储配额耗尽时，Release 下载仍然可用，临时 Artifact 上传不会阻断构建。Linux 产物为便携式 `tar.gz`；Windows 当前仅提供 sidecar 可执行文件，完整 Windows GUI 尚未打包。

GUI 源码可直接运行：

```sh
racket gui/main.rkt
racket gui/main.rkt --smoke-test
# 有桌面会话时验证工作线程到 UI 的回调（不访问网络、不修复）
racket gui/main.rkt --runtime-smoke-test
```

sidecar 查找顺序：`NETASSIST_SIDECAR`、当前可执行文件同目录的 `netassist-sidecar`、`build/netassist-sidecar`、`sidecar/target/{release,debug}/netassist-sidecar`。

## 实时 CLI

```sh
racket lib/live-main.rkt snapshot
racket lib/live-main.rkt capabilities
racket lib/live-main.rkt diagnose                 # 默认测量系统 DNS
racket lib/live-main.rkt diagnose --dns 1.1.1.1
```

修复必须显式授权，例如切换 DNS：

```sh
racket lib/live-main.rkt repair \
  --action switch_dns --targets 1.1.1.1 --allow-system-changes
```

可传 `--interface` 明确网卡/服务；`toggle_ipv6` 还需 `--enabled true|false`。成功退出码为 `0`，操作失败为 `2`，stdout 始终是 JSON。

## 纯规则协议

不启动 sidecar 的规则入口保持可用：

```sh
racket lib/main.rkt --demo
racket lib/main.rkt < request.json
```

它接收 [v1 诊断协议](docs/protocol.md) 的完整快照，输出整体状态、问题检查项、建议与提示，适合固定样本回归和嵌入脚本。`--demo` 不代表真实网络诊断。

## 测试

```sh
RACKET=/path/to/racket ./scripts/test.sh
# 可选：额外验证公网 IP/GeoIP（需要外网 HTTPS）
NETASSIST_LIVE_PROBE=1 RACKET=/path/to/racket ./scripts/test.sh
cargo test --all-targets --manifest-path sidecar/Cargo.toml
```

Racket 测试覆盖纯规则、mock sidecar、公网 IP 校验和设置持久化；历史模块与 Rust 测试分别覆盖采样边界、平台解析、DNS 包和安全输入。测试不要求管理员权限，也不执行真实修复。`CI` 在 Ubuntu、macOS、Windows 上运行测试；`Build` 工作流另外生成 macOS `.app`/便携归档、Linux 便携归档和 Windows sidecar，并发布到 Nightly Release Assets（同时尽量上传 Actions Artifacts）。

## 目录

```text
lib/          Racket 规则、sidecar 客户端、编排、设置、历史与报告
gui/          Racket 桌面界面与显示模型
test/         零第三方依赖的测试与 mock sidecar
sidecar/      Rust 采集、诊断、能力与修复实现
fixtures/     纯规则 golden 样本
docs/         架构、协议、平台验证与迁移记录
scripts/      测试、启动与打包脚本
```

## 文档

- [架构](docs/architecture.md)
- [纯诊断协议](docs/protocol.md)
- [Sidecar 协议](docs/sidecar-protocol.md)
- [平台验证清单与已知边界](docs/platform-verification.md)
- [原功能迁移对照](docs/migration.md)

## 许可

AGPL-3.0。详见 [LICENSE](LICENSE)。
