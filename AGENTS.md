# Guía para agentes que trabajen en v64

v64 es un emulador de PC x86 y x86-64 (derivado de v86): núcleo en Rust compilado a WebAssembly con JIT,
y dispositivos en JavaScript. Responde al usuario en español.

## Lo esencial

| Qué | Dónde |
|---|---|
| Intérprete de 64 bits, modo compatibilidad, excepciones | `src/rust/cpu/x86_64.rs` |
| Intérprete clásico (16/32 bits), bucle principal, TLB clásica | `src/rust/cpu/cpu.rs`, `instructions*.rs` |
| JIT de 64 bits: despacho y lotes / generación | `src/rust/jit.rs` / `src/rust/codegen64.rs` |
| JIT de 32 bits (heredado de v86) | `src/rust/jit.rs`, `codegen.rs`, `jit_instructions.rs` |
| APIC, IOAPIC, varias vCPU | `src/rust/cpu/apic.rs`, `ioapic.rs`, `smp.rs` |
| ACPI, IDE, VGA, PCI | `src/acpi.js`, `src/ide.js`, `src/vga.js`, `src/pci.js` |
| Red Intel E1000 | `src/e1000.js` |
| SATA, NVMe, USB, UEFI | `src/ahci.js`, `src/nvme.js`, `src/xhci.js`, `src/uefi.js` |
| Máquina fuera del navegador | `tools/v64-node.mjs`, `tools/host/` |

## Compilar y probar

```bash
RUSTC_BOOTSTRAP=1 CARGO_UNSTABLE_BUILD_STD=std,panic_abort make build/v86_64.wasm   # ~5 min
bash tests/v64/smoke/preparar.sh       # una vez (Ubuntu/Debian)
node tests/v64/smoke/prueba.mjs        # ~3 min; admite un filtro: ... prueba.mjs "32 bits"
```

- Hacen falta `rustup component add rust-src`, `rustup target add wasm32-unknown-unknown`, clang y Node.
- En Windows, compila en WSL. Si no puedes instalarlo, sube el cambio a una rama con PR: la CI de GitHub
  compila y deja el núcleo en el artefacto `v64-artifacts` (`gh run download`).
- Usa Node 20 o posterior o Bun 1.5 o posterior. Bun 1.4.4 da cálculos erróneos.
- **Antes de dar algo por bueno, pasa la batería completa.** Si tocas la CPU, añade un caso a
  `tests/v64/difftest/gen.py` (64 bits) o `gen32.py` (32 bits) y su resultado, sacado de una CPU real, a
  `esperado.txt` o `esperado32.txt`.

`V64_EXE=build/v64 node tests/v64/smoke/prueba.mjs` prueba el ejecutable de `tools/empaquetar.mjs`.

## Depurar un sistema operativo sin nadie delante (p. ej. Windows 7)

La ISO la pone el usuario. No la busques ni la descargues.

```bash
node tools/v64-node.mjs --cd win7.iso --disk win7.img --size 40G --mem 2048 --net e1000 \
     --capture pantalla.png --keys teclas.txt --state win7.estado 2> errores.txt
```

- **Ver:** `pantalla.png` se actualiza cada 5 s; en modo texto se escribe `pantalla.txt`.
- **Actuar:** añade líneas a `teclas.txt` (se vacía al arrancar): `texto hola`, `intro`,
  `teclas 0x38 0x3C 0xBC 0xB8` (códigos de teclado de la tabla 1; al soltar, +0x80), `raton 20 -5`
  (desplazamiento) y `clic`. El texto sale con teclado de EE. UU.
- **Paciencia:** copiar archivos puede llevar horas. Una captura que no cambia no es un cuelgue: comprueba
  el uso de CPU y que crezca `win7.img`.
- **Trabaja sobre una capa** cuando la instalación avance: `--disk win7.img --layer prueba.capa` permite
  repetir desde el mismo punto sin estropear el disco.

Cuando falle, por este orden:

1. **Pantalla azul:** apunta el código y los parámetros. F8 al arrancar permite el modo seguro, el registro
   de arranque y desactivar el reinicio automático.
2. **`errores.txt`:** un triple fallo imprime las últimas excepciones, los cambios de modo y el estado de la
   CPU. `V64_LOG=1` añade los mensajes de los dispositivos. Con la versión de depuración
   (`make build/v86_64-debug.wasm` y `--wasm`) salen además los `dbg_log` del núcleo.
3. **¿JIT o intérprete?** Repite con `V64_OPTS='{"disable_jit":true}'` (muy lento) o
   `V64_OPTS='{"jit32":false}'`. Si el fallo desaparece, es del JIT: `jit64_disable` admite una máscara de
   bits para apagarlo por partes (busca `JIT64_DISABLE_MASK`), y `jit64_verify: true` compara cada bloque
   con el intérprete.
