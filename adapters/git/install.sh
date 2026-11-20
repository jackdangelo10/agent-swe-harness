#!/bin/sh
# Install the harness pre-commit hook into the current git repository.

set -e

# Resolve the repository root so the script works from any subdirectory.
root=$(git rev-parse --show-toplevel)

# Copy the hook into place and make it executable.
cp "$root/adapters/git/pre-commit" "$root/.git/hooks/pre-commit"
chmod +x "$root/.git/hooks/pre-commit"

echo "installed pre-commit hook into $root/.git/hooks/pre-commit"
