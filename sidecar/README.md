# netassist-sidecar

Rust 2021 JSON Lines sidecar for the NetAssist Racket application. Runtime crate
dependencies are only `serde` (derive) and `serde_json`; there are no networking
libraries, shells, service managers, privilege-escalation helpers, or telemetry.

## Build and test

Use Rust 1.74 or newer (verified with Rust 1.100.1):

```sh
cargo test --manifest-path sidecar/Cargo.toml
cargo build --manifest-path sidecar/Cargo.toml
# optional cross-target compile checks
rustup target add x86_64-pc-windows-gnu x86_64-unknown-linux-gnu
cargo check --manifest-path sidecar/Cargo.toml --target x86_64-pc-windows-gnu
cargo check --manifest-path sidecar/Cargo.toml --target x86_64-unknown-linux-gnu
```

The binary is `target/debug/netassist-sidecar` (or the corresponding release
path). Tests use parser fixtures and a harmless shell-non-evaluation fixture;
they never execute real system-changing repairs. Tests do not require network.
The platform collectors run bounded read-only OS commands only in smoke tests.

## Persistent protocol

Start one process and write one UTF-8 JSON object per stdin line. Each request
produces exactly one JSON response on stdout, flushed immediately. stdout is
JSON-only; diagnostics/logs go to stderr. EOF or `shutdown` ends the process.

Success:

```json
{"id":1,"ok":true,"result":{}}
```

Failure:

```json
{"id":2,"ok":false,"error":{"code":"invalid_request","message":"action is required"}}
```

Commands:

- `snapshot`: interfaces, default gateway, traffic, connections, DNS servers,
  per-process traffic, timestamp/hostname/OS, and subsystem `source` notes.
- `diagnose`: optional `dns` IP string. With `dns: null` (or omitted), the first
  system DNS server is measured. Exactly four checks are returned:
  `network_connectivity`, `ip_configuration`, `dns_resolution`,
  `network_quality`, plus overall/problem summaries and sources.
- `capabilities`: allowlist actions with per-action support, reasons, required
  inputs, administrator and reboot indicators. Support is checked at runtime;
  a tool being present does not guarantee privileges or remote policy allows it.
- `repair`: `action`, `allow_system_changes: true`, and action-specific inputs.
- `shutdown`: returns `{"shutdown":true}` and exits.

DNS resolution makes an independent direct UDP DNS control query to a public
server (normally 1.1.1.1; 8.8.8.8 if the target is 1.1.1.1, with fallback).
`control_latency_ms` is measured independently of the target, even if the target
fails; it is `null` if neither control responds. Target failure retains its
`error`, latency is `null`, and `resolved` is false. The tiny RFC 1035 client
validates IDs, flags, rcode, answer counts, name bounds and A RRs, bypassing OS
DNS caches.

## Platform collection and traffic semantics

| Platform | Interfaces / gateway | Traffic | Connections / processes | DNS |
| --- | --- | --- | --- | --- |
| macOS | `ifconfig -a`, `route -n get default` | `netstat -I <default-iface> -b -n`, `Ibytes`=RX, `Obytes`=TX | BSD `netstat`, best-effort `lsof` PID/name mapping | `scutil --dns` |
| Linux | `ifconfig -a` with `ip address` fallback; `route -n get default` with `ip route` fallback | exact interface line in `/proc/net/dev`; never aggregate adapters | `/proc/net/{tcp,tcp6,udp,udp6}`, best-effort `lsof` | `/etc/resolv.conf` |
| Windows | PowerShell `Get-NetIPConfiguration/Get-NetIPAddress/Get-NetRoute`, `ipconfig` fallback | PowerShell `Get-NetAdapterStatistics` for the default-route interface: `ReceivedBytes`=RX, `SentBytes`=TX | `netstat -ano`, `Get-Process` name mapping | `Get-DnsClientServerAddress`, `ipconfig` fallback |

