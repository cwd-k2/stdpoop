#!/bin/bash
# Test: shell completion generation
set -e

for shell in bash zsh fish; do
    echo "--- $shell ---"
    OUTPUT=$(stdpoopctl completions "$shell" 2>/dev/null)
    echo "$OUTPUT" | head -3
    echo "$OUTPUT" | grep -q "stdpoopctl" || { echo "FAIL: $shell"; exit 1; }
    echo "PASS: $shell completions"
done
