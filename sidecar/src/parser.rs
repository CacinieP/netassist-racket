use crate::model::{Connection, Gateway, Interface};
use std::collections::HashMap;
use std::net::IpAddr;

pub fn valid_ip(text: &str) -> bool { text.parse::<IpAddr>().is_ok() }

pub fn parse_ifconfig(text: &str) -> Vec<Interface> {
    let mut result: Vec<Interface> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end();
        if !line.starts_with(char::is_whitespace) && line.contains(':') {
            let name = line.split(':').next().unwrap_or("").trim();
            if !name.is_empty() {
                result.push(Interface {
                    name: name.to_string(), display_name: name.to_string(),
                    ipv4: Vec::new(), ipv6: Vec::new(),
                    is_up: line.contains("UP") || line.contains("<UP,"),
                    is_loopback: name == "lo0" || name == "lo" || line.contains("LOOPBACK"),
                });
            }
        }
        let Some(iface) = result.last_mut() else { continue };
        let cols: Vec<&str> = line.split_whitespace().collect();
        for (i, col) in cols.iter().enumerate() {
            if (*col == "inet" || *col == "inet4") && cols.get(i + 1).is_some() {
                push_ip(&mut iface.ipv4, cols[i + 1].trim_end_matches(',').trim_start_matches("addr:"));
            } else if *col == "inet6" {
                if let Some(v) = cols.get(i + 1) { push_ip(&mut iface.ipv6, v.trim_start_matches("addr:")); }
            } else if let Some(rest) = col.strip_prefix("addr:") {
                // Linux's legacy "inet addr:172.16.0.2" has no standalone inet token.
                if cols[..i].contains(&"inet") && valid_ip(rest) { push_ip(&mut iface.ipv4, rest); }
            }
        }
    }
    for iface in &mut result {
        iface.is_loopback = iface.is_loopback || iface.name == "lo" || iface.name == "lo0"
            || iface.ipv4.iter().chain(&iface.ipv6).any(|ip| ip.starts_with("127.") || ip == "::1");
    }
    result
}

fn push_ip(target: &mut Vec<String>, raw: &str) {
    let ip = raw.split('%').next().unwrap_or(raw).trim_matches(['[', ']']);
    if valid_ip(ip) && !target.iter().any(|v| v == ip) { target.push(ip.to_string()); }
}

pub fn parse_route_default(text: &str, mac: bool) -> Option<Gateway> {
    if mac {
        let tokens: Vec<&str> = text.split_whitespace().collect();
        if !tokens.windows(3).any(|w| w[0] == "route" && w[1] == "to:" && w[2] == "default") { return None; }
        let address = tokens.iter().position(|c| *c == "gateway" || *c == "gateway:").and_then(|i| tokens.get(i + 1)).copied()?;
        let interface = tokens.iter().position(|c| *c == "interface" || *c == "interface:").and_then(|i| tokens.get(i + 1)).copied()?;
        if valid_ip(address) { return Some(Gateway { address: address.into(), interface: interface.into() }); }
        return None;
    }
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 5 && cols[0] == "default" {
            let address = if cols[1] == "via" { cols[2] } else { cols[1] };
            if !valid_ip(address) { continue; }
            let interface = cols.iter().position(|c| *c == "dev").and_then(|i| cols.get(i + 1)).copied().or_else(|| cols.last().copied())?;
            return Some(Gateway { address: address.into(), interface: interface.into() });
        } else if cols.len() >= 5 && cols[0] == "0.0.0.0" && cols[1] == "0.0.0.0" {
            return Some(Gateway { address: cols[2].into(), interface: cols.last().copied()?.into() });
        }
    }
    None
}

pub fn parse_resolv_conf(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split([' ', '\t', ';']).filter(|s| !s.is_empty()).collect();
        if cols.len() >= 2 && cols[0] == "nameserver" && valid_ip(cols[1]) && !out.contains(&cols[1].to_string()) {
            out.push(cols[1].into());
        }
    }
    out
}

