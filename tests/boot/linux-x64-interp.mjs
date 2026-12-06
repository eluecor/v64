#!/usr/bin/env node
/**
 * Hito Clave 1 (Fase 3): Arranque de Linux x86-64 en modo intérprete puro (`disable_jit: true`).
 *
 * Ejemplo con ISO de Alpine Linux x86_64:
 *   node tests/boot/linux-x64-interp.mjs \
 *     --iso images/alpine-virt-x86_64.iso \
 *     --memory 512 \
 *     --wasm build/v86_64-debug.wasm \
 *     --prompt "localhost login:"
 */

import fs from "node:fs";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { V86 } from "../../build/libv86.mjs";

function parseArgs(argv)
{
    const args = {
        iso: "images/alpine-virt-x86_64.iso",
        bios: "bios/seabios.bin",
        vgaBios: "bios/vgabios.bin",
        wasm: "build/v86_64-debug.wasm",
        memoryMb: 512,
        prompt: "login:",
        timeoutSec: 300,
    };
    for(let i = 2; i < argv.length; i++)
    {
        const k = argv[i];
        if(k === "--iso") args.iso = argv[++i];
        else if(k === "--wasm") args.wasm = argv[++i];
        else if(k === "--memory") args.memoryMb = Number(argv[++i]);
        else if(k === "--prompt") args.prompt = argv[++i];
        else if(k === "--timeout") args.timeoutSec = Number(argv[++i]);
    }
    return args;
}

const opts = parseArgs(process.argv);
for(const f of [opts.iso, opts.bios, opts.vgaBios, opts.wasm])
{
    if(!fs.existsSync(f))
    {
        console.error(`[ERROR] Falta archivo requerido: ${path.resolve(f)}`);
        process.exit(1);
    }
}

const t0 = performance.now();
let serialLog = "";
let done = false;

console.log(`[Hito 1] Arrancando ${opts.iso} con ${opts.wasm} (${opts.memoryMb} MB, JIT=OFF)...`);

const emulator = new V86({
    wasm_path: opts.wasm,
    bios: { url: opts.bios },
    vga_bios: { url: opts.vgaBios },
    cdrom: { url: opts.iso },
    memory_size: opts.memoryMb * 1024 * 1024,
    vga_memory_size: 8 * 1024 * 1024,
    disable_jit: true,
    autostart: true,
});

const timer = setTimeout(() => {
    if(!done)
    {
        done = true;
        console.error(`\n[TIMEOUT] No se alcanzó "${opts.prompt}" tras ${opts.timeoutSec}s.`);
        emulator.destroy();
        process.exit(2);
    }
}, opts.timeoutSec * 1000);

emulator.add_listener("serial0-output-byte", (byte) => {
    if(done) return;
    const ch = String.fromCharCode(byte);
    process.stdout.write(ch);
    serialLog += ch;
    if(serialLog.length > 16384) serialLog = serialLog.slice(-8192);

    if(serialLog.includes(opts.prompt))
    {
        done = true;
        clearTimeout(timer);
        const elapsed = ((performance.now() - t0) / 1000).toFixed(2);
        console.log(`\n[EXITO - HITO CLAVE 1] Linux x86-64 alcanzó "${opts.prompt}" en ${elapsed}s (intérprete puro).`);
        emulator.destroy();
        process.exit(0);
    }
});
