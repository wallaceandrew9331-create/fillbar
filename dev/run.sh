#!/usr/bin/env bash
# Run a command in the toolchain container with the repo mounted at /work.
#   dev/run.sh cargo test --workspace
#   dev/run.sh bash dev/check.sh
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$(pwd -W 2>/dev/null || pwd)"
IMAGE=fillbar-dev
docker image inspect "$IMAGE" >/dev/null 2>&1 || docker build -t "$IMAGE" dev
# The build directory lives in a named volume: bind mounts are slow on Windows.
MSYS_NO_PATHCONV=1 exec docker run --rm -v "$ROOT:/work" \
  -v fillbar-target:/target -v fillbar-cargo:/usr/local/cargo/registry \
  -e CARGO_TARGET_DIR=/target "$IMAGE" "$@"
