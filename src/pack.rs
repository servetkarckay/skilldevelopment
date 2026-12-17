//! Skill packaging: zip the skill directory with deterministic exclusions and
//! reproducible entry order, timestamps and permissions.

use anyhow::{Context, Result};
use std::io::Write;
use std::path::Path;

pub struct PackOptions {
    pub include_evals: bool,
    pub security_scan: bool,
}

fn excluded(path: &Path, rel: &str, output: &Path, include_evals: bool) -> bool {
    // Never package the output archive itself (re-pack must be clean).
    if path == output {
        return true;
    }
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let out_name = output.file_name().and_then(|f| f.to_str()).unwrap_or("");
    if !out_name.is_empty() && !rel.contains('/') && name == out_name {
        return true;
    }
    // Eval prompts are development fixtures unless explicitly requested.
    if !include_evals && (rel == "evals" || rel.starts_with("evals/")) {
        return true;
    }
    if rel.split('/').any(|seg| {
        matches!(
            seg,
            ".git" | "__pycache__" | "node_modules" | ".venv" | ".mypy_cache" | ".pytest_cache"
        )
    }) {
        return true;
    }
    matches!(name, ".DS_Store") || name.ends_with(".pyc") || name.ends_with(".tmp")
}

pub fn pack(dir: &Path, output: &Path, options: &PackOptions) -> Result<u64> {
    let skill_md = dir.join("SKILL.md");
    if !skill_md.is_file() {
        anyhow::bail!(
            "SKILL.md not found in {}; run validate first",
            dir.display()
        );
    }
    let validation = crate::validate::validate_with_options(dir, options.security_scan);
    if validation["valid"].as_bool().unwrap_or(false) {
        let warnings = validation["warnings"].as_array().cloned().unwrap_or_default();
        if !warnings.is_empty() {
            for w in warnings.iter() {
                eprintln!("warning: {}", w.as_str().unwrap_or(""));
            }
        }
    } else {
        anyhow::bail!(
            "skill is invalid; fix these errors before packaging: {}",
            validation["errors"]
                .as_array()
                .map(|a| a
                    .iter()
                    .filter_map(|e| e.as_str())
                    .collect::<Vec<_>>()
                    .join("; "))
                .unwrap_or_default()
        );
    }

    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current)
            .with_context(|| format!("read directory {}", current.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            let rel = path
                .strip_prefix(dir)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if excluded(&path, &rel, output, options.include_evals) {
                continue;
            }
            let meta = std::fs::symlink_metadata(&path)
                .with_context(|| format!("inspect {}", path.display()))?;
            if meta.file_type().is_symlink() {
                anyhow::bail!("refusing to package symlink: {rel}");
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                files.push((rel, path));
            } else {
                anyhow::bail!("refusing to package special file: {rel}");
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let file = std::fs::File::create(output)
        .with_context(|| format!("create {}", output.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    let mut added = 0u64;
    for (rel, path) in files {
        let mode = if rel.starts_with("scripts/") { 0o755 } else { 0o644 };
        let options: zip::write::FileOptions<'static, ()> = zip::write::FileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(mode);
        let bytes = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        zip.start_file(rel.clone(), options)
            .with_context(|| format!("zip entry {}", rel))?;
        zip.write_all(&bytes)?;
        added += 1;
    }
    zip.finish()?;
    Ok(added)
}
