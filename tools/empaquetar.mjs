#!/usr/bin/env bun
// Junta v64-node.mjs, el nucleo WebAssembly y las BIOS en un solo ejecutable que no necesita instalar
// nada ni permisos de administrador. Lleva dentro el motor de Bun, que es quien compila lo que genera el JIT.
//
//   bun tools/empaquetar.mjs                        ejecutable para este sistema, en build/v64
//   bun tools/empaquetar.mjs bun-windows-x64        para Windows, en build/v64.exe (descarga Bun para Windows)
import fs from "node:fs";
import path from "node:path";
import { VIEWER_FILES } from "./host/pantalla.mjs";

const root = path.join(import.meta.dir, ".."), target = process.argv[2];
const assets = ["build/v86_64.wasm", "bios/seabios.bin", "bios/vgabios.bin", "bios/ovmf.fd.gz", "tools/host/visor.html", ...VIEWER_FILES];
const entry = path.join(root, "build/v64-empaquetado.mjs");
const from = f => JSON.stringify(path.join(root, f));
fs.writeFileSync(entry,
    assets.map((f, i) => `import a${i} from ${from(f)} with { type: "file" };\n`).join("") +
    `globalThis.V64_ASSETS = { ${assets.map((f, i) => `${JSON.stringify(f)}: a${i}`).join(", ")} };\n` +
    `await import(${from("tools/v64-node.mjs")});\n`);
const outfile = path.join(root, "build", target?.includes("windows") ? "v64.exe" : "v64");
const result = await Bun.build({
    entrypoints: [entry],
    // solo se usan al depurar
    plugins: [{ name: "depuracion", setup: b => { b.onResolve({ filter: /(capstone-x86\.min\.js|libwabt\.cjs)$/ }, a => ({ path: a.path, external: true })); } }],
    compile: { outfile, ...(target ? { target } : {}) },
});
fs.rmSync(entry);
if(!result.success) { console.error(result.logs.join("\n")); process.exit(1); }
console.log(`${outfile} (${Math.round(fs.statSync(outfile).size / 1e6)} MB)`);
