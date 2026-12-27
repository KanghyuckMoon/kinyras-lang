#!/usr/bin/env bash
# Builds Kinyras for a web page and tests it: web/target/wasm32-wasip1/release/kinyras_web.wasm
#     rustup target add wasm32-wasip1 && web/build.sh
set -euo pipefail
cd "$(dirname "$0")"
root=$(cd .. && pwd)
# the page needs the stack pointer and a table that can grow, to join new code to this program; a page may use 1 GB.
# The last three keep the folders of this computer out of the file
export RUSTFLAGS="-C link-arg=--export=__stack_pointer -C link-arg=--export-table -C link-arg=--growable-table -C link-arg=-zstack-size=33554432 -C link-arg=--max-memory=1073741824 --remap-path-prefix=$root=kinyras --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=$(rustc --print sysroot)=rust"
export CARGO_TARGET_DIR=$PWD/target
cargo build --release --target wasm32-wasip1
if command -v node > /dev/null; then node test.mjs; else echo "no node here: web/test.mjs was not run"; fi
