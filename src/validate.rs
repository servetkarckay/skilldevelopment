//! Skill validation: the frontmatter schema, naming and size rules the
//! packaging step depends on, plus progressive-disclosure hints, eval schema,
//! resource reference checks and script permission checks.

use crate::security;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;

const ALLOWED_KEYS: [&str; 6] = [
    "name",
    "description",
    "license",
    "allowed-tools",
    "metadata",
    "compatibility",
];

fn regex_like_block_marker(raw: &str) -> bool {
    matches!(raw, ">" | "<" | "|")
        || (raw.len() <= 2
            && raw.starts_with(['>', '|'])
            && raw[1..].chars().all(|c| c == '-' || c == '+'))
}

fn parse_frontmatter(text: &str) -> Result<Option<Vec<(String, String)>>, String> {
    if !text.starts_with("---") {
        return Err("no YAML frontmatter found".to_string());
    }
    let rest = &text[3..];
    let end = rest
        .find("\n---")
        .ok_or_else(|| "invalid frontmatter format (no closing ---)".to_string())?;
    let block = &rest[..end];
    let mut pairs = Vec::new();
    let mut last_key: Option<String> = None;
    for raw in block.lines() {
        let line = raw.trim_end();
        if line.trim_start().is_empty() {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('-') {
            // Continuation of a folded scalar: append to the last key.
            if let Some(k) = &last_key {
                let trimmed = line.trim();
                for (key, val) in pairs.iter_mut() {
                    if key == k && !trimmed.is_empty() {
                        *val = format!("{} {}", val, trimmed).trim().to_string();
                        break;
                    }
                }
            }
            continue;
        }
        if let Some((key, val)) = line.split_once(':') {
            let key = key.trim().to_string();
            let raw = val.trim();
            // YAML block-scalar markers (>, |, with optional +/- chomping)
            // carry no value themselves; the indented lines that follow do.
            let val = if regex_like_block_marker(raw) {
                String::new()
            } else {
                raw.trim_matches('"').trim_matches('\'').to_string()
            };
            last_key = Some(key.clone());
            pairs.push((key, val));
        }
    }
    Ok(Some(pairs))
}

fn has_todo(text: &str) -> bool {
    text.to_ascii_lowercase().contains("todo")
}

fn validate_allowed_tools(
    allowed_tools: Option<&String>,
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    let Some(raw) = allowed_tools else {
        return;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        errors.push("'allowed-tools' is empty".to_string());
        return;
    }
    if has_todo(trimmed) {
        warnings.push(
            "allowed-tools still contains TODO: list only the tools the skill needs".to_string(),
        );
    }
    if trimmed.chars().any(|c| c.is_control()) {
        errors.push("'allowed-tools' contains control characters".to_string());
    }
    let entries: Vec<&str> = trimmed
        .split(|c: char| c == ',' || c.is_whitespace())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if entries.is_empty() {
        errors.push("'allowed-tools' has no tool entries".to_string());
        return;
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for entry in &entries {
        if !seen.insert(entry) {
            warnings.push(format!("duplicate entry in allowed-tools: '{entry}'"));
        }
    }
}

fn extract_resource_references(text: &str) -> Vec<String> {
    let prefixes = ["references/", "scripts/", "assets/", "evals/"];
    let mut refs: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for prefix in prefixes {
        let mut search_start = 0usize;
        while let Some(pos) = text[search_start..].find(prefix) {
            let idx = search_start + pos;
            let before = &text[..idx];
            let boundary_ok = match before.chars().next_back() {
                None => true,
                Some(c) if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':') => false,
                Some('/') => before.ends_with("./"),
                Some(_) => true,
            };
            search_start = idx + prefix.len();
            if !boundary_ok {
                continue;
            }
            let rest = &text[idx..];
            let end = rest
                .char_indices()
                .find(|(_, c)| {
                    c.is_whitespace()
                        || matches!(
                            c,
                            '`' | '"' | '\'' | '<' | '>' | ')' | ']' | '}' | ',' | ';'
                        )
                })
                .map(|(i, _)| i)
                .unwrap_or(rest.len());
            let raw_token = &rest[..end];
            let token = raw_token
                .trim_end_matches(|c: char| matches!(c, ',' | ';' | ':' | '!' | '?' | '*' | '.'))
                .split(['#', '?'])
                .next()
                .unwrap_or("");
            let normalized = token.strip_prefix("./").unwrap_or(token);
            if normalized.is_empty()
                || normalized
                    .chars()
                    .any(|c| matches!(c, '*' | '<' | '>' | '{' | '}'))
            {
                continue;
            }
            if normalized.len() <= prefix.len() && !normalized.ends_with('/') {
                continue;
            }
            if seen.insert(normalized.to_string()) {
                refs.push(normalized.to_string());
            }
        }
    }
    refs
}

fn validate_references(dir: &Path, content: &str, warnings: &mut Vec<String>) {
    for reference in extract_resource_references(content) {
        let clean = reference.trim_end_matches('/');
        if clean.split('/').any(|part| part == "..") {
            warnings.push(format!(
                "reference escapes skill directory: '{reference}'"
            ));
            continue;
        }
        let target = dir.join(clean);
        if !target.exists() {
            warnings.push(format!(
                "broken reference in SKILL.md: '{reference}' does not exist"
            ));
        }
    }
}

fn validate_scripts(dir: &Path, warnings: &mut Vec<String>) {
    let scripts = dir.join("scripts");
    if !scripts.is_dir() {
        return;
    }
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    let mut stack = vec![scripts.clone()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                if name.starts_with('.') {
                    continue;
                }
                let rel = path
                    .strip_prefix(&scripts)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                files.push((rel, path));
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (rel, path) in files {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if meta.permissions().mode() & 0o111 == 0 {
                warnings.push(format!(
                    "scripts/{rel} is not executable: run chmod +x scripts/{rel}"
                ));
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (rel, path);
        }
    }
}

fn validate_evals(
    dir: &Path,
    skill_name: Option<&str>,
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    let evals_path = dir.join("evals").join("evals.json");
    if !evals_path.exists() {
        warnings.push(
            "evals/evals.json not found: add 2-3 realistic test prompts for the eval loop"
                .to_string(),
        );
        return;
    }
    let text = match std::fs::read_to_string(&evals_path) {
        Ok(text) => text,
        Err(error) => {
            errors.push(format!("evals/evals.json unreadable: {error}"));
            return;
        }
    };
    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(error) => {
            errors.push(format!("evals/evals.json is not valid JSON: {error}"));
            return;
        }
    };
    let Some(object) = value.as_object() else {
        errors.push("evals/evals.json must contain a JSON object".to_string());
        return;
    };
    match object.get("skill_name") {
        None => errors.push("evals/evals.json: missing 'skill_name'".to_string()),
        Some(Value::String(name)) => {
            if name.trim().is_empty() {
                errors.push("evals/evals.json: 'skill_name' is empty".to_string());
            } else if has_todo(name) {
                warnings.push("evals/evals.json: 'skill_name' still contains TODO".to_string());
            } else if let Some(expected) = skill_name {
                if name != expected {
                    warnings.push(format!(
                        "evals/evals.json skill_name '{}' differs from frontmatter name '{}'",
                        name, expected
                    ));
                }
            }
        }
        Some(_) => errors.push("evals/evals.json: 'skill_name' must be a string".to_string()),
    }

    let Some(items) = object.get("evals").and_then(Value::as_array) else {
        errors.push("evals/evals.json: 'evals' must be a non-empty array".to_string());
        return;
    };
    if items.is_empty() {
        errors.push("evals/evals.json: 'evals' array is empty".to_string());
        return;
    }
    let mut seen_ids: HashSet<i64> = HashSet::new();
    for (index, item) in items.iter().enumerate() {
        let label = index + 1;
        let Some(entry) = item.as_object() else {
            errors.push(format!("evals/evals.json: entry {label} must be an object"));
            continue;
        };
        match entry.get("id") {
            Some(value) => match value.as_i64() {
                Some(id) if id > 0 => {
                    if !seen_ids.insert(id) {
                        errors.push(format!(
                            "evals/evals.json: duplicate eval id {id} at entry {label}"
                        ));
                    }
                }
                Some(_) => errors.push(format!(
                    "evals/evals.json: entry {label} 'id' must be a positive integer"
                )),
                None => errors.push(format!(
                    "evals/evals.json: entry {label} 'id' must be an integer"
                )),
            },
            None => errors.push(format!("evals/evals.json: entry {label} missing 'id'")),
        }
        match entry.get("prompt") {
            None => errors.push(format!("evals/evals.json: entry {label} missing 'prompt'")),
            Some(Value::String(prompt)) => {
                if prompt.trim().is_empty() {
                    errors.push(format!("evals/evals.json: entry {label} 'prompt' is empty"));
                } else if has_todo(prompt) {
                    warnings.push(format!(
                        "evals/evals.json: entry {label} 'prompt' still contains TODO"
                    ));
                }
            }
            Some(_) => errors.push(format!(
                "evals/evals.json: entry {label} 'prompt' must be a string"
            )),
        }
        match entry.get("expected_output") {
            None => warnings.push(format!(
                "evals/evals.json: entry {label} missing 'expected_output'"
            )),
            Some(Value::String(expected)) => {
                if expected.trim().is_empty() {
                    warnings.push(format!(
                        "evals/evals.json: entry {label} 'expected_output' is empty"
                    ));
                } else if has_todo(expected) {
                    warnings.push(format!(
                        "evals/evals.json: entry {label} 'expected_output' still contains TODO"
                    ));
                }
            }
            Some(_) => errors.push(format!(
                "evals/evals.json: entry {label} 'expected_output' must be a string"
            )),
        }
        for list_field in ["files", "assertions"] {
            if let Some(value) = entry.get(list_field) {
                match value.as_array() {
                    Some(list) => {
                        for (i, element) in list.iter().enumerate() {
                            match element.as_str() {
                                Some(text) => {
                                    if text.trim().is_empty() {
                                        warnings.push(format!(
                                            "evals/evals.json: entry {label} '{list_field}' item {} is empty",
                                            i + 1
                                        ));
                                    } else if has_todo(text) {
                                        warnings.push(format!(
                                            "evals/evals.json: entry {label} '{list_field}' item {} still contains TODO",
                                            i + 1
                                        ));
                                    }
                                }
                                None => errors.push(format!(
                                    "evals/evals.json: entry {label} '{list_field}' must contain strings"
                                )),
                            }
                        }
                    }
                    None => errors.push(format!(
                        "evals/evals.json: entry {label} '{list_field}' must be an array"
                    )),
                }
            }
        }
    }
}

fn validate_base(dir: &Path) -> Value {
    let skill_md = dir.join("SKILL.md");
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    if !skill_md.is_file() {
        return json!({
            "valid": false,
            "errors": ["SKILL.md not found"],
            "warnings": [],
        });
    }
    let content = match std::fs::read_to_string(&skill_md) {
        Ok(c) => c,
        Err(e) => {
            return json!({
                "valid": false,
                "errors": [format!("SKILL.md unreadable: {}", e)],
                "warnings": [],
            })
        }
    };

    let mut name: Option<String> = None;
    let mut description: Option<String> = None;
    let mut compatibility: Option<String> = None;
    let mut allowed_tools: Option<String> = None;
    let mut keys: Vec<String> = Vec::new();

    match parse_frontmatter(&content) {
        Err(e) => errors.push(e),
        Ok(None) => {}
        Ok(Some(pairs)) => {
            for (k, v) in pairs {
                if !ALLOWED_KEYS.contains(&k.as_str()) {
                    errors.push(format!(
                        "unexpected frontmatter key '{}'; allowed: {}",
                        k,
                        ALLOWED_KEYS.join(", ")
                    ));
                }
                keys.push(k.clone());
                match k.as_str() {
                    "name" => name = Some(v),
                    "description" => description = Some(v),
                    "compatibility" => compatibility = Some(v),
                    "allowed-tools" => allowed_tools = Some(v),
                    _ => {}
                }
            }
            if !keys.iter().any(|k| k == "name") {
                errors.push("missing 'name' in frontmatter".to_string());
            }
            if !keys.iter().any(|k| k == "description") {
                errors.push("missing 'description' in frontmatter".to_string());
            }
            if let Some(n) = &name {
                if n.is_empty() {
                    errors.push("'name' is empty".to_string());
                } else {
                    if !n
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                    {
                        errors.push(format!(
                            "name '{}' should be kebab-case (lowercase letters, digits, hyphens)",
                            n
                        ));
                    }
                    if n.starts_with('-') || n.ends_with('-') || n.contains("--") {
                        errors.push(format!(
                            "name '{}' cannot start/end with a hyphen or contain consecutive hyphens",
                            n
                        ));
                    }
                    let len = n.chars().count();
                    if len > 64 {
                        errors.push(format!("name too long ({} chars); maximum is 64", len));
                    }
                }
            }
            if let Some(d) = &description {
                if d.contains('<') || d.contains('>') {
                    errors.push("description cannot contain angle brackets (< or >)".to_string());
                }
                let len = d.chars().count();
                if len > 1024 {
                    errors.push(format!(
                        "description too long ({} chars); maximum is 1024",
                        len
                    ));
                }
                if d.to_ascii_lowercase().starts_with("todo") || d.contains("TODO") {
                    warnings.push("description still contains TODO: replace it with a pushy, specific trigger description".to_string());
                }
            }
            if let Some(c) = &compatibility {
                let len = c.chars().count();
                if len > 500 {
                    errors.push(format!(
                        "compatibility too long ({} chars); maximum is 500",
                        len
                    ));
                }
            }
            validate_allowed_tools(allowed_tools.as_ref(), &mut errors, &mut warnings);
        }
    }

    // Progressive-disclosure hints.
    let body_lines = content.lines().count();
    if body_lines > 500 {
        warnings.push(format!(
            "SKILL.md has {} lines (>500): move detail into references/ with clear pointers",
            body_lines
        ));
    }
    let refs = dir.join("references");
    if refs.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&refs) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("md") {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        let n = text.lines().count();
                        if n > 300
                            && !text.contains("Table of contents")
                            && !text.contains("## Contents")
                        {
                            warnings.push(format!(
                                "references/{} has {} lines: add a table of contents",
                                path.file_name().and_then(|f| f.to_str()).unwrap_or("?"),
                                n
                            ));
                        }
                    }
                }
            }
        }
    }
    if !keys.is_empty() && name.is_some() {
        let dir_name = dir
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or("")
            .to_string();
        if let Some(n) = &name {
            if !dir_name.is_empty() && &dir_name != n {
                warnings.push(format!(
                    "directory name '{}' differs from frontmatter name '{}'",
                    dir_name, n
                ));
            }
        }
    }

    validate_references(dir, &content, &mut warnings);
    validate_scripts(dir, &mut warnings);
    validate_evals(dir, name.as_deref(), &mut errors, &mut warnings);

    let valid = errors.is_empty();
    json!({
        "path": dir.display().to_string(),
        "valid": valid,
        "errors": errors,
        "warnings": warnings,
    })
}

