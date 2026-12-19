# syntax=docker/dockerfile:1
FROM rust:slim-bookworm@sha256:e7e97f5b70b6b2ddad4aa07a235d2cf56863618ea254483aebf9e93fbac6f3bc AS builder

WORKDIR /app

# Install system build dependencies required by tonic-build and prost
RUN apt-get update && apt-get install -y --no-install-recommends \
    protobuf-compiler \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

# Copy manifests and source files
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

# Build release binaries for all workspace members using BuildKit cache mounts,
# then copy compiled binaries to /app/bin so they persist after the cache-mounted
# /app/target directory is unmounted.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/app/target \
    cargo build --release --bins && \
    mkdir -p /app/bin && \
    cp /app/target/release/shardspan-director \
       /app/target/release/shardspan-node \
       /app/target/release/shardspan-village-node \
       /app/target/release/shardspan-asteroid-node \
       /app/target/release/shardspan-gateway \
       /app/target/release/shardspan-loadtest \
       /app/target/release/shardspan-replay \
       /app/bin/

# Runtime stage
FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS runtime

# Refresh Debian security patches (CVE-2026-150246, 2026-12-19)
RUN apt-get update && apt-get dist-upgrade -y --no-install-recommends && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd -g 10001 mmo \
    && useradd -u 10001 -g 10001 -s /usr/sbin/nologin -M mmo

WORKDIR /app
RUN chown 10001:10001 /app

# Copy compiled binaries from builder stage
COPY --from=builder /app/bin/shardspan-director /usr/local/bin/shardspan-director
COPY --from=builder /app/bin/shardspan-node /usr/local/bin/shardspan-node
COPY --from=builder /app/bin/shardspan-village-node /usr/local/bin/shardspan-village-node
COPY --from=builder /app/bin/shardspan-asteroid-node /usr/local/bin/shardspan-asteroid-node
COPY --from=builder /app/bin/shardspan-gateway /usr/local/bin/shardspan-gateway
COPY --from=builder /app/bin/shardspan-loadtest /usr/local/bin/shardspan-loadtest
COPY --from=builder /app/bin/shardspan-replay /usr/local/bin/shardspan-replay

# Backwards-compatible symlinks for legacy external manifests
RUN ln -s /usr/local/bin/shardspan-director /usr/local/bin/mmo-director && \
    ln -s /usr/local/bin/shardspan-node /usr/local/bin/mmo-node && \
    ln -s /usr/local/bin/shardspan-village-node /usr/local/bin/mmo-village-node && \
    ln -s /usr/local/bin/shardspan-asteroid-node /usr/local/bin/mmo-asteroid-node && \
    ln -s /usr/local/bin/shardspan-gateway /usr/local/bin/mmo-gateway && \
    ln -s /usr/local/bin/shardspan-loadtest /usr/local/bin/mmo-loadtest && \
    ln -s /usr/local/bin/shardspan-replay /usr/local/bin/mmo-replay

USER 10001:10001

EXPOSE 50051 50052 8080 9091 4433/udp

CMD ["shardspan-director"]
