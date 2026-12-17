//! Skill scaffolding: SKILL.md template with the frontmatter schema the
//! validator enforces, bundled resource directories, and an evals.json
//! template for the draft -> test -> iterate loop.

use crate::util;
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};

pub fn valid_name(name: &str) -> bool {
    let ok_len = !name.is_empty() && name.chars().count() <= 64;
    let ok_chars = name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let ok_edges = !name.starts_with('-') && !name.ends_with('-') && !name.contains("--");
    ok_len && ok_chars && ok_edges
}

fn skill_template(name: &str, description: Option<&str>) -> String {
    let desc = description
        .map(str::to_string)
        .unwrap_or_else(|| format!(
            "TODO: write a pushy, specific description - what this skill does AND when to \
             trigger it. Include concrete trigger contexts (topics, file types, user phrasings) \
             so the skill fires when useful, even when the user does not name it explicitly. \
             Must be under 1024 characters and contain no angle brackets."
        ));
    format!(
        r#"---
name: {name}
description: >
  {desc}
---

# {name}

TODO: one paragraph on what this skill does and how the process flows.

## Workflow

TODO: numbered steps in imperative form. Explain why steps matter instead of
stacking heavy-handed musts.

## Guidelines

- Keep SKILL.md under 500 lines; move detail into references/ with clear
  pointers about when to read each file.
- For reference files longer than 300 lines, include a table of contents.
- Prefer examples over abstract rules where possible.
- This skill must not contain malware, exploit code or anything that could
  surprise the user in its intent.

## Resources

- `scripts/` - deterministic helper code
- `references/` - docs loaded into context as needed
- `assets/` - files used in output

## Evaluation

Draft 2-3 realistic test prompts in `evals/evals.json` (prompts only; write
assertions later) and iterate: run them, review results, refine the skill.
"#,
        name = name,
        desc = desc
    )
}

fn evals_template(name: &str) -> String {
    format!(
        r#"{{
  "skill_name": "{name}",
  "evals": [
    {{
      "id": 1,
      "prompt": "TODO: a realistic prompt a real user would actually say",
      "expected_output": "TODO: description of the expected result",
      "files": []
    }}
  ]
}}
"#
    )
}

pub fn init(dir: &Path, name: &str, description: Option<&str>) -> Result<PathBuf> {
    if !valid_name(name) {
        bail!(
            "invalid skill name '{}': kebab-case only (lowercase letters, digits, hyphens), \
             max 64 chars, no leading/trailing or double hyphens",
            name
        );
    }
    let dir = if dir.file_name().map(|f| f == name).unwrap_or(false) || !dir.exists() {
        dir.to_path_buf()
    } else {
        dir.join(name)
    };
    if dir.exists() && std::fs::read_dir(&dir).map(|mut d| d.next().is_some()).unwrap_or(false) {
        bail!("directory {} is not empty; refusing to scaffold over it", dir.display());
    }
    util::ensure_dir(&dir)?;
    util::ensure_dir(&dir.join("scripts"))?;
    util::ensure_dir(&dir.join("references"))?;
    util::ensure_dir(&dir.join("assets"))?;
    util::ensure_dir(&dir.join("evals"))?;
    let skill_md = dir.join("SKILL.md");
    if !skill_md.exists() {
        util::atomic_write(&skill_md, skill_template(name, description).as_bytes())?;
    }
    let evals = dir.join("evals").join("evals.json");
    if !evals.exists() {
        util::atomic_write(&evals, evals_template(name).as_bytes())?;
    }
    Ok(dir)
}
