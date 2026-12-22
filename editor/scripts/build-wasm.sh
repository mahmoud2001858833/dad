#!/usr/bin/env bash
# يبني ضاد إلى WebAssembly ويضعه في web/public/wasm.
#
# يلزم مرة واحدة:
#   rustup target add wasm32-unknown-unknown
#   cargo install wasm-bindgen-cli --version <الإصدار الذي يطبعه هذا السكربت> --locked
set -euo pipefail
cd "$(dirname "$0")/../../crates/dad_wasm"

# الأداة والمكتبة يجب أن تتطابقا تماماً.
need=$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/^version = "\(.*\)"/\1/p')
have=$(wasm-bindgen --version 2>/dev/null | awk '{print $2}' || true)
if [ "$have" != "$need" ]; then
  echo "يلزم wasm-bindgen $need، والموجود: ${have:-لا شيء}" >&2
  exit 1
fi

cargo build --release --locked --target wasm32-unknown-unknown
out=../../editor/web/public/wasm
wasm-bindgen --target web --no-typescript --out-dir "$out" \
  ../../target/web/wasm32-unknown-unknown/release/dad_wasm.wasm
if command -v wasm-opt >/dev/null; then
  wasm-opt -Os "$out/dad_wasm_bg.wasm" -o "$out/dad_wasm_bg.wasm"
fi

size=$(gzip -9 -c "$out/dad_wasm_bg.wasm" | wc -c | tr -d ' ')
echo "الحجم مضغوطاً: $size بايت"
if [ "$size" -gt $((3 * 1024 * 1024)) ]; then
  echo "تجاوز الهدف: ٣ ميغابايت" >&2
  exit 1
fi
