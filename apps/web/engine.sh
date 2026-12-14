#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
cargo build --locked --target wasm32-unknown-unknown --release -p diskotter-wasm
wasm-bindgen --target web --out-dir apps/web/dist/engine target/wasm32-unknown-unknown/release/diskotter_wasm.wasm
wasm-bindgen --target no-modules --out-dir apps/web/dist/classic target/wasm32-unknown-unknown/release/diskotter_wasm.wasm
