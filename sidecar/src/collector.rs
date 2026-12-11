use crate::model::*;
use crate::process;
use crate::parser;
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TIMEOUT: Duration = Duration::from_secs(4);

pub fn platform_name() -> &'static str {
    if cfg!(target_os = "windows") { "windows" }
    else if cfg!(target_os = "macos") { "macos" }
    else if cfg!(target_os = "linux") { "linux" } else { "other" }
}

pub fn timestamp_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis().min(u128::from(u64::MAX)) as u64).unwrap_or(0)
}

pub fn snapshot() -> Snapshot {
    #[cfg(unix)]
    { unix::collect() }
    #[cfg(windows)]
    { windows::collect() }
    #[cfg(not(any(unix, windows)))]
    { other() }
}

#[cfg(not(any(unix, windows)))]
fn other() -> Snapshot {
    Snapshot {
        timestamp_ms: timestamp_ms(), hostname: hostname(),
        os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        source: BTreeMap::from([("snapshot".into(), "unsupported platform; no fabricated data".into())]),
        ..Snapshot::default()
    }
}

fn hostname() -> String {
    std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")).ok()
        .filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "unknown".into())
}

#[cfg(unix)]
mod unix {
    use super::*;
    #[cfg(target_os = "macos")]
    use crate::parser::{parse_bsd_netstat, parse_ifconfig, parse_lsof, parse_route_default, parse_scutil_dns};
    #[cfg(target_os = "linux")]
    use crate::parser::{parse_ifconfig, parse_proc_net, parse_resolv_conf, parse_route_default};
    #[cfg(target_os = "linux")]
    use std::fs;
    #[cfg(target_os = "linux")]
    use std::io::ErrorKind;

    pub fn collect() -> Snapshot {
        let mut s = Snapshot {
            timestamp_ms: timestamp_ms(), hostname: hostname(),
            os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            ..Snapshot::default()
        };
        s.interfaces = interfaces(&mut s.source);
        s.default_gateway = gateway(&mut s.source);
        s.traffic = traffic(&mut s.source, &s.default_gateway);
        s.connections = connections(&mut s.source);
        s.dns_servers = dns(&mut s.source);
        #[cfg(target_os = "macos")]
        {
            let (rows, note) = app_traffic();
            s.app_traffic = rows;
            s.source.insert("app_traffic".into(), note);
        }
        #[cfg(not(target_os = "macos"))]
        {
            s.app_traffic = Vec::new();
            s.source.insert("app_traffic".into(), app_traffic_note());
        }
        s
    }

    fn interfaces(source: &mut BTreeMap<String, String>) -> Vec<Interface> {
        match process::checked(&["/sbin/ifconfig", "-a"], TIMEOUT) {
            Ok(text) => {
                let out = parse_ifconfig(&text);
                source.insert("interfaces".into(), "/sbin/ifconfig -a".into());
                if !out.is_empty() { return out; }
            }
            Err(e) => { eprintln!("netassist-sidecar: ifconfig: {e}"); }
        }
        #[cfg(target_os = "linux")]
        if let Ok(text) = process::checked(&["/sbin/ip", "-o", "addr", "show"], TIMEOUT) {
            let out = parse_ip_addr(&text);
            source.insert("interfaces".into(), "/sbin/ip -o addr show".into());
            return out;
        }
        source.insert("interfaces".into(), "unavailable: ifconfig failed or returned no interfaces".into());
        Vec::new()
    }

