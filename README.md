# v64

**v64** es una expansión de [v86 (copy.sh)](https://github.com/copy/v86) diseñada para ejecutar sistemas operativos modernos de **64 bits (x86-64)** tanto en el **navegador (WebAssembly + JavaScript)** como **fuera de él**, con Bun, Node.js o un único ejecutable.

Conserva el frontend, bus de dispositivos y núcleo de 32 bits de `v86`, añadiendo soporte completo de Long Mode, compilador JIT64 (`x86-64 -> Wasm`), SMP multi-núcleo y controladores PCIe modernos.

---

## Características principales

### CPU x86-64 e Intérprete (`src/rust/cpu/x86_64.rs`)
- **Modo 64 bits y paginación**: Long Mode, paginación de 4 niveles y **LA57** (5 niveles), `SYSCALL`/`SYSRET`, `SYSENTER`/`SYSEXIT`, `FS/GS_BASE`, `SWAPGS`, `CR8`/TPR, `DRn`, `RDPMC`, `RDPID`, `MONITOR`/`MWAIT`.
- **Seguridad y sistema**: `PKU`/`PKE` (`RDPKRU`/`WRPKRU`), `CET` Shadow Stack (`ENDBR64`, `RDSSP`, `INCSSP`, `WRSS`), `UMIP`, `SMAP`/`SMEP`, `XSAVE`/`XRSTOR`.
- **Extensiones SIMD y cómputo**: `SSE`–`SSE4.2`, `AVX`, `AVX2`, `AVX-512` (`EVEX`, opmasks `KMOV*`, `FMA3`, `VNNI`, `BF16`, `VPTERNLOG*`, `VPERMD/Q`), `BMI1`/`BMI2`, `ADX`, `AES-NI`/`VAES`, `VPCLMULQDQ`, `SHA`, `GFNI`, `AMX` (`TILE*`), `TSX`.
- **Virtualización anidada**: base `VMX` (`VMXON`, `VMPTRLD`, `VMCLEAR`, `VMREAD`, `VMWRITE`, `VMLAUNCH`, `VMRESUME`, `INVEPT`, `INVVPID`) y `SVM` (`VMRUN`, `VMLOAD`, `VMSAVE`, `STGI`/`CLGI`).

### Compilador JIT64 (`src/rust/codegen64.rs` + `src/rust/jit64.rs`)
- Traducción directa de bloques x86-64 a WebAssembly con asignador perezoso de registros (`LazyRegLocals64`) y *fast-path* de TLB64 (`gen_safe_read64_tlb` / `gen_safe_write64_tlb`).
- Direccionamiento completo **`SIB`** y **`RIP`-relative**, `MOV`, `LEA`, `PUSH`/`POP`, `ALU` (registro, inmediato y memoria), `IMUL`, `NOT`/`NEG`, `XCHG`, `CMOVcc`, `SETcc`, `MOVZX`/`MOVSX`, `Jcc`/`JMP`/`CALL`/`RET`.
- Operaciones de bits nativas WASM (`POPCNT`, `BSF`/`TZCNT`, `BSR`/`LZCNT`, `BT`/`BTS`/`BTR`/`BTC`), bucles `REP MOVSQ`/`REP STOSQ` y `SSE`/`SSE2` (movimientos reg/mem, `XORPS`/`PXOR`, `ADDSD`/`SUBSD`/`MULSD`/`DIVSD`, `ADDSS`/`SUBSS`/`MULSS`/`DIVSS`).

### SMP, ACPI, PCIe y Firmware
- **SMP hasta 8 vCPUs** (`src/rust/cpu/smp.rs`): `INIT`/`SIPI`, bancos APIC por vCPU, planificación en `HLT` y por quantum (`schedule_next_vcpu`), e instalación de tablas ACPI (`RSDP`, `XSDT`, `FADT`, `MADT`, `MCFG`).
- **PCIe ECAM (`0xE000_0000`)**, **BARs de 32/64 bits** con reubicación dinámica MMIO en navegador (`src/pci.js`, `src/io.js`), **PCI MSI** y **MSI-X** entregando vectores directamente al LAPIC (`apic_deliver_msi`).
- **Firmware**: compatible con **SeaBIOS** y **UEFI / OVMF (`pflash`)** (memoria flash con variables, `src/uefi.js`; `--uefi` en el lanzador).

### Dispositivos modernos (Navegador + Nativo)
| Dispositivo | Navegador (JS + WASM) | Nativo (`v64-native`) | Notas |
| :--- | :--- | :--- | :--- |
| **NVMe 1.4** | `src/nvme.js` | `src/rust/cpu/nvme.rs` | Colas Admin/I/O, PRP1/PRP2/PRP-List, MSI y MSI-X |
| **AHCI SATA (ICH9)** | `src/ahci.js` | `src/rust/cpu/ahci.rs` | `IDENTIFY`, `READ/WRITE DMA (EXT)`, MSI/INTx |
| **USB 3.0 xHCI** | `src/xhci.js` | `src/rust/cpu/xhci.rs` | Command/Event/Transfer Rings, descriptores USB + HID |
| **Intel HD Audio (ICH6)** | `src/hda.js` | `src/rust/cpu/hda.rs` | CORB/RIRB, *Immediate Command*, codec virtual, MSI |
| **Intel E1000 (82540EM)** | `src/e1000.js` | — | Segmentación TCP, sumas de comprobación, VLAN; controlador incluido en Windows 7 |
| **VirtIO-Blk / Net** | `src/virtio_blk.js`, `src/virtio_net.js` | `virtio_blk.rs`, `native_host.rs` | En nativo incluye pila **SLIRP/NAT** integrada (`slirp.rs`) |
| **GPU BGA** | `src/vga.js` | `native_host.rs` | Framebuffer lineal (LFB) de hasta 16 MB |

---

## Estructura del repositorio

```text
├── src/
│   ├── rust/
│   │   ├── cpu/            # Intérprete x86/x86_64, SMP, APIC, IOAPIC, NVMe, AHCI, xHCI, HDA, SLIRP
│   │   ├── wasmgen/        # Generador de módulos WebAssembly en tiempo de ejecución
│   │   ├── bin/v64_native.rs
│   │   ├── codegen64.rs    # Compilador JIT64
│   │   ├── jit64.rs
│   │   └── native_host.rs  # Host nativo (PCIe, MMIO, discos, red SLIRP/UDP, UEFI pflash)
│   ├── *.js                # Frontend JS y dispositivos del navegador (pci, nvme, ahci, xhci, hda, cpu...)
│   └── browser/starter.js  # Punto de entrada del navegador
├── .github/workflows/ci.yml
├── Cargo.toml
├── Makefile
└── v86.d.ts
```

---

## Compilación

### 1. Compilación automática en GitHub Actions
Cada `push` a `main` ejecuta [`.github/workflows/ci.yml`](.github/workflows/ci.yml), que:
1. Verifica sintaxis JS con `node --check`.
2. Regenera las tablas de instrucciones (`src/rust/gen/*.rs`).
3. Compila `build/v86_64.wasm` enlazando `softfloat` y `zstd` con `clang`.
4. Compila el binario nativo `build/release/v64-native`.
5. Crea los ejecutables únicos para Linux y Windows, y prueba el de Linux.
6. Publica los artefactos **`v64-artifacts`** y **`v64-ejecutables`** en la pestaña **Actions**.

### 2. Compilación local (Linux / WSL)
Requisitos: `rustup` (target `wasm32-unknown-unknown`), `clang`, `make` y `node`.

```bash
# Generar tablas de instrucciones y compilar WebAssembly de 64 bits
make src/rust/gen/jit.rs src/rust/gen/jit0f.rs src/rust/gen/interpreter.rs src/rust/gen/interpreter0f.rs src/rust/gen/analyzer.rs src/rust/gen/analyzer0f.rs
make build/v86_64.wasm

# Compilar el ejecutable nativo
cargo build --release --bin v64-native --features "native x86_64"
```

---

## Uso rápido

### Sin navegador, con JIT y sin ser administrador (Bun o Node.js)

Sirve [Bun](https://bun.sh) **1.5 o posterior** (un solo ejecutable) o Node.js 20 o posterior, en una
carpeta del usuario. Con Node, escribe `node` en lugar de `bun`. Bun 1.4.4 tiene un fallo en su
optimizador que da resultados erróneos, y `v64-node.mjs` se niega a arrancar con él.

```bash
bun tools/v64-node.mjs --disk ubuntu.img --kernel vmlinuz --cmdline "console=ttyS0 root=/dev/sda rw"
bun tools/v64-node.mjs --cd instalador.iso --disk disco.img --size 20G --screen
bun tools/v64-node.mjs --help
```

**Un solo ejecutable.** `bun tools/empaquetar.mjs` crea `build/v64` (unos 170 MB) con el núcleo, las BIOS y el
motor de Bun dentro. Tiene el mismo JIT y las mismas opciones, y no hay que instalar nada ni ser
administrador: `v64 --cd instalador.iso --disk disco.img --size 20G --screen`. `bun tools/empaquetar.mjs bun-windows-x64`
crea `build/v64.exe`, **sin probar todavía en Windows**.

La consola serie sale en el terminal: `Ctrl+A` `X` sale y `Ctrl+A` `S` guarda el estado en `--state`;
la siguiente ejecución continúa desde ahí. No uses el disco por otro lado entre medias: el estado no
guarda su contenido.

- **Pantalla (`--screen`).** Muestra una dirección local para abrir en el navegador, con teclado y
  ratón. La máquina corre en su propio proceso: puedes cerrar la pestaña y volver a abrirla. Solo se
  puede entrar desde este equipo y con la clave de esa dirección.
- **Red.** NAT sin permisos de administrador: el invitado sale a internet como cualquier programa tuyo.
  Usa DHCP (o a mano: 10.0.2.15/24, puerta de enlace 10.0.2.2, DNS 10.0.2.3). `--forward 8080:80` abre un puerto
  hacia el invitado y `--host-access` le deja usar los servicios de este equipo en 10.0.2.2. No hay
  IPv6, y `ping` solo responde a 10.0.2.2.
  La tarjeta es VirtIO; `--net e1000` pone una Intel PRO/1000 MT, para la que Windows trae controlador.
- **Archivos.** `--share carpeta` la comparte con Linux
  (`mount -t 9p -o trans=virtio,version=9p2000.L host9p /mnt`; `--share-ro`, solo lectura). `--cd carpeta` la
  presenta como un CD, que también vale para Windows.
- **Discos con capas.** `--disk base.img --layer cambios.capa` guarda solo los cambios y no toca el
  base, así que varias máquinas pueden partir del mismo. No modifiques el base después de crear capas:
  v64 lo detecta y no arranca. `--flatten nuevo.img` junta las dos cosas.

- **UEFI.** `--uefi` arranca con OVMF (incluido) en vez de la BIOS y `--uefi-vars vars.fd` conserva sus
  variables. Con `--kernel` también arranca Linux directamente.
- **Otros dispositivos.** `--disk-bus ahci` (SATA) o `--disk-bus nvme`, y `--usb` para añadir teclado y tableta USB.
  Desde un disco NVMe solo se arranca con `--uefi`. AHCI trabaja sin NCQ.

En el navegador, `v64.html` también admite una carpeta como CD, y la red funciona con el puente
`bun tools/v64-red.mjs` abierto (`ws://127.0.0.1:8086` en «Puente de red»).

### Linux más rápido dentro de v64

En máquinas de prueba, añade `mitigations=off psi=0 audit=0 nowatchdog` a la línea del núcleo: quita protecciones
contra Spectre que en un emulador solo cuestan tiempo. En una prueba, la primera ejecución de varios
programas bajó de 16 a 12 s. Para Xfce, ver `tools/xfce-ligero.sh`.

### Pruebas

```bash
bash tests/v64/smoke/preparar.sh       # descarga un núcleo de Ubuntu y prepara build/smoke
bun tests/v64/smoke/prueba.mjs         # CPU (1229 casos de 64 bits y 424 de 32), varias vCPU, estado, discos, red y carpetas
```

### En modo nativo (`v64-native`)

> **No arranca todavía ningún sistema.** Es un intérprete en Rust sin JIT, IDE ni VGA. Ya no falla al
> empezar ni necesita `root`, pero se cae durante la BIOS. Usa el ejecutable único de más arriba.
```bash
# Arranque con SeaBIOS, 4 vCPUs, 512 MB RAM y disco
./build/release/v64-native --mem-mb 512 --cpus 4 --bios bios/seabios.bin --disk disco.img

# Arranque con UEFI / OVMF
./build/release/v64-native --mem-mb 512 --cpus 4 --uefi OVMF.fd --disk disco.img
```

Opciones de red en `v64-native`:
- Por defecto activa la pila **SLIRP/NAT** integrada (`10.0.2.0/24`, gateway `10.0.2.2`, DNS `10.0.2.3`, guest `10.0.2.15`, DHCP automático). Desactivable con `V64_NET_SLIRP=0`.
- Túnel UDP opcional: `V64_NET_UDP=127.0.0.1:9000|127.0.0.1:9001`.

### En el navegador (`V86`)
```js
const emulator = new V86({
    wasm_path: "build/v86_64.wasm",
    memory_size: 512 * 1024 * 1024,
    acpi: true,
    smp_cpus: 1, // ver "Varias CPU virtuales"
    nvme: true,
    ahci: true,
    xhci: true,
    hda_audio: true,
    hda: { url: "imagen.img" },
    bios: { url: "bios/seabios.bin" },
});
```

---

## Sistemas y programas de 32 bits

`v86_64.wasm` ejecuta también sistemas de 32 bits y programas de 32 bits dentro de uno de 64 (modo
compatibilidad, incluido el salto entre 32 y 64 bits que usa WoW64 en Windows), con el JIT de 32 bits
heredado de v86. La opción `jit32: false` lo desactiva.

Los programas de 32 bits disponen también de SSSE3, SSE4, AES, SHA, AVX, AVX2, FMA, F16C, BMI y XSAVE. Las
ejecuta el intérprete de 64 bits, llamado desde el JIT de 32: funcionan, pero no están compiladas, y la primera
vez que un sistema de 32 bits las usa se pagan unos 2 segundos. La opción `modern32: false` las oculta en CPUID
y lo evita. El núcleo solo de 32 bits no las tiene.

`make build/v86.wasm` genera un núcleo solo de 32 bits, de 2 MB en vez de 6,4.

## Varias CPU virtuales

`smp_cpus` (navegador) y `--cpus` (Bun/Node) admiten de 1 a 8, con `acpi: true`. Las CPU virtuales
**se turnan en un solo hilo**: sirven para probar software multiprocesador, no para ir más rápido.
Ubuntu 24.04 tarda en arrancar 57 s con 1 y 82 s con 2.

## Windows 7 x64

`v64.html` incluye un perfil **Windows 7 x64** (ACPI, IDE, 2 GB, CD primero) y discos
persistentes en el almacenamiento privado del navegador (OPFS), que conservan la instalación
entre sesiones. Los pasos están en [docs/windows7.md](docs/windows7.md).

## Licencia
Distribuido bajo licencia **BSD-2-Clause** (ver [LICENSE](LICENSE)). Basado en el proyecto original [v86](https://github.com/copy/v86).
