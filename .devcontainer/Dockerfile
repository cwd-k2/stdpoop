FROM rust:1.93-slim-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends \
    git \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add clippy rustfmt rust-analyzer

RUN mkdir -p /var/spool/stdpoop

WORKDIR /workspace
