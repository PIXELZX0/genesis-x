# Genesis X VM images: what every VM runs. Two variants from one file:
#
#   docker build -f images/guest/Dockerfile --target server  -t ghcr.io/pixelzx0/genesis-x-guest:server  .
#   docker build -f images/guest/Dockerfile --target desktop -t ghcr.io/pixelzx0/genesis-x-guest:desktop .
#
# server:  shell, dev tools and Chromium running headless (no display). Supports the
#          bash, file and browser tools.
# desktop: server + an X desktop (Xvfb + Xfce), x11vnc and xdotool. Adds the computer
#          tool and the panel's live Desktop view; Chromium runs visibly on the desktop.

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked -p gx-guest

FROM debian:bookworm-slim AS server
ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
RUN apt-get update && apt-get install -y --no-install-recommends \
        bash ca-certificates curl wget git openssh-client jq less nano procps \
        build-essential python3 python3-pip python3-venv nodejs npm unzip zip \
        chromium fonts-liberation fonts-noto-cjk fonts-noto-color-emoji tini sudo \
    && rm -rf /var/lib/apt/lists/*
RUN useradd -m -s /bin/bash agent && echo 'agent ALL=(ALL) NOPASSWD:ALL' > /etc/sudoers.d/agent
COPY --from=build /src/target/release/gx-guest /usr/local/bin/gx-guest
# No DISPLAY: gx-guest starts Chromium with --headless=new. Chromium's own sandbox needs
# user namespaces that containers usually lack; the VM is the isolation boundary.
ENV GX_GUEST_LISTEN=0.0.0.0:7070 GX_CHROMIUM_NO_SANDBOX=1 HOME=/home/agent
LABEL org.opencontainers.image.source="https://github.com/PIXELZX0/genesis-x" \
      org.opencontainers.image.description="Genesis X VM image (server: headless browser)"
USER agent
WORKDIR /home/agent
EXPOSE 7070
ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["/usr/local/bin/gx-guest"]

FROM server AS desktop
USER root
RUN apt-get update && apt-get install -y --no-install-recommends \
        xvfb x11-utils x11vnc xdotool imagemagick xfce4 xfce4-terminal dbus-x11 x11-xserver-utils \
    && rm -rf /var/lib/apt/lists/*
COPY images/guest/desktop-entrypoint.sh /usr/local/bin/desktop-entrypoint.sh
RUN chmod +x /usr/local/bin/desktop-entrypoint.sh
ENV DISPLAY=:1 GX_VNC_PORT=5900
LABEL org.opencontainers.image.description="Genesis X VM image (desktop: Xfce + VNC + browser)"
USER agent
CMD ["/usr/local/bin/desktop-entrypoint.sh"]
