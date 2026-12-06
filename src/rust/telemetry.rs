#![allow(dead_code)]

#[repr(C)]
#[derive(Copy, Clone, Default)]
pub struct TelemetryCounters {
    pub interp_instructions: u64,
    pub jit_entries: u64,
    pub jit_pages_compiled: u64,
    pub jit_blocks_compiled: u64,
    pub jit_wasm_bytes_total: u64,
    pub jit_codegen_calls: u64,
    pub jit_codegen_time_us: u64,
    pub jit_stackifier_time_us: u64,
    pub tlb_fast_hits: u64,
    pub tlb_misses: u64,
    pub tlb_flushes: u64,
    pub page_faults: u64,
    pub mmio_exits: u64,
}

static mut TELEMETRY: TelemetryCounters = TelemetryCounters {
    interp_instructions: 0,
    jit_entries: 0,
    jit_pages_compiled: 0,
    jit_blocks_compiled: 0,
    jit_wasm_bytes_total: 0,
    jit_codegen_calls: 0,
    jit_codegen_time_us: 0,
    jit_stackifier_time_us: 0,
    tlb_fast_hits: 0,
    tlb_misses: 0,
    tlb_flushes: 0,
    page_faults: 0,
    mmio_exits: 0,
};

#[inline(always)]
pub fn now_ms() -> f64 { 0.0 }

#[inline(always)]
pub fn record_jit_compile(blocks: u32, wasm_bytes: usize, codegen_ms: f64, stackifier_ms: f64) {
    #[cfg(feature = "profiler")]
    unsafe {
        TELEMETRY.jit_pages_compiled += 1;
        TELEMETRY.jit_blocks_compiled += blocks as u64;
        TELEMETRY.jit_wasm_bytes_total += wasm_bytes as u64;
        TELEMETRY.jit_codegen_calls += 1;
        TELEMETRY.jit_codegen_time_us += (codegen_ms * 1000.0) as u64;
        TELEMETRY.jit_stackifier_time_us += (stackifier_ms * 1000.0) as u64;
    }
    #[cfg(not(feature = "profiler"))]
    let _ = (blocks, wasm_bytes, codegen_ms, stackifier_ms);
}

#[inline(always)]
pub fn record_tlb_miss() {
    #[cfg(feature = "profiler")]
    unsafe {
        TELEMETRY.tlb_misses += 1;
    }
}

#[inline(always)]
pub fn record_tlb_flush() {
    #[cfg(feature = "profiler")]
    unsafe {
        TELEMETRY.tlb_flushes += 1;
    }
}

#[inline(always)]
pub fn record_page_fault() {
    #[cfg(feature = "profiler")]
    unsafe {
        TELEMETRY.page_faults += 1;
    }
}

#[inline(always)]
pub fn record_mmio_exit() {
    #[cfg(feature = "profiler")]
    unsafe {
        TELEMETRY.mmio_exits += 1;
    }
}

#[no_mangle]
pub extern "C" fn telemetry_get_ptr() -> *const TelemetryCounters { core::ptr::addr_of!(TELEMETRY) }

#[no_mangle]
pub extern "C" fn telemetry_reset() {
    unsafe {
        TELEMETRY = TelemetryCounters::default();
    }
}
