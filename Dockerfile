# syntax=docker/dockerfile:1

# ---- Build stage: Dioxus fullstack (server binary + WASM client) ----
# trixie: the prebuilt dx binary requires glibc >= 2.38
FROM rust:1-trixie AS builder

RUN rustup target add wasm32-unknown-unknown

# Prebuilt Dioxus CLI (matches local dx 0.7.3)
ADD https://github.com/DioxusLabs/dioxus/releases/download/v0.7.3/dx-x86_64-unknown-linux-gnu.tar.gz /tmp/dx.tar.gz
RUN tar -xzf /tmp/dx.tar.gz -C /tmp \
    && find /tmp -maxdepth 3 -name dx -type f -exec install -m 0755 {} /usr/local/bin/dx \; \
    && dx --version

WORKDIR /build
COPY . .
RUN dx build --release

# ---- Runtime stage ----
FROM debian:trixie-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
# dx output: server binary + public/ (WASM client assets)
COPY --from=builder /build/target/dx/skbot/release/web/ ./
# db::init() runs migrations from ./migrations at startup
COPY migrations/ ./migrations/

ENV IP=0.0.0.0 PORT=8080
EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s \
    CMD curl -fsS http://127.0.0.1:8080/ || exit 1

CMD ["./skbot"]
