#!/usr/bin/env bash
set -euo pipefail

echo "=== Installing system build dependencies ==="
sudo apt-get update
sudo apt-get install -y --no-install-recommends \
    protobuf-compiler \
    mold \
    clang \
    pkg-config \
    libssl-dev

echo "=== Configuring Rust toolchain components and targets ==="
rustup component add clippy rustfmt llvm-tools-preview
rustup target add wasm32-unknown-unknown

echo "=== Installing Cargo quality-gate and DX tools ==="
cargo install --locked \
    cargo-nextest \
    cargo-llvm-cov \
    cargo-deny \
    cargo-machete \
    cargo-mutants \
    just

echo "=== Installing Web & OpenSpec dependencies ==="
npm --prefix web ci
npm install -g @fission-ai/openspec@2.0.0
npx --prefix web playwright install --with-deps chromium

echo "=== DevContainer setup complete ==="