Traffic is byte-counter data, not an interval rate, and comes only from the
interface owning the selected default route. VPN/TUN and other adapters are not
aggregated. Without a default route or matching counters, traffic is empty and
`source` explains why; zero is never substituted for a missing measurement.

macOS per-process rows come from `nettop -P -J bytes_in,bytes_out -l 1 -n -x`.
Installed macOS nettop versions have text logging output rather than JSON. The
parser accepts its extended numeric rows (including process names containing
spaces) and JSON objects if emitted on another version. These are per-process
totals at sample time, not an exclusive allocation of interface traffic;
visibility may be limited by privileges. Linux per-process byte counters are
reported empty with an explicit source note rather than fabricated from socket
ownership. Unavailable counters do not become zero-byte rows.

## Repair matrix

Every action requires explicit `allow_system_changes: true`. The sidecar never
elevates itself, opens a shell, or executes unknown actions. Commands use static
argv with per-process timeout, output bounds, and nonzero-to-`command_failed`
mapping. Multi-step repairs are not transactional; a failure is reported with
argv/exit evidence and no automatic rollback is attempted.

| Action | macOS | Linux | Windows |
| --- | --- | --- | --- |
| flush_dns_cache | dscacheutil + mDNSResponder HUP | resolvectl/systemd-resolve; systemctl fallback | ipconfig /flushdns |
| switch_dns | networksetup on resolved service | nmcli connection DNS + reapply | netsh validated IP targets |
| restore_auto_dns | networksetup empty DNS | nmcli automatic DNS + reapply | netsh delete DNS |
| release_renew_ip | ipconfig set NONE then DHCP on selected/default device | nmcli disconnect/connect active connection | ipconfig release/renew |
| toggle_ipv6 | networksetup v6 on/off | nmcli ipv6 method + reapply | netsh interface enabled=yes/no |
| reset_adapter | networksetup service off/on | nmcli disconnect/connect | netsh disable/enable |
| reset_network_stack | explicitly unsupported | explicitly unsupported | netsh int ip reset + winsock reset; reboot |

Repair request inputs:

- `interface` optional on macOS/Linux for actions that need one; defaults to
  the default-route device. Windows switch/DNS/IPv6/adapter actions require an
  explicitly named interface; Windows DHCP applies to all adapters.
- `targets`: required 1–3 IP address literals for `switch_dns` (IPv4 or IPv6);
  accepted only for that action. Windows uses the IPv4 dnsservers command, so
  pass IPv4 literals there.
- `enabled`: required boolean for `toggle_ipv6`.

Adapter names are limited to safe characters/length and may not begin with `-`.
IPs must parse as literals; shell metacharacters, NULs and option injection are
rejected. macOS device-to-service mapping is exact and rejects missing/ambiguous
mappings. Linux resolves the device's active NetworkManager connection and
rejects an absent/ambiguous empty result. If `nmcli` is absent, the action is
`unsupported`, not a guessed distro command.

## Boundaries

- Administrator privileges are needed for most repairs. Lack of permission
  surfaces as `command_failed`; no automatic elevation is performed.
- Windows and Linux checks are cross-target compilation evidence, not runtime
  validation on those operating systems. Windows Cmdlet/module availability and
  Linux NetworkManager policy vary by host.
- macOS and Linux `reset_network_stack` is intentionally unsupported because no
  safe cross-version/distribution operation exists. Windows reset requires a
  reboot and may disrupt VPNs, containers, proxies and remote sessions.
- Traffic counters are snapshots of cumulative bytes, not rates. App rows are
  not summed into interface traffic. There is no packet capture or eBPF agent.
- Network diagnosis intentionally performs real TCP, UDP and ICMP probes when
  requested; collection itself is read-only. A firewalled ICMP path can fail
  `network_quality` even when TCP/DNS work.
- No VPN selection, automatic repair, rollback, history, credentials or
  configuration persistence is implemented in the sidecar.
