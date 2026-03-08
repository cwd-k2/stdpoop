# Contributing

## Prerequisites

- **Docker** (Docker Desktop or Docker Engine)
- **make**

That's it. All building, testing, and linting happen inside containers. No local Rust installation needed.

## Development

```sh
# Build the production image
make docker-build

# Run all checks (fmt, clippy, test) in Docker
make docker-check

# Run unit + integration tests
make docker-test

# Run the full test suite
make docker-test-all

# Run throughput benchmarks
make docker-bench

# Run stress tests (rotation + SIGHUP reload)
make docker-stress

# Run the noisy-server demo
make demo

# Enter a development shell (Rust toolchain, source mounted)
make dev
```

### devcontainer

If you use VS Code or Cursor, open the project and select **"Reopen in Container"**. The devcontainer provides:

- Rust 1.93 with rust-analyzer, clippy, rustfmt
- Spool volume at `/var/spool/stdpoop`
- Cargo registry cache (persistent across rebuilds)

### Direct cargo usage (inside container)

If you're inside the dev container or `make dev` shell:

```sh
cargo build --release --all
cargo test --all
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
```

## Project Structure

```
stdpoop/
├── Cargo.toml              # Workspace root
├── Dockerfile              # Multi-stage: build → slim runtime
├── docker-compose.yml      # Runtime, tools, dev services
├── Makefile                # All common tasks
├── SPEC.md                 # Technical specification
├── stdpoop-core/           # Shared library: tags, routing, redaction, spool
├── poopd/                  # Ingester daemon: stdin/FIFO → zstd spool
├── poopcat/                # Viewer: zstd spool → stdout
├── stdpoopctl/             # Management CLI: summarize, stink, compact, ship
├── libstdpoop/             # C preload library (LD_PRELOAD)
├── sdk/                    # Language SDKs (Python, Go)
├── dist/                   # systemd units, tmpfiles, sysusers, packaging
├── tests/                  # Benchmark and stress test scripts
├── examples/               # Usage examples
├── domain/                 # Domain knowledge research documents
├── .devcontainer/          # VS Code / Cursor dev container
└── .github/workflows/      # CI
```

## CI

GitHub Actions runs on every push and PR:

1. `cargo fmt --check`
2. `cargo clippy -- -D warnings`
3. `cargo test`
4. `cargo build --release`
5. Docker image build + smoke test

## Commit Style

- Short imperative subject line
- Body explains "why", not "what"
- Co-author tag for AI-assisted commits
