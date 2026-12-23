#!/usr/bin/env node
// v64 fuera del navegador: el mismo nucleo x86-64 (WebAssembly, con su JIT) sobre Bun o Node.js.
// No necesita permisos de administrador: basta con Bun, o con Node 20 o posterior, en una carpeta
// del usuario. En los ejemplos se puede escribir `bun` en lugar de `node`.
//
//   node tools/v64-node.mjs --disk ubuntu.img --kernel vmlinuz --cmdline "console=ttyS0 root=/dev/sda rw"
//   node tools/v64-node.mjs --cd instalador.iso --disk disco.img --size 20G --screen
//
// La consola serie (COM1) sale en el terminal. Salir: Ctrl+A y luego X. Guardar el estado: Ctrl+A y
// luego S (con --state).
import fs from "node:fs";
import zlib from "node:zlib";
import path from "node:path";
import url from "node:url";
import { FileDisk, LayerDisk } from "./host/discos.mjs";
import { share9p, folder_cd } from "./host/carpeta.mjs";
import { Nat } from "./host/red.mjs";

globalThis.DEBUG = false;
const ROOT = path.join(path.dirname(url.fileURLToPath(import.meta.url)), "..");
// En el ejecutable unico (tools/empaquetar.mjs) los archivos del proyecto van dentro
const asset = f => globalThis.V64_ASSETS?.[f] || path.join(ROOT, f);
const HELP = `Uso: ${globalThis.V64_ASSETS ? "v64" : "node tools/v64-node.mjs"} [opciones]
 Arranque
  --kernel FICHERO   nucleo Linux (bzImage)   --initrd FICHERO   --cmdline TEXTO
  --cd RUTA          ISO en el CD-ROM (arranca primero del CD), o una carpeta como CD de datos
  --uefi [FICHERO]   firmware UEFI en vez de BIOS (OVMF incluido, u otro .fd para i440FX)
  --uefi-vars FICH   guarda ahi las variables de UEFI (orden de arranque...); se crea si no existe
  --state FICHERO    si existe, continua desde ese estado; Ctrl+A S lo guarda
 Maquina
  --mem MB           memoria (1024)           --no-acpi          sin ACPI
  --cpus N           CPU virtuales, 1-8 (1); se turnan en un solo hilo, no aceleran nada
  --usb              teclado y tableta USB 3 (xHCI) ademas de los PS/2
  --screen [PUERTO]  pantalla, teclado y raton en una pestana del navegador
  --capture FICHERO  guarda la pantalla cada 5 s (.png; .txt en modo texto)
  --keys FICHERO     teclea lo que se vaya anadiendo a ese fichero (una linea por orden, ver AGENTS.md)
 Disco
  --disk FICHERO     disco IDE (imagen RAW, lectura y escritura)
  --size N[M|G]      crea el disco con ese tamano si no existe
  --readonly         no escribir en el disco (los cambios se pierden al salir)
  --layer FICHERO    guarda los cambios en este fichero (se crea si no existe) y no toca --disk
  --flatten SALIDA   junta --disk y --layer en una imagen RAW nueva y termina
  --disk-bus TIPO    ide (por defecto), ahci (SATA) o nvme; de nvme solo se arranca con --uefi
 Red y archivos
  --net TIPO         virtio (por defecto), e1000 (Intel; Windows 7 trae su controlador), ne2k o none
  --forward A:B      el puerto A de este equipo entra al puerto B del invitado (se puede repetir)
  --host-access      el invitado puede usar los servicios de este equipo en 10.0.2.2
  --share CARPETA    carpeta compartida con Linux:  mount -t 9p -o trans=virtio host9p /mnt
  --share-ro         la carpeta compartida es de solo lectura
 Otros
  --wasm FICHERO     nucleo (build/v86_64.wasm)`;

