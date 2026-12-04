# Stage 1: Build Svelte 5 Frontend
FROM node:22-bookworm-slim AS frontend
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

# Stage 2: Build Rust Workspace with BuildKit Registry & Target Cache (Instant incremental builds!)
FROM rust:bookworm AS builder
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev libxkbcommon-dev && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY . .
COPY --from=frontend /web/dist /build/web/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --release --workspace --locked && \
    cp /build/target/release/hub /usr/local/bin/hub && \
    cp /build/target/release/agent /usr/local/bin/agent

# Stage 3: Minimal Runtime Image for Cloud Deployment
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates libssl3 libxkbcommon0 curl git && \
    rm -rf /var/lib/apt/lists/*
COPY --from=builder /usr/local/bin/hub /usr/local/bin/hub
COPY --from=builder /usr/local/bin/agent /usr/local/bin/agent
WORKDIR /workspace
EXPOSE 8080
CMD ["hub"]
