# Genesis X VM images: what every VM runs. Two variants from one file:
#
#   docker build -f images/vm/Dockerfile --target server  -t ghcr.io/pixelzx0/genesis-x-vm:server  .
#   docker build -f images/vm/Dockerfile --target desktop -t ghcr.io/pixelzx0/genesis-x-vm:desktop .
#
# Each comes on Debian 12 (the default) or on Kali Linux with its core and top-10 tools:
#
#   docker build -f images/vm/Dockerfile --target server -t ghcr.io/pixelzx0/genesis-x-vm:kali \
#     --build-arg BASE=kalilinux/kali-rolling --build-arg DISTRO=Kali \
#     --build-arg EXTRA_PACKAGES="kali-linux-core kali-tools-top10" .
#   (--target desktop, tagged kali-desktop, for the desktop variant)
#
# server:  shell, dev tools and Firefox on a virtual screen (Xvfb, no desktop), so
#          sites see a browser with a window and WebGL, not a headless one. Supports
#          the bash, file and browser tools.
# desktop: server + an X desktop (Xvfb + Xfce), x11vnc and xdotool. Adds the computer
#          tool and the panel's live Desktop view; Firefox runs visibly on the desktop.
#
# Both boot systemd as PID 1 and run gx-vm as gx-vm.service when the container has
# CAP_SYS_ADMIN: the docker provider adds it to images labelled io.genesis-x.systemd=1,
# and gx-init drops it again before systemd starts. Agents manage services with
# `sudo systemctl`; gx-vm's logs are in `journalctl -u gx-vm`, not `docker logs`.
# Without the capability they fall back to gx-vm under tini.
#
# qemu:    a variant for the node's qemu provider: QEMU virtual machines with their own
#          kernel. QEMU_FROM picks what it adds the kernel to (server or desktop):
#
#   docker build -f images/vm/Dockerfile --target qemu --build-arg QEMU_FROM=desktop .
#
#          images/vm/qemu-disk.sh turns that into the disk image the node pulls,
#          ghcr.io/pixelzx0/genesis-x-vm:qemu-<variant>.

ARG BASE=debian:bookworm-slim
ARG QEMU_FROM=server

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked -p gx-vm