pub fn parse_scutil_dns(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once(':') {
            if key.trim().starts_with("nameserver[") {
                let ip = value.trim();
                if valid_ip(ip) && !out.contains(&ip.to_string()) { out.push(ip.into()); }
            }
        }
    }
    out
}

pub fn parse_ipconfig_dns(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut reading = false;
    for line in text.lines() {
        let trimmed = line.trim();
        // Works with both English and Chinese Windows ipconfig labels.
        let is_header = trimmed.contains("DNS Servers") || trimmed.contains("DNS 服务器")
            || trimmed.contains("DNS伺服器");
        if is_header {
            if let Some(ip) = trimmed.split_whitespace().find(|s| valid_ip(s)) {
                if !out.contains(&ip.to_string()) { out.push(ip.into()); }
            }
            reading = true; continue;
        }
        if reading {
            if trimmed.is_empty() { if !out.is_empty() { reading = false; } continue; }
            if let Some(ip) = trimmed.split_whitespace().find(|s| valid_ip(s)) {
                if !out.contains(&ip.to_string()) { out.push(ip.into()); }
                continue;
            }
            reading = false;
        }
    }
    out
}

fn endpoint(raw: &str) -> Option<(String, u16)> {
    if raw == "*.*" { return Some(("0.0.0.0".into(), 0)); }
    let (addr, port) = raw.rsplit_once('.')?;
    if port == "*" {
        if !valid_ip(addr) { return None; }
        return Some((addr.into(), 0));
    }
    let port = port.parse::<u16>().ok()?;
    let addr = addr.split('%').next()?;
    let addr = if valid_ip(addr) { addr.to_string() } else { return None };
    Some((addr, port))
}

fn windows_endpoint(raw: &str) -> Option<(String, u16)> {
    if raw == "*:*" { return Some(("0.0.0.0".into(), 0)); }
    let (addr, port) = raw.rsplit_once(':')?;
    if port == "*" { if !valid_ip(addr) { return None; } return Some((addr.into(), 0)); }
    let addr = addr.trim_matches(['[', ']']).split('%').next()?;
    let port = port.parse::<u16>().ok()?;
    if !valid_ip(addr) { return None; }
    Some((addr.into(), port))
}

pub fn state_name(raw: &str) -> String {
    let upper = raw.to_ascii_uppercase();
    match upper.as_str() {
        "LISTENING" => "listen", "LISTEN" => "listen", "ESTABLISHED" => "established",
        "TIME_WAIT" => "time_wait", "CLOSE_WAIT" => "close_wait", "FIN_WAIT1" | "FIN_WAIT_1" => "fin_wait_1",
        "FIN_WAIT2" | "FIN_WAIT_2" => "fin_wait_2", "SYN_SENT" => "syn_sent", "SYN_RECV" => "syn_recv",
        "LAST_ACK" => "last_ack", "CLOSING" => "closing", "CLOSE" | "CLOSED" => "closed",
        "UNCONN" | "UNCONNECTED" => "unconnected", _ => return upper.to_ascii_lowercase(),
    }.into()
}

/// BSD/macOS netstat -anv output. PID/process enrichment is performed by lsof.
pub fn parse_bsd_netstat(text: &str) -> Vec<Connection> {
    let mut out = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 5 || !cols[0].starts_with("tcp") && !cols[0].starts_with("udp") { continue; }
        let (Some(local), Some(remote)) = (endpoint(cols[3]), endpoint(cols[4])) else { continue };
        let protocol = if cols[0].starts_with("tcp") { "tcp" } else { "udp" };
        let state = if protocol == "udp" && !line.contains("ESTABLISHED") && !line.contains("CONNECTED") {
            "unconnected".into()
        } else { state_name(cols[5]) };
        out.push(Connection { protocol: protocol.into(), local_addr: local.0, local_port: local.1,
            remote_addr: remote.0, remote_port: remote.1, state, pid: None, process_name: None });
    }
    out
}

