# Toolchain image: Rust + wasm target + Python, so nothing needs installing on
# the host. Used by dev/run.sh.
# Same version as rust-toolchain.toml.
FROM rust:1.100.1-trixie
RUN rustup component add rustfmt clippy && rustup target add wasm32-unknown-unknown
RUN apt-get update && apt-get install -y --no-install-recommends python3 python3-venv python3-dev \
    && rm -rf /var/lib/apt/lists/*
RUN python3 -m venv /venv && /venv/bin/pip install --no-cache-dir \
    "maturin>=1.9,<2" numpy pandas pytest hypothesis ruff
ENV VIRTUAL_ENV=/venv PATH=/venv/bin:$PATH
ARG WASM_BINDGEN_VERSION=0.2.108
RUN cargo install wasm-bindgen-cli --version ${WASM_BINDGEN_VERSION} --locked
WORKDIR /work
