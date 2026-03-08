#!/bin/bash
# Test: systemd socket activation via LISTEN_FDS protocol
set -e

FIFO=/tmp/test-stdpoop-fifo
SPOOL=/tmp/test-spool

rm -rf "$SPOOL" "$FIFO"
mkfifo "$FIFO"

# Start poopd with socket-activated fd 3 (read-write to avoid blocking)
bash -c '
    exec 3<>"$1"
    exec env LISTEN_PID=$BASHPID LISTEN_FDS=1 poopd --spool "$2"
' _ "$FIFO" "$SPOOL" &
POOPD_PID=$!
sleep 0.5

echo "socket-activated line" > "$FIFO"
sleep 0.5

kill "$POOPD_PID" 2>/dev/null
wait "$POOPD_PID" 2>/dev/null || true
rm -f "$FIFO"

OUTPUT=$(find "$SPOOL" -name "*.poop.zst" -exec poopcat {} \; 2>/dev/null)
echo "$OUTPUT"

if echo "$OUTPUT" | grep -q "socket-activated line"; then
    echo "PASS: socket activation via LISTEN_FDS"
else
    echo "FAIL: expected 'socket-activated line' in spool output"
    exit 1
fi
