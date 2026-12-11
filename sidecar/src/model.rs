use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const ACTIONS: [&str; 7] = [
    "flush_dns_cache", "switch_dns", "restore_auto_dns", "release_renew_ip",
    "toggle_ipv6", "reset_adapter", "reset_network_stack",
];

#[derive(Debug, Deserialize)]
pub struct Request {
    pub id: Value,
    pub command: String,
    #[serde(default)]
    pub dns: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub allow_system_changes: Option<bool>,
    #[serde(default)]
    pub targets: Option<Vec<String>>,
    #[serde(default)]
    pub interface: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct ErrorBody {
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Response {
    Ok { id: Value, ok: bool, result: Value },
    Err { id: Value, ok: bool, error: ErrorBody },
}

impl Response {
    pub fn success(id: Value, result: Value) -> Self {
        Self::Ok { id, ok: true, result }
    }
    pub fn error(id: Value, code: &'static str, message: impl Into<String>) -> Self {
        Self::Err { id, ok: false, error: ErrorBody { code, message: message.into() } }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Interface {
    pub name: String,
    pub display_name: String,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub is_up: bool,
    pub is_loopback: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gateway { pub address: String, pub interface: String }

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Traffic { pub rx_bytes: u64, pub tx_bytes: u64 }

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Connection {
    pub protocol: String,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub state: String,
    pub pid: Option<u32>,
    pub process_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppTraffic {
    pub pid: u32,
    pub process_name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub timestamp_ms: u64,
    pub hostname: String,
    pub os: String,
    pub interfaces: Vec<Interface>,
    pub default_gateway: Option<Gateway>,
    pub traffic: Traffic,
    pub connections: Vec<Connection>,
    pub dns_servers: Vec<String>,
    pub app_traffic: Vec<AppTraffic>,
    pub source: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
pub struct Capabilities {
    pub platform: String,
    pub supported: Vec<&'static str>,
    pub reasons: BTreeMap<String, Value>,
}
