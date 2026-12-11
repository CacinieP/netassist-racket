use crate::collector;
use crate::parser;
use serde_json::{json, Value};
use std::io;
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const CHECK_NAMES: [&str; 4] = ["network_connectivity", "ip_configuration", "dns_resolution", "network_quality"];

pub fn diagnose(requested_dns: Option<&str>) -> Value {
    // Each collector command has its own bounded timeout. A failed subsystem
    // yields a failing/warning check, never invented measurements.
    let snapshot = collector::snapshot();
    let connectivity = connectivity();
    let ip = ip_configuration(&snapshot);
    let dns = dns_resolution(requested_dns, &snapshot);
    let quality = network_quality();
    assemble_checks(connectivity, ip, dns, quality, snapshot.source)
}

fn assemble_checks(connectivity: Value, ip: Value, dns: Value, quality: Value, source: BTreeMap<String, String>) -> Value {
    let checks = serde_json::Map::from_iter([
        ("network_connectivity".into(), connectivity),
        ("ip_configuration".into(), ip),
        ("dns_resolution".into(), dns),
        ("network_quality".into(), quality),
    ]);
    let overall = if checks.values().any(|c| c["status"] == "fail") { "fail" }
        else if checks.values().any(|c| c["status"] == "warning") { "warning" } else { "pass" };
    json!({ "checks": checks, "overall_status": overall,
        "problem_checks": CHECK_NAMES.iter().filter(|k| checks[**k]["status"] != "pass").copied().collect::<Vec<_>>(),
        "source": source })
}

fn connectivity() -> Value {
    let probes = [("1.1.1.1", 443), ("8.8.8.8", 53)];
    let mut results = Vec::new();
    let mut passed = 0;
    for (host, port) in probes {
        let start = Instant::now();
        let addr = SocketAddr::new(host.parse::<IpAddr>().expect("static IP"), port);
        match TcpStream::connect_timeout(&addr, Duration::from_secs(3)) {
            Ok(_) => { passed += 1; results.push(json!({"address":host,"port":port,"ok":true,"latency_ms":elapsed_ms(start)})); }
            Err(e) => results.push(json!({"address":host,"port":port,"ok":false,"latency_ms":null,"error":e.to_string()})),
        }
    }
    let status = if passed == 2 { "pass" } else if passed == 1 { "warning" } else { "fail" };
    json!({"status":status,"details":{"probes":results,"method":"direct TCP, 3000 ms timeout per probe"}})
}

fn ip_configuration(snapshot: &crate::model::Snapshot) -> Value {
    let active: Vec<_> = snapshot.interfaces.iter().filter(|i| i.is_up && !i.is_loopback).collect();
    let ipv4 = active.iter().any(|i| !i.ipv4.is_empty());
    let gateway = snapshot.default_gateway.is_some();
    let status = if ipv4 && gateway { "pass" } else if !active.is_empty() { "warning" } else { "fail" };
    json!({"status":status,"details":{
        "has_active_non_loopback_interface":!active.is_empty(),"has_ipv4":ipv4,"has_default_gateway":gateway,
        "default_gateway":snapshot.default_gateway,"interfaces":active,
        "source":snapshot.source.get("interfaces").cloned().unwrap_or_else(||"unavailable".into())
    }})
}

fn dns_resolution(requested: Option<&str>, snapshot: &crate::model::Snapshot) -> Value {
    let (server, server_source) = match requested {
        Some(s) if parser::valid_ip(s) => (s.to_string(), "request"),
        Some(s) => {
            let control_start = Instant::now();
            let mut control_latency_ms = None;
            for candidate in ["8.8.8.8", "1.1.1.1"] {
                let start = Instant::now();
                if udp_dns_query(candidate, "example.com").is_ok() { control_latency_ms = Some(elapsed_ms(start)); break; }
                if control_start.elapsed() >= Duration::from_secs(8) { break; }
            }
            return json!({"status":"fail","details":{"server":s,"server_source":"request","resolved":false,"latency_ms":null,"control_server":"8.8.8.8","control_latency_ms":control_latency_ms,"error":"invalid DNS server IP address"}});
        }
        None => match snapshot.dns_servers.first() {
            Some(s) => (s.clone(), "system"), None => ("1.1.1.1".into(), "fallback"),
        }
    };
    let control_server = if server == "1.1.1.1" { "8.8.8.8" } else { "1.1.1.1" };
    let control_start = Instant::now();
    let mut control_latency_ms = None;
    for candidate in [control_server, if control_server == "8.8.8.8" { "1.1.1.1" } else { "8.8.8.8" }] {
        let start = Instant::now();
        if udp_dns_query(candidate, "example.com").is_ok() { control_latency_ms = Some(elapsed_ms(start)); break; }
        if start.elapsed() >= Duration::from_secs(4) && control_start.elapsed() >= Duration::from_secs(8) { break; }
    }
    let start = Instant::now();
    let result = udp_dns_query(&server, "example.com");
    let details = json!({"server":server,"server_source":server_source,"control_server":control_server,
        "control_latency_ms":control_latency_ms,"method":"independent UDP DNS A control; target single query with retransmission"});
    match result {
        Ok(()) => {
            let mut details = details;
            details["resolved"] = json!(true);
            details["latency_ms"] = json!(elapsed_ms(start));
            json!({"status":"pass","details":details})
        }
        Err(e) => {
            let mut details = details;
            details["resolved"] = json!(false);
            details["latency_ms"] = Value::Null;
            details["error"] = json!(e);
            json!({"status":"fail","details":details})
        }
    }
}

