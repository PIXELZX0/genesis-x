#!/bin/sh
# Turns an image built from images/vm/Dockerfile's qemu stage into a QEMU disk image:
#
#   sudo images/vm/qemu-disk.sh <image> <out dir>
#
# <out dir> then holds disk.qcow2 (an ext4 root filesystem, no partition table),
# vmlinuz, initrd.img and a Dockerfile that packs them under /gx/ in an image of their
# own. Publish that as <repo>:qemu-<tag> (ghcr.io/pixelzx0/genesis-x-vm:qemu-server and
# so on): the node's qemu provider pulls it for computers of <repo>:<tag>.
#
# Needs root (to keep owners, modes and file capabilities), docker, tar, mkfs.ext4
# (e2fsprogs) and qemu-img (qemu-utils). Set TMPDIR to a disk with room for the root
# filesystem twice over.
set -eu

[ $# -eq 2 ] || { echo "usage: $0 <image> <out dir>" >&2; exit 2; }
[ "$(id -u)" = 0 ] || { echo "$0: run as root" >&2; exit 1; }
image=$1
out=$2

work=$(mktemp -d "${TMPDIR:-/tmp}/gx-qemu-disk.XXXXXX")
cid=
cleanup() {
	[ -z "$cid" ] || docker rm -f "$cid" >/dev/null 2>&1 || true
	rm -rf "$work"
}
trap cleanup EXIT

root=$work/root
mkdir -p "$root" "$out"
cid=$(docker create "$image" /bin/true)
docker export "$cid" | tar -xpf - -C "$root" --numeric-owner --xattrs --xattrs-include='*'
docker rm -f "$cid" >/dev/null
cid=

# Docker manages these in a container; a machine needs its own.
rm -f "$root/.dockerenv" "$root/etc/resolv.conf" "$root/etc/hosts" "$root/etc/hostname"
echo 'nameserver 10.0.2.3' > "$root/etc/resolv.conf" # QEMU's user network
printf '127.0.0.1\tlocalhost\n::1\tlocalhost ip6-localhost ip6-loopback\n' > "$root/etc/hosts"
: > "$root/etc/hostname" # the node names it on the kernel command line

# The newest kernel and its initramfs.
kernel=$(ls "$root"/boot/vmlinuz-* | sort -V | tail -n 1)
version=${kernel##*/vmlinuz-}
initrd=$root/boot/initrd.img-$version
[ -f "$initrd" ] || { echo "$0: no initramfs for kernel $version" >&2; exit 1; }
cp "$initrd" "$out/initrd.img"

# QEMU loads x86 bzImages and gzip-compressed arm64 Images; an arm64 kernel in an EFI
# zboot wrapper (newer kernels) is unpacked here for QEMU releases that cannot.
magic=$(od -An -tx1 -N2 "$kernel" | tr -d ' \n')
zboot=$(dd if="$kernel" bs=1 skip=4 count=4 2>/dev/null)
if [ "$magic" = 1f8b ]; then
	gzip -dc "$kernel" > "$out/vmlinuz"
elif [ "$magic" = 4d5a ] && [ "$zboot" = zimg ]; then
	le32() { od -An -tu4 -j "$1" -N4 "$kernel" | tr -d ' '; }
	offset=$(le32 8)
	size=$(le32 12)
	comp=$(dd if="$kernel" bs=1 skip=24 count=8 2>/dev/null | tr -d '\000')
	case "$comp" in
	gzip) unpack="gzip -dc" ;;
	zstd) unpack="zstd -dc" ;;
	xz) unpack="xz -dc" ;;
	lzma) unpack="lzma -dc" ;;
	*) echo "$0: kernel compressed with $comp, which this script cannot unpack" >&2; exit 1 ;;
	esac
	tail -c +"$((offset + 1))" "$kernel" | head -c "$size" | $unpack > "$out/vmlinuz"
else
	cp "$kernel" "$out/vmlinuz"
fi

# The filesystem: what the files take plus room for writes; computers' disks are larger
# overlays, and the guest grows the filesystem to them at boot.
used=$(du -sm "$root" | cut -f1)
size=$((used + used / 5 + 512))
mkfs.ext4 -q -F -L gx-root -i 8192 -E root_owner=0:0 -d "$root" "$work/disk.raw" "${size}M"
rm -rf "$root"
qemu-img convert -c -O qcow2 "$work/disk.raw" "$out/disk.qcow2"

cat > "$out/Dockerfile" <<'EOF'
FROM scratch
COPY disk.qcow2 vmlinuz initrd.img /gx/
LABEL org.opencontainers.image.description="Genesis X VM disk for QEMU (gx-node --provider qemu)"
EOF
echo "kernel $version, filesystem ${size} MB -> $(du -h "$out/disk.qcow2" | cut -f1) qcow2 in $out"
