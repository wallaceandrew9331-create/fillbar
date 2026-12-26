#!/usr/bin/env bash
# Everything CI checks for Rust and Python. Run it in the toolchain container:
#   dev/run.sh bash dev/check.sh
set -euo pipefail
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# Build and install a wheel rather than `maturin develop`, which would leave a
# Linux library inside the mounted source tree.
maturin build --release --out /tmp/wheels
pip install --quiet --force-reinstall --no-deps /tmp/wheels/*.whl
ruff check python bench
ruff format --check python bench
# Test the installed wheel, not the source folder next to it.
pytest -q python/tests
