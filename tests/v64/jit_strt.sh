#!/bin/sh
# Arranca el kernel minimo y ejecuta /bin/strt (pruebas de memcpy/strlen/... de glibc AVX2)
# con el JIT64 y una mascara de grupos desactivados. Uso: jit_strt.sh MASCARA [SALIDA]
MASK=${1:-0}
OUTF=${2:-/tmp/strt_$MASK.txt}
cd "$(dirname "$0")/../.."
timeout 400 python3 tests/v64/boot_linux.py --wasm /build/v86_64.wasm --bzimage /build/bzImage-min \
    --initrd /build/initrd-strt.gz --secs 300 --after 250 --marker "V64-LINUX-USERSPACE-OK" \
    --type "/bin/strt; echo ST\$((0))DONE" --stop-on ST0DONE --opts "{\"jit64_disable\": $MASK}" \
    --cmdline "console=ttyS0 quiet" --serial-out "$OUTF" > /dev/null 2>&1
tr -d '\r' < "$OUTF" | grep -a "^STRT\|ST0DONE\|Segm\|Illegal" | head -3
