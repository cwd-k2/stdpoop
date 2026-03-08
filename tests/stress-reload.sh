#!/bin/bash
# Stress test: SIGHUP config reload under sustained load
#
# Sends SIGHUP every 0.1s while streaming data through poopd.
# Verifies zero data loss despite continuous router/redactor rebuilds.
set -e

SPOOL=/tmp/stress-spool
FIFO=/tmp/stress-fifo
LINES=200000
LINE="reload-stress payload with realistic length padding for testing"
LINE_BYTES=${#LINE}
CONFDIR=/tmp/stress-conf

rm -rf "$SPOOL" "$FIFO" "$CONFDIR"
mkdir -p "$SPOOL" "$CONFDIR"

# Create a minimal config
cat > "$CONFDIR/poopd.toml" <<'TOML'
[spool]
dir = "/tmp/stress-spool"
max_age = "1d"

[compress]
level = 1
TOML

echo "=== stress: SIGHUP reload under load ==="
echo "lines=$LINES  sighup_interval=0.1s"
echo ""

# Start poopd
poopd --config "$CONFDIR/poopd.toml" --device "$FIFO" --spool "$SPOOL" --level 1 --rotate-mb 100 --rotate-sec 9999 2>/dev/null &
POOPD_PID=$!
sleep 0.3

# SIGHUP bombardment in background
(
    while kill -0 "$POOPD_PID" 2>/dev/null; do
        kill -HUP "$POOPD_PID" 2>/dev/null || true
        sleep 0.1
    done
) &
HUP_PID=$!

START=$(date +%s%N)

# Use yes+head for fast data generation (avoid slow bash for-loop)
yes "$LINE" | head -n "$LINES" > "$FIFO" &
WRITER_PID=$!

wait "$WRITER_PID" || true
sleep 0.5

# Stop SIGHUP sender, then gracefully stop poopd
kill "$HUP_PID" 2>/dev/null; wait "$HUP_PID" 2>/dev/null || true
kill "$POOPD_PID" 2>/dev/null
wait "$POOPD_PID" 2>/dev/null || true

END=$(date +%s%N)
ELAPSED_MS=$(( (END - START) / 1000000 ))

rm -f "$FIFO"

RECOVERED=$(find "$SPOOL" -name "*.poop.zst" -exec poopcat {} \; | wc -l | tr -d ' ')

echo "lines recovered: $RECOVERED / $LINES"
echo "elapsed: ${ELAPSED_MS}ms"

if [ "$RECOVERED" -ne "$LINES" ]; then
    LOST=$((LINES - RECOVERED))
    echo "FAIL: $LOST lines lost during reload stress"
    exit 1
fi

echo ""
echo "PASS: $LINES lines, continuous SIGHUP, 0 lost"
