#!/usr/bin/env node
// v64 fuera del navegador: el mismo nucleo x86-64 (WebAssembly, con su JIT) sobre Node.js.
// No necesita permisos de administrador: basta con Bun, o con Node 20 o posterior, en una carpeta
// del usuario. En los ejemplos se puede escribir `bun` en lugar de `node`.
//
//   node tools/v64-node.mjs --disk ubuntu.img --kernel vmlinuz --cmdline "console=ttyS0 root=/dev/sda rw"
//   node tools/v64-node.mjs --cd instalador.iso --disk disco.img --size 20G
//
// Muestra la consola serie (COM1) en el terminal. Las escrituras van directamente al fichero del
// disco. Salir: Ctrl+A y luego X. Guardar el estado: Ctrl+A y luego S (con --state).
import fs from "node:fs";
import path from "node:path";
import url from "node:url";

globalThis.DEBUG = false;
const ROOT = path.join(path.dirname(url.fileURLToPath(import.meta.url)), "..");
const HELP = `Uso: node tools/v64-node.mjs [opciones]
  --disk FICHERO     disco IDE (imagen RAW, lectura y escritura)
  --size N[M|G]      crea el disco con ese tamano si no existe
  --readonly         no escribir en el disco (los cambios se pierden al salir)
  --cd FICHERO       ISO en el CD-ROM (arranca primero del CD)
  --kernel FICHERO   nucleo Linux (bzImage)   --initrd FICHERO   --cmdline TEXTO
  --mem MB           memoria (1024)           --no-acpi          sin ACPI
  --cpus N           CPU virtuales, 1-8 (1); se turnan en un solo hilo, no aceleran nada
  --state FICHERO    si existe, continua desde ese estado; Ctrl+A S lo guarda
  --wasm FICHERO     nucleo (build/v86_64.wasm)`;

const args = {};
for(let i = 2; i < process.argv.length; i++)
{
    const k = process.argv[i].replace(/^--/, "");
    if(k === "help" || !process.argv[i].startsWith("--")) { console.log(HELP); process.exit(k === "help" ? 0 : 1); }
    args[k] = ["readonly", "no-acpi"].includes(k) ? true : process.argv[++i];
}

/** Disco en un fichero, con la interfaz de buffer de v86 */
class FileDisk
{
    constructor(file, writable)
    {
        this.fd = fs.openSync(file, writable ? "r+" : "r");
        this.byteLength = Math.floor(fs.fstatSync(this.fd).size / 512) * 512;
        this.overlay = writable ? null : new Map();
    }
    load() { this.onload && this.onload({}); }
    read(offset, len)
    {
        const b = new Uint8Array(len);
        fs.readSync(this.fd, b, 0, len, offset);
        if(this.overlay) for(let i = 0; i < len; i += 512)
        {
            const s = this.overlay.get(offset + i);
            if(s) b.set(s, i);
        }
        return b;
    }
    // La respuesta no puede llegar dentro de la propia orden: el controlador aun la esta procesando
    get(offset, len, fn) { const b = this.read(offset, len); setImmediate(() => fn(b)); }
    get_and_cache(offset, len, fn) { fn(this.read(offset, len)); }
    get_from_cache(offset, len) { return this.read(offset, len); }
    set(offset, data, fn)
    {
        if(this.overlay) for(let i = 0; i < data.length; i += 512) this.overlay.set(offset + i, data.slice(i, i + 512));
        else fs.writeSync(this.fd, data, 0, data.length, offset);
        fn();
    }
    get_buffer(fn) { fn(); }
    get_state() { return this.overlay ? [...this.overlay] : []; }
    set_state(s) { if(this.overlay) this.overlay = new Map(s); }
    sync() { if(!this.overlay) fs.fsyncSync(this.fd); }
}

const parse_size = s => parseFloat(s) * ({ M: 1 << 20, G: 1 << 30 }[s.slice(-1).toUpperCase()] || 1);
const read = f => { const b = fs.readFileSync(f); return b.buffer.slice(b.byteOffset, b.byteOffset + b.length); };

let disk;
if(args.disk)
{
    if(!fs.existsSync(args.disk))
    {
        if(!args.size) { console.error(`No existe ${args.disk} (usa --size para crearlo)`); process.exit(1); }
        fs.closeSync(fs.openSync(args.disk, "w"));
        fs.truncateSync(args.disk, parse_size(args.size)); // hueco: solo ocupa lo que se escribe
    }
    disk = new FileDisk(args.disk, !args.readonly);
}

const { V86 } = await import("../src/browser/starter.js");
const options = {
    wasm_path: args.wasm || path.join(ROOT, "build/v86_64.wasm"),
    memory_size: (parseInt(args.mem, 10) || 1024) << 20,
    vga_memory_size: 16 << 20,
    acpi: !args["no-acpi"],
    bios: { buffer: read(path.join(ROOT, "bios/seabios.bin")) },
    vga_bios: { buffer: read(path.join(ROOT, "bios/vgabios.bin")) },
    boot_order: args.cd ? 0x213 : 0x201,
    smp_cpus: parseInt(args.cpus, 10) || 1,
    disable_speaker: true,
    net_device: { type: "none" },
    autostart: true,
};
if(disk) options.hda = disk;
if(args.cd) options.cdrom = new FileDisk(args.cd, false);
if(args.kernel) options.bzimage = { buffer: read(args.kernel) };
if(args.initrd) options.initrd = { buffer: read(args.initrd) };
if(args.cmdline) options.cmdline = args.cmdline;
if(args.state && fs.existsSync(args.state)) options.initial_state = { buffer: read(args.state) };

const log = console.log;
console.log = console.debug = (...a) => { if(process.env.V64_LOG) console.error(...a); };
const emulator = new V86(options);

function quit()
{
    if(process.stdin.isTTY) process.stdin.setRawMode(false);
    disk && disk.sync();
    process.exit(0);
}
emulator.add_listener("serial0-output-byte", b => process.stdout.write(Uint8Array.of(b)));
emulator.add_listener("acpi-poweroff", () => { log("\r\n[v64] apagado"); quit(); });

let prefix = false;
if(process.stdin.isTTY) process.stdin.setRawMode(true);
process.stdin.on("data", async data => {
    for(const b of data)
    {
        if(prefix)
        {
            prefix = false;
            if(b === 0x78 || b === 0x58) { await emulator.stop(); quit(); }
            if((b === 0x73 || b === 0x53) && args.state)
            {
                await emulator.stop();
                await new Promise(r => setImmediate(r)); // entregar lecturas en curso
                const state = await emulator.save_state();
                fs.writeFileSync(args.state + ".tmp", new Uint8Array(state));
                fs.renameSync(args.state + ".tmp", args.state);
                disk && disk.sync();
                log(`\r\n[v64] estado guardado (${(state.byteLength / 1e6).toFixed(0)} MB)\r`);
                emulator.run();
            }
            if(b !== 1) continue;
        }
        else if(b === 1) { prefix = true; continue; }
        emulator.bus.send("serial0-input", b);
    }
});
process.on("SIGTERM", quit);
