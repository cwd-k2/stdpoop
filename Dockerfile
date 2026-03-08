# ---- build ----
FROM rust:1.93-slim-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    && rm -rf /var/lib/apt/lists/* \
    && rustup component add clippy rustfmt

WORKDIR /src

# Cache dependency download
COPY Cargo.toml Cargo.lock ./
COPY stdpoop-core/Cargo.toml stdpoop-core/Cargo.toml
COPY poopd/Cargo.toml poopd/Cargo.toml
COPY poopcat/Cargo.toml poopcat/Cargo.toml
COPY stdpoopctl/Cargo.toml stdpoopctl/Cargo.toml
RUN mkdir -p stdpoop-core/src poopd/src poopcat/src stdpoopctl/src \
    && echo '' > stdpoop-core/src/lib.rs \
    && echo 'fn main(){}' > poopd/src/main.rs \
    && echo 'fn main(){}' > poopcat/src/main.rs \
    && echo 'fn main(){}' > stdpoopctl/src/main.rs \
    && cargo fetch

# Build real source
COPY stdpoop-core/src stdpoop-core/src
COPY poopd/src poopd/src
COPY poopd/tests poopd/tests
COPY poopcat/src poopcat/src
COPY stdpoopctl/src stdpoopctl/src
RUN cargo build --release

# ---- runtime ----
FROM debian:bookworm-slim

RUN mkdir -p /var/spool/stdpoop /etc/stdpoop

COPY --from=builder /src/target/release/poopd /usr/local/bin/
COPY --from=builder /src/target/release/poopcat /usr/local/bin/
COPY --from=builder /src/target/release/stdpoopctl /usr/local/bin/

ENTRYPOINT ["poopd"]
