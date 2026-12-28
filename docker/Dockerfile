# ============================================================
# Picsou — Docker image (frontend + Rust backend, one process)
# Build context: project root (..)
# ============================================================

# ---------- Stage 1: Build frontend ----------
FROM oven/bun:1.5-alpine@sha256:7e147893b5d516a55e86dddb9e2613c9ff255533f43d88ae870f5fc86e897645 AS frontend-build

WORKDIR /build/frontend

COPY frontend/package.json frontend/bun.lock ./
RUN bun install --frozen-lockfile

# Declared after the install: a new version must not invalidate the dependency layer.
ARG APP_VERSION=dev
ENV VITE_APP_VERSION=$APP_VERSION

COPY frontend/ .
RUN bun run build

# ---------- Stage 2: Build backend ----------
# The runtime stage's Debian release, so glibc matches.
FROM rust:1.100-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS backend-build

WORKDIR /build/backend-rs

# The dependencies compile in their own layer, from the manifests and empty stand-ins for the
# sources: a source change then rebuilds the picsou crate alone. `cargo clean` drops what the
# stand-ins built: cargo keeps it when the real sources are older, and ships an empty binary.
# The layer fails if the binary survives.
COPY backend-rs/Cargo.toml backend-rs/Cargo.lock ./
COPY backend-rs/macros/ macros/
# The sql! macro compiles this one file of the backend.
COPY backend-rs/src/db/sqlite/dialect.rs src/db/sqlite/dialect.rs
RUN echo 'fn main() {}' > src/main.rs \
    && touch src/lib.rs \
    && cargo build --release --locked --bin picsou \
    && cargo clean --release --package picsou \
    && [ ! -e "target/release/picsou" ] \
    && rm -r src

# Only the binary stays in the layer: a build that exports its cache uploads it each time.
COPY backend-rs/ .
RUN cargo build --release --locked --bin picsou \
    && cp "target/release/picsou" /picsou \
    && rm -r target

# ---------- Stage 3: Runtime ----------
# One non-root process: the Rust backend serves the SPA and the API on 8080 and is PID 1.
# A shell and coreutils stay: Compose's data-permissions service runs chown in this image.
FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c

RUN groupadd --gid 1000 picsou \
    && useradd --uid 1000 --gid 1000 --home-dir /app --no-create-home --shell /usr/sbin/nologin picsou \
    && mkdir -p /data \
    && chown picsou:picsou /data

ARG APP_VERSION=dev
ENV APP_VERSION=$APP_VERSION

# Copy built frontend; the backend serves it from SPA_LOCATION
COPY --from=frontend-build /build/frontend/dist /app/spa
ENV SPA_LOCATION=/app/spa

# The app generates and persists its secrets here on first start (SecretBootstrap).
# A folder, not a secret.
ENV PICSOU_SECRETS_DIR=/data/.secrets

# Sync at startup stays off unless the operator turns it on.
ENV APP_STARTUP_SYNC_ENABLED=false

# Copy built backend; `picsou migrate|verify` is the release migration check.
COPY --from=backend-build /picsou /usr/local/bin/picsou

WORKDIR /app
USER 1000:1000
EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=3s --start-period=15s --retries=3 \
    CMD ["/usr/local/bin/picsou", "healthcheck"]

ENTRYPOINT ["picsou"]