const FLAGS = ["readonly", "no-acpi", "host-access", "share-ro", "usb", "help"];
const VALUES = ["disk", "size", "cd", "kernel", "initrd", "cmdline", "mem", "cpus", "state", "wasm", "layer", "flatten", "net", "forward", "share", "capture", "keys", "disk-bus", "uefi-vars"];
const die = m => { console.error(m); process.exit(1); };
const [major, minor] = (process.versions.bun || "9.9").split(".").map(Number);
if(major < 1 || major === 1 && minor < 5)
{
    // Con Bun 1.4.4, su optimizador de WebAssembly da el indicador de cero equivocado (detectado con
    // tests/v64/difftest): el sistema invitado calcularia mal sin avisar
    die(`Bun ${process.versions.bun} tiene un fallo que produce calculos erroneos. Actualiza a Bun 1.5 o posterior (bun upgrade), o usa Node.js.`);
}
const args = { forward: [] };
for(let i = 2; i < process.argv.length; i++)
{
    const k = process.argv[i].replace(/^--/, ""), next = process.argv[i + 1];
    if(!process.argv[i].startsWith("--") || ![...FLAGS, ...VALUES, "screen", "uefi"].includes(k)) die(`Opcion desconocida: ${process.argv[i]}\n\n${HELP}`);
    if(FLAGS.includes(k)) args[k] = true;
    else if(k === "screen") args.screen = /^\d+$/.test(next || "") ? +process.argv[++i] : 0;
    else if(k === "uefi") args.uefi = next && !next.startsWith("--") ? process.argv[++i] : true;
    else if(next === undefined) die(`Falta el valor de --${k}`);
    else if(k === "forward")
    {
        const m = next.match(/^(\d+):(\d+)$/);
        if(!m) die(`--forward ${next}: se espera PUERTO_DE_ESTE_EQUIPO:PUERTO_DEL_INVITADO`);
        args.forward.push([+m[1], +m[2]]); i++;
    }
    else args[k] = process.argv[++i];
}
if(args.help) { console.log(HELP); process.exit(0); }
args.net ||= "virtio";
if(!["virtio", "e1000", "ne2k", "none"].includes(args.net)) die("--net admite virtio, e1000, ne2k o none");

args["disk-bus"] ||= "ide";
if(!["ide", "ahci", "nvme"].includes(args["disk-bus"])) die("--disk-bus admite ide, ahci o nvme");

const parse_size = s => parseFloat(s) * ({ M: 1 << 20, G: 1 << 30 }[s.slice(-1).toUpperCase()] || 1);
const read = f => { const b = fs.readFileSync(f); return b.buffer.slice(b.byteOffset, b.byteOffset + b.length); };

let disk;
if(args.layer && !args.disk) die("--layer necesita el disco base en --disk");
if(args.disk)
{
    if(!fs.existsSync(args.disk))
    {
        if(!args.size || args.layer) die(`No existe ${args.disk}` + (args.layer ? "" : " (usa --size para crearlo)"));
        fs.closeSync(fs.openSync(args.disk, "w"));
        fs.truncateSync(args.disk, parse_size(args.size)); // hueco: solo ocupa lo que se escribe
    }
    try
    {
        if(args.layer && !fs.existsSync(args.layer)) LayerDisk.create(args.layer, args.disk);
        disk = args.layer ? new LayerDisk(args.layer, args.disk) : new FileDisk(args.disk, !args.readonly);
    }
    catch(e) { die(e.message); }
}
if(args.flatten)
{
    if(!args.layer) die("--flatten necesita --disk y --layer");
    disk.flatten(args.flatten);
    console.log(`Creado ${args.flatten}`);
    process.exit(0);
}

let firmware;
if(args.uefi)
{
    firmware = args.uefi === true ? zlib.gunzipSync(fs.readFileSync(asset("bios/ovmf.fd.gz"))) : fs.readFileSync(args.uefi);
    if(firmware.length <= 1 << 20) die("--uefi: no parece un firmware UEFI (OVMF.fd ocupa 2 o 4 MB)");
    firmware = new Uint8Array(firmware).slice();
    if(args["uefi-vars"] && fs.existsSync(args["uefi-vars"])) firmware.set(fs.readFileSync(args["uefi-vars"]));
}
else if(args["uefi-vars"]) die("--uefi-vars necesita --uefi");

if(parseInt(args.mem, 10) > 2048) console.error("[v64] --mem: el maximo son 2048 MB; se usan 2048");

const { V86 } = await import("../src/browser/starter.js");
const cd_folder = args.cd && fs.statSync(args.cd).isDirectory();
const options = {
    wasm_path: args.wasm || asset("build/v86_64.wasm"),
    memory_size: (parseInt(args.mem, 10) || 1024) * (1 << 20),
    vga_memory_size: 16 << 20,
    acpi: !args["no-acpi"],
    bios: { buffer: firmware ? firmware.buffer : read(asset("bios/seabios.bin")) },
    vga_bios: { buffer: read(asset("bios/vgabios.bin")) },
    boot_order: args.cd && !cd_folder ? 0x213 : 0x201,
    smp_cpus: parseInt(args.cpus, 10) || 1,
    disable_speaker: true,
    net_device: { type: args.net },
    autostart: true,
};
if(disk) { options.hda = disk; options.ahci = args["disk-bus"] === "ahci"; options.nvme = args["disk-bus"] === "nvme"; }
options.xhci = !!args.usb;
if(args.cd) options.cdrom = cd_folder ? folder_cd(args.cd) : new FileDisk(args.cd, false);
if(args.share) options.filesystem = { handle9p: share9p(args.share, !!args["share-ro"]) };
if(args.kernel) options.bzimage = { buffer: read(args.kernel) };
if(args.initrd) options.initrd = { buffer: read(args.initrd) };
if(args.cmdline) options.cmdline = args.cmdline;
if(args.state && fs.existsSync(args.state)) options.initial_state = { buffer: read(args.state) };

