# Instalar y arrancar Windows 7 x64 en v64

Esta guía explica cómo instalar Windows 7 de 64 bits en v64 en tu propio equipo, desde el
navegador, con un disco virtual que se conserva entre sesiones.

> **Estado: experimental.** Todo lo que Windows 7 necesita del hardware virtual está
> implementado y probado por separado: ACPI (con APIC, IOAPIC, HPET y apagado), IDE, CD-ROM de
> arranque, 2 GB de RAM y el disco persistente. Se ha probado arrancando Linux desde una ISO
> local con este mismo perfil. Windows 7 en sí **no se ha probado** con v64, porque no tenemos
> su ISO. Si algo falla, el apartado [Si algo va mal](#si-algo-va-mal) explica qué datos
> recoger.

## Qué necesitas

| | |
|---|---|
| Navegador | **Chrome o Edge** recientes (el disco persistente usa OPFS con acceso síncrono). Firefox 111+ también debería servir. |
| Memoria del equipo | 8 GB o más. La máquina virtual usa 2 GB más la memoria del propio emulador. |
| Espacio libre | Unos 25 GB. Windows 7 instalado ocupa 15–20 GB del disco virtual, que se guarda en el perfil del navegador. |
| ISO | Una ISO de **Windows 7 x64** (SP1 recomendado) y su clave de producto. |
| Tiempo | Mucho: v64 emula la CPU en WebAssembly y es bastante más lento que un PC real. La instalación completa puede llevar **varias horas**. |

## 1. Preparar v64

1. Descarga el repositorio (rama `main`):

   ```
   git clone https://github.com/eluecor/v64.git
   cd v64
   ```

2. Coloca el núcleo compilado en `build/v86_64.wasm`. Tienes dos opciones:
   - **Usar el fichero ya compilado** que te he enviado (`v86_64.wasm`): crea la carpeta
     `build/` y cópialo dentro.
   - **Compilarlo tú.** Necesitas Rust (rustup), `rust-src`, el destino `wasm32-unknown-unknown`,
     Node.js y `make`:

     ```
     rustup component add rust-src
     rustup target add wasm32-unknown-unknown
     RUSTC_BOOTSTRAP=1 CARGO_UNSTABLE_BUILD_STD=std,panic_abort make build/v86_64.wasm
     ```

     Si `make` se queja de permisos: `chmod +x gen/*.js tools/rust-lld-wrapper`.

3. Arranca un servidor web en la carpeta del repositorio:

   ```
   python3 tests/v64/serve.py 8064
   ```

   (también sirve `python3 -m http.server 8064`).

4. Abre **http://localhost:8064/v64.html** en Chrome o Edge. Tiene que ser `localhost` o
   `https`: el navegador solo permite el disco persistente en un contexto seguro.

## 2. Configurar la máquina

1. Pulsa **«Perfil Windows 7 x64»**. Ese botón:
   - pone 2 GB de RAM, 1 vCPU, ACPI activado y el orden de arranque «CD → Disco»;
   - desactiva NVMe, AHCI, USB 3.0, VirtIO y sonido, y deja IDE, VGA estándar, PS/2 y ACPI, para los
     que Windows 7 trae controladores;
   - pone la tarjeta de red **Intel E1000** (PRO/1000 MT), cuyo controlador también incluye Windows 7;
   - crea (o selecciona, si ya existe) el disco persistente **`win7.img` de 40 GB**.
     El disco no ocupa espacio hasta que se escribe en él.
2. En **«Imagen ISO / CD-ROM de arranque»** elige tu ISO de Windows 7. La ISO se lee
   directamente de tu disco, sin copiarla.
3. No elijas nada en «Disco duro (IMG / RAW)»: el disco persistente lo sustituye.

Si quieres otro tamaño o nombre, escríbelo en los campos del disco persistente y pulsa «Crear
disco (GB)» **antes** de pulsar el perfil. Windows 7 x64 pide al menos 20 GB.

## 3. Instalar

1. Pulsa **Iniciar**. SeaBIOS intentará arrancar desde el CD.
2. Si aparece *«Press any key to boot from CD or DVD…»*, haz clic en la pantalla y pulsa una
   tecla. En la primera instalación el disco está vacío y arranca del CD directamente.
3. «Windows is loading files…» y la pantalla «Starting Windows» pueden tardar bastante. Es
   normal que la barra avance muy despacio.
4. En el instalador:
   - **Instalación personalizada** → elige el disco de 40 GB («Disk 0 Unallocated Space») →
     *Siguiente*. Windows lo particiona y formatea él solo.
   - Copiar e instalar archivos es la fase más larga.
5. **Los reinicios.** Windows reinicia varias veces durante la instalación:
   - Si vuelve a aparecer «Press any key to boot from CD», **no pulses nada**: así arranca del
     disco y continúa la instalación.
   - Si el reinicio te deja la máquina parada (por ejemplo, cerraste la pestaña), vuelve a
     abrir v64.html. El disco `win7.img` sigue seleccionado (si no, elígelo en la lista). Vuelve
     a poner la ISO y pulsa Iniciar: la instalación sigue donde se quedó.
6. Al terminar, crea el usuario y entra en el escritorio.

### Consejos durante la instalación

- **Deja la pestaña visible.** En segundo plano el navegador frena los temporizadores y todo va
  mucho más lento.
- **Usa «Guardar instantánea», no «Guardar estado».** Con el disco persistente, «Guardar
  estado» no incluye el disco: si restauras un estado antiguo sobre un disco que ya ha cambiado,
  Windows puede corromper su sistema de archivos. «Guardar instantánea» sí guarda las dos cosas
  juntas (apartado 5).
- **Para apagar, usa Inicio → Apagar en Windows.** v64 detecta el apagado (ACPI) y se detiene
  solo; la barra de estado indica «Apagado por el sistema operativo (ACPI)». Cerrar la pestaña
  con Windows en marcha es como cortar la luz.
- **Haz copias.** «Exportar .img» descarga el disco entero como imagen RAW con la máquina
  parada. «Importar» (el selector de fichero bajo los botones) la vuelve a cargar, en este
  equipo o en otro.

## 4. Uso posterior

Con Windows ya instalado, basta con abrir v64.html, pulsar el perfil Windows 7 (o elegir
`win7.img` en la lista) y pulsar **Iniciar**. La ISO ya no hace falta.

- **Pantalla:** Windows usa el adaptador «VGA estándar». Puedes subir la resolución en
  *Panel de control → Pantalla*, hasta donde llegue la memoria de vídeo (16 MB).
- **Ratón y teclado:** haz clic en la pantalla para capturarlos. «Ctrl+Alt+Supr» tiene su
  propio botón en la barra.
- **Red y sonido:** desactivados en el perfil.

## 5. Instantáneas: continuar en segundos

El arranque es lo más lento. Para no repetirlo:

1. Con Windows en el escritorio, pulsa **«Guardar instantánea»**. Guarda la memoria, la CPU y el
   punto exacto del disco.
2. Otro día, abre v64.html, elige el mismo disco y pulsa **«Reanudar instantánea»**. La máquina
   continúa donde estaba, **con el disco tal como estaba en ese momento**.

Lo que escribas en el disco después de guardarla se descarta al reanudarla. Si quieres conservar
esos cambios, guarda otra instantánea o arranca con «Iniciar». Solo hay una por disco, y necesita
espacio para la memoria usada y para los cambios posteriores. «Borrar instantánea» lo libera.

Probado con Ubuntu: 197 MB guardados en 1 s y reanudación en 11–12 s. Con Windows 7 no se ha
podido medir.

## 6. Aligerar Windows

`tools/win7-ligero.cmd` desactiva lo que gasta CPU sin que lo veas: indexación de búsqueda,
Superfetch, Aero y efectos visuales, desfragmentación programada, WinSAT, hibernación y
salvapantallas. Cópialo dentro de Windows (con el apartado 7), clic derecho → *Ejecutar
como administrador* y reinicia. Para deshacerlo, ejecútalo con el argumento `deshacer`.

No se ha probado en un Windows 7 real; **guarda una instantánea o exporta el disco antes**. En
Ubuntu, el equivalente (`tools/xfce-ligero.sh`) redujo el arranque hasta el escritorio de 214 a
165 s.

## 7. Pasar archivos a Windows

En **«O una carpeta de este equipo como CD de datos»** elige una carpeta: aparece como una unidad de
CD de solo lectura. Hace falta apagar y volver a iniciar para cambiarla, y no sirve a la vez que una
ISO. De Windows hacia fuera, usa la red (apartado siguiente).

### Red

Windows debería instalar solo la tarjeta «Intel(R) PRO/1000 MT» y pedir la dirección por DHCP.
Se ha probado con Linux y con ReactOS, no con Windows 7.

- **Fuera del navegador:** añade `--net e1000`. Sale a internet sin más pasos; con `--host-access`, Windows
  llega también a los servicios de tu equipo en `10.0.2.2`.
- **En el navegador:** abre `bun tools/v64-red.mjs` y escribe `ws://127.0.0.1:8086` en «Puente de red». Sin él, la
  tarjeta aparece pero no hay conexión.

Windows 7 ya no recibe actualizaciones de seguridad: no lo uses con la red para nada delicado. Para instalarlo sin
red, usa `--net none` o elige «Desactivada» en «Red PCI».

## 8. Con el disco en un fichero normal (Bun o Node.js)

`tools/v64-node.mjs` ejecuta la misma máquina fuera del navegador, sin permisos de administrador:

```
bun tools/v64-node.mjs --cd win7.iso --disk win7.img --size 40G --mem 2048 --net e1000 --screen
```

Abre la dirección que muestra para ver la pantalla. Ventajas: el disco es un fichero que puedes
copiar, no depende del almacenamiento del navegador y la máquina no se frena al cambiar de pestaña.
Una vez instalado, quita `--cd`. Se ha probado con el escritorio de Ubuntu, no con Windows 7.

## Dónde se guarda el disco

En el almacenamiento privado del navegador (OPFS), dentro del perfil de Chrome/Edge, en la
carpeta interna `v64-discos/`. Al crear el disco, v64 pide al navegador que lo trate como
**almacenamiento persistente**, para que no lo borre si falta espacio. La línea junto a la
lista de discos indica cuánto ocupa y cuánta cuota queda.

Si borras los datos de navegación de `localhost` (o el perfil del navegador), **el disco se
borra con ellos**. Exporta una copia antes.

## Si algo va mal

| Síntoma | Qué probar |
|---|---|
| Se queda en «Starting Windows» o en la barra de «Windows is loading files» | Espera más: esa fase es muy lenta. Si no hay cambios en 30–60 minutos, abre la consola del navegador (F12) y guarda lo que aparezca. |
| Pantalla azul (BSOD) | Apunta el código (p. ej. `0x0000007B`, `0x000000A5`) y los nombres de fichero que aparezcan. |
| «Boot failed: could not read from CDROM» | Vuelve a elegir la ISO y pulsa Iniciar de nuevo. |
| El instalador no ve ningún disco | Comprueba que el disco persistente está seleccionado en la lista y que AHCI/NVMe están desactivados. |
| La máquina se reinicia en bucle antes de llegar al instalador | Pulsa F8 al arrancar desde el disco y elige *Disable automatic restart on system failure* para ver el error. |

También puedes dejar que un agente de programación lo depure en tu equipo: abre la carpeta del
repositorio con él, dale la ruta de tu ISO y pídele que siga `AGENTS.md`.

Para que se pueda corregir, envía:

1. una captura de la pantalla de la máquina;
2. el texto de la consola del navegador (F12 → Console → clic derecho → *Save as…*);
3. el momento en que ocurrió (instalador, primer reinicio, primer arranque…).

## Qué hay detrás (resumen técnico)

- **Firmware.** SeaBIOS 1.16.2 compilado sin SMM. Genera las tablas ACPI: RSDP, RSDT, FADT,
  DSDT, SSDT, MADT y HPET.
- **ACPI.** Gestión de energía del PIIX4: temporizador PM, eventos, SCI por IRQ 9 y apagado
  S5. Puertos de conexión en caliente PCI. APIC local con temporizador periódico, one-shot y
  TSC-deadline. IOAPIC de 24 entradas. HPET de 3 comparadores a 14,318 MHz.
- **Disco persistente.** Un Worker con `FileSystemSyncAccessHandle` lee y escribe sectores
  directamente en el fichero de OPFS, sin cargar el disco en memoria
  (`src/opfs_disk.js`).
- **Probado con este perfil.** Linux 6.8 arranca desde una ISO local de 700 MB por el CD-ROM
  IDE, con ACPI (intérprete, IOAPIC, HPET), y ve el disco persistente. Ubuntu 24.04 arranca
  con ACPI, mantiene la hora correcta y se apaga con `poweroff`. Lo escrito en el disco
  persistente sigue ahí al reiniciar el navegador.
