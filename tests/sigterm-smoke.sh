#!/bin/sh
# SIGTERM smoke test: verify that poopd produces a valid zstd frame
# when terminated by SIGTERM (finish() is called before exit).
#
# This test is designed to run inside Docker (Linux) where signal
# delivery to child processes is reliable.
set -eu

SPOOL=$(mktemp -d)
trap 'rm -rf "$SPOOL"' EXIT

# Start poopd in the background, reading from a pipe
(
    for i in $(seq 1 100); do
        echo "sigterm test line $i"
    done
    # Keep stdin open so poopd blocks on read (doesn't exit via EOF)
    sleep 60
) | poopd --spool "$SPOOL" &
POOPD_PID=$!

# Wait for poopd to process the lines
sleep 1

# Verify spool file exists before SIGTERM
SPOOL_FILE=$(find "$SPOOL" -name "*.poop.zst" | head -1)
if [ -z "$SPOOL_FILE" ]; then
    echo "FAIL: no spool file created before SIGTERM"
    kill $POOPD_PID 2>/dev/null || true
    exit 1
fi

# Send SIGTERM — poopd should flush and finish the zstd frame
kill -TERM $POOPD_PID

# Wait for poopd to exit (with timeout)
WAITED=0
while kill -0 $POOPD_PID 2>/dev/null; do
    sleep 0.1
    WAITED=$((WAITED + 1))
    if [ $WAITED -gt 30 ]; then
        echo "FAIL: poopd did not exit within 3 seconds of SIGTERM"
        kill -9 $POOPD_PID 2>/dev/null || true
        exit 1
    fi
done

# The critical check: the spool file must decompress without error
SPOOL_FILE=$(find "$SPOOL" -name "*.poop.zst" | head -1)
OUTPUT=$(poopcat "$SPOOL_FILE" 2>&1)
if echo "$OUTPUT" | grep -q "sigterm test line 1"; then
    LINES=$(echo "$OUTPUT" | wc -l | tr -d ' ')
    echo "PASS: SIGTERM graceful shutdown (${LINES} lines recovered)"
else
    echo "FAIL: spool file corrupt or empty after SIGTERM"
    echo "poopcat output: $OUTPUT"
    exit 1
fi