4. **¿Instrucción sin implementar?** Un `#UD` inesperado (código 0x1E o 0x7E con 0xC000001D) apunta a eso.
5. **¿Dispositivo?** 0x7B es el disco (IDE), 0xA5 es ACPI, 0x5C es el HAL (APIC, HPET).

## Trampas conocidas

- **64 ↔ 32 bits:** todo cambio pasa por `enter_compat_mode` y `leave_compat_mode`. En compatibilidad manda el
  estado clásico (`reg32`, `instruction_pointer`); en 64 bits, `CPU64`.
- **Traducciones:** si añades una forma de cambiar tablas de páginas o permisos, debe llamar a `jtlb_flush` o
  `jtlb_flush_page`: de ahí depende también la caché de despacho del JIT.
- **SSE4/AVX en 32 bits:** las ejecuta `step64_exclusive_opcode` con `COMPAT_EXEC` (ver `compat_step`). El JIT de
  32 bits las reconoce en `analysis::skip_modern`, que debe calcular bien su longitud. Una función nueva que lea
  registros desde el JIT de 32 bits necesita que antes se vuelquen a memoria.
- **Instrucciones SSE/VEX nuevas:** pasa `tests/v64/difftest/barrido.c`, que compara todos los opcodes.
- **Zonas del JIT de 64 bits:** un salto condicional a otro punto de la misma página sigue dentro de la función
  (`emit_zone_exit`). Cada tramo empieza con los registros en memoria y solo se salta hacia delante, salvo a su
  propio inicio o al del bloque. El bit 31 de `JIT64_DISABLE_MASK` las apaga.
- **`v64-native`** no arranca ningún sistema; el ejecutable utilizable es el de `tools/empaquetar.mjs`.
- **CPUID:** no anuncies nada que no esté completo, también en XSAVE y en 32 bits. El sistema lo usará.
- **Interrupciones:** Linux y Windows duermen con `sti; hlt`. Las interrupciones pendientes se atienden justo
  tras la instrucción que sigue a STI (`STI_SHADOW`).
- **CR8:** al bajarlo hay que atender lo pendiente antes de la instrucción siguiente. Windows y ReactOS bajan así el
  IRQL y cuentan con que sus interrupciones de software (APC, DPC) entren ya.
- **Vía clásica en 64 bits:** lo que el intérprete de 64 bits no conoce va al clásico, que **ignora REX** (R8 a R15). El
  registro lo avisa con `64-bit via clasica`; si aparece una instrucción nueva, impleméntala en `x86_64.rs`.
- **Interrupciones desde un dispositivo:** si las pide durante un acceso del invitado (`device_access`), se entregan al
  terminar la instrucción. A mitad, el JIT de 32 bits las perdía y el PIC se quedaba bloqueado.
- **MMIO en JavaScript:** las direcciones llegan con signo; usa `addr - base >>> 0`.
- **Vistas de la memoria de wasm:** si crece, dejan de valer. No las guardes; créalas en cada uso.
- **Zonas para llamadas y retornos:** probado y descartado (menos de un 1 % de despachos menos).
- **Tiempo:** el reloj del invitado es el real. Una pausa larga del emulador hace saltar plazos.
- No ejecutes dos máquinas a la vez en equipos con poca memoria, y mide siempre alternando versiones.

## ReactOS

Arranca desde su CD hasta el escritorio (32 bits, compatible con NT 5.2), con red por DHCP:
`node tools/v64-node.mjs --mem 1024 --cd bootcd.iso --screen`. También con `--net e1000`: es la prueba más parecida a
Windows que hay de esa tarjeta. Escribe sus mensajes de depuración por COM1.

**ReactOS de 64 bits** (`amd64`) llega también al escritorio, con red por E1000. Es la mejor prueba del modo de 64 bits
con un núcleo de estilo Windows. No hay CD oficial: se compila (`-DARCH=amd64`, con `g++-mingw-w64-x86-64-posix` y
`libgmp-dev`). La revisión `2f40c31e` necesita `docs/reactos-x64.patch`. No ejecuta programas de 32 bits.

## Estado de Windows 7 x64

**Nunca se ha arrancado en v64.** Están hechos y probados con Linux: ACPI, APIC, IOAPIC, HPET, IDE, CD, VGA,
programas de 32 bits y el salto de WoW64; y con ReactOS x64: CR8, APC, MMX en el núcleo y la red E1000. Guía de instalación: `docs/windows7.md`.