    fn gateway(source: &mut BTreeMap<String, String>) -> Option<Gateway> {
        #[cfg(target_os = "macos")]
        let args = ["/sbin/route", "-n", "get", "default"];
        #[cfg(target_os = "linux")]
        let args = ["/sbin/ip", "route", "show", "default"];
        if let Ok(text) = process::checked(&args, TIMEOUT) {
            let gw = parse_route_default(&text, cfg!(target_os = "macos"));
            source.insert("default_gateway".into(), format!("{}", args.join(" ")));
            if gw.is_some() { return gw; }
        }
        #[cfg(target_os = "linux")]
        if let Ok(text) = process::checked(&["/sbin/route", "-n"], TIMEOUT) {
            let gw = parse_route_default(&text, false);
            source.insert("default_gateway".into(), "/sbin/route -n".into());
            return gw;
        }
        source.insert("default_gateway".into(), "null: no default route found or route utility unavailable".into());
        None
    }

    fn traffic(source: &mut BTreeMap<String, String>, gateway: &Option<Gateway>) -> Traffic {
        let Some(gateway) = gateway else {
            source.insert("traffic".into(), "unavailable: no default route interface; counters are not aggregated across VPN/TUN adapters".into());
            return Traffic::default();
        };
        #[cfg(target_os = "macos")]
        {
            let iface = gateway.interface.as_str();
            if let Ok(text) = process::checked(&["/usr/sbin/netstat", "-I", iface, "-b", "-n"], TIMEOUT) {
                if let Some(out) = parse_mac_traffic(&text) {
                    source.insert("traffic".into(), format!("/usr/sbin/netstat -I {iface} -b -n (default-route interface byte counters)"));
                    return out;
                }
            }
        }
        #[cfg(target_os = "linux")]
        if let Ok(text) = fs::read_to_string("/proc/net/dev") {
            if let Some(out) = parse_proc_traffic(&text, &gateway.interface) {
                source.insert("traffic".into(), format!("/proc/net/dev (default-route interface {})", gateway.interface));
                return out;
            }
        }
        source.insert("traffic".into(), "unavailable: default-route interface byte counters inaccessible".into());
        Traffic::default()
    }

    fn dns(source: &mut BTreeMap<String, String>) -> Vec<String> {
        #[cfg(target_os = "macos")]
        if let Ok(text) = process::checked(&["/usr/sbin/scutil", "--dns"], TIMEOUT) {
            let out = parse_scutil_dns(&text);
            source.insert("dns_servers".into(), "/usr/sbin/scutil --dns".into());
            return out;
        }
        #[cfg(not(target_os = "macos"))]
        if let Ok(text) = fs::read_to_string("/etc/resolv.conf") {
            let out = parse_resolv_conf(&text);
            source.insert("dns_servers".into(), "/etc/resolv.conf".into());
            return out;
        }
        source.insert("dns_servers".into(), "unavailable: system resolver configuration inaccessible".into());
        Vec::new()
    }

    fn connections(source: &mut BTreeMap<String, String>) -> Vec<Connection> {
        #[cfg(target_os = "macos")]
        let mut out = if let Ok(text) = process::checked(&["/usr/sbin/netstat", "-anv", "-p", "tcp"], TIMEOUT) {
            parse_bsd_netstat(&text)
        } else if let Ok(text) = process::checked(&["/usr/sbin/netstat", "-anv", "-p", "udp"], TIMEOUT) {
            parse_bsd_netstat(&text)
        } else {
            source.insert("connections".into(), "unavailable: netstat failed".into());
            return Vec::new();
        };
        #[cfg(target_os = "macos")]
        if let Ok(text) = process::checked(&["/usr/sbin/netstat", "-anv", "-p", "udp"], TIMEOUT) {
            out.extend(parse_bsd_netstat(&text));
        }
        #[cfg(target_os = "macos")]
        {
            if let Ok(text) = process::checked(&["/usr/sbin/lsof", "-nP", "-iTCP", "-iUDP"], TIMEOUT) {
                let owners = parse_lsof(&text);
                for c in &mut out {
                    if let Some((pid, name)) = owners.get(&("any".into(), c.local_addr.clone(), c.local_port)) {
                        c.pid = Some(*pid); c.process_name = Some(name.clone());
                    }
                }
                source.insert("connections".into(), "/usr/sbin/netstat -anv + /usr/sbin/lsof -nP -iTCP -iUDP".into());
            } else {
                source.insert("connections".into(), "/usr/sbin/netstat -anv (PID/process unavailable: lsof failed)".into());
            }
            out
        }
        #[cfg(target_os = "linux")]
        {
            let mut all = Vec::new();
            let mut ok = false;
            for (path, tcp) in [("/proc/net/tcp", true), ("/proc/net/tcp6", true), ("/proc/net/udp", false), ("/proc/net/udp6", false)] {
                match fs::read_to_string(path) {
                    Ok(text) => { all.extend(parse_proc_net(&text, tcp).into_iter().map(|(c, _)| c)); ok = true; }
                    Err(e) if e.kind() == ErrorKind::NotFound => {},
                    Err(e) => eprintln!("netassist-sidecar: {path}: {e}"),
                }
            }
            source.insert("connections".into(), if ok { "/proc/net/{tcp,tcp6,udp,udp6}".into() } else { "unavailable: /proc socket tables inaccessible".into() });
            all
        }
    }

