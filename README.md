# SkillDevelopment

Create, validate and package agent skills: scaffold SKILL.md + resources + evals, validate them (optionally with a security scan) and build reproducible zip archives. An independent Rust reimplementation of the skill-creator workflow idea - no source code was copied (see `NOTICE`).

## Features

- `init` scaffolds a skill: `SKILL.md` template, resources and `evals/evals.json`.
- `validate` checks frontmatter, naming, limits, size hints, broken resource references, non-executable `scripts/` entries and the evals schema.
- `--security-scan` on `validate`/`pack` (and the MCP tools) runs the installed skill scanner: `DO_NOT_INSTALL` blocks, `CAUTION` warns, 30s timeout (`SKILLDEVELOPMENT_SCAN_TIMEOUT_SECS`); an explicitly invalid `SKILLSCANDETECTOR_BIN` never falls back to another binary.
- `pack` produces a reproducible zip: sorted entries, fixed timestamp (`1980-01-01 00:00:00`), fixed modes (`scripts/` 0755, others 0644), deterministic exclusions; `evals/` is excluded by default (`--include-evals` includes it).
- `install` registers the MCP server in `opencode.json` idempotently - existing entries are preserved.
- MCP tools: `skilldevelopment_init`, `skilldevelopment_validate`, `skilldevelopment_pack`.

## CLI

```bash
skilldevelopment init my-skill/
skilldevelopment validate my-skill/ [--json] [--security-scan]
skilldevelopment pack my-skill/ [--output out.zip] [--include-evals] [--security-scan]
skilldevelopment install [--config-dir ~/.config/opencode]
skilldevelopment mcp
skilldevelopment doctor [--json]
skilldevelopment version
```

## MCP tools

| Tool | Purpose |
|---|---|
| `skilldevelopment_init` | Scaffold a new skill directory. |
| `skilldevelopment_validate` | Validate a skill (optional security scan). |
| `skilldevelopment_pack` | Package a validated skill into a zip. |

## Install

```bash
cd /root/skilldevelopment
./install.sh
```

Installs the binary to `~/.config/opencode/bin/skilldevelopment` and registers the
OpenCode integration. State lives under ``~/.skilldevelopment`` by default.

## Development

```bash
cargo test --offline
cargo build --release --offline
./tests/smoke.sh
```

## License

MIT. See `LICENSE` and `NOTICE`.