if(process.env.V64_OPTS) Object.assign(options, JSON.parse(process.env.V64_OPTS)); // depuracion
const log = console.log;
console.log = console.debug = (...a) => { if(process.env.V64_LOG) console.error(...a); };
let screen, serve_screen;
let capture;
if(args.screen !== undefined || args.capture)
{
    const m = await import("./host/pantalla.mjs");
    if(args.screen !== undefined) serve_screen = m.serve_screen;
    capture = m.capture;
    screen = new m.RemoteScreen();
    options.screen = { adapter: screen };
}
const emulator = new V86(options);
if(args.net !== "none")
{
    const nat = new Nat(f => emulator.bus.send("net0-receive", f), { host: !!args["host-access"], ports: args.forward });
    emulator.add_listener("net0-send", f => nat.receive(f));
}
if(args.capture) setInterval(() => {
    try { if(emulator.is_running()) capture(emulator, screen, args.capture); }
    catch(e) { console.error("captura: " + e.message); }
}, 5000).unref();
if(args.keys)
{
    // "texto ..." escribe, "teclas 0x1D 0x38 ..." envia codigos de teclado, "raton dx dy" y "clic"
    fs.writeFileSync(args.keys, "");
    let done = 0, busy = false;
    setInterval(async () => {
        if(busy) return; // aun tecleando lo anterior
        busy = true;
        const lines = fs.readFileSync(args.keys, "utf8").split("\n");
        while(done < lines.length - 1)
        {
            const line = lines[done++].replace(/\r$/, ""), [cmd, ...rest] = line.split(" ");
            if(cmd === "texto") await emulator.keyboard_send_text(line.slice(6), 30);
            else if(cmd === "intro") await emulator.keyboard_send_scancodes([0x1C, 0x9C]);
            else if(cmd === "teclas") await emulator.keyboard_send_scancodes(rest.map(Number), 30);
            else if(cmd === "raton") emulator.bus.send("mouse-delta", rest.map(Number));
            else if(cmd === "clic") { emulator.bus.send("mouse-click", [true, false, false]); setTimeout(() => emulator.bus.send("mouse-click", [false, false, false]), 100); }
            else if(cmd) console.error(`--keys: orden desconocida: ${line}`);
        }
        busy = false;
    }, 500).unref();
}
if(serve_screen) emulator.add_listener("emulator-ready", () => {
    serve_screen(emulator, screen, args.screen, asset).then(
        u => process.stderr.write(`\r\n[v64] Pantalla: ${u}\r\n`),
        e => process.stderr.write(`\r\n[v64] No se pudo abrir la pantalla: ${e.message}\r\n`));
});

// La zona de variables va al principio de la imagen y termina donde empieza el codigo (OVMF de 2 o 4 MB)
function save_uefi_vars()
{
    const flash = args["uefi-vars"] && emulator.v86.cpu.flash;
    if(!flash || !flash.dirty) return;
    fs.writeFileSync(args["uefi-vars"], flash.data().subarray(0, flash.size >= 4 << 20 ? 0x84000 : 0x20000));
    flash.dirty = false;
}
if(args["uefi-vars"]) setInterval(save_uefi_vars, 10000).unref();

function quit()
{
    if(process.stdin.isTTY) process.stdin.setRawMode(false);
    disk && disk.sync();
    save_uefi_vars();
    process.exit(0);
}
emulator.add_listener("serial0-output-byte", b => process.stdout.write(Uint8Array.of(b)));
emulator.add_listener("acpi-poweroff", () => { log("\r\n[v64] apagado"); quit(); });

let prefix = false;
if(process.stdin.isTTY) process.stdin.setRawMode(true);
const ready = new Promise(r => emulator.add_listener("emulator-ready", r)); // no perder lo tecleado antes
process.stdin.on("data", async data => {
    await ready;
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