pub fn parse_windows_netstat(text: &str) -> Vec<Connection> {
    let mut out = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 { continue; }
        let protocol = if cols[0].eq_ignore_ascii_case("TCP") { "tcp" }
            else if cols[0].eq_ignore_ascii_case("UDP") { "udp" } else { continue };
        let (Some(local), Some(remote)) = (windows_endpoint(cols[1]), windows_endpoint(cols[2])) else { continue };
        let (state, pid) = if protocol == "udp" && cols.len() == 4 {
            ("unconnected".into(), cols[3].parse::<u32>().ok())
        } else if cols.len() >= 5 {
            (state_name(cols[3]), cols[4].parse::<u32>().ok())
        } else { continue };
        out.push(Connection { protocol: protocol.into(), local_addr: local.0, local_port: local.1,
            remote_addr: remote.0, remote_port: remote.1, state, pid, process_name: None });
    }
    out
}

pub fn parse_proc_hex_endpoint(raw: &str) -> Option<(String, u16)> {
    let (addr, port) = raw.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let addr = if addr.len() == 8 {
        let bytes: Vec<u8> = (0..4).filter_map(|i| u8::from_str_radix(&addr[i * 2..i * 2 + 2], 16).ok()).collect();
        if bytes.len() != 4 { return None; }
        format!("{}.{}.{}.{}", bytes[3], bytes[2], bytes[1], bytes[0])
    } else if addr.len() == 32 {
        let mut groups = [0u16; 8];
        for (i, group) in groups.iter_mut().enumerate() { *group = u16::from_str_radix(&addr[i * 4..i * 4 + 4], 16).ok()?; }
        let bytes: Vec<u8> = groups.iter().flat_map(|g| g.to_be_bytes()).collect();
        std::net::Ipv6Addr::from(<[u8; 16]>::try_from(bytes.as_slice()).ok()?).to_string()
    } else { return None; };
    Some((addr, port))
}

const PROC_STATES: [&str; 13] = ["unknown", "established", "syn_sent", "syn_recv", "fin_wait_1", "fin_wait_2", "time_wait", "close", "close_wait", "last_ack", "listen", "closing", "unknown"];

pub fn parse_proc_net(text: &str, tcp: bool) -> Vec<(Connection, u64)> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 { continue; }
        let (Some(local), Some(remote)) = (parse_proc_hex_endpoint(cols[1]), parse_proc_hex_endpoint(cols[2])) else { continue };
        let code = u8::from_str_radix(cols[3], 16).unwrap_or(0);
        let state = if !tcp { "unconnected".into() } else { PROC_STATES.get(code as usize).copied().unwrap_or("unknown").replace('_', "_") };
        let inode = cols[9].parse::<u64>().unwrap_or(0);
        out.push((Connection { protocol: if tcp { "tcp" } else { "udp" }.into(), local_addr: local.0, local_port: local.1,
            remote_addr: remote.0, remote_port: remote.1, state, pid: None, process_name: None }, inode));
    }
    out
}

