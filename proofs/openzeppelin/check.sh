#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
rev=bb10b0a51dd331e6cacb6adf7bf87b706e413a12
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/oz"
curl -fsSL "https://codeload.github.com/OpenZeppelin/stellar-contracts/tar.gz/$rev" -o "$work/oz.tar.gz"
tar -xzf "$work/oz.tar.gz" -C "$work/oz" --strip-components=1
cp -R proofs/openzeppelin/harness "$work/"
(
  cd "$work/harness"
  unset CARGO_TARGET_DIR
  stellar contract build --locked
)
export ENUM_WASM="$work/harness/target/wasm32v1-none/release/offline_enumeration.wasm"
test -s "$ENUM_WASM"
cargo test --locked -p redline-core --test concurrency_offline -- --ignored --exact upstream_enumeration --nocapture