pub fn validate_with_options(dir: &Path, security_scan: bool) -> Value {
    let mut value = validate_base(dir);
    if !security_scan {
        return value;
    }
    let scan = match security::scan(dir) {
        Ok(scan) => scan,
        Err(error) => json!({
            "available": false,
            "error": error.to_string(),
        }),
    };
    let mut errors: Vec<Value> = value["errors"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if scan.get("available").and_then(Value::as_bool) == Some(false) {
        errors.push(Value::String(format!(
            "security scan failed: {}",
            scan.get("error").and_then(Value::as_str).unwrap_or("unknown error")
        )));
    } else {
        let recommendation = scan
            .get("recommendation")
            .and_then(Value::as_str)
            .unwrap_or("UNKNOWN");
        let score = scan.get("score").and_then(Value::as_i64).unwrap_or(0);
        let rules = scan
            .get("rule_ids")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        if recommendation == "DO_NOT_INSTALL" {
            let suffix = if rules.is_empty() {
                String::new()
            } else {
                format!("; findings: {rules}")
            };
            errors.push(Value::String(format!(
                "security scan returned DO_NOT_INSTALL (score {score}{suffix})"
            )));
        } else if recommendation == "CAUTION" {
            let suffix = if rules.is_empty() {
                String::new()
            } else {
                format!("; findings: {rules}")
            };
            let mut warnings: Vec<Value> = value["warnings"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            warnings.push(Value::String(format!(
                "security scan returned CAUTION (score {score}{suffix})"
            )));
            value["warnings"] = Value::Array(warnings);
        }
    }
    value["valid"] = json!(errors.is_empty());
    value["errors"] = Value::Array(errors);
    value["security_scan"] = scan;
    value
}