# gx-vm is built against bookworm's glibc, so it runs on any newer Debian-based BASE.
FROM ${BASE} AS server
ARG DISTRO=Debian
ARG EXTRA_PACKAGES=""
ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
# ca-certificates first: Kali's mirror redirector may send the rest to HTTPS mirrors.
RUN apt-get update \
    && apt-get install -y --no-install-recommends -o Acquire::Retries=5 ca-certificates \
    && apt-get install -y --no-install-recommends -o Acquire::Retries=5 \
        bash curl wget git openssh-client jq less nano procps \
        build-essential python3 python3-pip python3-venv nodejs npm unzip zip \
        firefox-esr fonts-liberation fonts-noto-cjk fonts-noto-color-emoji tini sudo \
        xvfb libgl1 libegl1 libgl1-mesa-dri libglx-mesa0 libegl-mesa0 \
        systemd systemd-sysv dbus ${EXTRA_PACKAGES} \
    && rm -rf /var/lib/apt/lists/*
# Kali's nmap carries cap_net_admin, which containers lack, so it would not run at all.
# Raw sockets (SYN scans, OS detection) need only cap_net_raw.
RUN if [ -e /usr/lib/nmap/nmap ]; then setcap cap_net_raw,cap_net_bind_service+eip /usr/lib/nmap/nmap; fi
RUN useradd -m -s /bin/bash agent && echo 'agent ALL=(ALL) NOPASSWD:ALL' > /etc/sudoers.d/agent
COPY --from=build /src/target/release/gx-vm /usr/local/bin/gx-vm
COPY --chmod=755 images/vm/gx-init /usr/local/bin/gx-init
COPY images/vm/gx-vm.service /etc/systemd/system/gx-vm.service
# A container has no consoles or udev, and cannot mount kernel filesystems or tmpfs.
RUN systemctl enable gx-vm.service \
    && systemctl mask getty.target console-getty.service systemd-firstboot.service \
        systemd-udevd.service systemd-modules-load.service systemd-remount-fs.service \
        sys-kernel-config.mount sys-kernel-debug.mount sys-kernel-tracing.mount \
        dev-hugepages.mount sys-fs-fuse-connections.mount tmp.mount run-rpc_pipefs.mount \
    && : > /etc/machine-id
# No DISPLAY: gx-vm gives Firefox its own Xvfb screen. Firefox keeps its sandbox:
# without the user namespaces containers lack it still confines its processes with
# seccomp-bpf (GX_BROWSER_NO_SANDBOX=1 would turn it off).
ENV GX_VM_LISTEN=0.0.0.0:7070 HOME=/home/agent
LABEL org.opencontainers.image.source="https://github.com/PIXELZX0/genesis-x" \
      org.opencontainers.image.description="Genesis X VM image (${DISTRO}, server: browser on a virtual screen)" \
      io.genesis-x.systemd="1"
WORKDIR /home/agent
EXPOSE 7070
STOPSIGNAL SIGRTMIN+3
# Starts as root to boot systemd; gx-vm itself always runs as agent.
ENTRYPOINT ["/usr/local/bin/gx-init"]
CMD ["/usr/local/bin/gx-vm"]

FROM server AS desktop
ARG DISTRO=Debian
# at-spi2-core and the two after it: the accessibility tree, which the computer tool's
# elements action reads the controls of a window from.
RUN apt-get update && apt-get install -y --no-install-recommends \
        xvfb x11-utils x11vnc xdotool imagemagick xfce4 xfce4-terminal dbus-x11 x11-xserver-utils \
        at-spi2-core python3-gi gir1.2-atspi-2.0 \
    && rm -rf /var/lib/apt/lists/*
COPY images/vm/desktop-entrypoint.sh /usr/local/bin/desktop-entrypoint.sh
RUN chmod +x /usr/local/bin/desktop-entrypoint.sh
ENV DISPLAY=:1 GX_VNC_PORT=5900
LABEL org.opencontainers.image.description="Genesis X VM image (${DISTRO}, desktop: Xfce + VNC + browser)"
CMD ["/usr/local/bin/desktop-entrypoint.sh"]

# A real machine: a kernel and initramfs (booted directly by QEMU), udev, and DHCP on
# eth0 (QEMU's user network). The root filesystem is /dev/vda, grown to the disk's size
# at boot. Docker's ENV and CMD are not in a disk, so they are saved for gx-init --qemu.
FROM ${QEMU_FROM} AS qemu
ARG QEMU_FROM
RUN apt-get update \
    && apt-get install -y --no-install-recommends -o Acquire::Retries=5 \
        "linux-image-$(dpkg --print-architecture)" initramfs-tools udev kmod iproute2 \
        libnss-myhostname e2fsprogs \
    && rm -rf /var/lib/apt/lists/* \
    && printf '%s\n' virtio_pci virtio_blk virtio_net ext4 >> /etc/initramfs-tools/modules \
    && update-initramfs -u -k all \
    && ls /boot/vmlinuz-* /boot/initrd.img-*
COPY images/vm/gx-qemu.service /etc/systemd/system/gx-qemu.service
RUN systemctl unmask systemd-udevd.service systemd-modules-load.service systemd-remount-fs.service \
        sys-kernel-config.mount sys-kernel-debug.mount sys-kernel-tracing.mount \
        dev-hugepages.mount sys-fs-fuse-connections.mount \
    && systemctl enable gx-qemu.service systemd-networkd.service \
    && printf '[Match]\nName=eth*\n\n[Network]\nDHCP=yes\n' > /etc/systemd/network/20-gx.network \
    && printf '/dev/vda / ext4 rw,errors=remount-ro,x-systemd.growfs 0 1\n' > /etc/fstab \
    && mkdir -p /etc/gx-vm \
    && export -p | grep -v -e ' QEMU_FROM=' -e ' HOSTNAME=' -e ' PWD=' > /etc/gx-vm/image.env \
    && case "$QEMU_FROM" in desktop) cmd=/usr/local/bin/desktop-entrypoint.sh ;; *) cmd=/usr/local/bin/gx-vm ;; esac \
    && printf '%s\0' "$cmd" > /etc/gx-vm/cmd
LABEL org.opencontainers.image.description="Genesis X VM image for QEMU (root filesystem)"
