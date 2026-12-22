#!/bin/sh
# Genera build/bzImage-min (Linux 6.8 minimo x86-64) y build/initrd.gz (busybox estatico).
# Requisitos: git, gcc, make, flex, bison, bc, cpio, apt (Ubuntu/Debian) para busybox-static.
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
WORK=${WORK:-/tmp/v64-linux}
mkdir -p "$WORK" "$ROOT/build"

# Kernel
if [ ! -d "$WORK/linux-6.8" ]; then
    git clone --depth 1 --branch v6.8 https://github.com/torvalds/linux "$WORK/linux-6.8"
fi
cp "$HERE/kernel-6.8-min.config" "$WORK/linux-6.8/.config"
make -C "$WORK/linux-6.8" olddefconfig
make -C "$WORK/linux-6.8" -j"$(nproc)" bzImage
cp "$WORK/linux-6.8/arch/x86/boot/bzImage" "$ROOT/build/bzImage-min"

# Initramfs con busybox estatico
cd "$WORK"
apt-get download busybox-static
rm -rf bb initramfs && mkdir bb && dpkg-deb -x busybox-static_*.deb bb
mkdir -p initramfs/bin initramfs/sbin initramfs/proc initramfs/sys initramfs/dev initramfs/etc initramfs/tmp initramfs/root
cp bb/usr/bin/busybox initramfs/bin/
cp "$HERE/init" initramfs/init && chmod +x initramfs/init
(cd initramfs && find . | cpio -o -H newc | gzip -9) > "$ROOT/build/initrd.gz"
echo "Listo: build/bzImage-min y build/initrd.gz"
