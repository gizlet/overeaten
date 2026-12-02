#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
command=${1:-run}
if (($#)); then shift; fi
case "$command" in
  run) exec cargo run --locked --release -- "$@" ;;
  test) exec cargo test --locked "$@" ;;
  build) exec cargo build --locked --release "$@" ;;
  package)
    if (($# == 0)); then set -- aarch64-unknown-linux-gnu; fi
    for target in "$@"; do
      ./scripts/package.sh "$PWD/dist/$target" "$target"
    done ;;
  installer|test-installer) exec "${PYTHON:-python3}" scripts/installer.py "$command" "$@" ;;
  web) exec bash scripts/web.sh ;;
  test-web) exec node web/playtest.mjs "$@" ;;
  test-hosted)
    mkdir -p dist/hosted
    rustc --edition=2021 --crate-type=cdylib --target wasm32-unknown-unknown -C opt-level=2 \
      -C panic=abort -C link-arg=--strip-all hosted/guest.rs -o dist/hosted/overeaten.wasm
    exec node hosted/test.mjs dist/hosted/overeaten.wasm ;;
  *) echo "Unknown command: $command" >&2; exit 2 ;;
esac
