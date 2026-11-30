# Stage 1: Build Svelte 5 Frontend
FROM node:22-bookworm-slim AS frontend
WORKDIR /web
COPY web/package.json ./
RUN npm install
COPY web/ ./
RUN npm run build

# Stage 2: Build Rust Workspace (Hub embeds Svelte dist/ + Agent binary)
FROM rust:bookworm AS builder
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY . .
COPY --from=frontend /web/dist /build/web/dist
RUN cargo build --release --workspace

# Stage 3: Minimal Runtime Image for Cloud Deployment
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates libssl3 curl git && \
    rm -rf /var/lib/apt/lists/*
COPY --from=builder /build/target/release/hub /usr/local/bin/hub
COPY --from=builder /build/target/release/agent /usr/local/bin/agent
WORKDIR /workspace
EXPOSE 8080
CMD ["hub"]
