#!/bin/bash
# Stress test: high-frequency spool rotation under load
#
# Forces rotation every 10KB uncompressed, streams 500K lines.
# Verifies zero data loss across many rotation events.
set -e

SPOOL=/tmp/stress-spool
LINES=500000
LINE="stress-rotation-test payload with some realistic length padding here for throughput"
LINE_BYTES=${#LINE}
TOTAL_BYTES=$((LINE_BYTES * LINES))
# ~40MB total data, 1MB rotation = ~40 rotations
ROTATE_MB=1

rm -rf "$SPOOL"
mkdir -p "$SPOOL"

echo "=== stress: rotation under load ==="
echo "lines=$LINES  line_size=$LINE_BYTES  rotate_mb=$ROTATE_MB"
echo ""

START=$(date +%s%N)

yes "$LINE" | head -n "$LINES" | \
    poopd --spool "$SPOOL" --level 1 --rotate-mb "$ROTATE_MB" --rotate-sec 1 2>/dev/null

END=$(date +%s%N)
ELAPSED_MS=$(( (END - START) / 1000000 ))

FILE_COUNT=$(find "$SPOOL" -name "*.poop.zst" | wc -l)
RECOVERED=$(find "$SPOOL" -name "*.poop.zst" -exec poopcat {} \; | wc -l)

echo "spool files created: $FILE_COUNT"
echo "lines recovered: $RECOVERED / $LINES"
echo "elapsed: ${ELAPSED_MS}ms"

if [ "$RECOVERED" -ne "$LINES" ]; then
    LOST=$((LINES - RECOVERED))
    echo "FAIL: $LOST lines lost during rotation"
    exit 1
fi

echo ""
echo "PASS: $LINES lines, $FILE_COUNT rotations, 0 lost"
