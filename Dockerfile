# syntax=docker/dockerfile:1.7
#
# ATV Optimizer as a web app: the desktop app's interface, served to your
# browser, driving the desktop app's real Rust command layer
# (v2/crates/web-server). See docs/DOCKER.md.
#
#   docker compose up -d        then open http://<host>:<ATVOPT_PORT>
#
# Builds for linux/amd64 and linux/arm64.

ARG BASE_IMAGE=ubuntu:24.04
ARG NODE_IMAGE=node:22-bookworm-slim

# --- 1. The interface, built in web mode ------------------------------------
FROM ${NODE_IMAGE} AS ui
WORKDIR /src/v2
COPY v2/package.json v2/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY v2/ ./
RUN VITE_WEB=1 npm run build

# --- 2. The server -------------------------------------------------------------
FROM ${BASE_IMAGE} AS server
ENV DEBIAN_FRONTEND=noninteractive \
    RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:$PATH
# The tauri crate's build script links GTK and WebKitGTK even for a windowless build.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl build-essential pkg-config \
      libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev \
 && rm -rf /var/lib/apt/lists/* \
 && curl -fsSL -o /tmp/rustup-init \
      "https://static.rust-lang.org/rustup/dist/$(uname -m)-unknown-linux-gnu/rustup-init" \
 && chmod +x /tmp/rustup-init \
 && /tmp/rustup-init -y --profile minimal --default-toolchain stable --no-modify-path \
 && rm /tmp/rustup-init \
 && cargo --version
WORKDIR /src/v2
COPY v2/ ./
# The desktop crate embeds the built interface at compile time.
COPY --from=ui /src/v2/build ./build
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/v2/target \
    cargo build --release --locked -p web-server \
 && cp target/release/atv-optimizer-web /usr/local/bin/

# --- 3. Runtime -------------------------------------------------------------------
FROM ${BASE_IMAGE}
ENV DEBIAN_FRONTEND=noninteractive
# libgtk-3-0t64: linked by the tauri crate; no window is ever opened.
# adb: the "Google platform-tools" engine in Settings › ADB (the default
#      built-in engine needs no binary).
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates libgtk-3-0t64 adb tini \
 && rm -rf /var/lib/apt/lists/*

COPY --from=server /usr/local/bin/atv-optimizer-web /usr/local/bin/atv-optimizer-web
# Some builds (arm64) keep WebKitGTK as a load-time dependency even though it
# is never used; install it only then. Then fail the build, not the container,
# if any shared library is still missing.
RUN if ldd /usr/local/bin/atv-optimizer-web | grep -q 'libwebkit2gtk-4.1.so.0 => not found'; then \
      apt-get update \
      && apt-get install -y --no-install-recommends libwebkit2gtk-4.1-0 \
      && rm -rf /var/lib/apt/lists/*; \
    fi \
 && if ldd /usr/local/bin/atv-optimizer-web | grep 'not found'; then exit 1; fi
COPY --from=ui /src/v2/build /app/ui

# This image's own version (web-vX.Y.Z tags, see docs/DOCKER.md). The app's
# version, shown in the UI, comes from the upstream source.
ARG ATVOPT_IMAGE_VERSION=dev
ENV ATVOPT_IMAGE_VERSION=${ATVOPT_IMAGE_VERSION} \
    HOME=/data \
    XDG_DATA_HOME=/data \
    ATVOPT_UI_DIR=/app/ui \
    ATVOPT_HOST=0.0.0.0 \
    ATVOPT_PORT=8080 \
    ATV_OPTIMIZER_ADB=/usr/bin/adb \
    # Own adb server port: with host networking, the default 5037 would reuse
    # an adb server already running on the host, with the host's key.
    ANDROID_ADB_SERVER_PORT=5038 \
    RUST_LOG=info

# App data (snapshots, keys, logs) in /data/ATVOptimizer; apks/, uploads/ and
# downloads/ beside it.
VOLUME ["/data"]
EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=20s \
  CMD bash -c ': > /dev/tcp/127.0.0.1/${ATVOPT_PORT}' 2>/dev/null || exit 1

ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["atv-optimizer-web"]
