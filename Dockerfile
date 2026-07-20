# syntax=docker/dockerfile:1

# Builder stage: compile the Rust MCP server with Tauri Linux dependencies installed.
FROM rust:bookworm AS builder

# Install Tauri v2 Linux build dependencies. Even though the server itself does not
# run a webview inside the container, these are required for deterministic Tauri app
# builds in standalone / autonomous mode.
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    curl \
    file \
    libappindicator3-dev \
    libgtk-3-dev \
    libjavascriptcoregtk-4.1-dev \
    libsoup-3.0-dev \
    libssl-dev \
    libwebkit2gtk-4.1-dev \
    librsvg2-dev \
    patchelf \
    pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /usr/src/tauri-app-verify

# Copy build manifests first to maximize layer caching.
COPY Cargo.toml Cargo.lock ./
COPY src ./src

RUN cargo build --release

# Runtime stage: minimal image running the server as a non-root user.
FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    libssl3 \
    && rm -rf /var/lib/apt/lists/*

# Create a non-root user for the server.
RUN groupadd -r tauri-app-verify && \
    useradd -r -g tauri-app-verify -s /sbin/nologin -d /nonexistent tauri-app-verify

COPY --from=builder /usr/src/tauri-app-verify/target/release/tauri-app-verify /usr/local/bin/tauri-app-verify
COPY docker/entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod +x /usr/local/bin/entrypoint.sh

USER tauri-app-verify

EXPOSE 3000

ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
