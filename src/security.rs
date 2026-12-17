//! Optional bridge to SkillScanDetector. The scanner is invoked as a local
//! binary with deterministic JSON output; no network or agent is involved.

use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const DEFAULT_TIMEOUT_SECS: u64 = 30;

fn scan_timeout() -> Duration {
    let secs = std::env::var("SKILLDEVELOPMENT_SCAN_TIMEOUT_SECS")
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .unwrap_or(DEFAULT_TIMEOUT_SECS);
    Duration::from_secs(secs)
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn find_scanner() -> Option<PathBuf> {
    if let Ok(raw) = std::env::var("SKILLSCANDETECTOR_BIN") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            // An explicit override is authoritative: never silently fall back to
            // a different scanner when the configured path is wrong.
            let candidate = PathBuf::from(trimmed);
            return is_executable(&candidate).then_some(candidate);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("skillscandetector");
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let opencode_dir = std::env::var("OPENCODE_CONFIG_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".config").join("opencode")));
    if let Some(dir) = opencode_dir {
        let candidate = dir.join("bin").join("skillscandetector");
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    let candidate = PathBuf::from("/usr/local/bin/skillscandetector");
    if is_executable(&candidate) {
        return Some(candidate);
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("skillscandetector");
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn scan(path: &Path) -> Result<Value> {
    let scanner = find_scanner().ok_or_else(|| {
        anyhow::anyhow!(
            "skillscandetector not found (install it, add it to PATH or set SKILLSCANDETECTOR_BIN)"
        )
    })?;
    let mut child = Command::new(&scanner)
        .arg("scan")
        .arg(path)
        .arg("--format")
        .arg("json")
        .arg("--fail-on")
        .arg("never")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("failed to run {}", scanner.display()))?;
    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("failed to capture SkillScanDetector stdout"))?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| anyhow::anyhow!("failed to capture SkillScanDetector stderr"))?;
    let stdout_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });
    let stderr_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        buf
    });
    let timeout = scan_timeout();
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    bail!(
                        "SkillScanDetector timed out after {}s",
                        timeout.as_secs()
                    );
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error).context("failed while waiting for SkillScanDetector");
            }
        }
    };
    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr);
        let detail = stderr.lines().next().unwrap_or("").trim();
        if detail.is_empty() {
            bail!(
                "SkillScanDetector failed with exit status {}",
                status.code().unwrap_or(-1)
            );
        }
        bail!("SkillScanDetector failed: {detail}");
    }
    let report: Value = serde_json::from_slice(&stdout)
        .context("SkillScanDetector produced invalid JSON output")?;
    let risk = report
        .get("risk")
        .ok_or_else(|| anyhow::anyhow!("SkillScanDetector report has no risk object"))?;
    let recommendation = risk
        .get("recommendation")
        .and_then(Value::as_str)
        .unwrap_or("UNKNOWN");
    let severity = risk.get("severity").and_then(Value::as_str).unwrap_or("");
    let score = risk.get("score").and_then(Value::as_i64).unwrap_or(0);
    let findings = report
        .get("findings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut rule_ids: Vec<String> = Vec::new();
    for finding in &findings {
        if let Some(id) = finding.get("rule_id").and_then(Value::as_str) {
            if !rule_ids.iter().any(|existing| existing == id) {
                rule_ids.push(id.to_string());
                if rule_ids.len() >= 12 {
                    break;
                }
            }
        }
    }
    let coverage_complete = report
        .pointer("/coverage/is_complete")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Ok(serde_json::json!({
        "available": true,
        "scanner": scanner.display().to_string(),
        "recommendation": recommendation,
        "severity": severity,
        "score": score,
        "finding_count": findings.len(),
        "rule_ids": rule_ids,
        "coverage_complete": coverage_complete,
        "blocked": recommendation == "DO_NOT_INSTALL",
    }))
}
