# /dev/stdpoop Specification (Draft 1)

## Overview

stdpoop is the **third standard stream** — a sink for output that is neither result (stdout) nor immediate alert (stderr), but detailed noise suitable for deferred processing.

| Stream   | Role                | Consumer        |
|----------|---------------------|-----------------|
| stdout   | Results / output    | User / pipeline |
| stderr   | Immediate alerts    | Operator        |
| stdpoop  | Noise / debug trace | Post-processor  |

## Architecture

```
writer ──► poopd ──► spool (zstd)
                         │
              ┌──────────┼──────────┐
              ▼          ▼          ▼
          poopcat    summarizer   shipper
         (viewer)   (Phase 3)   (Phase 4)
```

## Components

### poopd — Ingest Daemon

Receives data and writes zstd-compressed spool files with automatic rotation.

- **Input**: stdin (Phase 1), Unix domain socket (Phase 2)
- **Output**: Spool files (`*.poop.zst`)
- **Compression**: zstd level 6 (default), dictionary learning optional (`/etc/stdpoop/dict.zstd`)
- **Buffer**: Internal 16MB ring buffer + spill to spool (Phase 2)
- **Non-blocking**: O_NONBLOCK support (Phase 2)

### poopcat — Spool Viewer

Decompresses and displays spool files with filtering capabilities.

- **Input**: `.poop.zst` file path or spool directory
- **Filters**: tag, time range, pid (Phase 2+)

### libstdpoop — Preload Library (Phase 2)

Intercepts `write(2)` / `fwrite(3)` to tee stderr to poopd.

- **Linux**: `LD_PRELOAD=libstdpoop.so`
- **macOS**: `DYLD_INSERT_LIBRARIES=libstdpoop.dylib`
- **Activation**: `STDPOOP=on|off|tee|sample:0.1`

### stdpoopctl — Management CLI (Phase 3+)

Subcommands: `ingest`, `compact`, `summarize`, `ship`

## Spool Format

### Directory Layout

```
{spool_root}/YYYY/MM/DD/HH/{host}.{pid}.{timestamp_ms}.poop.zst
```

- Default spool root: `/var/spool/stdpoop`
- Permissions: `0600` recommended
- Rotation trigger: 100 MB uncompressed **or** 5 minutes elapsed

### Meta Tags (Phase 2)

Line-level metadata via inline prefix:

```
#[svc=api,req=abc123,lv=trace] actual payload here
```

Auto-injected fields (when not specified): `host`, `pid`, `ts`

## Routing (Phase 2)

Rule engine with actions: `drop`, `keep`, `tee(stdout|stderr|syslog|kafka|s3)`

Example:

```toml
[[route.rules]]
match = "env=prod,lv=trace"
action = "drop"
```

## Alert — Stink Score (Phase 3)

```
stink_score = rate × novelty_ratio × error_word_weight
```

When `stink_score` exceeds threshold → Webhook / Slack notification.

## Summarization (Phase 3)

Batch processing by `poopd`:
1. **Frequency**: Count-Min Sketch for frequent message extraction
2. **Similarity**: MinHash for clustering similar messages
3. **Output**: Top-K summary as JSON

## Configuration

`/etc/stdpoop/poopd.toml`

```toml
[spool]
dir = "/var/spool/stdpoop"
max_age = "3d"

[compress]
level = 6
dict = "/etc/stdpoop/dict.zstd"  # optional

[route]
rules = [
  { match = "env=prod,lv=trace", action = "drop" },
]

[alert]
stink_threshold = 80
webhook = "https://hooks.slack.example.com/..."
```

## Runtime Control

- **Environment variable**: `STDPOOP=off|on|tee|sample:0.1`
- **Config reload**: `SIGHUP` to `poopd`

## Security

- Direct spool access: root / ops only
- PII redaction: regex-based mask rules (`pattern → [REDACTED]`)

## Phased Roadmap

### Phase 1 — Pipe & Store (current)

1. `poopd`: stdin → zstd spool with time/size rotation
2. `poopcat`: decompress + display spool files
3. Usage: `your_app 2> >(poopd)`

### Phase 2 — Tags & Routing

4. Meta tag `#[k=v,...]` parsing + auto-injection (host/pid/ts)
5. Rule engine (drop/keep/tee) + O_NONBLOCK ring buffer
6. Config hot-reload (SIGHUP)
7. Preload library (libstdpoop)

### Phase 3 — Summarize & Alert

8. Batch summary: Count-Min Sketch + MinHash → JSON
9. Stink score computation → Slack/Webhook alert

### Phase 4 — Ship & SDK

10. Shipper: S3 / Kafka export, dictionary-trained zstd
11. Language SDKs (C/Rust/Go/Python) with tag API