/// lsof -nP -iTCP -iUDP output: COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME.
pub fn parse_lsof(text: &str) -> HashMap<(String, String, u16), (u32, String)> {
    let mut out = HashMap::new();
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 9 { continue; }
        let Ok(pid) = cols[1].parse::<u32>() else { continue };
        let name = cols[8].rsplit_once(':').map(|(a, _)| a).unwrap_or("");
        let Some((addr, port)) = endpoint(name) else { continue };
        if !cols[4].starts_with("IPv4") && !cols[4].starts_with("IPv6") { continue; }
        // Caller filters TCP/UDP command output; both families are accepted.
        out.insert((String::from("any"), addr, port), (pid, cols[0].to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_macos_ifconfig_addresses_and_flags() {
        let parsed = parse_ifconfig("lo0: flags=8049<UP,LOOPBACK,RUNNING,MULTICAST> mtu 16384\n\tinet 127.0.0.1 netmask 0xff000000\nen0: flags=8863<UP,BROADCAST> mtu 1500\n\tinet 192.168.1.5 netmask 0xffffff00 broadcast 192.168.1.255\n\tinet6 fe80::1%en0 prefixlen 64\n");
        assert_eq!(parsed.len(), 2);
        assert!(parsed[0].is_up && parsed[0].is_loopback);
        assert_eq!(parsed[1].ipv4, vec!["192.168.1.5"]);
        assert_eq!(parsed[1].ipv6, vec!["fe80::1"]);
    }
    #[test]
    fn parses_linux_ifconfig_and_route() {
        let parsed = parse_ifconfig("eth0: flags=4163<UP,BROADCAST,RUNNING>  mtu 1500\n        inet 172.16.0.2  netmask 255.255.255.0\n        inet6 fe80::42  prefixlen 64\n");
        assert_eq!(parsed[0].ipv4, vec!["172.16.0.2"]);
        let gw = parse_route_default("default via 172.16.0.1 dev eth0 proto dhcp", false).unwrap();
        assert_eq!(gw.interface, "eth0");
        assert_eq!(gw.address, "172.16.0.1");
    }
    #[test]
    fn parses_macos_gateway_and_dns() {
        assert_eq!(parse_route_default("  route to: default\n  gateway: 10.0.0.1\n  interface: en0", true).unwrap().address, "10.0.0.1");
        assert_eq!(parse_scutil_dns("resolver #1\n nameserver[0] : 1.1.1.1\n nameserver[1] : 8.8.8.8"), vec!["1.1.1.1", "8.8.8.8"]);
        assert_eq!(parse_resolv_conf("nameserver 127.0.0.53\nnameserver ::1"), vec!["127.0.0.53", "::1"]);
    }
    #[test]
    fn parses_windows_dns_and_netstat() {
        let dns = parse_ipconfig_dns("Wireless LAN adapter Wi-Fi:\n   DNS Servers . . . . . . . . . . . : 8.8.8.8\n                                       1.1.1.1\n");
        assert_eq!(dns, vec!["8.8.8.8", "1.1.1.1"]);
        let conn = parse_windows_netstat("  TCP    127.0.0.1:135  0.0.0.0:0  LISTENING  4321\n  UDP    0.0.0.0:5353  *:*  9876\n");
        assert_eq!(conn[0].pid, Some(4321));
        assert_eq!(conn[0].state, "listen");
        assert_eq!(conn[1].pid, Some(9876));
        assert_eq!(conn[1].state, "unconnected");
    }
    #[test]
    fn parses_bsd_and_proc_connections() {
        let bsd = parse_bsd_netstat("tcp4  0  0  127.0.0.1.5000  127.0.0.1.*  LISTEN\nudp6  0  0  ::1.5353  *.*\n");
        assert_eq!(bsd[0].state, "listen");
        assert_eq!(bsd[1].local_addr, "::1");
        let proc = parse_proc_net("sl local_address rem_address st tx_queue tr tm->when retrnsmt uid timeout inode\n 0: 0100007F:1F90 00000000:0000 0A 0 0 0 0 0 1234\n", true);
        assert_eq!(proc[0].0.local_addr, "127.0.0.1");
        assert_eq!(proc[0].0.local_port, 8080);
        assert_eq!(proc[0].0.state, "listen");
        assert_eq!(proc[0].1, 1234);
    }
    #[test]
    fn rejects_invalid_endpoints_and_injection_as_ip() {
        assert!(!valid_ip("8.8.8.8; touch /tmp/x"));
        assert!(endpoint("127.0.0.1.bad").is_none());
        assert!(windows_endpoint("0.0.0.0:bad").is_none());
    }
}
