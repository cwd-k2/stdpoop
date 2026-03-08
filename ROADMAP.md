# Roadmap

stdpoop is built in phases. Each phase is independently useful — you can stop at any point and still have a working system.

The metaphor is composting. Phase 1 collects the waste. Phase 2 sorts it. Phase 2.5 hardens the bin. Phase 3 turns it into something useful. Phase 4 ships the fertilizer.

---

## Phase 1: Collect ✓

*"It flows, it compresses, you can read it back. That's a start."*

The minimum viable poop: a pipe-based ingester that compresses stdin into zstd spool files, and a viewer to read them back.

- [x] `poopd`: stdin → zstd → spool with size/time rotation
- [x] `poopcat`: decompress and display spool files
- [x] Docker-based build and development environment
- [x] Example scripts (noisy-server, build-compost, poop-tee, stink-check)

**Usage pattern**: `your_app 2> >(poopd)`

---

## Phase 2: Sort ✓

*"Not all poop is created equal."*

Add structure to the stream. Tag messages with metadata, route them by rules, reject what you don't need.

- [x] `stdpoop-core` shared library: tags, routing, config, redaction, spool layout
- [x] Meta tag parser: `#[svc=api,req=abc,lv=trace] payload`
- [x] Auto-injection of `host`, `pid`, `ts` when tags are absent
- [x] Rule engine: match tags → `drop` / `keep` / `tee(stdout|stderr)`
- [x] Config file: `/etc/stdpoop/poopd.toml`
- [x] `poopcat` filters: by tag, time range, PID
- [x] PII redaction: regex-based mask rules (`pattern → [REDACTED]`)
- [x] `/dev/stdpoop` support via named FIFO (`poopd --device /dev/stdpoop`)

**What you get**: Fine-grained control. Drop trace logs in production, keep them in dev. Filter by service, request ID, or severity. Write directly to `/dev/stdpoop` from any process.

---

## Phase 2.5: Harden ✓

*"A cracked bin composts nothing."*

Fix data-loss bugs and robustness gaps discovered through domain research before building further.

### Critical (data integrity)

- [x] **SIGTERM graceful shutdown**: trap SIGTERM → set shutdown flag → `finish()` zstd frame before exit. Second SIGTERM / SIGKILL for processes blocked on read (standard systemd `TimeoutStopSec` pattern).
- [x] **SIGHUP config reload — actually apply**: rebuilds `Router` and `Redactor` from the new config, re-applies CLI overrides.
- [x] **Tag value escaping**: backslash-escape for `,`, `]`, `\` in tag values. Both parser (`find_closing_bracket`, `split_unescaped`) and serializer (`escape_value`) updated.

### Important (robustness)

- [x] **ENOSPC awareness**: `Option<SpoolFile>` design — write/rotation errors degrade to line-dropping with stderr warning, auto-recovery on next successful open.
- [x] **Timestamp precision**: `to_rfc3339_opts(SecondsFormat::Millis, true)` — aligned with spool filename milliseconds.
- [x] **Compression level validation**: `clap::value_parser!(i32).range(1..=22)` — rejected at parse time.

### Quality

- [x] Integration tests: roundtrip, tag injection, zstd frame validity, compression level validation (4 tests in `poopd/tests/`)
- [x] Fix clippy warnings: `if let` chains, derivable `Default` impls
- [x] SIGTERM smoke test in Docker: `make docker-test-sigterm` (signal behaviour is platform-dependent)

### Domain-knowledge hardening

- [x] **Redactor graceful degradation**: invalid regex patterns are skipped with stderr warning instead of failing the entire redactor — partial redaction is safer than none
- [x] **Spool filename collision**: millisecond-precision timestamps collided during fast rotation. Fixed with sequence counter: `{host}.{pid}.{ts_ms}.{seq}.poop.zst`
- [x] **SIGTERM pipe buffer drain**: after shutdown flag, switch input fd to `O_NONBLOCK` and drain remaining kernel pipe buffer before finishing zstd frame
- [x] **SIGPIPE handling**: explicit `SIG_IGN` to prevent daemon crash when tee-to-stdout encounters a broken pipe
- [x] **FIFO permissions**: `0o622` (owner rw, group/other write-only) — matches stderr semantics for multi-user writes
- [x] **SIGHUP dict reload**: CLI `--dict` takes precedence over config file value on reload
- [x] **Tag newline injection**: `\n` and `\r` in tag values are escaped to preserve line-based format integrity

### Testing

- [x] Throughput benchmark: compression level, line size, multi-writer FIFO scaling (`make docker-bench`)
- [x] Stress tests: rotation under load, SIGHUP reload under sustained writes (`make docker-stress`)
- [x] Integration tests: rotation file creation, redaction with invalid patterns (8 tests in `poopd/tests/`)

### Also fixed

- [x] **Spool path double-nesting bug**: `SpoolFile::open` was passing `spool_dir()` result to `spool_path()` which calls `spool_dir()` again, producing doubled paths like `base/YYYY/MM/DD/YYYY/MM/DD/HH/file`. Fixed by passing `spool_base` directly.

---

## Phase 3: Compost ✓

*"Turn waste into insight."*

Analyze the spool. Find patterns. Raise alarms when things smell worse than usual.

### Core (implemented)

- [x] `stdpoopctl summarize`: message frequency analysis with pattern normalization
- [x] `stdpoopctl stink`: Stink Score computation (`volume × error_density × novelty`)
- [x] `stdpoopctl compact`: spool aging and cleanup

### Extensions

- [x] Webhook alert integration: `stdpoopctl stink --alert` sends POST to configured webhook when score exceeds threshold (uses curl; Slack-compatible JSON payload)
- [x] Tag value redaction: `Redactor` now applies to tag values as well as payload (prevents PII leaking in `#[user=alice@corp.com]`)
- [x] MinHash for similar message clustering: `stdpoopctl summarize --cluster` merges similar patterns via LSH
- [x] Count-Min Sketch for frequency at scale: `stdpoopctl summarize --sketch` uses bounded-memory TopK tracker

