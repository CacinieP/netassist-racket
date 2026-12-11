use crate::collector;
use crate::model::{Capabilities, Request, ACTIONS};
use crate::process;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, PartialEq)]
pub enum RepairError { ConfirmationRequired, Unsupported(&'static str), Invalid(String), Failed(String) }

impl RepairError {
    pub fn code(&self) -> &'static str {
        match self { Self::ConfirmationRequired => "confirmation_required", Self::Unsupported(_) => "unsupported",
            Self::Invalid(_) => "invalid_request", Self::Failed(_) => "command_failed" }
    }
}

pub fn capabilities() -> Value {
    serde_json::to_value(build_capabilities()).expect("capability serialization")
}

fn build_capabilities() -> Capabilities {
    let platform = collector::platform_name().to_string();
    let mut supported = Vec::new();
    let mut reasons = std::collections::BTreeMap::new();
    for action in ACTIONS {
        let (ok, reason, inputs, reboot) = match (platform.as_str(), action) {
            ("macos", "flush_dns_cache") => (process::exists("dscacheutil") && process::exists("killall"),
                "Runs dscacheutil -flushcache then killall -HUP mDNSResponder; usually needs root.", json!([]), false),
            ("linux", "flush_dns_cache") => {
                let resolvectl = process::exists("resolvectl") || process::exists("systemd-resolve");
                let systemctl = process::exists("systemctl");
                (resolvectl || systemctl,
                 if resolvectl { "Uses resolvectl/systemd-resolve --flush-caches; needs privileges." }
                 else if systemctl { "Uses systemctl restart systemd-resolved; may fail if service is absent." }
                 else { "No supported DNS cache service tool found (resolvectl/systemd-resolve/systemctl)." }, json!([]), false)
            }
            ("windows", "flush_dns_cache") => (process::exists("ipconfig"), "Runs ipconfig /flushdns; no elevation required for this command.", json!([]), false),
            ("windows", "switch_dns") => (process::exists("netsh"), "Runs netsh interface ipv4 set dnsservers with validated IP arguments; needs administrator.", json!(["interface","targets[1..3]"]), false),
            ("windows", "restore_auto_dns") => (process::exists("netsh"), "Runs netsh interface ipv4 delete dnsservers for the supplied adapter; needs administrator.", json!(["interface"]), false),
            ("windows", "release_renew_ip") => (process::exists("ipconfig"), "Runs ipconfig /release then /renew; temporarily disconnects active adapters; needs administrator.", json!([]), false),
            ("windows", "toggle_ipv6") => (process::exists("netsh"), "Runs netsh interface ipv6 set interface with enabled=yes/no; needs administrator.", json!(["interface","enabled"]), false),
            ("windows", "reset_adapter") => (process::exists("netsh"), "Disables then re-enables the explicitly named adapter with netsh; needs administrator.", json!(["interface"]), false),
            ("windows", "reset_network_stack") => (process::exists("netsh"), "Runs netsh int ip reset and netsh winsock reset; destructive, needs administrator and reboot.", json!([]), true),
            ("macos", "reset_network_stack") => (false, "No safe cross-version macOS stack reset is exposed; explicit unsupported rather than destructive guesswork.", json!([]), false),
            ("linux", "reset_network_stack") => (false, "No safe cross-distribution Linux stack reset is exposed; explicit unsupported rather than destructive guesswork.", json!([]), false),
            ("macos", _) => {
                let inputs = match action { "switch_dns" => json!(["targets[1..3]","interface optional"]), "toggle_ipv6" => json!(["enabled","interface optional"]), "release_renew_ip" => json!(["interface optional"]), _ => json!(["interface optional"]) };
                (process::exists("/usr/sbin/networksetup") || process::exists("networksetup"), "Uses networksetup service mapping (or ipconfig for DHCP) on the default-route device or explicit interface; needs administrator and may briefly disconnect networking.", inputs, false)
            }
            ("linux", _) => {
                let inputs = match action { "switch_dns" => json!(["targets[1..3]","interface optional"]), "toggle_ipv6" => json!(["enabled","interface optional"]), _ => json!(["interface optional"]) };
                (process::exists("nmcli"), "Uses nmcli active connection on the default-route device or explicit interface; no NetworkManager means unsupported. Stack resets are never guessed.", inputs, false)
            }
            _ => (false, "Unsupported platform.", json!([]), false),
        };
        if ok { supported.push(action); }
        reasons.insert(action.into(), json!({"supported":ok,"reason":reason,"required_inputs":inputs,"needs_admin":action != "flush_dns_cache" || platform == "macos","reboot_required":reboot}));
    }
    Capabilities { platform, supported, reasons }
}

pub fn repair(request: &Request) -> Result<Value, RepairError> {
    if request.allow_system_changes != Some(true) {
        return Err(RepairError::ConfirmationRequired);
    }
    let action = request.action.as_deref().ok_or_else(|| RepairError::Invalid("action is required".into()))?;
    if !ACTIONS.contains(&action) { return Err(RepairError::Invalid("action is not in the allowlist".into())); }
    let cap = build_capabilities();
    if !cap.supported.contains(&action) {
        return Err(RepairError::Unsupported("action is not supported on this platform or its required tools are absent"));
    }
    // Validate every caller-controlled value before constructing argv. No
    // shell is used anywhere. Only parsed IP literals and constrained adapter
    // names are accepted; argv values never start with '-'.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if action != "flush_dns_cache" && action != "reset_network_stack" {
        return unix_repair(request, action);
    }
    match action {
        "switch_dns" => {
            let interface = adapter_name(request.interface.as_deref())?;
            let targets = request.targets.as_ref().ok_or_else(|| RepairError::Invalid("targets[1..3] are required".into()))?;
            if targets.is_empty() || targets.len() > 3 || !targets.iter().all(|t| t.parse::<std::net::Ipv4Addr>().is_ok()) {
                return Err(RepairError::Invalid("targets must contain 1 to 3 IPv4 address literals".into()));
            }
            let mut args = vec!["netsh".to_string(), "interface".into(), "ipv4".into(), "set".into(), "dnsservers".into(), format!("name={interface}"), "static".into()];
            args.extend(targets.clone());
            execute(action, vec![args], false)
        }
        "restore_auto_dns" => {
            let interface = adapter_name(request.interface.as_deref())?;
            execute(action, vec![vec!["netsh".into(), "interface".into(), "ipv4".into(), "delete".into(), "dnsservers".into(), format!("name={interface}"), "all".into()]], false)
        }
        "toggle_ipv6" => {
            let interface = adapter_name(request.interface.as_deref())?;
            let enabled = request.enabled.ok_or_else(|| RepairError::Invalid("enabled boolean is required".into()))?;
            execute(action, vec![vec!["netsh".into(), "interface".into(), "ipv6".into(), "set".into(), "interface".into(), format!("interface={interface}"), format!("enabled={}", if enabled { "yes" } else { "no" })]], false)
        }
        "reset_adapter" => {
            let interface = adapter_name(request.interface.as_deref())?;
            execute(action, vec![
                vec!["netsh".into(), "interface".into(), "set".into(), "interface".into(), format!("name={interface}"), "disable".into()],
                vec!["netsh".into(), "interface".into(), "set".into(), "interface".into(), format!("name={interface}"), "enable".into()],
            ], false)
        }
        "reset_network_stack" => execute(action, vec![
            vec!["netsh".into(), "int".into(), "ip".into(), "reset".into()],
            vec!["netsh".into(), "winsock".into(), "reset".into()],
        ], true),
        "release_renew_ip" => execute(action, vec![
            vec!["ipconfig".into(), "/release".into()], vec!["ipconfig".into(), "/renew".into()],
        ], false),
        "flush_dns_cache" => flush_dns(action),
        _ => unreachable!("allowlist checked above"),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn unix_repair(request: &Request, action: &str) -> Result<Value, RepairError> {
    #[cfg(target_os = "macos")]
    if !process::exists("/usr/sbin/networksetup") && !process::exists("networksetup") {
        return Err(RepairError::Unsupported("networksetup is unavailable"));
    }
    #[cfg(target_os = "linux")]
    if !process::exists("nmcli") {
        return Err(RepairError::Unsupported("nmcli/NetworkManager is required; no distribution-specific fallback is guessed"));
    }
    let interface = match request.interface.as_deref() {
        Some(raw) => adapter_name(Some(raw))?,
        None => adapter_name(Some(&collector::snapshot().default_gateway.map(|g| g.interface)
            .filter(|v| !v.is_empty()).ok_or_else(|| RepairError::Invalid("interface is required when no default-route interface exists".into()))?))?,
    };
    if request.targets.is_some() && action != "switch_dns" {
        return Err(RepairError::Invalid("targets is only valid for switch_dns".into()));
    }
    #[cfg(target_os = "macos")]
    {
        if action == "release_renew_ip" {
            return execute(action, vec![
                vec!["/usr/sbin/ipconfig".into(), "set".into(), interface.clone(), "NONE".into()],
                vec!["/usr/sbin/ipconfig".into(), "set".into(), interface, "DHCP".into()],
            ], false);
        }
        let service = mac_service_for_device(&interface)?;
        let commands = match action {
            "switch_dns" => vec![vec!["/usr/sbin/networksetup".into(), "-setdnsservers".into(), service, dns_targets(request)?.join(" ")]],
            "restore_auto_dns" => vec![vec!["/usr/sbin/networksetup".into(), "-setdnsservers".into(), service, "empty".into()]],
            "toggle_ipv6" => {
                let enabled = request.enabled.ok_or_else(|| RepairError::Invalid("enabled boolean is required".into()))?;
                vec![vec!["/usr/sbin/networksetup".into(), if enabled { "-setv6automatic" } else { "-setv6off" }.into(), service]]
            }
            "reset_adapter" => vec![
                vec!["/usr/sbin/networksetup".into(), "-setnetworkserviceenabled".into(), service.clone(), "off".into()],
                vec!["/usr/sbin/networksetup".into(), "-setnetworkserviceenabled".into(), service, "on".into()],
            ],
            _ => return Err(RepairError::Invalid("action is not a Unix repair action".into())),
        };
        execute(action, commands, false)
    }
    #[cfg(target_os = "linux")]
    {
        let connection = process::checked(&["nmcli", "-g", "GENERAL.CONNECTION", "device", "show", &interface], Duration::from_secs(6))
            .map_err(|e| RepairError::Failed(format!("nmcli connection lookup failed: {e}")))?
            .lines().next().unwrap_or("").trim().to_string();
        if connection.is_empty() || connection == "--" {
            return Err(RepairError::Failed("nmcli did not return an active connection for the selected device".into()));
        }
        adapter_name(Some(&connection))?;
        let commands = match action {
            "switch_dns" => vec![
                vec!["nmcli".into(), "connection".into(), "modify".into(), connection.clone(), "ipv4.dns".into(), dns_targets(request)?.join(" "), "ipv4.ignore-auto-dns".into(), "yes".into()],
                vec!["nmcli".into(), "device".into(), "reapply".into(), interface],
            ],
            "restore_auto_dns" => vec![
                vec!["nmcli".into(), "connection".into(), "modify".into(), connection.clone(), "ipv4.dns".into(), "".into(), "ipv4.ignore-auto-dns".into(), "no".into()],
                vec!["nmcli".into(), "device".into(), "reapply".into(), interface],
            ],
            "release_renew_ip" | "reset_adapter" => vec![
                vec!["nmcli".into(), "device".into(), "disconnect".into(), interface.clone()],
                vec!["nmcli".into(), "device".into(), "connect".into(), interface],
            ],
            "toggle_ipv6" => {
                let enabled = request.enabled.ok_or_else(|| RepairError::Invalid("enabled boolean is required".into()))?;
                vec![vec!["nmcli".into(), "connection".into(), "modify".into(), connection, "ipv6.method".into(), if enabled { "auto" } else { "disabled" }.into()],
                    vec!["nmcli".into(), "device".into(), "reapply".into(), interface]]
            }
            _ => return Err(RepairError::Invalid("action is not a Unix repair action".into())),
        };
        execute(action, commands, false)
    }
}

#[cfg(target_os = "macos")]
fn mac_service_for_device(device: &str) -> Result<String, RepairError> {
    let text = process::checked(&["/usr/sbin/networksetup", "-listallhardwareports"], Duration::from_secs(6))
        .map_err(|e| RepairError::Failed(format!("networksetup service enumeration failed: {e}")))?;
    parse_mac_service_for_device(&text, device)
        .ok_or_else(|| RepairError::Invalid("selected device has no unique networksetup service; supply a mapped interface".into()))
}

#[cfg(target_os = "macos")]
fn parse_mac_service_for_device(text: &str, device: &str) -> Option<String> {
    let mut service = None;
    let mut found = None;
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("Hardware Port:") {
            service = Some(value.trim().to_string());
        } else if let Some(value) = line.strip_prefix("Device:") {
            if value.trim() == device {
                if found.is_some() { return None; }
                found = service.clone();
            }
        }
    }
    found.filter(|s| !s.is_empty())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn dns_targets(request: &Request) -> Result<Vec<String>, RepairError> {
    let targets = request.targets.as_ref().ok_or_else(|| RepairError::Invalid("targets[1..3] are required".into()))?;
    if targets.is_empty() || targets.len() > 3 || !targets.iter().all(|t| t.parse::<std::net::Ipv4Addr>().is_ok()) {
        return Err(RepairError::Invalid("targets must contain 1 to 3 IPv4 address literals".into()));
    }
    Ok(targets.clone())
}

fn adapter_name(raw: Option<&str>) -> Result<String, RepairError> {
    let name = raw.ok_or_else(|| RepairError::Invalid("interface is required".into()))?;
    let valid = !name.is_empty() && name.len() <= 128 && !name.starts_with('-')
        && name.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '_' || c == '-' || c == '.' || c == '(' || c == ')');
    if !valid { return Err(RepairError::Invalid("interface contains unsafe characters".into())); }
    Ok(name.into())
}

fn flush_dns(action: &str) -> Result<Value, RepairError> {
    #[cfg(target_os = "macos")]
    let commands = vec![vec!["dscacheutil".into(), "-flushcache".into()], vec!["killall".into(), "-HUP".into(), "mDNSResponder".into()]];
    #[cfg(target_os = "windows")]
    let commands = vec![vec!["ipconfig".into(), "/flushdns".into()]];
    #[cfg(target_os = "linux")]
    let commands = if process::exists("resolvectl") {
        vec![vec!["resolvectl".into(), "--flush-caches".into()]]
    } else if process::exists("systemd-resolve") {
        vec![vec!["systemd-resolve".into(), "--flush-caches".into()]]
    } else {
        vec![vec!["systemctl".into(), "restart".into(), "systemd-resolved".into()]]
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    let commands: Vec<Vec<String>> = Vec::new();
    execute(action, commands, false)
}

fn execute(action: &str, commands: Vec<Vec<String>>, requires_reboot: bool) -> Result<Value, RepairError> {
    let mut executed = Vec::new();
    for args in &commands {
        if args.is_empty() || args[0].is_empty() || args.iter().any(|a| a.contains('\0')) {
            return Err(RepairError::Invalid("invalid command construction".into()));
        }
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = process::run(&refs, Duration::from_secs(30)).map_err(|e| RepairError::Failed(format!("{}: {e}", args.join(" "))))?;
        let exit_code = output.status.code();
        let stderr = String::from_utf8_lossy(&output.stderr).chars().take(1000).collect::<String>();
        executed.push(json!({"argv":args,"exit_code":exit_code,"stderr":stderr}));
        if !output.status.success() {
            return Err(RepairError::Failed(format!("{} exited with {}{}", args.join(" "), output.status,
                if stderr.trim().is_empty() { String::new() } else { format!(": {}", stderr.trim()) })));
        }
    }
    Ok(json!({"action":action,"executed":true,"commands":executed,"requires_reboot":requires_reboot,
        "message":"Allowlisted commands completed; system changes were not elevated or rolled back automatically."}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::from_value;
    fn request() -> Request {
        from_value(json!({"id":1,"command":"repair","action":"flush_dns_cache"})).unwrap()
    }
    #[test]
    fn requires_explicit_true_confirmation() {
        let mut r = request();
        assert_eq!(repair(&r).unwrap_err(), RepairError::ConfirmationRequired);
        r.allow_system_changes = Some(false);
        assert_eq!(repair(&r).unwrap_err(), RepairError::ConfirmationRequired);
    }
    #[test]
    fn unknown_actions_never_execute() {
        let mut r = request(); r.allow_system_changes = Some(true); r.action = Some("sh -c id".into());
        assert_eq!(repair(&r).unwrap_err().code(), "invalid_request");
    }
    #[test]
    fn rejects_adapter_injection_and_leading_dash() {
        for bad in ["-enable", "Wi-Fi & whoami", "Wi-Fi; reboot", "Wi-Fi
foo", ""] {
            assert!(adapter_name(Some(bad)).is_err(), "accepted {bad:?}");
        }
        assert_eq!(adapter_name(Some("Wi-Fi (Work)")).unwrap(), "Wi-Fi (Work)");
    }
    #[test]
    fn rejects_dns_target_injection() {
        let mut r = request(); r.allow_system_changes = Some(true); r.action = Some("switch_dns".into()); r.interface = Some("Wi-Fi".into());
        for target in ["8.8.8.8;whoami", "::1", "999.1.1.1"] {
            r.targets = Some(vec![target.into()]);
            assert!(matches!(repair(&r), Err(RepairError::Invalid(_)) | Err(RepairError::Unsupported(_))));
        }
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn mac_service_mapping_is_exact_and_rejects_ambiguity() {
        let sample = "Hardware Port: Wi-Fi\nDevice: en0\nEthernet Address: 0:1\n\nHardware Port: Ethernet\nDevice: en1\n";
        assert_eq!(parse_mac_service_for_device(sample, "en0").as_deref(), Some("Wi-Fi"));
        assert!(parse_mac_service_for_device(sample, "en9").is_none());
        assert!(parse_mac_service_for_device(&sample.replace("Device: en1", "Device: en0"), "en0").is_none());
    }
    #[test]
    fn capabilities_use_protocol_actions() {
        let cap = build_capabilities();
        assert!(cap.supported.iter().all(|a| ACTIONS.contains(a)));
        assert_eq!(cap.reasons.len(), ACTIONS.len());
    }
}
