# Architecture

## Architecture summary

- Modules: 7 across 1 language group(s)
- Layer `src`: 7 module(s) [Rust]
- Import edges: external=10, local=12, std=25
- HTTP routes: 0 (0 verified, 0 inferred)
- Layers are derived from directory structure and imports; nothing is assumed that the code does not show.

> Status: `inferred` (medium) - id `architecture-summary`
> Sources: `src/main.rs`, `src/mcp.rs`, `src/pack.rs`, `src/scaffold.rs`, `src/security.rs`, `src/util.rs`, `src/validate.rs`

```mermaid
flowchart LR
  src["src (7 files)"]
  tests["tests (1 files)"]
```
