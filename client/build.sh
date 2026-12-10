#!/usr/bin/env bash
# Builds the client into client/dist, which the server serves, or into PLINKO_DIST when it is set.
# Needs the wasm32-unknown-unknown target and wasm-bindgen-cli. Pass --release for an optimised
# build, which is smaller with wasm-opt installed and is also compressed, with gzip and with
# brotli if that is installed, so the server can send the smaller copy a browser accepts.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${PLINKO_DIST:-client/dist}
profile=debug
flag=()
if [ "${1:-}" = "--release" ]; then profile=release; flag=(--release); fi
cargo build -p plinko-client --target wasm32-unknown-unknown "${flag[@]}"
rm -rf "$out" && mkdir -p "$out"
wasm-bindgen --target web --no-typescript --out-dir "$out" \
    "target/wasm32-unknown-unknown/$profile/plinko_client.wasm"
if [ "$profile" = release ] && command -v wasm-opt >/dev/null; then
    wasm-opt -Oz -o "$out/plinko_client_bg.wasm" "$out/plinko_client_bg.wasm"
fi
cp client/static/* "$out/"
if [ "$profile" = release ]; then
    for file in "$out"/*.wasm "$out"/*.js "$out"/*.css; do
        gzip -9 -k "$file"
        if command -v brotli >/dev/null; then brotli -q 11 "$file"; fi
    done
fi
