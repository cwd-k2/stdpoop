# stdpoop

> stdout is what you want to say.
> stderr is what you need to say.
> stdpoop is what you had to say but nobody wants to hear.

**stdpoop** is the third standard stream — a dedicated sink for the output that is neither result nor alarm, but the endless, verbose, nobody-asked-for-it noise that every system produces.

You know the kind: trace-level logs at 10,000 lines/sec, debug dumps that scroll faster than you can read, dependency warnings you've seen a thousand times. Too detailed to watch, too valuable to discard.

stdpoop gives it a proper home. Compress it, forget about it, come back later when you actually need it.

## The Idea

Unix gave us two streams and called it a day:

| fd | Stream | Purpose |
|----|--------|---------|
| 0  | stdin  | Input |
| 1  | stdout | Results — what the program produces |
| 2  | stderr | Alerts — what went wrong right now |
| 3  | **stdpoop** | Noise — what happened in excruciating detail |

stderr was never meant to carry 50MB of trace logs. stdout was definitely not the place. So where does it go? `/dev/null`? That's throwing away fertilizer.

stdpoop collects the noise, compresses it with zstd, and spools it for later processing. Think of it as composting: today's waste becomes tomorrow's insight.

## Quick Start

Development and execution are **Docker-based**. No local Rust toolchain required.

```sh
# Build the image
make docker-build

# Pipe something in, read it back
echo "your noisy logs here" | docker run --rm -i -v poop-spool:/var/spool/stdpoop stdpoop
docker run --rm -v poop-spool:/var/spool/stdpoop --entrypoint sh stdpoop \
  -c 'poopcat $(find /var/spool/stdpoop -name "*.zst" | head -1)'

# Or use docker compose
echo "more noise" | docker compose run --rm poopd

# Run the demo: a fake noisy server
make demo
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for full development setup.

## Components

### poopd — The Ingester

Reads stdin, compresses with zstd, writes to spool files with automatic rotation.

```
stdin ──► zstd ──► /var/spool/stdpoop/YYYY/MM/DD/HH/{host}.{pid}.{ts}.{seq}.poop.zst
```

Options:
- `--spool <path>` — Spool root directory (default: `/var/spool/stdpoop`)
- `--level <1-22>` — Zstd compression level (default: 6)
- `--rotate-mb <n>` — Rotate after N MB uncompressed (default: 100)
- `--rotate-sec <n>` — Rotate after N seconds (default: 300)
- `--tags` — Enable meta tag parsing and auto-injection
- `--device <path>` — Create a named FIFO (e.g., `/dev/stdpoop`) and read from it
- `--dict <path>` — Zstd dictionary for improved compression
- `--config <path>` — Config file (default: `/etc/stdpoop/poopd.toml`)

### poopcat — The Viewer

Decompresses and displays spool files. Like `cat`, but for poop.

```sh
# View a specific spool file
poopcat /var/spool/stdpoop/2026/03/08/12/myhost.1234.1709884800000.poop.zst

# List spool files in a directory
poopcat -l /var/spool/stdpoop/2026/03/08/12/

# Filter by tag, time, or PID
poopcat --tag svc=api --since 2026-03-08T12:00:00Z --pid 1234 /var/spool/stdpoop/
```

### stdpoopctl — Management CLI

```sh
# Summarize recent spool contents (top-K frequent messages as JSON)
stdpoopctl summarize --spool /var/spool/stdpoop --minutes 60

# Compute stink score
stdpoopctl stink --spool /var/spool/stdpoop

# Clean up old spool files
stdpoopctl compact --spool /var/spool/stdpoop --max-age 3d
stdpoopctl compact --spool /var/spool/stdpoop --max-age 3d --dry-run
```

### /dev/stdpoop — The Device

The namesake. A FIFO that any process can write to:

```sh
# Start poopd listening on the FIFO
poopd --device /dev/stdpoop --tags

# From anywhere:
echo "debug noise" > /dev/stdpoop
your_app 3>/dev/stdpoop
```

## Why, Though?

Serious answer: the gap between stderr and `/dev/null` is real. In production, you either log everything (and drown in storage costs) or log nothing (and fly blind when things break at 3 AM). stdpoop is the middle ground — cheap storage for verbose output that you only read when you need to.

Also, the name is funny.

## Spool Format

```
/var/spool/stdpoop/
  └── YYYY/
      └── MM/
          └── DD/
              └── HH/
                  ├── myhost.1234.1709884800000.0.poop.zst
                  ├── myhost.1234.1709884801000.1.poop.zst
                  └── myhost.5678.1709884800500.0.poop.zst
```

Each `.poop.zst` file is a zstd-compressed stream of the raw input, rotated by size (100MB) or time (5 min). The `{seq}` counter prevents filename collisions during fast rotation.

## Testing

All tests run in Docker. No local Rust toolchain required.

```sh
make docker-test          # Unit + integration tests (49 tests)
make docker-test-all      # Full test suite (unit, integration, socket, sigterm, deb, workload)
make docker-bench         # Throughput benchmark (compression/line size/writer scaling)
make docker-stress        # Stress tests (rotation + SIGHUP reload under sustained load)
```

## Examples

See [`examples/`](examples/) for usage patterns:

| Script | What it does |
|--------|-------------|
| `noisy-server.sh` | Simulates a web server spewing trace logs. stdout = access log, stderr = errors, fd 3 / stdout = noise for composting. |
| `build-compost.sh` | Wraps any build command. Compiler warnings and dependency noise go to stdpoop. |
| `poop-tee.sh` | Generic wrapper: tees stderr to both terminal and poopd. |
| `stink-check.sh` | Phase 3 prototype: computes a "stink score" from recent spool files. How bad does your system smell? |

## Roadmap

See [ROADMAP.md](ROADMAP.md) for the full plan.

**TL;DR**: Five phases complete — from raw pipe to a hardened, packaged Linux citizen. Collect, sort, harden, compost, fertilize, integrate.

## Origin

Born from [a Mastodon thread](https://social.mikutter.hachune.net/@d_flat_aug7/116186722191222264) where a human asked a robot "what if /dev/stdpoop existed?" and the robot took it way too seriously. See [thread.txt](thread.txt) for the full conversation.

## License

TBD