/// Minimal RFC 1035 A query. No system resolver cache, HTTP, or third-party
/// crate. Validates transaction ID, response bit, rcode and at least one A RR.
fn udp_dns_query(server: &str, name: &str) -> Result<(), String> {
    if name.len() > 253 || name.is_empty() { return Err("invalid DNS query name".into()); }
    let ip: IpAddr = server.parse().map_err(|_| "invalid DNS server".to_string())?;
    let id = (collector::timestamp_ms() as u16) ^ 0x4e41;
    let mut packet = Vec::with_capacity(512);
    packet.extend_from_slice(&id.to_be_bytes());
    packet.extend_from_slice(&[0x01, 0x00]); // recursion desired
    packet.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 { return Err("invalid DNS label".into()); }
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    packet.push(0); packet.extend_from_slice(&[0, 1, 0, 1]); // A IN
    let peer = SocketAddr::new(ip, 53);
    let bind: SocketAddr = if ip.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }.parse().unwrap();
    let socket = UdpSocket::bind(bind).map_err(|e| format!("UDP bind: {e}"))?;
    socket.set_read_timeout(Some(Duration::from_secs(2))).map_err(|e| e.to_string())?;
    socket.set_write_timeout(Some(Duration::from_secs(2))).map_err(|e| e.to_string())?;
    socket.connect(peer).map_err(|e| format!("UDP connect: {e}"))?;
    let started = Instant::now();
    let mut response = [0u8; 512];
    loop {
        socket.send(&packet).map_err(|e| format!("UDP send: {e}"))?;
        match socket.recv(&mut response) {
            Ok(n) => {
                if n < 12 { return Err("short DNS response".into()); }
                let rid = u16::from_be_bytes([response[0], response[1]]);
                if rid != id { return Err("DNS transaction ID mismatch".into()); }
                if response[2] & 0x80 == 0 { return Err("not a DNS response".into()); }
                let rcode = response[3] & 0x0f;
                if rcode != 0 { return Err(format!("DNS rcode {rcode}")); }
                if response[2] & 0x02 != 0 { return Err("truncated DNS response".into()); }
                let answers = u16::from_be_bytes([response[6], response[7]]);
                if answers == 0 { return Err("DNS response has no answers".into()); }
                // Skip header/question, then walk compressed answer names and
                // fixed fields. Only accept type A/class IN with 4-byte data.
                let mut pos = 12usize;
                for _ in 0..u16::from_be_bytes([response[4], response[5]]) { pos = skip_name(&response, pos)? + 4; }
                for _ in 0..answers {
                    pos = skip_name(&response, pos)?;
                    if pos + 10 > n { return Err("truncated DNS answer".into()); }
                    let ty = u16::from_be_bytes([response[pos], response[pos + 1]]);
                    let class = u16::from_be_bytes([response[pos + 2], response[pos + 3]]);
                    let len = u16::from_be_bytes([response[pos + 8], response[pos + 9]]) as usize;
                    pos += 10;
                    if pos + len > n { return Err("truncated DNS rdata".into()); }
                    if ty == 1 && class == 1 && len == 4 { return Ok(()); }
                    pos += len;
                }
                return Err("DNS response has no A records".into());
            }
            Err(e) if e.kind() == io::ErrorKind::TimedOut || e.kind() == io::ErrorKind::WouldBlock => {
                if started.elapsed() >= Duration::from_secs(4) { return Err("DNS query timed out after 4000 ms".into()); }
            }
            Err(e) => return Err(format!("UDP receive: {e}")),
        }
    }
}

fn skip_name(packet: &[u8], mut pos: usize) -> Result<usize, String> {
    loop {
        let len = *packet.get(pos).ok_or("truncated DNS name")?;
        if len & 0xc0 == 0xc0 {
            packet.get(pos + 1).ok_or("truncated DNS pointer")?;
            return Ok(pos + 2);
        }
        if len & 0xc0 != 0 { return Err("invalid DNS label".into()); }
        pos += 1;
        if len == 0 { return Ok(pos); }
        pos = pos.checked_add(len as usize).ok_or("DNS name overflow")?;
        if pos > packet.len() { return Err("truncated DNS name".into()); }
    }
}

