#!/usr/bin/env bash
#
# stink-check.sh — Quick-and-dirty stink score for your spool.
#
# Decompresses recent spool files and computes a rough "stink score"
# based on error density, volume, and novelty. This is the Phase 3
# prototype — proof that your poop can tell you something useful.
#
# Usage:
#   ./examples/stink-check.sh /var/spool/stdpoop
#   ./examples/stink-check.sh /tmp/stdpoop-demo
#
# Stink levels:
#   0-20   fresh    — barely any noise
#   21-50  ripe     — normal operating smell
#   51-80  funky    — something's off, maybe check it
#   81+    biohazard — things are rotting, investigate now

set -euo pipefail

if ! command -v poopcat &>/dev/null; then
    echo "poopcat not found." >&2
    exit 1
fi

SPOOL="${1:-/var/spool/stdpoop}"

if [[ ! -d "$SPOOL" ]]; then
    echo "Spool directory not found: ${SPOOL}" >&2
    exit 1
fi

# Find recent .poop.zst files (last hour)
mapfile -t FILES < <(find "$SPOOL" -name '*.poop.zst' -mmin -60 2>/dev/null | sort)

if [[ ${#FILES[@]} -eq 0 ]]; then
    echo "No recent spool files (last 60 min). Nothing to smell."
    exit 0
fi

total_lines=0
error_lines=0
unique_msgs=0
total_files=${#FILES[@]}

for f in "${FILES[@]}"; do
    content=$(poopcat "$f" 2>/dev/null || true)
    lines=$(echo "$content" | wc -l)
    errors=$(echo "$content" | grep -ci -E '(error|fatal|panic|exception|fail|critical)' || true)
    total_lines=$((total_lines + lines))
    error_lines=$((error_lines + errors))
done

# Uniqueness: how many distinct message patterns?
if [[ $total_lines -gt 0 ]]; then
    all_content=""
    for f in "${FILES[@]}"; do
        all_content+=$(poopcat "$f" 2>/dev/null || true)
        all_content+=$'\n'
    done
    unique_msgs=$(echo "$all_content" | sort -u | wc -l)
    novelty_ratio=$(awk "BEGIN { printf \"%.2f\", ${unique_msgs} / ${total_lines} }")
else
    novelty_ratio="0.00"
fi

# Stink score: volume * error_density * novelty
# Normalized to roughly 0-100 range
if [[ $total_lines -gt 0 ]]; then
    error_density=$(awk "BEGIN { printf \"%.4f\", ${error_lines} / ${total_lines} }")
    volume_factor=$(awk "BEGIN { v = log(${total_lines}) / log(10); printf \"%.2f\", (v > 5 ? 5 : v) * 20 }")
    stink=$(awk "BEGIN {
        base = ${volume_factor} * (1 + ${error_density} * 10)
        novelty_boost = ${novelty_ratio} * 20
        score = base + novelty_boost
        if (score > 100) score = 100
        printf \"%.0f\", score
    }")
else
    stink=0
fi

# Report
echo "=== Stink Report ==="
echo "Spool:        ${SPOOL}"
echo "Files (1h):   ${total_files}"
echo "Total lines:  ${total_lines}"
echo "Error lines:  ${error_lines}"
echo "Unique msgs:  ${unique_msgs}"
echo "Novelty:      ${novelty_ratio}"
echo ""
echo "Stink Score:  ${stink}/100"
echo ""

if [[ $stink -le 20 ]]; then
    echo "Status: FRESH — barely any noise."
elif [[ $stink -le 50 ]]; then
    echo "Status: RIPE — normal operating smell."
elif [[ $stink -le 80 ]]; then
    echo "Status: FUNKY — something might be off."
else
    echo "Status: BIOHAZARD — things are rotting. investigate."
fi
