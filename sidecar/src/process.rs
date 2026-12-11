use std::io::Read;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Run a fixed argv vector without a shell. stdout/stderr are captured and
/// bounded so a malfunctioning system utility cannot exhaust sidecar memory.
/// The child is killed on timeout, reaped, and surfaced as a structured error.
pub fn run(argv: &[&str], timeout: Duration) -> Result<Output, String> {
    if argv.is_empty() { return Err("empty command".into()); }
    let program = argv[0];
    if argv.iter().any(|a| a.contains('\0')) { return Err("NUL in command argument".into()); }
    let mut command = Command::new(program);
    command.args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|e| format!("failed to start {program}: {e}"))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.take(8 * 1024 * 1024).read_to_end(&mut out);
        let _ = tx.send(out);
    });
    let (etx, erx) = mpsc::channel();
    thread::spawn(move || {
        let mut err = Vec::new();
        let _ = stderr.take(1024 * 1024).read_to_end(&mut err);
        let _ = etx.send(err);
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("command timed out after {} ms", timeout.as_millis()));
            }
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("failed waiting for {program}: {e}"));
            }
        }
    }
    let status = child.wait().map_err(|e| format!("failed waiting for {program}: {e}"))?;
    let out = rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let err = erx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    Ok(Output { status, stdout: out, stderr: err })
}

pub fn exists(program: &str) -> bool {
    if program.contains('/') { return std::path::Path::new(program).is_file(); }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            if dir.join(program).is_file() { return true; }
        }
    }
    false
}

pub fn text(output: &Output) -> String { String::from_utf8_lossy(&output.stdout).into_owned() }

pub fn checked(argv: &[&str], timeout: Duration) -> Result<String, String> {
    let output = run(argv, timeout)?;
    if !output.status.success() {
        return Err(format!("{} exited with {}{}", argv.join(" "), output.status, stderr_suffix(&output)));
    }
    Ok(text(&output))
}

fn stderr_suffix(output: &Output) -> String {
    let err = String::from_utf8_lossy(&output.stderr);
    let compact = err.chars().take(500).collect::<String>().replace('\n', " ");
    if compact.is_empty() { String::new() } else { format!(": {compact}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_argv_is_rejected() { assert!(run(&[], Duration::from_millis(50)).is_err()); }
    #[test]
    fn nul_argument_is_rejected() { assert!(run(&["bad\0program"], Duration::from_millis(50)).is_err()); }
    #[cfg(unix)]
    #[test]
    fn arguments_are_not_shell_evaluated() {
        let out = run(&["/bin/sh", "-c", "printf %s \"$1\"", "sh", "; touch /tmp/netassist-injection"], Duration::from_secs(1)).unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "; touch /tmp/netassist-injection");
    }
}