fn network_quality() -> Value {
    #[cfg(target_os = "windows")]
    let argv = ["ping.exe", "-n", "3", "-w", "2000", "1.1.1.1"];
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let argv = ["/sbin/ping", "-c", "3", "-W", "2000", "1.1.1.1"];
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    let argv: [&str; 5] = ["ping", "-c", "3", "-W", "2"];
    let start = Instant::now();
    match crate::process::checked(&argv, Duration::from_secs(8)) {
        Ok(text) => {
            let latency = parse_ping_average_ms(&text);
            let loss = parse_ping_loss(&text);
            let status = if loss >= 100.0 { "fail" } else if loss > 0.0 || latency.unwrap_or(u128::MAX) > 150 { "warning" } else { "pass" };
            json!({"status":status,"details":{"latency_ms":latency,"packet_loss_percent":loss,"duration_ms":elapsed_ms(start),"method":"3 ICMP echo probes"}})
        }
        Err(e) => json!({"status":"warning","details":{"latency_ms":null,"packet_loss_percent":null,"error":e,"method":"ICMP unavailable; not treated as a successful measurement"}}),
    }
}

pub fn parse_ping_average_ms(text: &str) -> Option<u128> {
    let lower = text.to_ascii_lowercase();
    for marker in ["avg/", "average =", "average=", "mittelwert", "mittlere"] {
        if let Some(index) = lower.find(marker) {
            let tail = &text[index + marker.len()..];
            if marker == "avg/" {
                // round-trip min/avg/max/mdev = 1.0/2.0/3.0/0.1 ms
                let values = tail.split('=').nth(1).unwrap_or("");
                let value = values.split('/').nth(1).unwrap_or("").split_whitespace().next()?;
                if let Ok(ms) = value.parse::<f64>() { if ms.is_finite() { return Some(ms.max(0.0) as u128); } }
            } else {
                let raw = tail.split_whitespace().next().unwrap_or("");
                let value = raw.trim().trim_start_matches('=').trim_end_matches(['m', 's', ',', '.']);
                if let Ok(ms) = value.parse::<f64>() { if ms.is_finite() { return Some(ms.max(0.0) as u128); } }
            }
        }
    }
    None
}

pub fn parse_ping_loss(text: &str) -> f64 {
    for marker in ["packet loss", "loss", "verlust", "丢失"] {
        if let Some(index) = text.to_ascii_lowercase().find(marker) {
            let tail = &text[index..];
            // Linux places the percentage before "packet loss"; Windows
            // places it before "loss". Prefer the number preceding '%'.
            let percentage_before_marker = text[..index].contains('%');
            let metric = if percentage_before_marker { &text[..index] } else { tail };
            let number = if percentage_before_marker {
                metric.split(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')
                    .filter(|s| !s.is_empty() && *s != "." && *s != ",").last()
            } else {
                metric.split(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')
                    .find(|s| !s.is_empty() && *s != "." && *s != ",")
            }.unwrap_or("");
            if let Ok(loss) = number.replace(',', ".").parse::<f64>() { return loss.clamp(0.0, 100.0); }
        }
    }
    100.0
}

fn elapsed_ms(start: Instant) -> u128 { start.elapsed().as_millis() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_linux_and_windows_ping_metrics() {
        assert_eq!(parse_ping_average_ms("rtt min/avg/max/mdev = 1.000/2.500/4.000/0.5 ms"), Some(2));
        assert_eq!(parse_ping_average_ms("Minimum = 1ms, Maximum = 4ms, Average = 3ms"), Some(3));
        assert_eq!(parse_ping_loss("3 packets transmitted, 3 received, 0% packet loss"), 0.0);
        assert_eq!(parse_ping_loss("Packets: Sent = 3, Received = 2, Lost = 1 (33% loss)"), 33.0);
        assert_eq!(parse_ping_loss("no metrics"), 100.0);
        assert_eq!(parse_ping_average_ms("no metrics"), None);
    }
    #[test]
    fn rejects_invalid_dns_server_before_io() { assert!(udp_dns_query("8.8.8.8;bad", "example.com").is_err()); }
    #[test]
    fn dns_name_pointer_parser_checks_bounds() {
        assert_eq!(skip_name(&[3, b'f', b'o', b'o', 0], 0).unwrap(), 5);
        assert_eq!(skip_name(&[0xc0, 0x0c], 0).unwrap(), 2);
        assert!(skip_name(&[0xc0], 0).is_err());
        assert!(skip_name(&[3, b'a'], 0).is_err());
    }
    #[test]
    fn diagnostic_result_has_exactly_four_protocol_checks() {
        let check = |status: &str| json!({"status":status,"details":{}});
        let value = assemble_checks(check("pass"), check("pass"), check("fail"), check("warning"), BTreeMap::new());
        let checks = value["checks"].as_object().unwrap();
        assert_eq!(checks.len(), 4);
        for key in CHECK_NAMES {
            assert!(matches!(checks[key]["status"].as_str(), Some("pass" | "fail" | "warning")));
            assert!(checks[key]["details"].is_object());
        }
        assert!(checks["dns_resolution"]["details"]["control_latency_ms"].is_null()
            || checks["dns_resolution"]["details"]["control_latency_ms"].is_u64());
    }
}
