# Forge Admin API — multi-stage build.
# syntax=docker/dockerfile:1
FROM rust:bookworm AS build
WORKDIR /app
COPY . .
RUN cargo build --release -p forge-admin-server

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/forge-admin /usr/local/bin/forge-admin
RUN useradd -r -u 10001 forge \
    && mkdir -p /app/data/files \
    && chown -R forge:forge /app
USER forge
WORKDIR /app
ENV FORGE_HTTP_ADDR=0.0.0.0:3020 \
    FORGE_STORAGE_DIR=/app/data/files
EXPOSE 3020
HEALTHCHECK --interval=10s --timeout=3s --retries=6 \
    CMD curl -fsS http://127.0.0.1:3020/ready >/dev/null || exit 1
CMD ["forge-admin"]
