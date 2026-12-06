#!/usr/bin/env node
/**
 * Compara dos reportes JSON generados por benchmarks de arranque.
 * Uso: node tests/benchmark/compare.mjs <baseline.json> <candidate.json>
 */
import fs from "node:fs";

const [basePath, nextPath] = process.argv.slice(2);
if(!basePath || !nextPath)
{
    console.error("Uso: node tests/benchmark/compare.mjs <baseline.json> <candidate.json>");
    process.exit(1);
}

const base = JSON.parse(fs.readFileSync(basePath, "utf8"));
const next = JSON.parse(fs.readFileSync(nextPath, "utf8"));

function delta(label, a, b, lowerIsBetter = true)
{
    if(a == null || b == null || a === 0) return;
    const pct = ((b - a) / a) * 100;
    const improved = lowerIsBetter ? pct < 0 : pct > 0;
    const sign = pct > 0 ? "+" : "";
    const tag = improved ? "MEJORA" : "REGRESION";
    console.log(
        `${label.padEnd(30)} | ${String(a).padStart(10)} -> ${String(b).padStart(10)} | ${sign}${pct.toFixed(2)}% [${tag}]`
    );
}

console.log("=== Comparativa de Rendimiento v86 ===");
delta("Boot time (ms)", base.metrics.boot_time_ms, next.metrics.boot_time_ms, true);
delta("Avg codegen (ms/page)", base.metrics.avg_codegen_ms_per_page, next.metrics.avg_codegen_ms_per_page, true);
delta("Avg wasm size (bytes/page)", base.metrics.avg_wasm_bytes_per_page, next.metrics.avg_wasm_bytes_per_page, true);

if(base.metrics.telemetry && next.metrics.telemetry)
{
    delta("Total codegen time (ms)", base.metrics.telemetry.jit_codegen_time_ms, next.metrics.telemetry.jit_codegen_time_ms, true);
    delta("Stackifier time (ms)", base.metrics.telemetry.jit_stackifier_time_ms, next.metrics.telemetry.jit_stackifier_time_ms, true);
    delta("JIT pages compiled", base.metrics.telemetry.jit_pages_compiled, next.metrics.telemetry.jit_pages_compiled, true);
    delta("TLB misses", base.metrics.telemetry.tlb_misses, next.metrics.telemetry.tlb_misses, true);
}