    #[cfg(target_os = "macos")]
    fn app_traffic() -> (Vec<AppTraffic>, String) {
        match process::checked(&["/usr/bin/nettop", "-P", "-J", "bytes_in,bytes_out", "-l", "1", "-n", "-x"], Duration::from_secs(6)) {
            Ok(text) => {
                let rows = parse_nettop(&text);
                if rows.is_empty() {
                    return (rows, "empty: nettop logging returned no parsable per-process byte counters".into());
                }
                (rows, "/usr/bin/nettop -P -J bytes_in,bytes_out -l 1 -n -x (extended numeric per-process totals; privileges may limit visibility)".into())
            }
            Err(e) => (Vec::new(), format!("empty: nettop unavailable: {e}; no zero-byte placeholders emitted")),
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn app_traffic_note() -> String {
        #[cfg(target_os = "linux")]
        { "empty: /proc exposes per-process socket ownership but not byte counters; no eBPF dependency or zero-byte placeholders".into() }
    }
}

fn parse_nettop(text: &str) -> Vec<AppTraffic> {
    let mut out = Vec::new();
    for line in text.lines() {
        // Some macOS releases emit JSON objects; logging mode emits aligned
        // columns. Parse JSON first, without assuming either format is present.
        if line.trim_start().starts_with('{') {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                let process = &v["process"];
                let pid = process["pid"].as_u64().or_else(|| v["pid"].as_u64());
                let name = process["name"].as_str().or_else(|| v["process_name"].as_str()).unwrap_or("unknown").to_string();
                let Some(pid) = pid else { continue };
                let Ok(pid) = u32::try_from(pid) else { continue };
                let rx = v["bytes_in"].as_u64().or_else(|| v["rx_bytes"].as_u64());
                let tx = v["bytes_out"].as_u64().or_else(|| v["tx_bytes"].as_u64());
                if let (Some(rx_bytes), Some(tx_bytes)) = (rx, tx) {
                    out.push(AppTraffic { process_name: name, pid, rx_bytes, tx_bytes, source: "nettop per-process byte totals".into() });
                }
                continue;
            }
        }
        let c: Vec<&str> = line.split_whitespace().collect();
        if c.len() < 4 || !c[0].contains(':') { continue; }
        let Ok(rx_bytes) = c[c.len() - 2].parse::<u64>() else { continue };
        let Ok(tx_bytes) = c[c.len() - 1].parse::<u64>() else { continue };
        let process = c[1..c.len() - 2].join(" ");
        let Some((name, pid)) = process.rsplit_once('.') else { continue };
        let Ok(pid) = pid.parse::<u32>() else { continue };
        out.push(AppTraffic { process_name: name.to_string(), pid, rx_bytes, tx_bytes, source: "nettop per-process byte totals".into() });
    }
    out
}

#[cfg(target_os = "macos")]
fn parse_mac_traffic(text: &str) -> Option<Traffic> {
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next()?.split_whitespace().collect();
    let rx_col = header.iter().position(|v| *v == "Ibytes")?;
    let tx_col = header.iter().position(|v| *v == "Obytes")?;
    let name_col = header.iter().position(|v| *v == "Name")?;
    for line in lines {
        let c: Vec<&str> = line.split_whitespace().collect();
        if c.len() > rx_col.max(tx_col) && c[name_col] != "lo0" && c[name_col] != "lo" {
            if let (Ok(rx_bytes), Ok(tx_bytes)) = (c[rx_col].parse(), c[tx_col].parse()) {
                return Some(Traffic { rx_bytes, tx_bytes });
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn parse_proc_traffic(text: &str, interface: &str) -> Option<Traffic> {
    for line in text.lines().skip(2) {
        let (name, rest) = line.split_once(':')?;
        if name.trim() != interface { continue; }
        let c: Vec<&str> = rest.split_whitespace().collect();
        if c.len() < 9 { return None; }
        return Some(Traffic { rx_bytes: c[0].parse().ok()?, tx_bytes: c[8].parse().ok()? });
    }
    None
}

fn parse_ip_addr(text: &str) -> Vec<Interface> {
    let mut out: Vec<Interface> = Vec::new();
    for line in text.lines() {
        let c: Vec<&str> = line.split_whitespace().collect();
        if c.len() < 4 { continue; }
        let name = c[1].split('@').next().unwrap_or(c[1]);
        let family = c[2];
        // `ip -o addr show` normally prints the address directly in column 4;
        // accept an "inet/<prefix>" form as well for synthetic inputs.
        let raw = c[3].strip_prefix(family).and_then(|v| v.strip_prefix('/')).unwrap_or(c[3]);
        let ip = raw.split('/').next().unwrap_or("");
        if !parser::valid_ip(ip) { continue; }
        let iface = match out.iter_mut().find(|i| i.name == name) {
            Some(i) => i, None => { out.push(Interface { name: name.into(), display_name: name.into(), is_up: line.contains("state UP") || line.contains("state UNKNOWN") && line.contains("scope Global"), ..Interface::default() }); out.last_mut().unwrap() }
        };
        if family == "inet" && !iface.ipv4.contains(&ip.into()) { iface.ipv4.push(ip.into()); }
        if family == "inet6" && !iface.ipv6.contains(&ip.into()) { iface.ipv6.push(ip.into()); }
        iface.is_loopback = name == "lo" || ip == "::1" || ip.starts_with("127.");
    }
    out
}

#[cfg(windows)]
mod windows {
    use super::*;
    use serde_json::Value;
    use std::collections::HashMap;

    const PS: &str = "powershell.exe";
    const SCRIPT: &str = "$ErrorActionPreference='Stop';$i=@(Get-NetIPConfiguration|ForEach-Object{$a=$_|Get-NetIPAddress -ErrorAction SilentlyContinue;@{name=$_.InterfaceAlias;display_name=$_.InterfaceDescription;ipv4=@($a|Where-Object AddressFamily -eq 2|ForEach-Object IPAddress);ipv6=@($a|Where-Object AddressFamily -eq 23|ForEach-Object IPAddress);is_up=($_.NetAdapter.Status -eq 'Up');is_loopback=($_.InterfaceIndex -eq 1)}});$g=@(Get-NetRoute -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue|Sort-Object RouteMetric|Select-Object -First 1|ForEach-Object{@{address=$_.NextHop;interface=$_.InterfaceAlias}});$d=@(Get-DnsClientServerAddress -AddressFamily Inet -ErrorAction SilentlyContinue|ForEach-Object{$_.ServerAddresses});$t=@($g|ForEach-Object{$stat=Get-NetAdapterStatistics -Name $_.interface -ErrorAction SilentlyContinue|Select-Object -First 1;if($stat){@{interface=$_.interface;rx_bytes=[long]$stat.ReceivedBytes;tx_bytes=[long]$stat.SentBytes}}});@{interfaces=$i;gateway=@($g);dns=@($d);traffic=@($t)}|ConvertTo-Json -Compress -Depth 6";

    pub fn collect() -> Snapshot {
        let mut s = Snapshot { timestamp_ms: timestamp_ms(), hostname: hostname(), os: format!("windows {}", std::env::consts::ARCH), ..Snapshot::default() };
        match process::checked(&[PS, "-NoLogo", "-NoProfile", "-NonInteractive", "-Command", SCRIPT], Duration::from_secs(12)) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(v) => { parse_ps(&v, &mut s); s.source.insert("interfaces/default_gateway/dns_servers".into(), "PowerShell Get-NetIPConfiguration/Get-NetIPAddress/Get-NetRoute/Get-DnsClientServerAddress ConvertTo-Json".into()); }
                Err(e) => { eprintln!("netassist-sidecar: PowerShell JSON: {e}"); s.source.insert("interfaces/default_gateway/dns_servers".into(), format!("unavailable: PowerShell JSON parse failed: {e}")); }
            },
            Err(e) => { eprintln!("netassist-sidecar: PowerShell collection: {e}"); fallback_interfaces(&mut s); fallback_dns(&mut s); }
        }
        s.connections = connections(&mut s.source);
        s.traffic = Traffic::default();
        s.source.insert("traffic".into(), "unavailable: Windows byte counters require a performance-counter query; no fabricated values".into());
        s.app_traffic = Vec::new();
        s.source.insert("app_traffic".into(), "empty: no per-process byte counters without IP Helper/ETW sampling".into());
        s
    }

    fn fallback_interfaces(s: &mut Snapshot) {
        if let Ok(text) = process::checked(&["ipconfig", "/all"], TIMEOUT) {
            s.interfaces = parse_ipconfig_interfaces(&text);
            s.source.insert("interfaces".into(), "ipconfig /all fallback (state inferred from reported address presence)".into());
        } else { s.source.insert("interfaces".into(), "unavailable: PowerShell and ipconfig failed".into()); }
        s.source.insert("default_gateway".into(), "unavailable: PowerShell Get-NetRoute failed; no fabricated gateway".into());
    }

    fn fallback_dns(s: &mut Snapshot) {
        match process::checked(&["ipconfig", "/all"], TIMEOUT) {
            Ok(text) => { s.dns_servers = parser::parse_ipconfig_dns(&text); s.source.insert("dns_servers".into(), "ipconfig /all fallback".into()); }
            Err(e) => { s.source.insert("dns_servers".into(), format!("unavailable: {e}")); }
        }
    }

    fn parse_ps(v: &Value, s: &mut Snapshot) {
        if let Some(items) = v.get("interfaces").and_then(Value::as_array) {
            for item in items {
                s.interfaces.push(Interface {
                    name: str_field(item, "name"), display_name: str_field(item, "display_name"),
                    ipv4: string_array(item.get("ipv4")), ipv6: string_array(item.get("ipv6")),
                    is_up: item.get("is_up").and_then(Value::as_bool).unwrap_or(false),
                    is_loopback: item.get("is_loopback").and_then(Value::as_bool).unwrap_or(false),
                });
            }
        }
        if let Some(items) = v.get("gateway").and_then(Value::as_array) {
            if let Some(item) = items.first() {
                let address = str_field(item, "address");
                if parser::valid_ip(&address) { s.default_gateway = Some(Gateway { address, interface: str_field(item, "interface") }); }
            }
        }
        if let Some(items) = v.get("traffic").and_then(Value::as_array) {
            if let Some(item) = items.first() {
                if let (Some(rx_bytes), Some(tx_bytes)) = (item.get("rx_bytes").and_then(Value::as_u64), item.get("tx_bytes").and_then(Value::as_u64)) {
                    s.traffic = Traffic { rx_bytes, tx_bytes };
                    s.source.insert("traffic".into(), "Get-NetAdapterStatistics for default-route interface (ReceivedBytes/SentBytes)".into());
                }
            }
        }
        if s.source.get("traffic").is_none() {
            s.source.insert("traffic".into(), "unavailable: Get-NetAdapterStatistics has no counters for default-route interface".into());
        }
        s.dns_servers = string_array(v.get("dns"));
        s.dns_servers.retain(|s| parser::valid_ip(s));
        s.dns_servers.sort(); s.dns_servers.dedup();
    }

    fn string_array(v: Option<&Value>) -> Vec<String> {
        match v {
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
            Some(Value::String(s)) => vec![s.clone()],
            _ => Vec::new(),
        }
    }

    fn str_field(v: &Value, key: &str) -> String { v.get(key).and_then(Value::as_str).unwrap_or("").into() }

    fn connections(source: &mut BTreeMap<String, String>) -> Vec<Connection> {
        let mut out = match process::checked(&["netstat", "-ano"], TIMEOUT) {
            Ok(text) => parser::parse_windows_netstat(&text),
            Err(e) => { eprintln!("netassist-sidecar: netstat: {e}"); source.insert("connections".into(), format!("unavailable: {e}")); return Vec::new(); }
        };
        let mut names = HashMap::new();
        if let Ok(text) = process::checked(&[PS, "-NoLogo", "-NoProfile", "-NonInteractive", "-Command", "Get-Process|Select-Object Id,ProcessName|ConvertTo-Json -Compress"], TIMEOUT) {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                let items: Vec<&Value> = match &v { Value::Array(a) => a.iter().collect(), other => vec![other] };
                for item in items { if let (Some(pid), Some(name)) = (item.get("Id").and_then(Value::as_u64), item.get("ProcessName").and_then(Value::as_str)) { names.insert(pid as u32, name.to_string()); } }
            }
        }
        for c in &mut out { if let Some(pid) = c.pid { c.process_name = names.get(&pid).cloned(); } }
        source.insert("connections".into(), "netstat -ano + Get-Process (best-effort process names)".into());
        out
    }
}

fn parse_ipconfig_interfaces(text: &str) -> Vec<Interface> {
    let mut out: Vec<Interface> = Vec::new();
    let mut current: Option<Interface> = None;
    for raw in text.lines() {
        if !raw.starts_with(char::is_whitespace) && raw.ends_with(':') {
            if let Some(old) = current.take() { out.push(old); }
            current = Some(Interface { name: raw.trim_end_matches(':').into(), display_name: raw.trim_end_matches(':').into(), ..Interface::default() });
        } else if let Some(i) = current.as_mut() {
            let value = raw.trim();
            if (value.contains("IPv4") || value.contains("IP Address") || value.contains("IP 地址")) && !value.contains("Default") {
                if let Some(ip) = value.split_whitespace().find(|s| parser::valid_ip(s.split('(').next().unwrap_or(s))) { i.ipv4.push(ip.split('(').next().unwrap_or(ip).into()); i.is_up = true; }
            }
            if value.contains("IPv6") || value.contains("Temporary IPv6") {
                if let Some(ip) = value.split_whitespace().find(|s| parser::valid_ip(s.split('(').next().unwrap_or(s))) { i.ipv6.push(ip.split('(').next().unwrap_or(ip).into()); i.is_up = true; }
            }
            if value.contains("127.0.0.1") || value.contains("::1") { i.is_loopback = true; }
        }
    }
    if let Some(last) = current { out.push(last); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timestamp_is_epoch_milliseconds() { assert!(timestamp_ms() > 1_000_000_000_000); }
    #[cfg(target_os = "linux")]
    #[test]
    fn proc_traffic_reads_only_requested_interface() {
        let sample = "Inter-| Receive | Transmit\n face |bytes packets|bytes packets\n lo: 100 1 200 1\n eth0: 1000 1 2000 1 0 0 0 0 3000\n eth1: 5000 1 6000 1 0 0 0 0 7000\n";
        let t = parse_proc_traffic(sample, "eth0").unwrap();
        assert_eq!(t.rx_bytes, 1000); assert_eq!(t.tx_bytes, 3000);
        assert!(parse_proc_traffic(sample, "missing").is_none());
    }
    #[test]
    fn ip_addr_parser_handles_scoped_and_down_interfaces() {
        let out = parse_ip_addr("1: lo inet 127.0.0.1/8 scope host lo\n2: eth0 inet 10.0.0.2/24 scope global eth0\n2: eth0 inet6 fe80::1/64 scope link\n3: down0 inet 192.0.2.1/24 scope global down0\n");
        assert!(out[0].is_loopback); assert_eq!(out[1].ipv4, vec!["10.0.0.2"]); assert_eq!(out[1].ipv6, vec!["fe80::1"]); assert!(!out[2].is_up);
    }
    #[test]
    fn ipconfig_fallback_extracts_addresses() {
        let out = parse_ipconfig_interfaces("Ethernet adapter Ethernet:\n   IPv4 Address. . . . . . . . . . . : 10.0.0.5(Preferred)\n   Subnet Mask . . . . . . . . . . . : 255.255.255.0\n");
        assert_eq!(out[0].ipv4, vec!["10.0.0.5"]); assert!(out[0].is_up);
    }
    #[test]
    fn nettop_extended_rows_and_json_are_parsed_without_inventing_bytes() {
        let rows = parse_nettop("time bytes_in bytes_out\n21:39:12.496155 Notion Helper.868 629000 652000\n");
        assert_eq!(rows[0].process_name, "Notion Helper");
        assert_eq!(rows[0].pid, 868);
        assert_eq!((rows[0].rx_bytes, rows[0].tx_bytes), (629000, 652000));
        let rows = parse_nettop(r#"{"process":{"pid":42,"name":"demo"},"bytes_in":7,"bytes_out":9}"#);
        assert_eq!((rows[0].rx_bytes, rows[0].tx_bytes), (7, 9));
        assert!(parse_nettop("garbage").is_empty());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn mac_traffic_uses_ibytes_and_obytes_columns() {
        let text = "Name Mtu Network Address Ipkts Ierrs Ibytes Opkts Oerrs Obytes Coll\nen0 1500 <Link#5> 0a:36 1 0 2814495881 2 0 1648448580 0\nen0 1500 fe80::1 fe80::2 1 0 2814495881 2 0 1648448580 0\n";
        let traffic = parse_mac_traffic(text).unwrap();
        assert_eq!(traffic.rx_bytes, 2814495881);
        assert_eq!(traffic.tx_bytes, 1648448580);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn proc_traffic_uses_only_selected_default_interface() {
        let text = "header\nheader\nen0: 100 0 0 0 0 0 0 0 200\ntun0: 999 0 0 0 0 0 0 0 999\n";
        let traffic = parse_proc_traffic(text, "en0").unwrap();
        assert_eq!((traffic.rx_bytes, traffic.tx_bytes), (100, 200));
        assert!(parse_proc_traffic(text, "missing").is_none());
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn real_snapshot_has_required_shape_and_sources() {
        let s = snapshot();
        assert!(!s.os.is_empty()); assert!(!s.hostname.is_empty()); assert!(!s.source.is_empty());
        let v = serde_json::to_value(s).unwrap();
        for key in ["timestamp_ms", "hostname", "os", "interfaces", "default_gateway", "traffic", "connections", "dns_servers", "app_traffic", "source"] { assert!(v.get(key).is_some(), "missing {key}"); }
    }
}
