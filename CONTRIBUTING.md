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

# Run the smoke test (build image, pipe data in, read it back)
make docker-test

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
├── poopd/                  # Ingester: stdin → zstd spool
│   └── src/main.rs
├── poopcat/                # Viewer: zstd spool → stdout
│   └── src/main.rs
├── examples/               # Usage examples
│   ├── noisy-server.sh     # Simulated noisy web server
│   ├── build-compost.sh    # Build output composting
│   ├── poop-tee.sh         # stderr tee wrapper
│   └── stink-check.sh      # Stink score prototype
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
