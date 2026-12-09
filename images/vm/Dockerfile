# Genesis X VM images: what every VM runs. Two variants from one file:
#
#   docker build -f images/vm/Dockerfile --target server  -t ghcr.io/pixelzx0/genesis-x-vm:server  .
#   docker build -f images/vm/Dockerfile --target desktop -t ghcr.io/pixelzx0/genesis-x-vm:desktop .
#
# server:  shell, dev tools and Chromium running headless (no display). Supports the
#          bash, file and browser tools.
# desktop: server + an X desktop (Xvfb + Xfce), x11vnc and xdotool. Adds the computer
#          tool and the panel's live Desktop view; Chromium runs visibly on the desktop.
#
# Both boot systemd as PID 1 and run gx-vm as gx-vm.service when the container has
# CAP_SYS_ADMIN: the docker provider adds it to images labelled io.genesis-x.systemd=1,
# and gx-init drops it again before systemd starts. Agents manage services with
# `sudo systemctl`; gx-vm's logs are in `journalctl -u gx-vm`, not `docker logs`.
# Without the capability they fall back to gx-vm under tini.

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked -p gx-vm

FROM debian:bookworm-slim AS server
ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
RUN apt-get update && apt-get install -y --no-install-recommends \
        bash ca-certificates curl wget git openssh-client jq less nano procps \
        build-essential python3 python3-pip python3-venv nodejs npm unzip zip \
        chromium fonts-liberation fonts-noto-cjk fonts-noto-color-emoji tini sudo \
        systemd systemd-sysv dbus \
    && rm -rf /var/lib/apt/lists/*
RUN useradd -m -s /bin/bash agent && echo 'agent ALL=(ALL) NOPASSWD:ALL' > /etc/sudoers.d/agent
COPY --from=build /src/target/release/gx-vm /usr/local/bin/gx-vm
COPY --chmod=755 images/vm/gx-init /usr/local/bin/gx-init
COPY images/vm/gx-vm.service /etc/systemd/system/gx-vm.service
# A container has no consoles, udev or kernel filesystems of its own to manage.
RUN systemctl enable gx-vm.service \
    && systemctl mask getty.target console-getty.service systemd-firstboot.service \
        systemd-udevd.service systemd-modules-load.service systemd-remount-fs.service \
        sys-kernel-config.mount sys-kernel-debug.mount sys-kernel-tracing.mount \
        dev-hugepages.mount sys-fs-fuse-connections.mount \
    && : > /etc/machine-id
# No DISPLAY: gx-vm starts Chromium with --headless=new. Chromium's own sandbox needs
# user namespaces that containers usually lack; the VM is the isolation boundary.
ENV GX_VM_LISTEN=0.0.0.0:7070 GX_CHROMIUM_NO_SANDBOX=1 HOME=/home/agent
LABEL org.opencontainers.image.source="https://github.com/PIXELZX0/genesis-x" \
      org.opencontainers.image.description="Genesis X VM image (server: headless browser)" \
      io.genesis-x.systemd="1"
WORKDIR /home/agent
EXPOSE 7070
STOPSIGNAL SIGRTMIN+3
# Starts as root to boot systemd; gx-vm itself always runs as agent.
ENTRYPOINT ["/usr/local/bin/gx-init"]
CMD ["/usr/local/bin/gx-vm"]

FROM server AS desktop
RUN apt-get update && apt-get install -y --no-install-recommends \
        xvfb x11-utils x11vnc xdotool imagemagick xfce4 xfce4-terminal dbus-x11 x11-xserver-utils \
    && rm -rf /var/lib/apt/lists/*
COPY images/vm/desktop-entrypoint.sh /usr/local/bin/desktop-entrypoint.sh
RUN chmod +x /usr/local/bin/desktop-entrypoint.sh
ENV DISPLAY=:1 GX_VNC_PORT=5900
LABEL org.opencontainers.image.description="Genesis X VM image (desktop: Xfce + VNC + browser)"
CMD ["/usr/local/bin/desktop-entrypoint.sh"]
