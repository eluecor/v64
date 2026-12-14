#!/bin/sh
# Ejecuta difftest de forma nativa y dentro de Linux en v64, y compara.
# Requisitos: build/bzImage-min, servidor HTTP en la raiz del repo (puerto 8064),
# y un initramfs base en $INITRAMFS_DIR (por defecto /home/claude/linux/initramfs).
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
INITRAMFS_DIR=${INITRAMFS_DIR:-/home/claude/linux/initramfs}
OUT=${OUT:-/tmp/difftest-run}
[ -n "$OPTS" ] || OPTS='{"disable_jit": true}'
mkdir -p "$OUT"
python3 "$HERE/gen.py" > "$OUT/difftest.c"
gcc -O1 -static -march=x86-64-v3 -maes -msha -mpclmul -o "$OUT/difftest" "$OUT/difftest.c" -lm
"$OUT/difftest" > "$OUT/native.txt"
cp "$OUT/difftest" "$INITRAMFS_DIR/bin/difftest"
(cd "$INITRAMFS_DIR" && find . | cpio -o -H newc 2>/dev/null | gzip -9) > "$ROOT/build/initrd-dt.gz"
cd "$ROOT"
python3 tests/v64/boot_linux.py --wasm "${WASM:-/build/v86_64.wasm}" --bzimage /build/bzImage-min --initrd /build/initrd-dt.gz \
    --secs 1500 --after 1400 --stop-on DIFFTEST-END --type "/bin/difftest" --opts "$OPTS" \
    --cmdline "console=ttyS0 quiet" --serial-out "$OUT/v64_raw.txt" --log-out "$OUT/v64_console.txt" > /dev/null 2>&1 || true
tr -d '\r' < "$OUT/v64_raw.txt" | sed -n '/DIFFTEST-BEGIN/,/DIFFTEST-END/p' | sed 's/^~ # //' | grep -v '^\s*$' > "$OUT/v64.txt"
join <(sort "$OUT/native.txt") <(sort "$OUT/v64.txt") | awk '$2!=$3{print $1, ($3 ~ /SIG/ ? $3 : "distinto")}' | sort > "$OUT/fail.txt"
echo "total: $(grep -c . "$OUT/native.txt")  fallos: $(grep -c . "$OUT/fail.txt")"
awk '{printf "%s(%s) ", $1, $2}' "$OUT/fail.txt"; echo
