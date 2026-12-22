#!/usr/bin/env bash
# Everything the build server checks.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

if command -v pnpm >/dev/null; then run=(pnpm); else run=(npx --yes pnpm@11.9.0); fi

cargo fmt --all --check
"${run[@]}" typecheck
"${run[@]}" test
"${run[@]}" build
# The desktop shell embeds the built front end, so it is checked after it.
cargo clippy --workspace --all-targets -- -D warnings
SAMPAN_REQUIRE_JDK=1 cargo test --workspace --no-fail-fast
if git rev-parse --verify -q HEAD >/dev/null; then
  git diff --exit-code -- apps/desktop/src/bindings
fi
cargo build --release -p sampan-server
"${run[@]}" --dir apps/desktop e2e
