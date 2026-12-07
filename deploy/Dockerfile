# Genesis X control plane (API + embedded web panel) and the gx-node binary.
# Published as ghcr.io/pixelzx0/genesis-x. Build locally with:
#   docker build -f deploy/Dockerfile -t ghcr.io/pixelzx0/genesis-x .

FROM node:22-bookworm-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web ./
RUN npm run build

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY migrations ./migrations
COPY --from=web /web/dist ./web/dist
RUN cargo build --release --locked -p gx-server -p gx-node

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates docker.io \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/gx-server /src/target/release/gx-node /usr/local/bin/
ENV GX_BIND=0.0.0.0:8080 GX_DATA_DIR=/data
LABEL org.opencontainers.image.source="https://github.com/PIXELZX0/genesis-x" \
      org.opencontainers.image.description="Genesis X control plane (gx-server) and node daemon (gx-node)"
VOLUME /data
EXPOSE 8080
CMD ["gx-server"]
