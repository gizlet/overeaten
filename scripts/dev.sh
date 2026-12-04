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
  test-web)
    # gizlet-input as Cargo.lock pins gizlet-device-input: the page loads it from /sdk/input/.
    if [[ -z ${GIZLET_INPUT_SDK:-} ]]; then
      manifest=$(cargo metadata --locked --format-version=1 --filter-platform wasm32-unknown-emscripten | "${PYTHON:-python3}" -c \
        'import json, sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "gizlet-device-input"))')
      export GIZLET_INPUT_SDK="$(dirname "$manifest")/web/src"
    fi
    node web/playtest.mjs "$@"
    exec node web/playtest-hosted.mjs ;;
  test-hosted)
    mkdir -p dist/hosted
    rustc --edition=2021 --crate-type=cdylib --target wasm32-unknown-unknown -C opt-level=2 \
      -C panic=abort -C link-arg=--strip-all hosted/guest.rs -o dist/hosted/overeaten.wasm
    exec node hosted/test.mjs dist/hosted/overeaten.wasm ;;
  *) echo "Unknown command: $command" >&2; exit 2 ;;
esac
