#!/bin/bash
# Prepara build/smoke/{vmlinuz,initrd.gz}: el nucleo de Ubuntu, busybox, algunos modulos y difftest.
# Requisitos: Ubuntu/Debian con apt, gcc con gcc-multilib, python3, cpio y zstd. No necesita root.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../../.." && pwd); OUT=$ROOT/build/smoke
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
mkdir -p "$OUT"; cd "$W"
IMG=${KERNEL_PKG:-$(apt-cache depends linux-image-generic | awk '/Depends: linux-image-[0-9]/{print $2; exit}')}
V=${IMG#linux-image-}
apt-get download "$IMG" "linux-modules-$V" busybox-static >/dev/null
for d in *.deb; do dpkg-deb -x "$d" x; done
cp x/boot/vmlinuz-"$V" "$OUT/vmlinuz"; chmod 644 "$OUT/vmlinuz"
R=$W/r; mkdir -p "$R"/{bin,sbin,proc,sys,dev,etc,tmp,root,mod,mnt}
cp "$(find x -name busybox -type f | head -1)" "$R/bin/busybox"
cp "$ROOT/tests/v64/linux/init" "$R/init"; chmod +x "$R/init"
for m in netfs 9pnet 9pnet_virtio 9p isofs 8390 ne2k-pci e1000 libahci ahci nvme-auth nvme-core nvme xhci-pci-renesas xhci-pci hid usbhid hid-generic; do
    f=$(find x -name "$m.ko*" | head -1)
    [ -n "$f" ] || continue   # incluido en el nucleo
    case $f in *.zst) zstd -qd "$f" -o "$R/mod/$m.ko" ;; *) cp "$f" "$R/mod/" ;; esac
done
python3 "$ROOT/tests/v64/difftest/gen.py" > d.c
gcc -O1 -static -march=x86-64-v3 -maes -msha -mpclmul -o "$R/bin/difftest" d.c -lm
python3 "$ROOT/tests/v64/difftest/gen32.py" > d32.c
gcc -m32 -O1 -static -march=i686 -msse2 -mfpmath=387 -fno-pie -no-pie -w -o "$R/bin/difftest32" d32.c
(cd "$R" && find . | cpio -o -H newc 2>/dev/null | gzip -9) > "$OUT/initrd.gz"
echo "Listo: $OUT ($V)"
