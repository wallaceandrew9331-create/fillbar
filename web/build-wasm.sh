#!/usr/bin/env bash
# Compile the engine for the demo page into web/src/wasm (not committed).
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --package fillbar-wasm --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir web/src/wasm \
  "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/fillbar_wasm.wasm"
