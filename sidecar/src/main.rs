mod collector;
mod diagnostics;
mod model;
mod parser;
mod process;
mod repair;

use model::{Request, Response};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

fn main() {
    let stdin = io::stdin();
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    let mut shutdown = false;
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(e) => {
                eprintln!("netassist-sidecar: stdin read failed: {e}");
                let response = Response::error(Value::Null, "io_error", format!("stdin read failed: {e}"));
                let _ = serde_json::to_writer(&mut stdout, &response);
                let _ = stdout.write_all(b"\n");
                let _ = stdout.flush();
                break;
            }
        };
        if line.trim().is_empty() { continue; }
        let (response, should_shutdown) = handle_line(&line);
        if serde_json::to_writer(&mut stdout, &response).is_err() {
            eprintln!("netassist-sidecar: stdout write failed");
            break;
        }
        if stdout.write_all(b"\n").and_then(|_| stdout.flush()).is_err() {
            eprintln!("netassist-sidecar: stdout flush failed");
            break;
        }
        if should_shutdown { shutdown = true; break; }
    }
    if shutdown { eprintln!("netassist-sidecar: shutdown requested"); }
}

fn handle_line(line: &str) -> (Response, bool) {
    let value: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return (Response::error(Value::Null, "invalid_json", format!("invalid JSON request: {e}")), false),
    };
    let id = value.get("id").cloned().unwrap_or(Value::Null);
    let request: Request = match serde_json::from_value(value) {
        Ok(r) => r,
        Err(e) => return (Response::error(id, "invalid_request", format!("invalid request schema: {e}")), false),
    };
    let result: Result<Value, (&'static str, String)> = match request.command.as_str() {
        "snapshot" => collector::snapshot().pipe(serde_json::to_value).map_err(|e| ("serialization_error", e)),
        "diagnose" => Ok(diagnostics::diagnose(request.dns.as_deref())),
        "capabilities" => Ok(repair::capabilities()),
        "repair" => repair::repair(&request).map_err(|e| (e.code(), e.to_string())),
        "shutdown" => Ok(json!({"shutdown":true})),
        _ => Err(("unknown_command", format!("unknown command: {}", request.command))),
    };
    match result {
        Ok(result) => (Response::success(request.id, result), request.command == "shutdown"),
        Err((code, message)) => (Response::error(request.id, code, message), false),
    }
}

trait Pipe<T> { fn pipe<U>(self, f: impl FnOnce(T) -> Result<U, serde_json::Error>) -> Result<U, String>; }
impl<T> Pipe<T> for T {
    fn pipe<U>(self, f: impl FnOnce(T) -> Result<U, serde_json::Error>) -> Result<U, String> {
        f(self).map_err(|e| format!("result serialization failed: {e}"))
    }
}

impl std::fmt::Display for repair::RepairError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            repair::RepairError::ConfirmationRequired => f.write_str("repair requires allow_system_changes=true; no system command was executed"),
            repair::RepairError::Unsupported(message) => write!(f, "{message}"),
            repair::RepairError::Invalid(message) => write!(f, "{message}"),
            repair::RepairError::Failed(message) => write!(f, "{message}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(line: &str) -> (Value, bool) {
        let (response, shutdown) = handle_line(line);
        let value = serde_json::to_value(response).unwrap();
        (value, shutdown)
    }
    #[test]
    fn capabilities_request_has_id_ok_result() {
        let (v, _) = run(r#"{"id":3,"command":"capabilities"}"#);
        assert_eq!(v["id"], 3); assert_eq!(v["ok"], true); assert!(v["result"]["supported"].is_array());
    }
    #[test]
    fn confirmation_error_has_protocol_shape() {
        let (v, _) = run(r#"{"id":4,"command":"repair","action":"flush_dns_cache"}"#);
        assert_eq!(v["id"], 4); assert_eq!(v["ok"], false); assert_eq!(v["error"]["code"], "confirmation_required");
    }
    #[test]
    fn invalid_json_and_unknown_commands_are_structured() {
        assert_eq!(run("not json").0["error"]["code"], "invalid_json");
        assert_eq!(run(r#"{"id":"x","command":"run"}"#).0["id"], "x");
        assert_eq!(run(r#"{"id":1,"command":"run"}"#).0["error"]["code"], "unknown_command");
        assert_eq!(run(r#"{"id":1}"#).0["error"]["code"], "invalid_request");
    }
    #[test]
    fn shutdown_response_precedes_exit() {
        let (v, shutdown) = run(r#"{"id":5,"command":"shutdown"}"#);
        assert!(shutdown); assert_eq!(v["ok"], true); assert_eq!(v["result"]["shutdown"], true);
    }
    #[test]
    fn snapshot_is_real_data_with_required_keys() {
        let (v, _) = run(r#"{"id":1,"command":"snapshot"}"#);
        assert_eq!(v["ok"], true);
        for key in ["timestamp_ms", "hostname", "os", "interfaces", "default_gateway", "traffic", "connections", "dns_servers", "app_traffic", "source"] {
            assert!(v["result"].get(key).is_some(), "missing {key}");
        }
    }
}
