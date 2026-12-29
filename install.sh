#!/bin/bash
set -e
cd "$(dirname "$0")"

# Install Rust if it is missing
if ! command -v cargo >/dev/null; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  . "$HOME/.cargo/env"
fi

# Build and install the app and the command line tool
cargo install --path . --force
