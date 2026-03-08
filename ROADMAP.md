# Roadmap

stdpoop is built in phases. Each phase is independently useful — you can stop at any point and still have a working system.

The metaphor is composting. Phase 1 collects the waste. Phase 2 sorts it. Phase 3 turns it into something useful. Phase 4 ships the fertilizer.

---

## Phase 1: Collect (current)

*"It flows, it compresses, you can read it back. That's a start."*

The minimum viable poop: a pipe-based ingester that compresses stdin into zstd spool files, and a viewer to read them back.

- [x] `poopd`: stdin → zstd → spool with size/time rotation
- [x] `poopcat`: decompress and display spool files
- [ ] Basic integration tests
- [ ] `cargo install` support

**Usage pattern**: `your_app 2> >(poopd)`

**What you get**: Your verbose logs are no longer vanishing into `/dev/null` or filling up your disk as plaintext. They're compressed ~10x and organized by time.

---

## Phase 2: Sort

*"Not all poop is created equal."*

Add structure to the stream. Tag messages with metadata, route them by rules, reject what you don't need.

- [ ] Meta tag parser: `#[svc=api,req=abc,lv=trace] payload`
- [ ] Auto-injection of `host`, `pid`, `ts` when tags are absent
- [ ] Rule engine: match tags → `drop` / `keep` / `tee(stdout|stderr|syslog)`
- [ ] O_NONBLOCK ring buffer (16MB) for non-blocking writes
- [ ] Config file: `/etc/stdpoop/poopd.toml`
- [ ] Hot-reload on SIGHUP
- [ ] `poopcat` filters: by tag, time range, PID
- [ ] Preload library (`libstdpoop`) for transparent stderr interception
  - Linux: `LD_PRELOAD`
  - macOS: `DYLD_INSERT_LIBRARIES`

**What you get**: Fine-grained control. Drop trace logs in production, keep them in dev. Filter by service, request ID, or severity. All without changing your application code.

---

## Phase 3: Compost

*"Turn waste into insight."*

Analyze the spool. Find patterns. Raise alarms when things smell worse than usual.

- [ ] Batch summarizer
  - Count-Min Sketch for frequent message extraction
  - MinHash for similar message clustering
  - Top-K summary output as JSON
- [ ] Stink Score: `rate x novelty_ratio x error_word_weight`
  - Threshold-based alerts → Webhook / Slack
  - "Your CI smells worse than yesterday" notifications
- [ ] `stdpoopctl summarize` command
- [ ] PII redaction: regex-based mask rules (`pattern → [REDACTED]`)

**What you get**: Your spool isn't just an archive — it's a signal. Stink Score tells you when something is rotting faster than usual, without you having to read a single line of logs.

---

## Phase 4: Fertilize

*"Export the good stuff."*

Ship processed data to external systems. Provide SDKs for native integration.

- [ ] Shipper: S3, Kafka, syslog export
- [ ] Dictionary-trained zstd compression for even better ratios
- [ ] Spool compaction and aging (`max_age = "3d"`)
- [ ] Language SDKs with tag API
  - Rust (native)
  - C (FFI)
  - Go
  - Python
- [ ] `stdpoopctl ship` / `stdpoopctl compact` commands

**What you get**: stdpoop becomes a full pipeline. Collect, sort, analyze, export. From raw noise to structured data, all through the medium of poop.

---

## Non-Goals

Things stdpoop intentionally does not do:

- **Replace your log aggregator.** Datadog, Loki, ELK exist. stdpoop handles the tier below — the stuff too verbose for your aggregator but too useful to throw away.
- **Real-time streaming.** stdpoop is batch-first. If you need sub-second log tailing, use stderr.
- **Be a database.** Spool files are append-only, time-partitioned, and meant to be ephemeral. Query them with `poopcat`, not SQL.
