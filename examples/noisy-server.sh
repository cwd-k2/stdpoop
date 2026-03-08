#!/usr/bin/env bash
#
# noisy-server.sh — Simulates a web server that produces way too much output.
#
# stdout gets the access log (the useful part).
# stderr gets real errors (the important part).
# stdpoop gets the trace-level noise (the part nobody reads until 3 AM).
#
# Usage:
#   ./examples/noisy-server.sh 2>/dev/stderr | poopd --spool /tmp/stdpoop-demo
#
# Or to keep stderr visible and poop the rest:
#   ./examples/noisy-server.sh 2>/dev/stderr 3> >(poopd --spool /tmp/stdpoop-demo)

set -euo pipefail

METHODS=("GET" "POST" "PUT" "DELETE" "PATCH")
PATHS=("/api/users" "/api/orders" "/api/health" "/api/auth/login" "/api/products" "/api/cart")
STATUSES=(200 200 200 200 200 201 204 301 400 401 403 404 500 502 503)
TRACE_MSGS=(
    "resolving DNS for upstream-db-replica-3.internal"
    "TLS handshake completed in 2.3ms, cipher=TLS_AES_256_GCM_SHA384"
    "connection pool: acquired slot 17/50, wait=0ms"
    "deserializing request body: content-length=1847, content-type=application/json"
    "middleware chain: auth(0.1ms) -> rate-limit(0.02ms) -> cors(0.01ms) -> handler(12.3ms)"
    "SQL query plan: seq-scan on users (cost=0.00..431.00 rows=12000 width=128)"
    "cache MISS key=user:profile:e82fa9 ttl=300s backend=redis-cluster-2"
    "serializing response: 247 fields, 3 nested objects, estimated 4.2KB"
    "gc pause: 1.2ms (young gen), heap=234MB/512MB"
    "keepalive: reusing connection 0x7fa3b2c0 age=12s idle=0.3s"
    "rate limiter: bucket=api:10.0.3.42 tokens=847/1000 refill=100/s"
    "response compression: gzip ratio=0.31 saved=3.1KB"
    "audit log: action=read resource=users actor=svc:gateway request_id=req-7fa3b2c0"
    "metrics flush: 47 counters, 12 histograms, 3 gauges -> statsd://localhost:8125"
    "session: extending TTL for sid=a8f2e1 remaining=1740s -> 3600s"
)

request_id() {
    printf "req-%04x%04x" $((RANDOM)) $((RANDOM))
}

i=0
while true; do
    method=${METHODS[$((RANDOM % ${#METHODS[@]}))]}
    path=${PATHS[$((RANDOM % ${#PATHS[@]}))]}
    status=${STATUSES[$((RANDOM % ${#STATUSES[@]}))]}
    rid=$(request_id)
    latency=$((RANDOM % 500 + 1))

    # stdout: access log (the useful stuff)
    echo "$(date -u +%Y-%m-%dT%H:%M:%SZ) ${method} ${path} ${status} ${latency}ms ${rid}"

    # stderr: actual errors only
    if ((status >= 500)); then
        echo "[ERROR] ${rid} ${method} ${path} -> ${status}: internal server error" >&2
    fi

    # stdpoop (fd 3, falls back to stdout if fd 3 isn't open): trace noise
    for _ in $(seq $((RANDOM % 5 + 2))); do
        trace=${TRACE_MSGS[$((RANDOM % ${#TRACE_MSGS[@]}))]}
        if { true >&3; } 2>/dev/null; then
            echo "[TRACE] ${rid} ${trace}" >&3
        else
            echo "[TRACE] ${rid} ${trace}"
        fi
    done

    ((i++))
    if ((i % 100 == 0)); then
        if { true >&3; } 2>/dev/null; then
            echo "[TRACE] checkpoint: ${i} requests served, heap=234MB, goroutines=147" >&3
        else
            echo "[TRACE] checkpoint: ${i} requests served, heap=234MB, goroutines=147"
        fi
    fi

    sleep 0.05
done
