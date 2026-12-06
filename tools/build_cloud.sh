#!/usr/bin/env bash
set -euo pipefail

# Build script for Google Cloud Shell, Gitpod, GitHub Codespaces, or WSL (Ubuntu/Debian).
# Produces:
#   - build/v86.wasm       (classic 32-bit with Phase 1 optimizations)
#   - build/v86_64.wasm    (experimental x86-64 Long Mode build)

echo "[1/4] Checking toolchain..."
if ! command -v clang >/dev/null 2>&1 || ! command -v make >/dev/null 2>&1; then
    if command -v apt-get >/dev/null 2>&1; then
        sudo apt-get update
        sudo apt-get install -y clang lld make
    else
        echo "Please install clang, lld, and make first." >&2
        exit 1
    fi
fi

if ! command -v rustup >/dev/null 2>&1; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
    source "$HOME/.cargo/env"
fi

rustup target add wasm32-unknown-unknown

echo "[2/4] Generating Rust instruction tables..."
node gen/generate_jit.js --all
node gen/generate_interpreter.js --all
node gen/generate_analyzer.js --all

echo "[3/4] Compiling C runtime objects (softfloat + zstd)..."
make build/softfloat.o build/zstddeclib.o

echo "[4/4] Building v86.wasm (32-bit) and v86_64.wasm (64-bit)..."
make build/v86.wasm build/v86_64.wasm

ls -lh build/v86.wasm build/v86_64.wasm
echo "Done! Both Wasm artifacts are ready in build/."
