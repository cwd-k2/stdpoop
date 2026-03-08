#!/usr/bin/env bash
#
# build-compost.sh — Capture verbose build output as compost.
#
# The build result (success/failure) goes to your terminal.
# The wall of compiler warnings and dependency resolution goes to stdpoop.
#
# Usage:
#   ./examples/build-compost.sh cargo build --release
#   ./examples/build-compost.sh make -j8
#   ./examples/build-compost.sh npm install
#
# Later:
#   poopcat /var/spool/stdpoop/2026/03/08/12/*.poop.zst | grep "warning"

set -euo pipefail

SPOOL="${STDPOOP_SPOOL:-/var/spool/stdpoop}"

if ! command -v poopd &>/dev/null; then
    echo "poopd not found. Install with: cargo install --path poopd" >&2
    exit 1
fi

if [[ $# -eq 0 ]]; then
    echo "Usage: $0 <build-command> [args...]" >&2
    echo "Example: $0 cargo build --release" >&2
    exit 1
fi

echo "--- building: $*"
echo "--- compost spool: ${SPOOL}"
echo ""

# Run the build command.
# stdout passes through (for build artifacts / success messages).
# stderr is teed: real output to terminal, copy to poopd for composting.
"$@" 2> >(tee >(poopd --spool "${SPOOL}") >&2)
status=$?

echo ""
if [[ $status -eq 0 ]]; then
    echo "--- build succeeded. warnings composted to ${SPOOL}"
else
    echo "--- build failed (exit ${status}). full output composted to ${SPOOL}"
fi

exit $status
