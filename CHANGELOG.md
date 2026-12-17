# Changelog

All notable changes to this project are documented here.

## 0.2.0

- Optional security scan on validate/pack (blocks on DO_NOT_INSTALL, warns on
  CAUTION, configurable timeout, explicit invalid scanner path never falls
  back).
- Reproducible zip archives (sorted entries, fixed timestamps and modes,
  `evals/` excluded by default with `--include-evals`).
- Evals schema validation, broken resource-reference and non-executable
  `scripts/` warnings.
- Idempotent `install` that preserves existing `opencode.json` entries; the
  installer no longer needs Node.js.

## 0.1.0

- Initial release: `init`, `validate`, `pack`, MCP tools and `doctor`.
