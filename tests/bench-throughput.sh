#!/bin/bash
# Benchmark: poopd ingestion throughput
#
# Measures lines/sec and MB/sec at various compression levels,
# line sizes, and writer counts.
set -e

SPOOL=/tmp/bench-spool
FIFO=/tmp/bench-fifo
LINES=500000

cleanup() {
    rm -rf "$SPOOL" "$FIFO"
    kill %1 2>/dev/null; wait 2>/dev/null || true
}
trap cleanup EXIT

# Generate a log line of approximately N bytes
make_line() {
    local size=$1
    local base="2026-03-08T12:00:00.000Z INFO handler processed request id=abc123 status=200 duration=42ms path=/api/v1/users"
    local line="$base"
    while [ ${#line} -lt "$size" ]; do
        line="${line} padding"
    done
    echo "${line:0:$size}"
}

# ── Single-writer stdin throughput ──

bench_stdin() {
    local level=$1
    local line_size=$2
    local line
    line=$(make_line "$line_size")
    local line_bytes=${#line}
    local total_bytes=$((line_bytes * LINES))

    rm -rf "$SPOOL"
    mkdir -p "$SPOOL"

    local start
    start=$(date +%s%N)

    yes "$line" | head -n "$LINES" | poopd --spool "$SPOOL" --level "$level" --rotate-mb 100 --rotate-sec 9999 2>/dev/null

    local end
    end=$(date +%s%N)
    local elapsed_ms=$(( (end - start) / 1000000 ))

    if [ "$elapsed_ms" -eq 0 ]; then elapsed_ms=1; fi

    local lines_per_sec=$((LINES * 1000 / elapsed_ms))
    local mb_per_sec=$((total_bytes * 1000 / elapsed_ms / 1048576))

    # Compression ratio: sum all file sizes
    local compressed_bytes
    compressed_bytes=$(find "$SPOOL" -name "*.poop.zst" -exec stat -c%s {} + 2>/dev/null || \
                       find "$SPOOL" -name "*.poop.zst" -print0 | xargs -0 stat -f%z 2>/dev/null | awk '{s+=$1}END{print s}' || echo 0)
    local ratio="N/A"
    if [ "$compressed_bytes" -gt 0 ] 2>/dev/null; then
        ratio=$(awk "BEGIN { printf \"%.1fx\", $total_bytes / $compressed_bytes }")
    fi

    printf "  level=%-2d  line=%-5d  %s lines/sec  %s MB/sec  ratio=%s  (%d ms)\n" \
        "$level" "$line_size" \
        "$(printf '%6d' "$lines_per_sec")" \
        "$(printf '%4d' "$mb_per_sec")" \
        "$ratio" "$elapsed_ms"

    rm -rf "$SPOOL"
}

# ── Multi-writer FIFO throughput ──

bench_fifo() {
    local writers=$1
    local level=$2
    local lines_per_writer=$((LINES / writers))
    local line
    line=$(make_line 128)
    local line_bytes=${#line}
    local total_lines=$((lines_per_writer * writers))
    local total_bytes=$((line_bytes * total_lines))

    rm -rf "$SPOOL" "$FIFO"
    mkdir -p "$SPOOL"

    poopd --device "$FIFO" --spool "$SPOOL" --level "$level" --rotate-mb 100 --rotate-sec 9999 2>/dev/null &
    sleep 0.3

    local start
    start=$(date +%s%N)

    local pids=""
    for i in $(seq 1 "$writers"); do
        yes "$line" | head -n "$lines_per_writer" > "$FIFO" &
        pids="$pids $!"
    done

    for pid in $pids; do
        wait "$pid" || true
    done

    sleep 0.5
    kill %1 2>/dev/null || true
    wait 2>/dev/null || true

    local end
    end=$(date +%s%N)
    local elapsed_ms=$(( (end - start) / 1000000 ))
    if [ "$elapsed_ms" -eq 0 ]; then elapsed_ms=1; fi

    local lines_per_sec=$((total_lines * 1000 / elapsed_ms))
    local mb_per_sec=$((total_bytes * 1000 / elapsed_ms / 1048576))

    # Verify line count
    local recovered
    recovered=$(find "$SPOOL" -name "*.poop.zst" -exec poopcat {} \; | wc -l | tr -d ' ')

    local status="OK"
    if [ "$recovered" -ne "$total_lines" ]; then
        status="LOST:$((total_lines - recovered))"
    fi

    printf "  writers=%-3d  %s lines/sec  %s MB/sec  recovered=%d/%d  %s  (%d ms)\n" \
        "$writers" \
        "$(printf '%6d' "$lines_per_sec")" \
        "$(printf '%4d' "$mb_per_sec")" \
        "$recovered" "$total_lines" "$status" "$elapsed_ms"

    rm -rf "$SPOOL" "$FIFO"
}

echo "=== poopd throughput benchmark ==="
echo ""
echo "--- stdin: compression level scaling ($LINES lines) ---"
for level in 1 3 6 12; do
    bench_stdin "$level" 128
done

echo ""
echo "--- stdin: line size scaling (level=6, $LINES lines) ---"
for size in 64 128 256 1024 4096; do
    bench_stdin 6 "$size"
done

echo ""
echo "--- FIFO: writer scaling (level=6, $LINES total lines) ---"
for writers in 1 5 10 50; do
    bench_fifo "$writers" 6
done

echo ""
echo "=== benchmark complete ==="
