//! MCP stdio server (newline-delimited JSON-RPC 2.0) exposing the skill
//! creation workflow to agents: scaffold, validate, pack.

use crate::{pack, scaffold, validate};
use crate::util::log_error;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

const PROTOCOL_VERSION: &str = "2024-11-05";

fn tool_defs() -> Vec<Value> {
    vec![
        json!({
            "name": "skilldevelopment_init",
            "description": "Scaffold a new agent skill: SKILL.md template with the correct frontmatter schema, scripts/, references/, assets/ and an evals.json template. Refuses non-empty directories.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "Kebab-case skill name (max 64 chars)"},
                    "directory": {"type": "string", "description": "Parent directory; the skill is created as <directory>/<name>"},
                    "description": {"type": "string", "description": "Optional pushy trigger description to prefill"}
                },
                "required": ["name", "directory"]
            }
        }),
        json!({
            "name": "skilldevelopment_validate",
            "description": "Validate a skill directory: frontmatter schema, allowed-tools, kebab-case name (max 64), description limits (max 1024, no angle brackets), compatibility limit, progressive-disclosure size hints, evals/evals.json schema and TODO checks, broken references/scripts/assets/evals links, scripts/ executable permissions. Read-only unless security_scan is enabled.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "security_scan": {"type": "boolean", "description": "Also run SkillScanDetector locally; DO_NOT_INSTALL makes validation fail"}
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "skilldevelopment_pack",
            "description": "Package a validated skill directory into a reproducible .zip (sorted entries, fixed timestamps/permissions, deterministic exclusions). Fails when validation fails. evals/ is excluded unless include_evals is true.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "output": {"type": "string", "description": "Output .zip path; default <dir>/<name>.zip next to the skill"},
                    "include_evals": {"type": "boolean", "description": "Include evals/ in the archive (default false)"},
                    "security_scan": {"type": "boolean", "description": "Run SkillScanDetector before packaging; DO_NOT_INSTALL makes packaging fail"}
                },
                "required": ["path"]
            }
        }),
    ]
}

fn text_result(text: String, is_error: bool) -> Value {
    json!({
        "content": [{"type": "text", "text": text}],
        "isError": is_error
    })
}

fn resolve(base: &Path, path: &str) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

fn call_tool(name: &str, args: &Value, base: &Path) -> Value {
    let result = std::panic::catch_unwind(|| -> anyhow::Result<String> {
        match name {
            "skilldevelopment_init" => {
                let skill_name = args.get("name").and_then(Value::as_str).unwrap_or("");
                let directory = args.get("directory").and_then(Value::as_str).unwrap_or(".");
                let description = args.get("description").and_then(Value::as_str);
                if skill_name.trim().is_empty() {
                    anyhow::bail!("name is required");
                }
                let dir = resolve(base, directory);
                let created = scaffold::init(&dir, skill_name, description)?;
                Ok(format!(
                    "SkillDevelopment: scaffolded skill at {}\nNext: fill in the TODOs in SKILL.md (pushy description first), then run validate and pack.",
                    created.display()
                ))
            }
            "skilldevelopment_validate" => {
                let path = args.get("path").and_then(Value::as_str).unwrap_or(".");
                let dir = resolve(base, path);
                let security_scan = args
                    .get("security_scan")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                Ok(serde_json::to_string_pretty(
                    &validate::validate_with_options(&dir, security_scan),
                )?)
            }
            "skilldevelopment_pack" => {
                let path = args.get("path").and_then(Value::as_str).unwrap_or(".");
                let dir = resolve(base, path);
                let output = args
                    .get("output")
                    .and_then(Value::as_str)
                    .map(|o| resolve(base, o))
                    .unwrap_or_else(|| {
                        let name = dir
                            .file_name()
                            .and_then(|f| f.to_str())
                            .unwrap_or("skill")
                            .to_string();
                        dir.join(format!("{}.zip", name))
                    });
                let options = pack::PackOptions {
                    include_evals: args
                        .get("include_evals")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    security_scan: args
                        .get("security_scan")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                };
                let added = pack::pack(&dir, &output, &options)?;
                Ok(format!(
                    "SkillDevelopment: packaged {} file(s) into {}",
                    added,
                    output.display()
                ))
            }
            other => anyhow::bail!("unknown tool '{}'", other),
        }
    });
    match result {
        Ok(Ok(text)) => text_result(text, false),
        Ok(Err(e)) => text_result(format!("SkillDevelopment: {:#}", e), true),
        Err(_) => {
            log_error("mcp tool panicked");
            text_result("SkillDevelopment error: internal panic; failing closed.".to_string(), true)
        }
    }
}

fn handle(request: &Value, base: &Path) -> Option<Value> {
    let method = request.get("method").and_then(Value::as_str)?;
    let id = request.get("id").cloned();
    let response = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "skilldevelopment", "version": env!("CARGO_PKG_VERSION")}
            }
        }),
        "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {"tools": tool_defs()}
        }),
        "tools/call" => {
            let name = request
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let args = request.pointer("/params/arguments").cloned().unwrap_or(json!({}));
            json!({"jsonrpc": "2.0", "id": id, "result": call_tool(&name, &args, base)})
        }
        m if m.starts_with("notifications/") => return None,
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("Method not found: {}", other)}
        }),
    };
    Some(response)
}

pub fn run() -> i32 {
    let base = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(msg) => handle(&msg, &base),
            Err(_) => Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": {"code": -32700, "message": "Parse error"}
            })),
        };
        if let Some(resp) = response {
            if let Ok(text) = serde_json::to_string(&resp) {
                let _ = writeln!(out, "{}", text);
                let _ = out.flush();
            }
        }
    }
    0
}
