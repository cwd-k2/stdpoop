#!/bin/bash
# Test: multi-writer concurrent workload via FIFO
#
# Simulates real-world scenario: multiple processes writing to /dev/stdpoop
# simultaneously with gaps between writer lifetimes.
#
# poopd uses O_RDWR on the FIFO, so it survives all writers disconnecting
# without needing a "hold" file descriptor.
set -e

FIFO=/tmp/test-stdpoop-fifo
SPOOL=/tmp/test-spool
WRITERS=5
LINES_PER_WRITER=2000
EXPECTED_TOTAL=$((WRITERS * LINES_PER_WRITER))

rm -rf "$SPOOL" "$FIFO"
mkdir -p "$SPOOL"

echo "=== workload: $WRITERS writers x $LINES_PER_WRITER lines = $EXPECTED_TOTAL total ==="

# Start poopd — it creates the FIFO and opens O_RDWR (no EOF on writer disconnect)
poopd --device "$FIFO" --spool "$SPOOL" --rotate-sec 2 --rotate-mb 1 &
POOPD_PID=$!
sleep 0.5

# Spawn concurrent writers (no hold writer needed — poopd handles it)
PIDS=""
for i in $(seq 1 $WRITERS); do
    (
        for j in $(seq 1 $LINES_PER_WRITER); do
            printf 'writer-%d line-%05d payload-padding-for-realistic-length\n' "$i" "$j"
        done > "$FIFO"
    ) &
    PIDS="$PIDS $!"
done

# Wait for all writers to finish
for pid in $PIDS; do
    wait "$pid" || true
done

# Give poopd time to drain the pipe buffer
sleep 1

# poopd is still alive (O_RDWR keeps it running) — send SIGTERM
kill "$POOPD_PID" 2>/dev/null
wait "$POOPD_PID" 2>/dev/null || true
rm -f "$FIFO"

# Count recovered lines
FILE_COUNT=$(find "$SPOOL" -name "*.poop.zst" | wc -l)
TOTAL_LINES=$(find "$SPOOL" -name "*.poop.zst" -exec poopcat {} \; | wc -l)

echo "spool files: $FILE_COUNT"
echo "total lines recovered: $TOTAL_LINES"
echo "expected: $EXPECTED_TOTAL"

# Verify line integrity: each line should match the expected format
CORRUPT=$(find "$SPOOL" -name "*.poop.zst" -exec poopcat {} \; \
    | grep -cv '^writer-[0-9] line-[0-9]\{5\} payload-padding-for-realistic-length$' || true)

echo "corrupt lines: $CORRUPT"

# Check each writer's lines are present
MISSING=0
for i in $(seq 1 $WRITERS); do
    COUNT=$(find "$SPOOL" -name "*.poop.zst" -exec poopcat {} \; \
        | grep -c "^writer-$i " || true)
    if [ "$COUNT" -ne "$LINES_PER_WRITER" ]; then
        echo "  writer-$i: $COUNT/$LINES_PER_WRITER lines"
        MISSING=$((MISSING + LINES_PER_WRITER - COUNT))
    fi
done

if [ "$CORRUPT" -gt 0 ]; then
    echo "FAIL: $CORRUPT corrupt lines detected (interleaved writes?)"
    exit 1
fi

if [ "$TOTAL_LINES" -ne "$EXPECTED_TOTAL" ]; then
    echo "FAIL: expected $EXPECTED_TOTAL lines, got $TOTAL_LINES (missing: $MISSING)"
    exit 1
fi

echo ""
echo "PASS: $EXPECTED_TOTAL lines from $WRITERS concurrent writers, 0 corrupt, $FILE_COUNT spool files"
