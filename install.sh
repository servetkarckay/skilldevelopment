#!/usr/bin/env bash
# Build SkillDevelopment and install the binary plus the OpenCode MCP registration.
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OPENCODE_CONFIG="${OPENCODE_CONFIG_DIR:-$HOME/.config/opencode}"
STATE_HOME="${SKILLDEVELOPMENT_HOME:-$HOME/.skilldevelopment}"

export PATH="$HOME/.cargo/bin:$PATH"

echo "[1/4] Building skilldevelopment (release)..."
cargo build --release --manifest-path "$REPO/Cargo.toml"

echo "[2/4] Installing binary to $OPENCODE_CONFIG/bin"
mkdir -p "$OPENCODE_CONFIG/bin"
install -m 755 "$REPO/target/release/skilldevelopment" "$OPENCODE_CONFIG/bin/skilldevelopment.new"
mv -f "$OPENCODE_CONFIG/bin/skilldevelopment.new" "$OPENCODE_CONFIG/bin/skilldevelopment"

echo "[3/4] Installing command symlink on PATH (if writable)"
if [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; then
  ln -sf "$OPENCODE_CONFIG/bin/skilldevelopment" /usr/local/bin/skilldevelopment
fi

echo "[4/4] Registering SkillDevelopment MCP server in $OPENCODE_CONFIG/opencode.json"
"$OPENCODE_CONFIG/bin/skilldevelopment" install --config-dir "$OPENCODE_CONFIG"

echo "Done. Try: skilldevelopment init <name>  or  skilldevelopment validate <dir>"
