#!/usr/bin/env bash
#
# poop-tee.sh — Wrapper that sends stderr to both terminal and poopd.
#
# Think of it as `tee` for the third stream.
# Your app runs normally, but everything on stderr also gets composted.
#
# Usage:
#   ./examples/poop-tee.sh your_app --verbose
#   STDPOOP_SPOOL=/tmp/my-spool ./examples/poop-tee.sh python train.py
#
# What goes where:
#   stdout → your terminal (unchanged)
#   stderr → your terminal AND poopd (tee'd)
#
# Later, when something breaks:
#   poopcat /var/spool/stdpoop/2026/03/08/14/*.poop.zst | less

set -euo pipefail

SPOOL="${STDPOOP_SPOOL:-/var/spool/stdpoop}"

if ! command -v poopd &>/dev/null; then
    echo "poopd not found." >&2
    exit 1
fi

if [[ $# -eq 0 ]]; then
    echo "Usage: $0 <command> [args...]" >&2
    exit 1
fi

"$@" 2> >(tee >(poopd --spool "${SPOOL}") >&2)
