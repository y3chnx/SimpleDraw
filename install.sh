echo "Welecome to SimpleDraw!"
echo "Visit my Github Repository: https://github.com/y3chnx/SimpleDraw"

#!/usr/bin/env bash
set -euo pipefail

echo "Welcome to SimpleDraw!"
echo "Visit my Github Repository: https://github.com/y3chnx/SimpleDraw"

REPO_URL="https://github.com/y3chnx/SimpleDraw.git"
BRANCH="main"
WORK_DIR="$(mktemp -d)"

cleanup() {
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

if ! command -v git >/dev/null 2>&1; then
  echo "Error: git is required to install SimpleDraw." >&2
  exit 1
fi

if ! command -v cargo >/dev/null 2>&1; then
  echo "Error: cargo (Rust toolchain) is required to install SimpleDraw." >&2
  echo "Install Rust from https://rustup.rs/ and try again." >&2
  exit 1
fi

echo "Downloading SimpleDraw..."
git clone --depth 1 --branch "$BRANCH" "$REPO_URL" "$WORK_DIR/SimpleDraw"

cd "$WORK_DIR/SimpleDraw"

if [ ! -f "Cargo.toml" ]; then
  echo "Error: Cargo.toml not found in $WORK_DIR/SimpleDraw." >&2
  exit 1
fi

echo "Installing SimpleDraw..."
cargo install --path . --force

echo "Done! SimpleDraw has been installed."
echo "Thank you very much!"
