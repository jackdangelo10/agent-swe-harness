#!/usr/bin/env bash
# One-shot local install: build the swe-harness binary and the Harness Atlas VS Code extension from
# this repo, then install both on this machine - the binary into ~/.cargo/bin and the extension into
# VS Code. Nothing is published anywhere; the .vsix never leaves your disk. Run from anywhere:
#   bash adapters/vscode/install.sh
set -euo pipefail

ext_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo_dir=$(cd "$ext_dir/../.." && pwd)

echo "==> [1/3] Building and installing the swe-harness binary (into ~/.cargo/bin)"
cargo install --path "$repo_dir" --force

echo "==> [2/3] Building the extension and packaging harness-atlas.vsix"
cd "$ext_dir"
npm install
npm run package

echo "==> [3/3] Installing the extension into VS Code"
if ! command -v code >/dev/null 2>&1; then
  echo "The 'code' command is not on your PATH, so the extension was built but not installed." >&2
  echo "Enable it from VS Code (Command Palette -> \"Shell Command: Install 'code' command in PATH\")," >&2
  echo "then run: code --install-extension \"$ext_dir/harness-atlas.vsix\" --force" >&2
  exit 1
fi
code --install-extension "$ext_dir/harness-atlas.vsix" --force

echo "==> Done. Reload VS Code, open your project, and run 'Harness Atlas: Open Codebase Map'."
