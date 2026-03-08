# ---- build ----
FROM rust:1.93-slim-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    && rm -rf /var/lib/apt/lists/* \
    && rustup component add clippy rustfmt

WORKDIR /src

# Cache dependency build
COPY Cargo.toml Cargo.lock ./
COPY poopd/Cargo.toml poopd/Cargo.toml
COPY poopcat/Cargo.toml poopcat/Cargo.toml
RUN mkdir -p poopd/src poopcat/src \
    && echo 'fn main(){}' > poopd/src/main.rs \
    && echo 'fn main(){}' > poopcat/src/main.rs \
    && cargo build --release \
    && rm -rf poopd/src poopcat/src

# Build real source
COPY poopd/src poopd/src
COPY poopcat/src poopcat/src
RUN touch poopd/src/main.rs poopcat/src/main.rs \
    && cargo build --release

# ---- runtime ----
FROM debian:bookworm-slim

RUN mkdir -p /var/spool/stdpoop

COPY --from=builder /src/target/release/poopd /usr/local/bin/
COPY --from=builder /src/target/release/poopcat /usr/local/bin/

ENTRYPOINT ["poopd"]