**What you get**: Your spool isn't just an archive — it's a signal. Stink Score tells you when something is rotting faster than usual, without you having to read a single line of logs.

---

## Phase 4: Fertilize ✓

*"Export the good stuff."*

Ship processed data to external systems. Provide SDKs for native integration.

- [x] Shipper: S3, syslog, command backends (shell-out to `aws`/`logger`/`sh -c`; no heavy dependencies)
- [x] Dictionary-trained zstd compression: `stdpoopctl train-dict` trains from spool data; `poopd --dict` and `poopcat --dict` use it
- [x] `stdpoopctl ship` command: `--backend`, `--delete`, `--dry-run`; config via `[ship]` TOML section
- [x] Preload library (`libstdpoop`): C implementation, `LD_PRELOAD`/`DYLD_INSERT_LIBRARIES`, intercepts `write(2)` on fd 3 to tee into poopd. macOS `__DATA,__interpose` section for dyld compatibility.
- [x] Language SDKs: Python (`sdk/python/stdpoop.py`) and Go (`sdk/go/`) — tag formatter + writer, auto-injection of host/pid/ts, escape support. No FFI needed.

**What you get**: stdpoop becomes a full pipeline. Collect, sort, analyze, export. From raw noise to structured data, all through the medium of poop.

---

## Phase 5: Integrate ✓

*"Plant it in the garden."*

Make stdpoop a proper Linux citizen. `apt install stdpoop` gives you everything. systemd manages it. `/dev/stdpoop` appears. You opt in per-service.

### systemd

- [x] `poopd.service`: main daemon with hardening (NoNewPrivileges, ProtectSystem=strict, ProtectHome)
- [x] `poopd.socket`: `ListenFIFO=/dev/stdpoop` — socket activation creates FIFO before daemon starts, writers never see ENOENT
- [x] `poopd@.service`: per-application template (`poopd@myapp.service` reads from `/run/stdpoop/myapp.fifo`)
- [x] `stdpoop-compact.timer` + `.service`: daily spool cleanup with `RandomizedDelaySec`
- [x] Socket activation in poopd: detects `LISTEN_FDS`/`LISTEN_PID` env vars, uses inherited fd

### System integration

- [x] `tmpfiles.d/stdpoop.conf`: creates `/var/spool/stdpoop`, `/run/stdpoop`, `/etc/stdpoop` on boot
- [x] `sysusers.d/stdpoop.conf`: creates `stdpoop` system user/group
- [x] `/etc/default/stdpoop`: environment overrides via `$POOPD_OPTS`
- [x] `/etc/profile.d/stdpoop.sh`: shell function `stdpoop "message"` for interactive use

### Packaging

- [x] `cargo-deb` metadata: single `.deb` bundles all binaries, systemd units, tmpfiles, sysusers, and shell integration
- [x] Debian maintainer scripts: `postinst` (user creation, directory setup, default config), `prerm` (service stop)
- [x] `stdpoopctl completions`: generates bash/zsh/fish completions via `clap_complete`

**What you get**: `apt install stdpoop && systemctl enable --now poopd.socket` — that's it. `/dev/stdpoop` appears, any process can write to it, spool gets cleaned up automatically. Using it is a choice, not a mandate.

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
- **Ring buffer / non-blocking I/O.** SPEC.md mentions these as Phase 2 concepts; deferred indefinitely. The synchronous, line-buffered model is correct for the current throughput target.
