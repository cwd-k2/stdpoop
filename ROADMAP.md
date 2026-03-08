# Roadmap

stdpoop is built in phases. Each phase is independently useful — you can stop at any point and still have a working system.

The metaphor is composting. Phase 1 collects the waste. Phase 2 sorts it. Phase 3 turns it into something useful. Phase 4 ships the fertilizer.

---

## Phase 1: Collect

*"It flows, it compresses, you can read it back. That's a start."*

The minimum viable poop: a pipe-based ingester that compresses stdin into zstd spool files, and a viewer to read them back.

- [x] `poopd`: stdin → zstd → spool with size/time rotation
- [x] `poopcat`: decompress and display spool files
- [x] Docker-based build and development environment
- [x] Example scripts (noisy-server, build-compost, poop-tee, stink-check)

**Usage pattern**: `your_app 2> >(poopd)`

---

## Phase 2: Sort

*"Not all poop is created equal."*

Add structure to the stream. Tag messages with metadata, route them by rules, reject what you don't need.

- [x] `stdpoop-core` shared library: tags, routing, config, redaction, spool layout
- [x] Meta tag parser: `#[svc=api,req=abc,lv=trace] payload`
- [x] Auto-injection of `host`, `pid`, `ts` when tags are absent
- [x] Rule engine: match tags → `drop` / `keep` / `tee(stdout|stderr)`
- [x] Config file: `/etc/stdpoop/poopd.toml`
- [x] Hot-reload on SIGHUP
- [x] `poopcat` filters: by tag, time range, PID
- [x] PII redaction: regex-based mask rules (`pattern → [REDACTED]`)
- [x] `/dev/stdpoop` support via named FIFO (`poopd --device /dev/stdpoop`)
- [ ] Preload library (`libstdpoop`) for transparent stderr interception

**What you get**: Fine-grained control. Drop trace logs in production, keep them in dev. Filter by service, request ID, or severity. Write directly to `/dev/stdpoop` from any process.

---

## Phase 3: Compost

*"Turn waste into insight."*

Analyze the spool. Find patterns. Raise alarms when things smell worse than usual.

- [x] `stdpoopctl summarize`: message frequency analysis with pattern normalization
- [x] `stdpoopctl stink`: Stink Score computation (`volume × error_density × novelty`)
- [x] `stdpoopctl compact`: spool aging and cleanup
- [ ] Webhook / Slack alert integration
- [ ] MinHash for similar message clustering

**What you get**: Your spool isn't just an archive — it's a signal. Stink Score tells you when something is rotting faster than usual, without you having to read a single line of logs.

---

## Phase 4: Fertilize

*"Export the good stuff."*

Ship processed data to external systems. Provide SDKs for native integration.

- [ ] Shipper: S3, Kafka, syslog export
- [ ] Dictionary-trained zstd compression for even better ratios
- [ ] Language SDKs with tag API (Rust, C/FFI, Go, Python)
- [ ] `stdpoopctl ship` command

**What you get**: stdpoop becomes a full pipeline. Collect, sort, analyze, export. From raw noise to structured data, all through the medium of poop.

---

## `/dev/stdpoop` — The Device

The namesake. A character device (or FIFO) at `/dev/stdpoop` that any process can write to.

```sh
# poopd creates and listens on the FIFO
poopd --device /dev/stdpoop

# Any process can write to it
echo "debug noise" > /dev/stdpoop
your_app 3>/dev/stdpoop
```

| Implementation | How | Trade-offs |
|----------------|-----|------------|
| **Named FIFO** (current) | `mkfifo /dev/stdpoop`, poopd reads | Simple; writes up to PIPE_BUF (4KB) are atomic |
| **CUSE** (future) | Character device in userspace | True device semantics; requires `/dev/cuse` |
| **Kernel module** (aspirational) | `misc_register()` | Maximum legitimacy; maximum maintenance burden |

---

## Non-Goals

Things stdpoop intentionally does not do:

- **Replace your log aggregator.** Datadog, Loki, ELK exist. stdpoop handles the tier below — the stuff too verbose for your aggregator but too useful to throw away.
- **Real-time streaming.** stdpoop is batch-first. If you need sub-second log tailing, use stderr.
- **Be a database.** Spool files are append-only, time-partitioned, and meant to be ephemeral. Query them with `poopcat`, not SQL.
