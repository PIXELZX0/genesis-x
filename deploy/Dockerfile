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
# gx-node drives the host's Docker with the docker CLI. Debian's docker.io (20.10) speaks
# API 1.41 only, which Docker 29 and later refuse, so install the current CLI from Docker's
# repository; it settles on an API version the host's daemon supports, old or new.
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && install -m 0755 -d /etc/apt/keyrings \
    && curl -fsSL https://download.docker.com/linux/debian/gpg -o /etc/apt/keyrings/docker.asc \
    && echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/debian bookworm stable" \
        > /etc/apt/sources.list.d/docker.list \
    && apt-get update && apt-get install -y --no-install-recommends docker-ce-cli \
    && apt-get purge -y curl && apt-get autoremove -y && rm -rf /var/lib/apt/lists/* \
    && docker --version
COPY --from=build /src/target/release/gx-server /src/target/release/gx-node /usr/local/bin/
ENV GX_BIND=0.0.0.0:8080 GX_DATA_DIR=/data
LABEL org.opencontainers.image.source="https://github.com/PIXELZX0/genesis-x" \
      org.opencontainers.image.description="Genesis X control plane (gx-server) and node daemon (gx-node)"
VOLUME /data
EXPOSE 8080
CMD ["gx-server"]
