use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::iter::FromIterator;
use std::mem::{self, MaybeUninit};
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;
use std::sync::{Mutex, MutexGuard};

use crate::analysis;
use crate::analysis::AnalysisType;
use crate::codegen;
use crate::control_flow;
use crate::control_flow::WasmStructure;
use crate::cpu::cpu;
use crate::cpu::global_pointers;
use crate::cpu::memory;
use crate::cpu_context::CpuContext;
use crate::jit_instructions;
use crate::opstats;
use crate::page::Page;
use crate::profiler;
use crate::profiler::stat;
use crate::state_flags::CachedStateFlags;
use crate::wasmgen::wasm_builder::{Label, WasmBuilder, WasmLocal};

#[derive(Copy, Clone, Eq, Hash, PartialEq)]
#[repr(transparent)]
pub struct WasmTableIndex(u16);
impl WasmTableIndex {
    pub fn to_u16(self) -> u16 { self.0 }
}

mod unsafe_jit {
    use super::{CachedStateFlags, WasmTableIndex};

    #[link(wasm_import_module = "env")]
    extern "C" {
        pub fn codegen_finalize(
            wasm_table_index: WasmTableIndex,
            phys_addr: u32,
            state_flags: CachedStateFlags,
            ptr: u32,
            len: u32,
        );
        pub fn jit_clear_func(wasm_table_index: WasmTableIndex);
        pub fn codegen_finalize_batch(batch_id: u32, ptr: u32, len: u32, idx_ptr: u32, count: u32);
    }
}

fn codegen_finalize(
    wasm_table_index: WasmTableIndex,
    phys_addr: u32,
    state_flags: CachedStateFlags,
    ptr: u32,
    len: u32,
) {
    unsafe { unsafe_jit::codegen_finalize(wasm_table_index, phys_addr, state_flags, ptr, len) }
}

pub fn jit_clear_func(wasm_table_index: WasmTableIndex) {
    unsafe { unsafe_jit::jit_clear_func(wasm_table_index) }
}

static mut JIT_DISABLED: bool = false;

// Maximum number of pages per wasm module. Necessary for the following reasons:
// - There is an upper limit on the size of a single function in wasm (currently ~7MB in all browsers)
//   See https://github.com/WebAssembly/design/issues/1138
// - v8 poorly handles large br_table elements and OOMs on modules much smaller than the above limit
//   See https://bugs.chromium.org/p/v8/issues/detail?id=9697 and https://bugs.chromium.org/p/v8/issues/detail?id=9141
//   Will hopefully be fixed in the near future by generating direct control flow
static mut MAX_PAGES: u32 = 3;

static mut JIT_USE_LOOP_SAFETY: bool = true;

pub static mut MAX_EXTRA_BASIC_BLOCKS: u32 = 250;

pub const MAX_BASIC_BLOCKS_PER_MODULE: usize = 350;
pub const MAX_DISPATCHER_ENTRIES: usize = 128;
pub const MAX_JIT_COMPILATIONS_PER_TICK: u32 = 2;

static mut JIT_COMPILATIONS_THIS_TICK: u32 = 0;

#[cfg(feature = "x86_64")]
static mut JIT64: Option<crate::jit64::pipeline::Jit64Engine> = None;

#[cfg(feature = "x86_64")]
#[allow(static_mut_refs)]
pub fn get_jit64() -> &'static mut crate::jit64::pipeline::Jit64Engine {
    unsafe { JIT64.get_or_insert_with(crate::jit64::pipeline::Jit64Engine::new) }
}

#[cfg(feature = "x86_64")]
#[allow(dead_code)]
pub fn jit64_lookup_cached(phys_addr: u32, is_user: bool) -> Option<u32> {
    let page = crate::addr::PhysPage::from_u32(phys_addr >> 12);
    let offset = (phys_addr & 0xFFF) as u16;
    let mode = crate::jit64::mode_cache::JitModeKey::new(true, false, is_user, true, false);
    get_jit64().lookup_block(page, offset, mode)
}

/// RIP virtual para el que se compilo cada bloque JIT64: el codigo generado incrusta RIP
/// absolutos, asi que una misma pagina fisica mapeada en otra direccion virtual (otra
/// instancia de una biblioteca, codigo reubicado) no puede reutilizar el bloque.
#[cfg(feature = "x86_64")]
pub static mut JIT64_BLOCK_COUNT: [u32; WASM_TABLE_SIZE as usize] = [0; WASM_TABLE_SIZE as usize];
/// Bloques con instrucciones interpretadas dentro: el verificador no puede repetirlos (esas
/// instrucciones tocan estado que su instantanea no guarda: GS, x87, segmentos...).
pub static mut JIT64_BLOCK_INTERP: [bool; WASM_TABLE_SIZE as usize] = [false; WASM_TABLE_SIZE as usize];
pub static mut JIT64_BLOCK_EXIT: [u8; WASM_TABLE_SIZE as usize] = [0; WASM_TABLE_SIZE as usize];
pub static mut JIT64_EXIT_HIST: [u64; 16] = [0; 16];
pub static mut JIT64_TRANS: [u64; 16] = [0; 16];
pub static mut JIT64_EXIT_INSNS: [u64; 16] = [0; 16];
/// Modo verificacion: cada bloque JIT64 se compara con el interprete (lento; solo depuracion)
#[cfg(feature = "x86_64")]
pub static mut JIT64_VERIFY: bool = false;
#[cfg(feature = "x86_64")]
pub static mut JIT64_LAST_INDEX: u32 = 0;
#[cfg(feature = "x86_64")]
pub static mut JIT64_VERIFY_TIMES: [u8; WASM_TABLE_SIZE as usize] = [0; WASM_TABLE_SIZE as usize];

#[no_mangle]
#[cfg(feature = "x86_64")]
pub unsafe fn jit64_set_verify(on: bool) { JIT64_VERIFY = on; }

#[cfg(feature = "x86_64")]
pub static mut JIT64_DISABLE_MASK: u32 = 0;

#[no_mangle]
#[cfg(feature = "x86_64")]
pub unsafe fn jit64_set_disable_mask(m: u32) { JIT64_DISABLE_MASK = m; }

#[cfg(feature = "x86_64")]
pub static mut JIT64_BLOCK_RIP: [u64; WASM_TABLE_SIZE as usize] = [u64::MAX; WASM_TABLE_SIZE as usize];

/// Mapa de bits de paginas fisicas con algun bloque JIT64 registrado (evita traducir y
/// buscar en la cache en cada instruccion de paginas sin codigo compilado).
#[cfg(feature = "x86_64")]
pub static mut JIT64_STATS: [u64; 16] = [0; 16]; // [bloques ejecutados, compilaciones, fallos de rip, instr en bloques]
#[cfg(feature = "x86_64")]
pub static mut JIT64_INVALIDATIONS: u64 = 0;
#[cfg(feature = "x86_64")]
pub static mut JIT64_PAGE_BITS: [u64; 16384] = [0; 16384];

#[cfg(feature = "x86_64")]
#[inline(always)]
pub unsafe fn jit64_page_bit(page: u32) -> bool {
    let p = page as usize;
    p < 16384 * 64 && JIT64_PAGE_BITS[p >> 6] & (1u64 << (p & 63)) != 0
}

#[cfg(feature = "x86_64")]
#[inline(always)]
unsafe fn jit64_rip_phys(rip: u64, is_user: bool) -> Option<u32> {
    let c = &crate::cpu::x86_64::CPU64;
    if c.rip_cache_valid && c.rip_cache_page == rip & !0xFFF && (c.rip_cache_cpl == 3) == is_user {
        return Some(c.rip_cache_phys_base | (rip as u32 & 0xFFF));
    }
    crate::paging::mmu64::translate_address64(rip, false, is_user, true, false, true).ok()
}

#[cfg(feature = "x86_64")]
/// Cache de despacho por RIP virtual (directa): evita traducir RIP, mirar el mapa de bits
/// de paginas y buscar en la tabla hash fisica en cada bloque. Una entrada vale mientras no
/// cambie la traduccion (JIT64_DC_EPOCH sube con cada invalidacion de TLB, salvo cambios de
/// CR3 con PCID sin vaciado: las entradas de usuario guardan el CR3) y el bloque no se libere
/// (JIT64_BLOCK_SERIAL).
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Jit64Dc {
    rip: u64,
    /// pagina fisica (base) a la que traducia `rip` al guardar la entrada
    phys: u32,
    serial: u32,
    idx: u32,
    user: u32,
    /// JIT64_DISPATCH_EPOCH en la ultima comprobacion completa: si coincide, la entrada vale
    /// sin volver a mirar la TLB ni la serie del bloque
    epoch: u32,
    _pad: u32,
}
/// Sube cuando cambia o se quita alguna traduccion (junto con la JTLB) o se libera un bloque
pub static mut JIT64_DISPATCH_EPOCH: u32 = 1;
pub const JIT64_DC_SIZE: usize = 1 << 15;
/// Sube cada vez que se registra un bloque JIT64 nuevo (invalida las entradas negativas)
pub static mut JIT64_COMPILE_GEN: u32 = 1;
#[cfg(feature = "x86_64")]
pub static mut JIT64_DC: [Jit64Dc; JIT64_DC_SIZE] =
    [Jit64Dc { rip: u64::MAX, phys: 0, serial: 0, idx: 0, user: 0, epoch: 0, _pad: 0 }; JIT64_DC_SIZE];
pub static mut JIT64_DC_EPOCH: u32 = 1;
/// Depuracion: limite de bloques compilados (0 = tamano de la tabla) para forzar vaciados.
pub static mut JIT64_TABLE_CAP: u32 = 0;
#[no_mangle]
pub unsafe fn jit64_set_table_cap(n: u32) { JIT64_TABLE_CAP = n; }
pub static mut JIT64_BLOCK_SERIAL: [u32; WASM_TABLE_SIZE as usize] = [0; WASM_TABLE_SIZE as usize];

/// Estadisticas por bloque ejecutado (opcion jit64_stats): cuestan varios accesos a memoria en
/// cada despacho, asi que estan apagadas por defecto.
pub static mut JIT64_STATS_ON: bool = false;
#[no_mangle]
pub unsafe fn jit64_set_stats(on: bool) { JIT64_STATS_ON = on; }

/// El navegador admite llamadas de cola (lo comprueba el JS al arrancar)
pub static mut JIT64_TAILCALL: bool = false;
#[no_mangle]
pub unsafe fn jit64_set_tailcall(on: bool) { JIT64_TAILCALL = on; }

/// Bloques que se pueden encadenar por despacho antes de volver al bucle principal
pub const JIT64_CHAIN_MAX: u32 = 256;
pub static mut JIT64_CHAIN_LEFT: u32 = 0;

extern "C" fn jit64_chain_stop(_: i32) {}

#[cold]
#[inline(never)]
#[cfg(feature = "x86_64")]
unsafe fn jit64_stats_block(idx: u32) {
    // transiciones entre bloques: [mismo salto, misma pagina], por motivo de salida del anterior
    static mut PREV: (u8, u64) = (0, 0);
    let rip = crate::cpu::x86_64::CPU64.rip;
    let k = (PREV.0 & 7) as usize;
    JIT64_TRANS[k * 2] += 1;
    if rip >> 12 == PREV.1 >> 12 {
        JIT64_TRANS[k * 2 + 1] += 1;
    }
    PREV = (JIT64_BLOCK_EXIT[idx as usize], rip);
    JIT64_STATS[0] += 1;
    JIT64_STATS[3] += JIT64_BLOCK_COUNT[idx as usize] as u64;
    let r = (JIT64_BLOCK_EXIT[idx as usize] & 15) as usize;
    JIT64_EXIT_HIST[r] += 1;
    JIT64_EXIT_INSNS[r] += JIT64_BLOCK_COUNT[idx as usize] as u64;
}

/// Motivo de cada fallo de la cache de despacho: [otra direccion, negativa caducada, bloque
/// liberado, sin traduccion en la TLB, otra pagina fisica]
pub static mut JIT64_MISS: [u64; 6] = [0; 6];
#[cold]
#[inline(never)]
#[cfg(feature = "x86_64")]
unsafe fn jit64_stats_miss(rip: u64, is_user: bool) {
    let e = JIT64_DC[((rip ^ (rip >> 13)) as usize) & (JIT64_DC_SIZE - 1)];
    let k = if e.rip != rip || e.user != is_user as u32 { 0 }
    else if e.idx == u32::MAX && e.serial != JIT64_COMPILE_GEN { 1 }
    else if e.idx != u32::MAX && e.serial != JIT64_BLOCK_SERIAL[e.idx as usize] { 2 }
    else {
        let perms = crate::paging::mmu64::TLB64_VALID
            | if is_user { crate::paging::mmu64::TLB64_USER_OK } else { 0 };
        match crate::paging::mmu64::tlb64_lookup(rip, perms) { None => 3, _ => 4 }
    };
    JIT64_MISS[k] += 1;
}

/// Busca en la cache de despacho. Ok(Some) bloque, Ok(None) entrada negativa valida, Err fallo.
#[inline(always)]
#[cfg(feature = "x86_64")]
unsafe fn jit64_dc_lookup(rip: u64, is_user: bool) -> Result<Option<u32>, ()> {
    let h = ((rip ^ (rip >> 13)) as usize) & (JIT64_DC_SIZE - 1);
    let e = &*(&raw const JIT64_DC[h]);
    if e.rip != rip || e.user != is_user as u32 {
        return Err(());
    }
    if e.epoch == JIT64_DISPATCH_EPOCH {
        return Ok(Some(e.idx));
    }
    let negative = e.idx == u32::MAX;
    if e.serial
        != if negative { JIT64_COMPILE_GEN } else { JIT64_BLOCK_SERIAL[e.idx as usize] }
    {
        return Err(());
    }
    // La entrada se valida contra la TLB actual (no contra una epoca global): un INVLPG,
    // un cambio de CR3 o una pagina nueva con codigo ya no vacian toda la cache de despacho.
    let perms = crate::paging::mmu64::TLB64_VALID
        | if is_user { crate::paging::mmu64::TLB64_USER_OK } else { 0 };
    match crate::paging::mmu64::tlb64_lookup(rip, perms) {
        Some(p) if p & !0xFFF == e.phys => Ok(if negative {
            None
        }
        else {
            JIT64_DC[h].epoch = JIT64_DISPATCH_EPOCH;
            Some(e.idx)
        }),
        _ => Err(()),
    }
}

/// Llamada desde el final de cada bloque: indice de tabla del bloque siguiente (CPU64.rip), o de
/// la funcion vacia para volver al bucle principal (interrupcion pendiente, bloque sin compilar,
/// traduccion fuera de la TLB o presupuesto agotado).
#[no_mangle]
#[cfg(feature = "x86_64")]
pub unsafe fn jit64_chain(is_user: i32) -> i32 {
    if JIT64_CHAIN_LEFT != 0 && !cpu::IRQ_CHECK_PENDING {
        if let Ok(Some(idx)) = jit64_dc_lookup(crate::cpu::x86_64::CPU64.rip, is_user != 0) {
            JIT64_CHAIN_LEFT -= 1;
            if JIT64_STATS_ON {
                jit64_stats_block(idx);
                JIT64_STATS[14] += 1;
            }
            return idx as i32 + cpu::WASM_TABLE_OFFSET as i32;
        }
    }
    jit64_chain_stop as extern "C" fn(i32) as usize as i32
}

#[cfg(feature = "x86_64")]
pub unsafe fn jit64_try_dispatch(rip: u64, is_user: bool) -> bool {
    if JIT_DISABLED {
        return false;
    }
    let found = match jit64_dc_lookup(rip, is_user) {
        Ok(r) => r,
        Err(()) => {
            JIT64_STATS[9] += 1;
            if JIT64_STATS_ON {
                jit64_stats_miss(rip, is_user);
            }
            let phys_addr = match jit64_rip_phys(rip, is_user) {
                Some(p) => p,
                None => return false,
            };
            let h = ((rip ^ (rip >> 13)) as usize) & (JIT64_DC_SIZE - 1);
            let e = JIT64_DC[h];
            let r = if e.rip == rip
                && e.user == is_user as u32
                && e.idx != u32::MAX
                && e.phys == phys_addr & !0xFFF
                && e.serial == JIT64_BLOCK_SERIAL[e.idx as usize]
            {
                // solo faltaba la traduccion en la TLB: el bloque sigue siendo el mismo
                Some(e.idx)
            }
            else if jit64_page_bit(phys_addr >> 12) {
                jit64_lookup_cached(phys_addr, is_user)
            }
            else {
                None
            };
            JIT64_DC[h] = Jit64Dc {
                rip,
                phys: phys_addr & !0xFFF,
                serial: match r {
                    Some(i) => JIT64_BLOCK_SERIAL[i as usize],
                    None => JIT64_COMPILE_GEN,
                },
                idx: r.unwrap_or(u32::MAX),
                user: is_user as u32,
                // la traduccion se acaba de comprobar por la via completa
                epoch: if r.is_some() { JIT64_DISPATCH_EPOCH } else { 0 },
                _pad: 0,
            };
            r
        },
    };
    let Some(mut wasm_table_index) = found else { return false };
    // el codigo generado es relativo a RIP: vale para cualquier direccion virtual
    JIT64_LAST_INDEX = wasm_table_index;
    if JIT64_STATS_ON {
        JIT64_STATS[12] += 1;
        jit64_stats_block(wasm_table_index);
    }
    JIT64_CHAIN_LEFT = if JIT64_VERIFY { 0 } else { JIT64_CHAIN_MAX };
    crate::cpu::x86_64::JIT64_FAULT = 0;
    loop {
        cpu::wasm::call_indirect1(wasm_table_index as i32 + cpu::WASM_TABLE_OFFSET as i32, 0);
        if crate::cpu::x86_64::JIT64_FAULT != 0 {
            // el bloque se detuvo en una instruccion que provoca fallo de pagina: que la
            // ejecute el interprete (entregara el #PF correctamente)
            crate::cpu::x86_64::JIT64_FAULT = 0;
            return false;
        }
        // Bucle corto de bloque en bloque, sin las comprobaciones del bucle principal
        if JIT64_CHAIN_LEFT == 0
            || cpu::IRQ_CHECK_PENDING
            || cpu::STI_SHADOW
            || *global_pointers::in_hlt
            || !cpu::is_64bit_mode()
            || JIT64_DISABLE_MASK & (1 << 30) != 0
        {
            return true;
        }
        let is_user = *global_pointers::cpl == 3;
        let rip = crate::cpu::x86_64::CPU64.rip;
        let h = ((rip ^ (rip >> 13)) as usize) & (JIT64_DC_SIZE - 1);
        let e = &*(&raw const JIT64_DC[h]);
        if e.rip != rip || e.epoch != JIT64_DISPATCH_EPOCH || e.user != is_user as u32 {
            return true;
        }
        JIT64_CHAIN_LEFT -= 1;
        wasm_table_index = e.idx;
        if JIT64_STATS_ON {
            jit64_stats_block(wasm_table_index);
            JIT64_STATS[14] += 1;
        }
    }
}

#[cfg(feature = "x86_64")]
pub unsafe fn jit64_record_hotness(rip: u64, is_user: bool) {
    if JIT_DISABLED || JIT_COMPILATIONS_THIS_TICK >= JIT64_MAX_COMPILATIONS_PER_TICK || !jit64_batch_has_room() {
        return;
    }
    let phys_addr = match jit64_rip_phys(rip, is_user) {
        Some(p) => p,
        None => return,
    };
    if memory::in_mapped_range(phys_addr) {
        return;
    }
    // ya compilado para este RIP: no recompilar (antes se recompilaba cada ~200k
    // instrucciones, y compilar un modulo Wasm cuesta milisegundos)
    if jit64_lookup_cached(phys_addr, is_user).is_some() || jit64_batch_contains(phys_addr, is_user) {
        return;
    }
    let mut ctx = get_jit_state();
    if ctx.wasm_table_index_free_list.is_empty() {
        return;
    }
    let page = Page::page_of(phys_addr);
    jit_code_bit_set(page);
    let (hotness, _) = ctx.entry_points.entry(page).or_insert_with(|| {
        cpu::tlb_set_has_code(page, true);
        // Las entradas TLB64 ya existentes de esta pagina fisica tienen NOT_CODE: las
        // escrituras por la via rapida no invalidarian el codigo compilado. Quitarlas.
        crate::paging::mmu64::tlb64_drop_phys_page(page.to_u32() << 12);
        (0, HashSet::new())
    });
    *hotness = hotness.saturating_add(64);
    if *hotness < JIT_THRESHOLD {
        return;
    }
    *hotness = 0;
    jit64_compile_at(ctx, phys_addr, rip, is_user);
}

/// Contadores de destinos de salto (direccion fisica -> ejecuciones), para compilar
/// bloques que empiezan donde de verdad entra el flujo de control. Antes solo habia un
/// contador por pagina (200k instrucciones por bloque compilado): en Ubuntu casi nada
/// llegaba a compilarse y el despacho del JIT era coste puro.
#[cfg(feature = "x86_64")]
static mut HOT64_TAG: [u32; 1 << 16] = [u32::MAX; 1 << 16];
#[cfg(feature = "x86_64")]
static mut HOT64_CNT: [u16; 1 << 16] = [0; 1 << 16];
#[cfg(feature = "x86_64")]
pub const JIT64_TARGET_THRESHOLD: u16 = 50;

/// Si el flujo de control ha entrado alguna vez por esta direccion (aproximado)
#[cfg(feature = "x86_64")]
pub unsafe fn jit64_target_seen(phys_addr: u32, is_user: bool) -> bool {
    let key = phys_addr ^ (is_user as u32) << 31;
    HOT64_TAG[((key.wrapping_mul(0x9E37_79B1)) >> 16) as usize] == key
}

#[cfg(feature = "x86_64")]
pub unsafe fn jit64_note_target(rip: u64, is_user: bool) {
    if JIT_DISABLED {
        return;
    }
    let phys_addr = match jit64_rip_phys(rip, is_user) {
        Some(p) => p,
        None => return,
    };
    let key = phys_addr ^ (is_user as u32) << 31;
    let h = ((key.wrapping_mul(0x9E37_79B1)) >> 16) as usize;
    if HOT64_TAG[h] != key {
        HOT64_TAG[h] = key;
        HOT64_CNT[h] = 1;
        return;
    }
    HOT64_CNT[h] += 1;
    if HOT64_CNT[h] < JIT64_TARGET_THRESHOLD {
        return;
    }
    if JIT_COMPILATIONS_THIS_TICK >= JIT64_MAX_COMPILATIONS_PER_TICK
        || !jit64_batch_has_room()
        || memory::in_mapped_range(phys_addr)
    {
        HOT64_CNT[h] = JIT64_TARGET_THRESHOLD - 1;
        return;
    }
    if jit64_lookup_cached(phys_addr, is_user).is_some() || jit64_batch_contains(phys_addr, is_user) {
        return;
    }
    let mut ctx = get_jit_state();
    let full = ctx.wasm_table_index_free_list.is_empty()
        || (JIT64_TABLE_CAP != 0
            && WASM_TABLE_SIZE as usize - ctx.wasm_table_index_free_list.len() >= JIT64_TABLE_CAP as usize);
    if full && JIT64_DISABLE_MASK & (1 << 15) != 0 {
        return;
    }
    if full {
        // Tabla llena: descartar las paginas con los bloques mas antiguos.
        if JIT64_DISABLE_MASK & (1 << 19) != 0 {
            jit_clear_cache(&mut ctx);
        }
        else {
            jit64_evict_oldest(&mut ctx);
        }
        JIT64_STATS[2] += 1;
        if ctx.wasm_table_index_free_list.is_empty() {
            return;
        }
    }
    HOT64_CNT[h] = 0;
    let page = Page::page_of(phys_addr);
    ctx.entry_points.entry(page).or_insert_with(|| {
        cpu::tlb_set_has_code(page, true);
        crate::paging::mmu64::tlb64_drop_phys_page(page.to_u32() << 12);
        (0, HashSet::new())
    });
    jit_code_bit_set(page);
    jit64_compile_at(ctx, phys_addr, rip, is_user);
}

/// Mapa de bits de paginas fisicas que pueden tener codigo (entry_points o pages): las
/// escrituras a paginas sin el bit no buscan en los HashMap (era ~9% del tiempo).
/// JIT clasico de 32 bits (firmware, arranque, sistemas de 32 bits y programas de 32 bits en uno de
/// 64): 0 nunca, 1 solo con paginacion, 2 siempre.
pub static mut JIT32_MODE: u8 = 2;
#[no_mangle]
pub unsafe fn jit32_set_mode(mode: u32) { JIT32_MODE = mode as u8; }

pub static mut JIT_CODE_BITS: [u64; 16384] = [0; 16384];
#[inline(always)]
pub fn jit_code_bit_set(page: Page) {
    let p = page.to_u32() as usize;
    if p < 16384 * 64 {
        unsafe { JIT_CODE_BITS[p >> 6] |= 1u64 << (p & 63) };
    }
}
#[inline(always)]
pub fn jit_code_bit_maybe(page: Page) -> bool {
    let p = page.to_u32() as usize;
    p >= 16384 * 64 || unsafe { JIT_CODE_BITS[p >> 6] & (1u64 << (p & 63)) != 0 }
}

/// Bloque JIT64 compilado y pendiente de instanciar (va en un modulo Wasm con otros: llamar
/// a funciones de modulos distintos cuesta ~10 veces mas que a funciones del mismo modulo).
#[cfg(feature = "x86_64")]
struct Jit64Pending {
    idx: WasmTableIndex,
    phys: u32,
    user: bool,
    flags: CachedStateFlags,
    valid: bool,
}
#[cfg(feature = "x86_64")]
static mut JIT64_BUILDER: Option<WasmBuilder> = None;
#[cfg(feature = "x86_64")]
static mut JIT64_PENDING: Vec<Jit64Pending> = Vec::new();
#[cfg(feature = "x86_64")]
static mut JIT64_INFLIGHT: Vec<(u32, Vec<Jit64Pending>)> = Vec::new();
#[cfg(feature = "x86_64")]
static mut JIT64_BATCH_ID: u32 = 0;
#[cfg(feature = "x86_64")]
static mut JIT64_BATCH_IDX: Vec<u32> = Vec::new();
#[cfg(feature = "x86_64")]
pub const JIT64_BATCH_MAX: usize = 48;
#[cfg(feature = "x86_64")]
const JIT64_MAX_INFLIGHT: usize = 4;
#[cfg(feature = "x86_64")]
pub const JIT64_MAX_COMPILATIONS_PER_TICK: u32 = 64;

/// Bloques registrados en orden de compilacion: (indice, serie, pagina fisica)
#[cfg(feature = "x86_64")]
static mut JIT64_FIFO: std::collections::VecDeque<(u16, u32, u32)> = std::collections::VecDeque::new();

/// Libera las paginas de los bloques mas antiguos hasta tener libre una cuarta parte de la tabla.
#[cfg(feature = "x86_64")]
#[allow(static_mut_refs)]
unsafe fn jit64_evict_oldest(ctx: &mut JitState) {
    let cap = if JIT64_TABLE_CAP != 0 { JIT64_TABLE_CAP } else { WASM_TABLE_SIZE } as usize;
    let used = |ctx: &JitState| WASM_TABLE_SIZE as usize - ctx.wasm_table_index_free_list.len();
    while used(ctx) > cap - cap / 4 {
        let Some((idx, serial, page)) = JIT64_FIFO.pop_front() else {
            // el resto son modulos de 32 bits o lotes en vuelo
            jit_clear_cache(ctx);
            return;
        };
        if JIT64_BLOCK_SERIAL[idx as usize] == serial {
            jit_dirty_page_ctx(ctx, Page::of_u32(page));
        }
    }
}

#[cfg(feature = "x86_64")]
#[allow(static_mut_refs)]
unsafe fn jit64_batch_has_room() -> bool {
    JIT64_PENDING.len() < JIT64_BATCH_MAX
}

#[cfg(feature = "x86_64")]
#[allow(static_mut_refs)]
unsafe fn jit64_batch_contains(phys: u32, user: bool) -> bool {
    JIT64_PENDING.iter().any(|e| e.phys == phys && e.user == user && e.valid)
        || JIT64_INFLIGHT
            .iter()
            .any(|(_, v)| v.iter().any(|e| e.phys == phys && e.user == user && e.valid))
}

/// Una pagina con bloques pendientes se ha escrito: esos bloques no se registraran.
#[cfg(feature = "x86_64")]
#[allow(static_mut_refs)]
unsafe fn jit64_batch_invalidate_page(page: u32) {
    for e in JIT64_PENDING.iter_mut() {
        if e.phys >> 12 == page {
            e.valid = false;
        }
    }
    for (_, v) in JIT64_INFLIGHT.iter_mut() {
        for e in v.iter_mut() {
            if e.phys >> 12 == page {
                e.valid = false;
            }
        }
    }
}

#[cfg(feature = "x86_64")]
#[allow(static_mut_refs)]
unsafe fn jit64_batch_invalidate_all() {
    for e in JIT64_PENDING.iter_mut() {
        e.valid = false;
    }
    for (_, v) in JIT64_INFLIGHT.iter_mut() {
        for e in v.iter_mut() {
            e.valid = false;
        }
    }
}

/// Envia a instanciar el lote pendiente (si lo hay y caben mas lotes en vuelo).
#[cfg(feature = "x86_64")]
#[allow(static_mut_refs)]
pub unsafe fn jit64_flush_batch() {
    if JIT64_PENDING.is_empty() || JIT64_INFLIGHT.len() >= JIT64_MAX_INFLIGHT {
        return;
    }
    let b = JIT64_BUILDER.as_mut().unwrap();
    b.finish_module();
    JIT64_BATCH_IDX.clear();
    for e in JIT64_PENDING.iter() {
        JIT64_BATCH_IDX.push(e.idx.to_u16() as u32);
    }
    JIT64_BATCH_ID = JIT64_BATCH_ID.wrapping_add(1);
    let id = JIT64_BATCH_ID;
    let n = JIT64_PENDING.len() as u32;
    let batch = std::mem::take(&mut JIT64_PENDING);
    JIT64_INFLIGHT.push((id, batch));
    unsafe_jit::codegen_finalize_batch(
        id,
        b.get_output_ptr() as u32,
        b.get_output_len(),
        JIT64_BATCH_IDX.as_ptr() as u32,
        n,
    );
    // el JS ya ha copiado el codigo (WebAssembly.instantiate copia el buffer)
    b.reset();
}

/// La instanciacion del lote fallo: descartar sus bloques.
#[cfg(feature = "x86_64")]
#[no_mangle]
#[allow(static_mut_refs)]
pub unsafe fn jit64_batch_failed(id: u32) {
    for (i, v) in JIT64_INFLIGHT.iter_mut() {
        if *i == id {
            for e in v.iter_mut() {
                e.valid = false;
            }
        }
    }
    jit64_batch_finished(id);
}

/// El JS ha instanciado el lote y puesto sus funciones en la tabla: registrar los bloques.
#[cfg(feature = "x86_64")]
#[no_mangle]
#[allow(static_mut_refs)]
pub unsafe fn jit64_batch_finished(id: u32) {
    let Some(pos) = JIT64_INFLIGHT.iter().position(|(i, _)| *i == id) else {
        dbg_assert!(false);
        return;
    };
    let (_, batch) = JIT64_INFLIGHT.remove(pos);
    for e in batch {
        if !e.valid {
            let mut ctx = get_jit_state();
            free_wasm_table_index(&mut ctx, e.idx);
            continue;
        }
        let prev = {
            let mut ctx = get_jit_state();
            let page = Page::page_of(e.phys);
            let mut page_info = HashMap::new();
            page_info.insert(
                page,
                PageInfo {
                    wasm_table_index: e.idx,
                    state_flags: e.flags,
                    entry_points: vec![((e.phys & 0xFFF) as u16, 0)],
                    hidden_wasm_table_indices: Vec::new(),
                },
            );
            mem::replace(
                &mut ctx.compiling,
                Some((e.idx, CompilingPageState::Compiling { pages: page_info })),
            )
        };
        codegen_finalize_finished(e.idx, e.phys, e.flags);
        get_jit_state().compiling = prev;
        let i = e.idx.to_u16();
        JIT64_FIFO.push_back((i, JIT64_BLOCK_SERIAL[i as usize], e.phys >> 12));
    }
}

#[cfg(feature = "x86_64")]
#[allow(static_mut_refs)]
unsafe fn jit64_compile_at(mut ctx: JitStateRef, phys_addr: u32, rip: u64, is_user: bool) {
    if !jit64_batch_has_room() {
        return;
    }
    let b = JIT64_BUILDER.get_or_insert_with(WasmBuilder::new);
    if JIT64_PENDING.is_empty() {
        b.reset();
    }
    let count = crate::codegen64::compile_block64(b, phys_addr, rip);
    if count == 0 {
        return;
    }
    JIT_COMPILATIONS_THIS_TICK += 1;
    let wasm_table_index = ctx.wasm_table_index_free_list.pop().unwrap();
    drop(ctx);
    JIT64_BLOCK_RIP[wasm_table_index.to_u16() as usize] = rip;
    JIT64_BLOCK_COUNT[wasm_table_index.to_u16() as usize] = count;
    JIT64_BLOCK_INTERP[wasm_table_index.to_u16() as usize] = crate::codegen64::LAST_BLOCK_INTERP != 0;
    JIT64_BLOCK_EXIT[wasm_table_index.to_u16() as usize] = crate::codegen64::LAST_BLOCK_EXIT;
    JIT64_VERIFY_TIMES[wasm_table_index.to_u16() as usize] = 0;
    JIT64_STATS[1] += 1;
    let state_flags = CachedStateFlags::of_u32((1 << 4) | if is_user { 1 << 2 } else { 0 });
    JIT64_PENDING.push(Jit64Pending {
        idx: wasm_table_index,
        phys: phys_addr,
        user: is_user,
        flags: state_flags,
        valid: true,
    });
    if JIT64_PENDING.len() >= JIT64_BATCH_MAX {
        jit64_flush_batch();
    }
}

pub fn jit_reset_tick_budget() {
    unsafe {
        JIT_COMPILATIONS_THIS_TICK = 0;
    }
}

pub const JIT_THRESHOLD: u32 = 200 * 1000;

// less branches will generate if-else, more will generate brtable
pub const BRTABLE_CUTOFF: usize = 10;

// needs to be synced to const.js
pub const WASM_TABLE_SIZE: u32 = 60000;

pub const CHECK_JIT_STATE_INVARIANTS: bool = false;

const MAX_INSTRUCTION_LENGTH: u32 = 16;

static JIT_STATE: Mutex<MaybeUninit<JitState>> = Mutex::new(MaybeUninit::uninit());
fn get_jit_state() -> JitStateRef { JitStateRef(JIT_STATE.try_lock().unwrap()) }

struct JitStateRef(MutexGuard<'static, MaybeUninit<JitState>>);

impl Deref for JitStateRef {
    type Target = JitState;
    fn deref(&self) -> &Self::Target { unsafe { self.0.assume_init_ref() } }
}
impl DerefMut for JitStateRef {
    fn deref_mut(&mut self) -> &mut Self::Target { unsafe { self.0.assume_init_mut() } }
}

#[no_mangle]
pub fn rust_init() {
    dbg_assert!(std::mem::size_of::<[Option<NonNull<cpu::Code>>; 0x100000]>() == 0x100000 * 4);

    let _ = JIT_STATE
        .try_lock()
        .unwrap()
        .write(JitState::create_and_initialise());

    use std::panic;

    panic::set_hook(Box::new(|panic_info| {
        console_log!("{}", panic_info.to_string());
    }));
}

struct PageInfo {
    wasm_table_index: WasmTableIndex,
    hidden_wasm_table_indices: Vec<WasmTableIndex>,
    entry_points: Vec<(u16, u16)>,
    state_flags: CachedStateFlags,
}

enum CompilingPageState {
    Compiling { pages: HashMap<Page, PageInfo> },
    CompilingWritten,
}

struct JitState {
    wasm_builder: WasmBuilder,

    // as an alternative to HashSet, we could use a bitmap of 4096 bits here
    // (faster, but uses much more memory)
    // or a compressed bitmap (likely faster)
    // or HashSet<u32> rather than nested
    entry_points: HashMap<Page, (u32, HashSet<u16>)>,
    pages: HashMap<Page, PageInfo>,
    wasm_table_index_free_list: Vec<WasmTableIndex>,
    compiling: Option<(WasmTableIndex, CompilingPageState)>,
    #[cfg(debug_assertions)]
    wasm_table_index_to_page: HashMap<WasmTableIndex, HashSet<Page>>,
}

fn check_jit_state_invariants(ctx: &mut JitState) {
    if !CHECK_JIT_STATE_INVARIANTS {
        return;
    }

    match &ctx.compiling {
        Some((_, CompilingPageState::Compiling { pages })) => {
            dbg_assert!(pages.keys().all(|page| ctx.entry_points.contains_key(page)));
        },
        _ => {},
    }

    let free: HashSet<WasmTableIndex> =
        HashSet::from_iter(ctx.wasm_table_index_free_list.iter().copied());
    let used = HashSet::from_iter(ctx.pages.values().map(|info| info.wasm_table_index));
    let compiling = HashSet::from_iter(ctx.compiling.as_ref().map(|&(index, _)| index));
    dbg_assert!(free.intersection(&used).next().is_none());
    dbg_assert!(used.intersection(&compiling).next().is_none());
    dbg_assert!(free.len() + used.len() + compiling.len() == (WASM_TABLE_SIZE - 1) as usize);

    let hidden: HashSet<WasmTableIndex> = ctx
        .pages
        .values()
        .flat_map(|info| info.hidden_wasm_table_indices.iter().copied())
        .collect();
    dbg_assert!(free.intersection(&hidden).next().is_none());
    dbg_assert!(hidden.is_subset(&used));

    #[cfg(debug_assertions)]
    for (wasm_table_index, pages) in &ctx.wasm_table_index_to_page {
        for page in pages {
            match ctx.pages.get(page) {
                Some(info) => dbg_assert!(
                    info.wasm_table_index == *wasm_table_index
                        || info.hidden_wasm_table_indices.contains(wasm_table_index)
                ),
                None => dbg_assert!(false),
            }
        }
    }

    match &ctx.compiling {
        Some((_, CompilingPageState::Compiling { pages })) => {
            dbg_assert!(pages.keys().all(|page| ctx.entry_points.contains_key(page)));
        },
        _ => {},
    }

    for i in 0..unsafe { cpu::valid_tlb_entries_count } {
        let page = unsafe { cpu::valid_tlb_entries[i as usize] };
        let entry = unsafe { cpu::tlb_data[page as usize] };
        if 0 != entry {
            let tlb_physical_page = Page::of_u32(
                (entry as u32 >> 12 ^ page as u32) - (unsafe { memory::mem8 } as u32 >> 12),
            );
            let w = match unsafe { cpu::tlb_code[page as usize] } {
                None => None,
                Some(c) => unsafe { Some(c.as_ref().wasm_table_index) },
            };
            let tlb_has_code = entry & cpu::TLB_HAS_CODE == cpu::TLB_HAS_CODE;
            let infos = ctx.pages.get(&tlb_physical_page);
            let entry_points = ctx.entry_points.get(&tlb_physical_page);
            dbg_assert!(tlb_has_code || !w.is_some());
            dbg_assert!(tlb_has_code || !infos.is_some());
            dbg_assert!(tlb_has_code || !entry_points.is_some());
            //dbg_assert!((w.is_some() || page.is_some() || entry_points.is_some()) == tlb_has_code); // XXX: check this
        }
    }
}

impl JitState {
    pub fn create_and_initialise() -> JitState {
        // don't assign 0 (XXX: Check)
        let wasm_table_indices = (1..=(WASM_TABLE_SIZE - 1) as u16).map(|x| WasmTableIndex(x));

        JitState {
            wasm_builder: WasmBuilder::new(),

            entry_points: HashMap::new(),
            pages: HashMap::new(),

            wasm_table_index_free_list: Vec::from_iter(wasm_table_indices),
            compiling: None,

            #[cfg(debug_assertions)]
            wasm_table_index_to_page: HashMap::new(),
        }
    }
}

#[derive(PartialEq, Eq)]
pub enum BasicBlockType {
    Normal {
        next_block_addr: Option<u32>,
        jump_offset: i32,
        jump_offset_is_32: bool,
    },
    ConditionalJump {
        next_block_addr: Option<u32>,
        next_block_branch_taken_addr: Option<u32>,
        condition: u8,
        jump_offset: i32,
        jump_offset_is_32: bool,
    },
    // Set eip to an absolute value (ret, jmp r/m, call r/m)
    AbsoluteEip,
    Exit,
}

pub struct BasicBlock {
    pub addr: u32,
    pub virt_addr: i32,
    pub last_instruction_addr: u32,
    pub end_addr: u32,
    pub is_entry_block: bool,
    pub ty: BasicBlockType,
    pub number_of_instructions: u32,
}

#[derive(Copy, Clone, PartialEq)]
pub struct CachedCode {
    pub wasm_table_index: WasmTableIndex,
    pub initial_state: u16,
}

impl CachedCode {
    pub const NONE: CachedCode = CachedCode {
        wasm_table_index: WasmTableIndex(0),
        initial_state: 0,
    };
}

#[derive(PartialEq)]
pub enum InstructionOperandDest {
    WasmLocal(WasmLocal),
    Other,
}
#[derive(PartialEq)]
pub enum InstructionOperand {
    WasmLocal(WasmLocal),
    Immediate(i32),
    Other,
}
impl InstructionOperand {
    pub fn is_zero(&self) -> bool {
        match self {
            InstructionOperand::Immediate(0) => true,
            _ => false,
        }
    }
}
impl Into<InstructionOperand> for InstructionOperandDest {
    fn into(self: InstructionOperandDest) -> InstructionOperand {
        match self {
            InstructionOperandDest::WasmLocal(l) => InstructionOperand::WasmLocal(l),
            InstructionOperandDest::Other => InstructionOperand::Other,
        }
    }
}
pub enum Instruction {
    Cmp {
        dest: InstructionOperandDest,
        source: InstructionOperand,
        opsize: i32,
    },
    Sub {
        dest: InstructionOperandDest,
        source: InstructionOperand,
        opsize: i32,
        is_dec: bool,
    },
    Add {
        dest: InstructionOperandDest,
        source: InstructionOperand,
        opsize: i32,
        is_inc: bool,
    },
    AdcSbb {
        dest: InstructionOperandDest,
        #[allow(dead_code)]
        source: InstructionOperand,
        opsize: i32,
    },
    NonZeroShift {
        dest: InstructionOperandDest,
        opsize: i32,
    },
    Bitwise {
        dest: InstructionOperandDest,
        opsize: i32,
    },
    Other,
}

pub struct JitContext<'a> {
    pub cpu: &'a mut CpuContext,
    pub builder: &'a mut WasmBuilder,
    pub register_locals: &'a mut Vec<WasmLocal>,
    pub start_of_current_instruction: u32,
    pub exit_with_fault_label: Label,
    pub exit_label: Label,
    pub current_instruction: Instruction,
    pub previous_instruction: Instruction,
    pub instruction_counter: WasmLocal,
    pub wasm_table_index: WasmTableIndex,
}
impl<'a> JitContext<'a> {
    pub fn reg(&self, i: u32) -> WasmLocal {
        match self.register_locals.get(i as usize) {
            Some(x) => x.unsafe_clone(),
            None => {
                dbg_assert!(false);
                unsafe { std::hint::unreachable_unchecked() }
            },
        }
    }
}

pub const JIT_INSTR_BLOCK_BOUNDARY_FLAG: u32 = 1 << 0;

pub fn is_near_end_of_page(address: u32) -> bool {
    address & 0xFFF >= 0x1000 - MAX_INSTRUCTION_LENGTH
}

pub fn jit_find_cache_entry(phys_address: u32, state_flags: CachedStateFlags) -> CachedCode {
    // TODO: dedup with jit_find_cache_entry_in_page?
    // NOTE: This is currently only used for invariant/missed-entry-point checking
    let ctx = get_jit_state();

    match ctx.pages.get(&Page::page_of(phys_address)) {
        Some(PageInfo {
            wasm_table_index,
            state_flags: s,
            entry_points,
            hidden_wasm_table_indices: _,
        }) => {
            if *s == state_flags {
                let page_offset = phys_address as u16 & 0xFFF;
                if let Some(&(_, initial_state)) =
                    entry_points.iter().find(|(p, _)| p == &page_offset)
                {
                    return CachedCode {
                        wasm_table_index: *wasm_table_index,
                        initial_state,
                    };
                }
            }
        },
        None => {},
    }

    return CachedCode::NONE;
}

#[no_mangle]
pub fn jit_find_cache_entry_in_page(
    virt_address: u32,
    wasm_table_index: WasmTableIndex,
    state_flags: u32,
) -> i32 {
    // TODO: generate code for this
    profiler::stat_increment(stat::INDIRECT_JUMP);

    let state_flags = CachedStateFlags::of_u32(state_flags);

    unsafe {
        match cpu::tlb_code[(virt_address >> 12) as usize] {
            None => {},
            Some(c) => {
                let c = c.as_ref();
                if state_flags == c.state_flags && wasm_table_index == c.wasm_table_index {
                    let state = c.state_table[virt_address as usize & 0xFFF];
                    if state != u16::MAX {
                        return state.into();
                    }
                }
            },
        }
    }

    profiler::stat_increment(stat::INDIRECT_JUMP_NO_ENTRY);

    return -1;
}

fn jit_find_basic_blocks(
    ctx: &mut JitState,
    entry_points: HashSet<i32>,
    cpu: CpuContext,
) -> Vec<BasicBlock> {
    fn follow_jump(
        virt_target: i32,
        ctx: &mut JitState,
        pages: &mut HashSet<Page>,
        page_blacklist: &mut HashSet<Page>,
        max_pages: u32,
        marked_as_entry: &mut HashSet<i32>,
        to_visit_stack: &mut Vec<i32>,
    ) -> Option<u32> {
        if is_near_end_of_page(virt_target as u32) {
            return None;
        }
        let phys_target = match cpu::translate_address_read_no_side_effects(virt_target) {
            Err(()) => {
                dbg_log!("Not analysing {:x} (page not mapped)", virt_target);
                return None;
            },
            Ok(t) => t,
        };

        let phys_page = Page::page_of(phys_target);

        if !pages.contains(&phys_page) && pages.len() as u32 == max_pages
            || page_blacklist.contains(&phys_page)
            || (!pages.contains(&phys_page) && marked_as_entry.len() >= MAX_DISPATCHER_ENTRIES)
        {
            return None;
        }

        if !pages.contains(&phys_page) {
            // page seen for the first time, handle entry points
            if let Some((hotness, entry_points)) = ctx.entry_points.get_mut(&phys_page) {
                let existing_entry_points = match ctx.pages.get(&phys_page) {
                    Some(PageInfo { entry_points, .. }) => {
                        HashSet::from_iter(entry_points.iter().map(|x| x.0))
                    },
                    None => HashSet::new(),
                };

                if entry_points
                    .iter()
                    .all(|entry_point| existing_entry_points.contains(entry_point))
                {
                    page_blacklist.insert(phys_page);
                    return None;
                }

                // XXX: Remove this paragraph
                //let old_length = entry_points.len();
                //entry_points.extend(existing_entry_points);
                //dbg_assert!(
                //    entry_points.union(&existing_entry_points).count() == entry_points.len()
                //);

                *hotness = 0;

                for &addr_low in entry_points.iter() {
                    let addr = virt_target & !0xFFF | addr_low as i32;
                    to_visit_stack.push(addr);
                    marked_as_entry.insert(addr);
                }
            }
            else {
                // no entry points: ignore this page?
                page_blacklist.insert(phys_page);
                return None;
            }

            pages.insert(phys_page);
            dbg_assert!(pages.len() as u32 <= max_pages);
        }

        to_visit_stack.push(virt_target);
        Some(phys_target)
    }

    let mut to_visit_stack: Vec<i32> = Vec::new();
    let mut marked_as_entry: HashSet<i32> = HashSet::new();
    let mut basic_blocks: BTreeMap<u32, BasicBlock> = BTreeMap::new();
    let mut pages: HashSet<Page> = HashSet::new();
    let mut page_blacklist = HashSet::new();

    // 16-bit doesn't work correctly, most likely due to instruction pointer wrap-around
    let max_pages = if cpu.state_flags.is_32() { unsafe { MAX_PAGES } } else { 1 };

    for virt_addr in entry_points {
        let ok = follow_jump(
            virt_addr,
            ctx,
            &mut pages,
            &mut page_blacklist,
            max_pages,
            &mut marked_as_entry,
            &mut to_visit_stack,
        );
        dbg_assert!(ok.is_some());
        dbg_assert!(marked_as_entry.contains(&virt_addr));
    }

    while let Some(to_visit) = to_visit_stack.pop() {
        if basic_blocks.len() >= MAX_BASIC_BLOCKS_PER_MODULE
            && !marked_as_entry.contains(&to_visit)
        {
            continue;
        }
        let phys_addr = match cpu::translate_address_read_no_side_effects(to_visit) {
            Err(()) => {
                dbg_log!("Not analysing {:x} (page not mapped)", to_visit);
                continue;
            },
            Ok(phys_addr) => phys_addr,
        };

        if basic_blocks.contains_key(&phys_addr) {
            continue;
        }

        if is_near_end_of_page(phys_addr) {
            // Empty basic block, don't insert
            profiler::stat_increment(stat::COMPILE_CUT_OFF_AT_END_OF_PAGE);
            continue;
        }

        let mut current_address = phys_addr;
        let mut current_block = BasicBlock {
            addr: current_address,
            virt_addr: to_visit,
            last_instruction_addr: 0,
            end_addr: 0,
            ty: BasicBlockType::Exit,
            is_entry_block: false,
            number_of_instructions: 0,
        };
        loop {
            let addr_before_instruction = current_address;
            let mut cpu = &mut CpuContext {
                eip: current_address,
                ..cpu
            };
            let analysis = analysis::analyze_step(&mut cpu);
            let has_next_instruction = !analysis.no_next_instruction;
            current_address = cpu.eip;

            dbg_assert!(Page::page_of(current_address) == Page::page_of(addr_before_instruction));
            let current_virt_addr = to_visit & !0xFFF | current_address as i32 & 0xFFF;

            current_block.number_of_instructions += 1;
            current_block.last_instruction_addr = addr_before_instruction;
            current_block.end_addr = current_address;

            match analysis.ty {
                AnalysisType::Normal => {
                    dbg_assert!(has_next_instruction);
                    dbg_assert!(!analysis.absolute_jump);

                    if basic_blocks.contains_key(&current_address) {
                        dbg_assert!(!is_near_end_of_page(current_address));
                        current_block.ty = BasicBlockType::Normal {
                            next_block_addr: Some(current_address),
                            jump_offset: 0,
                            jump_offset_is_32: true,
                        };
                        break;
                    }
                },
                AnalysisType::Jump {
                    offset,
                    is_32,
                    condition: Some(condition),
                } => {
                    dbg_assert!(!analysis.absolute_jump);
                    // conditional jump: continue at next and continue at jump target

                    let jump_target = if is_32 {
                        current_virt_addr + offset
                    }
                    else {
                        cpu.cs_offset as i32
                            + (current_virt_addr - cpu.cs_offset as i32 + offset & 0xFFFF)
                    };

                    dbg_assert!(has_next_instruction);
                    to_visit_stack.push(current_virt_addr);

                    let next_block_addr = if is_near_end_of_page(current_address) {
                        None
                    }
                    else {
                        Some(current_address)
                    };

                    current_block.ty = BasicBlockType::ConditionalJump {
                        next_block_addr,
                        next_block_branch_taken_addr: follow_jump(
                            jump_target,
                            ctx,
                            &mut pages,
                            &mut page_blacklist,
                            max_pages,
                            &mut marked_as_entry,
                            &mut to_visit_stack,
                        ),
                        condition,
                        jump_offset: offset,
                        jump_offset_is_32: is_32,
                    };

                    break;
                },
                AnalysisType::Jump {
                    offset,
                    is_32,
                    condition: None,
                } => {
                    dbg_assert!(!analysis.absolute_jump);
                    // non-conditional jump: continue at jump target

                    let jump_target = if is_32 {
                        current_virt_addr + offset
                    }
                    else {
                        cpu.cs_offset as i32
                            + (current_virt_addr - cpu.cs_offset as i32 + offset & 0xFFFF)
                    };

                    if has_next_instruction {
                        // Execution will eventually come back to the next instruction (CALL)
                        marked_as_entry.insert(current_virt_addr);
                        to_visit_stack.push(current_virt_addr);
                    }

                    current_block.ty = BasicBlockType::Normal {
                        next_block_addr: follow_jump(
                            jump_target,
                            ctx,
                            &mut pages,
                            &mut page_blacklist,
                            max_pages,
                            &mut marked_as_entry,
                            &mut to_visit_stack,
                        ),
                        jump_offset: offset,
                        jump_offset_is_32: is_32,
                    };

                    break;
                },
                AnalysisType::BlockBoundary => {
                    // a block boundary but not a jump, get out

                    if analysis.inhibits_interrupts {
                        dbg_assert!(has_next_instruction);
                        if !is_near_end_of_page(current_address) {
                            let next_analysis = analysis::analyze_step(&mut cpu);
                            dbg_assert!(Page::page_of(cpu.eip) == Page::page_of(current_address));
                            if !next_analysis.no_next_instruction {
                                let next_virt_addr = to_visit & !0xFFF | cpu.eip as i32 & 0xFFF;
                                marked_as_entry.insert(next_virt_addr);
                                to_visit_stack.push(next_virt_addr);
                            }
                        }
                    }
                    else if has_next_instruction {
                        // block boundary, but execution will eventually come back
                        // to the next instruction. Create a new basic block
                        // starting at the next instruction and register it as an
                        // entry point
                        marked_as_entry.insert(current_virt_addr);
                        to_visit_stack.push(current_virt_addr);
                    }

                    if analysis.absolute_jump {
                        current_block.ty = BasicBlockType::AbsoluteEip;
                    }

                    break;
                },
            }

            if is_near_end_of_page(current_address) {
                profiler::stat_increment(stat::COMPILE_CUT_OFF_AT_END_OF_PAGE);
                break;
            }
        }

        dbg_assert!(current_block.number_of_instructions > 0);

        let previous_block = basic_blocks
            .range(..current_block.addr)
            .next_back()
            .map(|(_, previous_block)| previous_block);

        if let Some(previous_block) = previous_block {
            if current_block.addr < previous_block.end_addr {
                // If this block overlaps with the previous block, re-analyze the previous block
                to_visit_stack.push(previous_block.virt_addr);

                let addr = previous_block.addr;
                let old_block = basic_blocks.remove(&addr);
                dbg_assert!(old_block.is_some());

                // Note that this does not ensure the invariant that two consecutive blocks don't
                // overlay. For that, we also need to check the following block.
            }
        }

        dbg_assert!(current_block.addr < current_block.end_addr);
        dbg_assert!(current_block.addr <= current_block.last_instruction_addr);
        dbg_assert!(current_block.last_instruction_addr < current_block.end_addr);

        basic_blocks.insert(current_block.addr, current_block);
    }

    dbg_assert!(pages.len() as u32 <= max_pages);

    for block in basic_blocks.values_mut() {
        if marked_as_entry.contains(&block.virt_addr) {
            block.is_entry_block = true;
        }
    }

    // delete edges pointing to blocks that were dropped (e.g. jump targets near the end of a page)
    let known_addresses: HashSet<u32> = basic_blocks.keys().copied().collect();
    for block in basic_blocks.values_mut() {
        match &mut block.ty {
            BasicBlockType::Normal {
                next_block_addr, ..
            } => {
                if next_block_addr.map_or(false, |a| !known_addresses.contains(&a)) {
                    *next_block_addr = None;
                }
            },
            BasicBlockType::ConditionalJump {
                next_block_addr,
                next_block_branch_taken_addr,
                ..
            } => {
                if next_block_addr.map_or(false, |a| !known_addresses.contains(&a)) {
                    *next_block_addr = None;
                }
                if next_block_branch_taken_addr.map_or(false, |a| !known_addresses.contains(&a)) {
                    *next_block_branch_taken_addr = None;
                }
            },
            BasicBlockType::Exit | BasicBlockType::AbsoluteEip => {},
        }
    }

    let basic_blocks: Vec<BasicBlock> = basic_blocks.into_iter().map(|(_, block)| block).collect();

    for i in 0..basic_blocks.len() - 1 {
        let next_block_addr = basic_blocks[i + 1].addr;
        let next_block_end_addr = basic_blocks[i + 1].end_addr;
        let next_block_is_entry = basic_blocks[i + 1].is_entry_block;
        let block = &basic_blocks[i];
        dbg_assert!(block.addr < next_block_addr);
        if next_block_addr < block.end_addr {
            dbg_log!(
                "Overlapping first=[from={:x} to={:x} is_entry={}] second=[from={:x} to={:x} is_entry={}]",
                block.addr,
                block.end_addr,
                block.is_entry_block as u8,
                next_block_addr,
                next_block_end_addr,
                next_block_is_entry as u8
            );
        }
    }

    basic_blocks
}

#[no_mangle]
#[cfg(debug_assertions)]
pub fn jit_force_generate_unsafe(virt_addr: i32) {
    dbg_assert!(
        !is_near_end_of_page(virt_addr as u32),
        "cannot force compile near end of page"
    );
    jit_increase_hotness_and_maybe_compile(
        virt_addr,
        cpu::translate_address_read(virt_addr).unwrap(),
        cpu::get_seg_cs() as u32,
        cpu::get_state_flags(),
        JIT_THRESHOLD,
    );
    dbg_assert!(get_jit_state().compiling.is_some());
}

#[inline(never)]
fn jit_analyze_and_generate(
    ctx: &mut JitState,
    virt_entry_point: i32,
    phys_entry_point: u32,
    cs_offset: u32,
    state_flags: CachedStateFlags,
) {
    let page = Page::page_of(phys_entry_point);

    dbg_assert!(ctx.compiling.is_none());

    let (_, entry_points) = match ctx.entry_points.get(&page) {
        None => return,
        Some(entry_points) => entry_points,
    };

    let existing_entry_points = match ctx.pages.get(&page) {
        Some(PageInfo { entry_points, .. }) => HashSet::from_iter(entry_points.iter().map(|x| x.0)),
        None => HashSet::new(),
    };

    if entry_points
        .iter()
        .all(|entry_point| existing_entry_points.contains(entry_point))
    {
        profiler::stat_increment(stat::COMPILE_SKIPPED_NO_NEW_ENTRY_POINTS);
        return;
    }

    // XXX: check and remove
    //let old_length = entry_points.len();
    //entry_points.extend(existing_entry_points);
    //dbg_log!(
    //    "{} + {} = {}",
    //    entry_points.len(),
    //    existing_entry_points.len(),
    //    entry_points.union(&existing_entry_points).count()
    //);
    //dbg_assert!(entry_points.union(&existing_entry_points).count() == entry_points.len());

    profiler::stat_increment(stat::COMPILE);

    let cpu = CpuContext {
        eip: 0,
        prefixes: 0,
        cs_offset,
        state_flags,
    };

    dbg_assert!(
        cpu::translate_address_read_no_side_effects(virt_entry_point).unwrap() == phys_entry_point
    );
    let virt_page = Page::page_of(virt_entry_point as u32);
    let entry_points: HashSet<i32> = entry_points
        .iter()
        .map(|e| virt_page.to_address() as i32 | *e as i32)
        .collect();
    let basic_blocks = jit_find_basic_blocks(ctx, entry_points, cpu.clone());

    let mut pages = HashSet::new();

    for b in basic_blocks.iter() {
        // Remove this assertion once page-crossing jit is enabled
        dbg_assert!(Page::page_of(b.addr) == Page::page_of(b.end_addr));
        pages.insert(Page::page_of(b.addr));
    }

    let print = false;

    for b in basic_blocks.iter() {
        if !print {
            break;
        }
        let last_instruction_opcode = memory::read32s(b.last_instruction_addr);
        let op = opstats::decode(last_instruction_opcode as u32);
        dbg_log!(
            "BB: 0x{:x} {}{:02x} {} {}",
            b.addr,
            if op.is_0f { "0f" } else { "" },
            op.opcode,
            if b.is_entry_block { "entry" } else { "noentry" },
            match &b.ty {
                BasicBlockType::ConditionalJump {
                    next_block_addr: Some(next_block_addr),
                    next_block_branch_taken_addr: Some(next_block_branch_taken_addr),
                    ..
                } => format!(
                    "0x{:x} 0x{:x}",
                    next_block_addr, next_block_branch_taken_addr
                ),
                BasicBlockType::ConditionalJump {
                    next_block_addr: None,
                    next_block_branch_taken_addr: Some(next_block_branch_taken_addr),
                    ..
                } => format!("0x{:x}", next_block_branch_taken_addr),
                BasicBlockType::ConditionalJump {
                    next_block_addr: Some(next_block_addr),
                    next_block_branch_taken_addr: None,
                    ..
                } => format!("0x{:x}", next_block_addr),
                BasicBlockType::ConditionalJump {
                    next_block_addr: None,
                    next_block_branch_taken_addr: None,
                    ..
                } => format!(""),
                BasicBlockType::Normal {
                    next_block_addr: Some(next_block_addr),
                    ..
                } => format!("0x{:x}", next_block_addr),
                BasicBlockType::Normal {
                    next_block_addr: None,
                    ..
                } => format!(""),
                BasicBlockType::Exit => format!(""),
                BasicBlockType::AbsoluteEip => format!(""),
            }
        );
    }

    let graph = control_flow::make_graph(&basic_blocks);
    let mut structure = control_flow::loopify(&graph);

    if print {
        dbg_log!("before blockify:");
        for group in &structure {
            dbg_log!("=> Group");
            group.print(0);
        }
    }

    control_flow::blockify(&mut structure, &graph);

    if cfg!(debug_assertions) {
        control_flow::assert_invariants(&structure);
    }

    if print {
        dbg_log!("after blockify:");
        for group in &structure {
            dbg_log!("=> Group");
            group.print(0);
        }
    }

    if ctx.wasm_table_index_free_list.is_empty() {
        dbg_log!("wasm_table_index_free_list empty, clearing cache");

        // When no free slots are available, delete all cached modules. We could increase the
        // size of the table, but this way the initial size acts as an upper bound for the
        // number of wasm modules that we generate, which we want anyway to avoid getting our
        // tab killed by browsers due to memory constraints.
        jit_clear_cache(ctx);

        profiler::stat_increment(stat::INVALIDATE_ALL_MODULES_NO_FREE_WASM_INDICES);

        dbg_log!(
            "after jit_clear_cache: {} free",
            ctx.wasm_table_index_free_list.len(),
        );

        // This assertion can fail if all entries are pending (not possible unless
        // WASM_TABLE_SIZE is set very low)
        dbg_assert!(!ctx.wasm_table_index_free_list.is_empty());
    }

    // allocate an index in the wasm table
    let wasm_table_index = ctx
        .wasm_table_index_free_list
        .pop()
        .expect("allocate wasm table index");
    dbg_assert!(wasm_table_index != WasmTableIndex(0));

    dbg_assert!(!pages.is_empty());
    dbg_assert!(pages.len() <= unsafe { MAX_PAGES } as usize);

    let basic_block_by_addr: HashMap<u32, BasicBlock> =
        basic_blocks.into_iter().map(|b| (b.addr, b)).collect();

    let entries = jit_generate_module(
        structure,
        &basic_block_by_addr,
        cpu,
        &mut ctx.wasm_builder,
        wasm_table_index,
        state_flags,
    );
    dbg_assert!(!entries.is_empty());

    let mut page_info = HashMap::new();
    for &p in &pages {
        page_info.entry(p).or_insert_with(|| PageInfo {
            wasm_table_index,
            state_flags,
            entry_points: Vec::new(),
            hidden_wasm_table_indices: Vec::new(),
        });
        ctx.entry_points
            .entry(p)
            .or_insert_with(|| (0, HashSet::new()));
    }
    for &(addr, state) in &entries {
        let code = page_info.get_mut(&Page::page_of(addr)).unwrap();
        code.entry_points.push((addr as u16 & 0xFFF, state));
    }

    profiler::stat_increment_by(
        stat::COMPILE_WASM_TOTAL_BYTES,
        ctx.wasm_builder.get_output_len() as u64,
    );
    profiler::stat_increment_by(stat::COMPILE_PAGE, pages.len() as u64);

    cpu::tlb_set_has_code_multiple(&pages, true);
    // Todas las paginas del modulo (tambien las que solo alcanza un bloque que cruza de pagina y
    // no tienen puntos de entrada) deben estar en el mapa de bits: si no, una escritura durante
    // la compilacion no marcaba CompilingWritten y quedaba registrado codigo obsoleto (fallaba
    // de forma intermitente SeaBIOS con ACPI al reubicar su codigo).
    for &p in pages.iter() {
        jit_code_bit_set(p);
    }

    dbg_assert!(ctx.compiling.is_none());
    ctx.compiling = Some((
        wasm_table_index,
        CompilingPageState::Compiling { pages: page_info },
    ));

    let phys_addr = page.to_address();

    // will call codegen_finalize_finished asynchronously when finished
    codegen_finalize(
        wasm_table_index,
        phys_addr,
        state_flags,
        ctx.wasm_builder.get_output_ptr() as u32,
        ctx.wasm_builder.get_output_len(),
    );

    check_jit_state_invariants(ctx);
}

#[no_mangle]
pub fn codegen_finalize_finished(
    wasm_table_index: WasmTableIndex,
    phys_addr: u32,
    state_flags: CachedStateFlags,
) {
    let mut ctx = get_jit_state();

    dbg_assert!(wasm_table_index != WasmTableIndex(0));

    dbg_log!(
        "Finished compiling for page at {:x}",
        Page::page_of(phys_addr).to_address()
    );

    let pages = match mem::replace(&mut ctx.compiling, None) {
        None => {
            dbg_assert!(false);
            return;
        },
        Some((in_progress_wasm_table_index, CompilingPageState::CompilingWritten)) => {
            dbg_assert!(wasm_table_index == in_progress_wasm_table_index);

            profiler::stat_increment(stat::INVALIDATE_MODULE_WRITTEN_WHILE_COMPILED);
            free_wasm_table_index(&mut ctx, wasm_table_index);
            check_jit_state_invariants(&mut ctx);
            return;
        },
        Some((in_progress_wasm_table_index, CompilingPageState::Compiling { pages })) => {
            dbg_assert!(wasm_table_index == in_progress_wasm_table_index);
            dbg_assert!(!pages.is_empty());
            pages
        },
    };

    let compiled_pages: HashSet<Page> = pages.keys().copied().collect();

    #[cfg(feature = "x86_64")]
    if state_flags.is_64() {
        let mode = crate::jit64::mode_cache::JitModeKey::new(
            true,
            false,
            state_flags.cpl3(),
            true,
            false,
        );
        unsafe {
            let p = (phys_addr >> 12) as usize;
            if p < 16384 * 64 {
                JIT64_PAGE_BITS[p >> 6] |= 1u64 << (p & 63);
            }
        }
        unsafe { JIT64_COMPILE_GEN = JIT64_COMPILE_GEN.wrapping_add(1); }
        get_jit64().register_block(
            crate::addr::PhysPage::from_u32(phys_addr >> 12),
            (phys_addr & 0xFFF) as u16,
            mode,
            wasm_table_index.to_u16() as u32,
        );
    }

    #[cfg(debug_assertions)]
    if CHECK_JIT_STATE_INVARIANTS {
        ctx.wasm_table_index_to_page
            .insert(wasm_table_index, pages.keys().copied().collect());
    }

    let mut check_for_unused_wasm_table_index = HashSet::new();

    for (page, mut info) in pages {
        dbg_assert!(info.state_flags == state_flags);
        if let Some(old_entry) = ctx.pages.remove(&page) {
            info.hidden_wasm_table_indices
                .extend(old_entry.hidden_wasm_table_indices);
            info.hidden_wasm_table_indices
                .push(old_entry.wasm_table_index);
            check_for_unused_wasm_table_index.insert(old_entry.wasm_table_index);
        }
        jit_code_bit_set(page);
        ctx.pages.insert(page, info);
    }

    for i in 0..unsafe { cpu::valid_tlb_entries_count } {
        let page = unsafe { cpu::valid_tlb_entries[i as usize] };
        let entry = unsafe { cpu::tlb_data[page as usize] };
        if 0 != entry {
            let tlb_physical_page = Page::of_u32(
                (entry as u32 >> 12 ^ page as u32) - (unsafe { memory::mem8 } as u32 >> 12),
            );
            if compiled_pages.contains(&tlb_physical_page) {
                update_tlb_code_ctx(&ctx, Page::of_u32(page as u32), tlb_physical_page);
            }
        }
    }

    // Los bloques JIT64 son uno por punto de entrada y siguen registrados en la cache de
    // modo de 64 bits aunque la pagina tenga ya otro modulo principal: no se pueden liberar
    // aqui (se liberan, como indices ocultos, cuando la pagina se ensucia).
    let unused: Vec<&WasmTableIndex> = check_for_unused_wasm_table_index
        .iter()
        .filter(|&&i| ctx.pages.values().all(|page| page.wasm_table_index != i))
        .filter(|&&i| {
            #[cfg(feature = "x86_64")]
            unsafe {
                if JIT64_BLOCK_RIP[i.to_u16() as usize] != u64::MAX {
                    return false;
                }
            }
            true
        })
        .collect();

    for &index in unused {
        for p in ctx.pages.values_mut() {
            p.hidden_wasm_table_indices.retain(|&w| w != index);
        }

        dbg_log!("unused after overwrite {}", index.to_u16());
        profiler::stat_increment(stat::INVALIDATE_MODULE_UNUSED_AFTER_OVERWRITE);
        free_wasm_table_index(&mut ctx, index);
    }

    check_jit_state_invariants(&mut ctx);
}

pub fn update_tlb_code(virt_page: Page, phys_page: Page) {
    update_tlb_code_ctx(&get_jit_state(), virt_page, phys_page)
}

fn update_tlb_code_ctx(ctx: &JitState, virt_page: Page, phys_page: Page) {
    if unsafe { cpu::tlb_data[virt_page.to_u32() as usize] } & (cpu::TLB_VALID | cpu::TLB_NO_EXEC)
        != cpu::TLB_VALID
    {
        cpu::clear_tlb_code(virt_page.to_u32() as i32);
        return;
    }

    let info = match ctx.pages.get(&phys_page) {
        Some(info) => info,
        None => {
            cpu::clear_tlb_code(virt_page.to_u32() as i32);
            return;
        },
    };

    let c = match unsafe { cpu::tlb_code[virt_page.to_u32() as usize] } {
        None => {
            let state_table = [u16::MAX; 0x1000];
            unsafe {
                let mut c = NonNull::new_unchecked(Box::into_raw(Box::new(cpu::Code {
                    wasm_table_index: info.wasm_table_index,
                    state_flags: info.state_flags,
                    state_table,
                })));
                cpu::tlb_code[virt_page.to_u32() as usize] = Some(c);
                c.as_mut()
            }
        },
        Some(mut c) => unsafe {
            let c = c.as_mut();
            c.state_table.fill(u16::MAX);
            c.state_flags = info.state_flags;
            c.wasm_table_index = info.wasm_table_index;
            c
        },
    };

    for &(addr, state) in &info.entry_points {
        dbg_assert!(state != u16::MAX);
        c.state_table[addr as usize] = state;
    }
}

fn jit_generate_module(
    structure: Vec<WasmStructure>,
    basic_blocks: &HashMap<u32, BasicBlock>,
    mut cpu: CpuContext,
    builder: &mut WasmBuilder,
    wasm_table_index: WasmTableIndex,
    state_flags: CachedStateFlags,
) -> Vec<(u32, u16)> {
    builder.reset();

    let mut register_locals = (0..8)
        .map(|i| {
            builder.load_fixed_i32(global_pointers::get_reg32_offset(i));
            builder.set_new_local()
        })
        .collect();

    builder.const_i32(0);
    let instruction_counter = builder.set_new_local();

    let exit_label = builder.block_void();
    let exit_with_fault_label = builder.block_void();
    let main_loop_label = builder.loop_void();
    if unsafe { JIT_USE_LOOP_SAFETY } {
        builder.get_local(&instruction_counter);
        builder.const_i32(cpu::LOOP_COUNTER);
        builder.geu_i32();
        if cfg!(feature = "profiler") {
            builder.if_void();
            codegen::gen_debug_track_jit_exit(builder, 0);
            builder.br(exit_label);
            builder.block_end();
        }
        else {
            builder.br_if(exit_label);
        }
    }
    let brtable_default = builder.block_void();

    let ctx = &mut JitContext {
        cpu: &mut cpu,
        builder,
        register_locals: &mut register_locals,
        start_of_current_instruction: 0,
        exit_with_fault_label,
        exit_label,
        current_instruction: Instruction::Other,
        previous_instruction: Instruction::Other,
        instruction_counter,
        wasm_table_index,
    };

    let entry_blocks = {
        let mut nodes = &structure;
        let result;
        loop {
            match &nodes[0] {
                WasmStructure::Dispatcher(e) => {
                    result = e.clone();
                    break;
                },
                WasmStructure::Loop { .. } => {
                    dbg_assert!(false);
                },
                WasmStructure::BasicBlock(_) => {
                    dbg_assert!(false);
                },
                // Note: We could use these blocks as entry points, which will yield
                // more entries for free, but it requires adding those to the dispatcher
                // It's to be investigated if this yields a performance improvement
                // See also the comment at the bottom of this function when creating entry
                // points
                WasmStructure::Block(children) => {
                    nodes = children;
                },
            }
        }
        result
    };

    let mut index_for_addr = HashMap::new();
    for (i, &addr) in entry_blocks.iter().enumerate() {
        dbg_assert!(i < 0x10000);
        index_for_addr.insert(addr, i as u16);
    }
    for b in basic_blocks.values() {
        if !index_for_addr.contains_key(&b.addr) {
            let i = index_for_addr.len();
            dbg_assert!(i < 0x10000);
            index_for_addr.insert(b.addr, i as u16);
        }
    }

    let mut label_for_addr: HashMap<u32, (Label, Option<u16>)> = HashMap::new();

    enum Work {
        WasmStructure(WasmStructure),
        BlockEnd {
            label: Label,
            targets: Vec<u32>,
            olds: HashMap<u32, (Label, Option<u16>)>,
        },
        LoopEnd {
            label: Label,
            entries: Vec<u32>,
            olds: HashMap<u32, (Label, Option<u16>)>,
        },
    }
    let mut work: VecDeque<Work> = structure
        .into_iter()
        .map(|x| Work::WasmStructure(x))
        .collect();

    while let Some(block) = work.pop_front() {
        let next_addr: Option<Vec<u32>> = work.iter().find_map(|x| match x {
            Work::WasmStructure(l) => Some(l.head().collect()),
            _ => None,
        });
        let target_block = &ctx.builder.arg_local_initial_state.unsafe_clone();

        match block {
            Work::WasmStructure(WasmStructure::BasicBlock(addr)) => {
                let block = basic_blocks.get(&addr).unwrap();
                jit_generate_basic_block(ctx, block);

                match &block.ty {
                    BasicBlockType::Exit => {
                        // Exit this function
                        codegen::gen_debug_track_jit_exit(ctx.builder, block.last_instruction_addr);
                        codegen::gen_profiler_stat_increment(ctx.builder, stat::DIRECT_EXIT);
                        ctx.builder.br(ctx.exit_label);
                    },
                    BasicBlockType::AbsoluteEip => {
                        // Check if we can stay in this module, if not exit
                        codegen::gen_get_eip(ctx.builder);
                        ctx.builder.const_i32(wasm_table_index.to_u16() as i32);
                        ctx.builder.const_i32(state_flags.to_u32() as i32);
                        ctx.builder.call_fn3_ret("jit_find_cache_entry_in_page");
                        ctx.builder.tee_local(target_block);
                        ctx.builder.const_i32(0);
                        ctx.builder.ge_i32();
                        // TODO: Could make this unconditional by including exit_label in the main br_table
                        ctx.builder.br_if(main_loop_label);

                        codegen::gen_debug_track_jit_exit(ctx.builder, block.last_instruction_addr);
                        ctx.builder.br(ctx.exit_label);
                    },
                    &BasicBlockType::Normal {
                        next_block_addr: None,
                        jump_offset,
                        jump_offset_is_32,
                    } => {
                        if jump_offset_is_32 {
                            codegen::gen_set_eip_low_bits_and_jump_rel32(
                                ctx.builder,
                                block.end_addr as i32 & 0xFFF,
                                jump_offset,
                            );
                        }
                        else {
                            codegen::gen_set_eip_low_bits(
                                ctx.builder,
                                block.end_addr as i32 & 0xFFF,
                            );
                            codegen::gen_jmp_rel16(ctx.builder, jump_offset as u16);
                        }

                        codegen::gen_debug_track_jit_exit(ctx.builder, block.last_instruction_addr);
                        codegen::gen_profiler_stat_increment(ctx.builder, stat::DIRECT_EXIT);
                        ctx.builder.br(ctx.exit_label);
                    },
                    &BasicBlockType::Normal {
                        next_block_addr: Some(next_block_addr),
                        jump_offset,
                        jump_offset_is_32,
                    } => {
                        // Unconditional jump to next basic block
                        // - All instructions that don't change eip
                        // - Unconditional jumps

                        if Page::page_of(next_block_addr) != Page::page_of(block.addr) {
                            if jump_offset_is_32 {
                                codegen::gen_set_eip_low_bits_and_jump_rel32(
                                    ctx.builder,
                                    block.end_addr as i32 & 0xFFF,
                                    jump_offset,
                                );
                            }
                            else {
                                codegen::gen_set_eip_low_bits(
                                    ctx.builder,
                                    block.end_addr as i32 & 0xFFF,
                                );
                                codegen::gen_jmp_rel16(ctx.builder, jump_offset as u16);
                            }

                            codegen::gen_profiler_stat_increment(
                                ctx.builder,
                                stat::NORMAL_PAGE_CHANGE,
                            );

                            codegen::gen_page_switch_check(
                                ctx,
                                next_block_addr,
                                block.last_instruction_addr,
                            );

                            #[cfg(debug_assertions)]
                            codegen::gen_fn2_const(
                                ctx.builder,
                                "check_page_switch",
                                block.addr,
                                next_block_addr,
                            );
                        }

                        if next_addr
                            .as_ref()
                            .map_or(false, |n| n.contains(&next_block_addr))
                        {
                            // Blocks are consecutive
                            if next_addr.unwrap().len() > 1 {
                                let target_index = *index_for_addr.get(&next_block_addr).unwrap();
                                if cfg!(feature = "profiler") {
                                    ctx.builder.const_i32(target_index.into());
                                    ctx.builder.call_fn1("debug_set_dispatcher_target");
                                }
                                ctx.builder.const_i32(target_index.into());
                                ctx.builder.set_local(target_block);
                                codegen::gen_profiler_stat_increment(
                                    ctx.builder,
                                    stat::NORMAL_FALLTHRU_WITH_TARGET_BLOCK,
                                );
                            }
                            else {
                                codegen::gen_profiler_stat_increment(
                                    ctx.builder,
                                    stat::NORMAL_FALLTHRU,
                                );
                            }
                        }
                        else {
                            let &(br, target_index) = label_for_addr.get(&next_block_addr).unwrap();
                            if let Some(target_index) = target_index {
                                if cfg!(feature = "profiler") {
                                    ctx.builder.const_i32(target_index.into());
                                    ctx.builder.call_fn1("debug_set_dispatcher_target");
                                }
                                ctx.builder.const_i32(target_index.into());
                                ctx.builder.set_local(target_block);
                                codegen::gen_profiler_stat_increment(
                                    ctx.builder,
                                    stat::NORMAL_BRANCH_WITH_TARGET_BLOCK,
                                );
                            }
                            else {
                                codegen::gen_profiler_stat_increment(
                                    ctx.builder,
                                    stat::NORMAL_BRANCH,
                                );
                            }
                            ctx.builder.br(br);
                        }
                    },
                    &BasicBlockType::ConditionalJump {
                        next_block_addr,
                        next_block_branch_taken_addr,
                        condition,
                        jump_offset,
                        jump_offset_is_32,
                    } => {
                        // Conditional jump to next basic block
                        // - jnz, jc, loop, jcxz, etc.

                        // Generate:
                        // (1) condition()
                        // (2) br_if()
                        // (3) br()
                        // Except:
                        // If we need to update eip in case (2), it's replaced by if { update_eip(); br() }
                        // If case (3) can fall through to the next basic block, the branch is eliminated
                        // Dispatcher target writes can be generated in either case
                        // Condition may be inverted if it helps generate a fallthrough instead of the second branch

                        codegen::gen_profiler_stat_increment(ctx.builder, stat::CONDITIONAL_JUMP);

                        #[derive(PartialEq)]
                        enum Case {
                            BranchTaken,
                            BranchNotTaken,
                        }

                        let mut handle_case = |case: Case, is_first| {
                            // first case generates condition and *has* to branch away,
                            // second case branches unconditionally or falls through

                            if is_first {
                                if case == Case::BranchNotTaken {
                                    codegen::gen_condition_fn_negated(ctx, condition);
                                }
                                else {
                                    codegen::gen_condition_fn(ctx, condition);
                                }
                            }

                            let next_block_addr = if case == Case::BranchTaken {
                                next_block_branch_taken_addr
                            }
                            else {
                                next_block_addr
                            };

                            if let Some(next_block_addr) = next_block_addr {
                                if Page::page_of(next_block_addr) != Page::page_of(block.addr) {
                                    dbg_assert!(case == Case::BranchTaken); // currently not possible in other case
                                    if is_first {
                                        ctx.builder.if_i32();
                                    }
                                    if jump_offset_is_32 {
                                        codegen::gen_set_eip_low_bits_and_jump_rel32(
                                            ctx.builder,
                                            block.end_addr as i32 & 0xFFF,
                                            jump_offset,
                                        );
                                    }
                                    else {
                                        codegen::gen_set_eip_low_bits(
                                            ctx.builder,
                                            block.end_addr as i32 & 0xFFF,
                                        );
                                        codegen::gen_jmp_rel16(ctx.builder, jump_offset as u16);
                                    }

                                    codegen::gen_profiler_stat_increment(
                                        ctx.builder,
                                        stat::CONDITIONAL_JUMP_PAGE_CHANGE,
                                    );
                                    codegen::gen_page_switch_check(
                                        ctx,
                                        next_block_addr,
                                        block.last_instruction_addr,
                                    );

                                    #[cfg(debug_assertions)]
                                    codegen::gen_fn2_const(
                                        ctx.builder,
                                        "check_page_switch",
                                        block.addr,
                                        next_block_addr,
                                    );

                                    if is_first {
                                        ctx.builder.const_i32(1);
                                        ctx.builder.else_();
                                        ctx.builder.const_i32(0);
                                        ctx.builder.block_end();
                                    }
                                }

                                if next_addr
                                    .as_ref()
                                    .map_or(false, |n| n.contains(&next_block_addr))
                                {
                                    // blocks are consecutive

                                    // fallthrough, has to be second
                                    dbg_assert!(!is_first);

                                    if next_addr.as_ref().unwrap().len() > 1 {
                                        let target_index =
                                            *index_for_addr.get(&next_block_addr).unwrap();
                                        if cfg!(feature = "profiler") {
                                            ctx.builder.const_i32(target_index.into());
                                            ctx.builder.call_fn1("debug_set_dispatcher_target");
                                        }
                                        ctx.builder.const_i32(target_index.into());
                                        ctx.builder.set_local(target_block);
                                        codegen::gen_profiler_stat_increment(
                                            ctx.builder,
                                            stat::CONDITIONAL_JUMP_FALLTHRU_WITH_TARGET_BLOCK,
                                        );
                                    }
                                    else {
                                        codegen::gen_profiler_stat_increment(
                                            ctx.builder,
                                            stat::CONDITIONAL_JUMP_FALLTHRU,
                                        );
                                    }
                                }
                                else {
                                    let &(br, target_index) =
                                        label_for_addr.get(&next_block_addr).unwrap();
                                    if let Some(target_index) = target_index {
                                        if cfg!(feature = "profiler") {
                                            // Note: Currently called unconditionally, even if the
                                            // br_if below doesn't branch
                                            ctx.builder.const_i32(target_index.into());
                                            ctx.builder.call_fn1("debug_set_dispatcher_target");
                                        }
                                        ctx.builder.const_i32(target_index.into());
                                        ctx.builder.set_local(target_block);
                                    }

                                    if is_first {
                                        if cfg!(feature = "profiler") {
                                            ctx.builder.if_void();
                                            codegen::gen_profiler_stat_increment(
                                                ctx.builder,
                                                if target_index.is_some() {
                                                    stat::CONDITIONAL_JUMP_BRANCH_WITH_TARGET_BLOCK
                                                }
                                                else {
                                                    stat::CONDITIONAL_JUMP_BRANCH
                                                },
                                            );
                                            ctx.builder.br(br);
                                            ctx.builder.block_end();
                                        }
                                        else {
                                            ctx.builder.br_if(br);
                                        }
                                    }
                                    else {
                                        codegen::gen_profiler_stat_increment(
                                            ctx.builder,
                                            if target_index.is_some() {
                                                stat::CONDITIONAL_JUMP_BRANCH_WITH_TARGET_BLOCK
                                            }
                                            else {
                                                stat::CONDITIONAL_JUMP_BRANCH
                                            },
                                        );
                                        ctx.builder.br(br);
                                    }
                                }
                            }
                            else {
                                // target is outside of this module, update eip and exit
                                if is_first {
                                    ctx.builder.if_void();
                                }

                                if case == Case::BranchTaken {
                                    if jump_offset_is_32 {
                                        codegen::gen_set_eip_low_bits_and_jump_rel32(
                                            ctx.builder,
                                            block.end_addr as i32 & 0xFFF,
                                            jump_offset,
                                        );
                                    }
                                    else {
                                        codegen::gen_set_eip_low_bits(
                                            ctx.builder,
                                            block.end_addr as i32 & 0xFFF,
                                        );
                                        codegen::gen_jmp_rel16(ctx.builder, jump_offset as u16);
                                    }
                                }
                                else {
                                    codegen::gen_set_eip_low_bits(
                                        ctx.builder,
                                        block.end_addr as i32 & 0xFFF,
                                    );
                                }

                                codegen::gen_debug_track_jit_exit(
                                    ctx.builder,
                                    block.last_instruction_addr,
                                );
                                codegen::gen_profiler_stat_increment(
                                    ctx.builder,
                                    stat::CONDITIONAL_JUMP_EXIT,
                                );
                                ctx.builder.br(ctx.exit_label);

                                if is_first {
                                    ctx.builder.block_end();
                                }
                            }
                        };

                        let branch_taken_is_fallthrough = next_block_branch_taken_addr
                            .map_or(false, |addr| {
                                next_addr.as_ref().map_or(false, |n| n.contains(&addr))
                            });
                        let branch_not_taken_is_fallthrough = next_block_addr
                            .map_or(false, |addr| {
                                next_addr.as_ref().map_or(false, |n| n.contains(&addr))
                            });

                        if branch_not_taken_is_fallthrough && branch_taken_is_fallthrough {
                            let next_block_addr = next_block_addr.unwrap();
                            let next_block_branch_taken_addr =
                                next_block_branch_taken_addr.unwrap();

                            dbg_log!(
                                "Conditional control flow: fallthrough in both cases, page_switch={} next_is_multi={}",
                                Page::page_of(next_block_branch_taken_addr)
                                    != Page::page_of(block.addr),
                                next_addr.as_ref().unwrap().len() > 1,
                            );

                            dbg_assert!(
                                Page::page_of(next_block_addr) == Page::page_of(block.addr)
                            ); // currently not possible

                            if Page::page_of(next_block_branch_taken_addr)
                                != Page::page_of(block.addr)
                            {
                                codegen::gen_condition_fn(ctx, condition);
                                ctx.builder.if_void();

                                if jump_offset_is_32 {
                                    codegen::gen_set_eip_low_bits_and_jump_rel32(
                                        ctx.builder,
                                        block.end_addr as i32 & 0xFFF,
                                        jump_offset,
                                    );
                                }
                                else {
                                    codegen::gen_set_eip_low_bits(
                                        ctx.builder,
                                        block.end_addr as i32 & 0xFFF,
                                    );
                                    codegen::gen_jmp_rel16(ctx.builder, jump_offset as u16);
                                }

                                codegen::gen_profiler_stat_increment(
                                    ctx.builder,
                                    stat::CONDITIONAL_JUMP_PAGE_CHANGE,
                                );
                                codegen::gen_page_switch_check(
                                    ctx,
                                    next_block_branch_taken_addr,
                                    block.last_instruction_addr,
                                );

                                #[cfg(debug_assertions)]
                                codegen::gen_fn2_const(
                                    ctx.builder,
                                    "check_page_switch",
                                    block.addr,
                                    next_block_branch_taken_addr,
                                );

                                dbg_assert!(next_addr.unwrap().len() > 1);

                                let target_index_taken =
                                    *index_for_addr.get(&next_block_branch_taken_addr).unwrap();
                                let target_index_not_taken =
                                    *index_for_addr.get(&next_block_addr).unwrap();

                                ctx.builder.const_i32(target_index_taken.into());
                                ctx.builder.set_local(target_block);

                                ctx.builder.else_();
                                ctx.builder.const_i32(target_index_not_taken.into());
                                ctx.builder.set_local(target_block);

                                ctx.builder.block_end();
                            }
                            else if next_addr.unwrap().len() > 1 {
                                let target_index_taken =
                                    *index_for_addr.get(&next_block_branch_taken_addr).unwrap();
                                let target_index_not_taken =
                                    *index_for_addr.get(&next_block_addr).unwrap();

                                codegen::gen_condition_fn(ctx, condition);
                                ctx.builder.if_i32();
                                ctx.builder.const_i32(target_index_taken.into());
                                ctx.builder.else_();
                                ctx.builder.const_i32(target_index_not_taken.into());
                                ctx.builder.block_end();
                                ctx.builder.set_local(target_block);
                            }
                        }
                        else if branch_taken_is_fallthrough {
                            handle_case(Case::BranchNotTaken, true);
                            handle_case(Case::BranchTaken, false);
                        }
                        else {
                            handle_case(Case::BranchTaken, true);
                            handle_case(Case::BranchNotTaken, false);
                        }
                    },
                }
            },
            Work::WasmStructure(WasmStructure::Dispatcher(entries)) => {
                profiler::stat_increment(stat::COMPILE_DISPATCHER);

                if cfg!(feature = "profiler") {
                    ctx.builder.get_local(target_block);
                    ctx.builder.const_i32(index_for_addr.len() as i32);
                    ctx.builder.call_fn2("check_dispatcher_target");
                }

                if entries.len() > BRTABLE_CUTOFF {
                    // generate a brtable
                    codegen::gen_profiler_stat_increment(ctx.builder, stat::DISPATCHER_LARGE);
                    let mut cases = Vec::new();
                    for &addr in &entries {
                        let &(label, target_index) = label_for_addr.get(&addr).unwrap();
                        let &index = index_for_addr.get(&addr).unwrap();
                        dbg_assert!(target_index.is_none() || target_index == Some(index));
                        while index as usize >= cases.len() {
                            cases.push(brtable_default);
                        }
                        cases[index as usize] = label;
                    }
                    ctx.builder.get_local(target_block);
                    ctx.builder.brtable(brtable_default, &mut cases.iter());
                }
                else {
                    // generate a if target == block.addr then br block.label ...
                    codegen::gen_profiler_stat_increment(ctx.builder, stat::DISPATCHER_SMALL);
                    let nexts: HashSet<u32> = next_addr
                        .as_ref()
                        .map_or(HashSet::new(), |nexts| nexts.iter().copied().collect());
                    for &addr in &entries {
                        if nexts.contains(&addr) {
                            continue;
                        }
                        let index = *index_for_addr.get(&addr).unwrap();
                        let &(label, _) = label_for_addr.get(&addr).unwrap();
                        ctx.builder.get_local(target_block);
                        ctx.builder.const_i32(index.into());
                        ctx.builder.eq_i32();
                        ctx.builder.br_if(label);
                    }
                }
            },
            Work::WasmStructure(WasmStructure::Loop(children)) => {
                profiler::stat_increment(stat::COMPILE_WASM_LOOP);

                let entries: Vec<u32> = children[0].head().collect();
                let label = ctx.builder.loop_void();
                codegen::gen_profiler_stat_increment(ctx.builder, stat::LOOP);

                if entries.len() == 1 {
                    let addr = entries[0];
                    codegen::gen_set_eip_low_bits(ctx.builder, addr as i32 & 0xFFF);
                    profiler::stat_increment(stat::COMPILE_WITH_LOOP_SAFETY);
                    codegen::gen_profiler_stat_increment(ctx.builder, stat::LOOP_SAFETY);
                    if unsafe { JIT_USE_LOOP_SAFETY } {
                        ctx.builder.get_local(&ctx.instruction_counter);
                        ctx.builder.const_i32(cpu::LOOP_COUNTER);
                        ctx.builder.geu_i32();
                        if cfg!(feature = "profiler") {
                            ctx.builder.if_void();
                            codegen::gen_debug_track_jit_exit(ctx.builder, addr);
                            ctx.builder.br(exit_label);
                            ctx.builder.block_end();
                        }
                        else {
                            ctx.builder.br_if(exit_label);
                        }
                    }
                }

                let mut olds = HashMap::new();
                for &target in entries.iter() {
                    let index = if entries.len() == 1 {
                        None
                    }
                    else {
                        Some(*index_for_addr.get(&target).unwrap())
                    };
                    let old = label_for_addr.insert(target, (label, index));
                    if let Some(old) = old {
                        olds.insert(target, old);
                    }
                }

                work.push_front(Work::LoopEnd {
                    label,
                    entries,
                    olds,
                });
                for c in children.into_iter().rev() {
                    work.push_front(Work::WasmStructure(c));
                }
            },
            Work::LoopEnd {
                label,
                entries,
                olds,
            } => {
                for target in entries {
                    let old = label_for_addr.remove(&target);
                    dbg_assert!(old.map(|(l, _)| l) == Some(label));
                }
                for (target, old) in olds {
                    let old = label_for_addr.insert(target, old);
                    dbg_assert!(old.is_none());
                }

                ctx.builder.block_end();
            },
            Work::WasmStructure(WasmStructure::Block(children)) => {
                profiler::stat_increment(stat::COMPILE_WASM_BLOCK);

                let targets = next_addr.clone().unwrap();
                let label = ctx.builder.block_void();
                let mut olds = HashMap::new();
                for &target in targets.iter() {
                    let index = if targets.len() == 1 {
                        None
                    }
                    else {
                        Some(*index_for_addr.get(&target).unwrap())
                    };
                    let old = label_for_addr.insert(target, (label, index));
                    if let Some(old) = old {
                        olds.insert(target, old);
                    }
                }

                work.push_front(Work::BlockEnd {
                    label,
                    targets,
                    olds,
                });
                for c in children.into_iter().rev() {
                    work.push_front(Work::WasmStructure(c));
                }
            },
            Work::BlockEnd {
                label,
                targets,
                olds,
            } => {
                for target in targets {
                    let old = label_for_addr.remove(&target);
                    dbg_assert!(old.map(|(l, _)| l) == Some(label));
                }
                for (target, old) in olds {
                    let old = label_for_addr.insert(target, old);
                    dbg_assert!(old.is_none());
                }

                ctx.builder.block_end();
            },
        }
    }

    dbg_assert!(label_for_addr.is_empty());

    {
        ctx.builder.block_end(); // default case for the brtable
        ctx.builder.unreachable();
    }
    {
        ctx.builder.block_end(); // main loop
    }
    {
        // exit with exception or due to smc
        ctx.builder.block_end();
        codegen::gen_move_registers_from_locals_to_memory(ctx);
        codegen::gen_fn0_const(ctx.builder, "exit_jit");
        codegen::gen_update_instruction_counter(ctx);
        ctx.builder.return_();
    }
    {
        // exit
        ctx.builder.block_end();
        codegen::gen_move_registers_from_locals_to_memory(ctx);
        codegen::gen_update_instruction_counter(ctx);
    }

    for local in ctx.register_locals.drain(..) {
        ctx.builder.free_local(local);
    }
    ctx.builder
        .free_local(ctx.instruction_counter.unsafe_clone());

    ctx.builder.finish();

    let entries = Vec::from_iter(entry_blocks.iter().map(|addr| {
        let block = basic_blocks.get(&addr).unwrap();
        let index = *index_for_addr.get(&addr).unwrap();

        profiler::stat_increment(stat::COMPILE_ENTRY_POINT);

        dbg_assert!(block.addr < block.end_addr);
        // Note: We also insert blocks that weren't originally marked as entries here
        //       This doesn't have any downside, besides making the hash table slightly larger

        (block.addr, index)
    }));

    for b in basic_blocks.values() {
        if b.is_entry_block {
            dbg_assert!(entries.iter().find(|(addr, _)| *addr == b.addr).is_some());
        }
    }

    return entries;
}

fn jit_generate_basic_block(ctx: &mut JitContext, block: &BasicBlock) {
    let needs_eip_updated = match block.ty {
        BasicBlockType::Exit => true,
        _ => false,
    };

    profiler::stat_increment(stat::COMPILE_BASIC_BLOCK);

    let start_addr = block.addr;
    let last_instruction_addr = block.last_instruction_addr;
    let stop_addr = block.end_addr;

    // First iteration of do-while assumes the caller confirms this condition
    dbg_assert!(!is_near_end_of_page(start_addr));

    if cfg!(feature = "profiler") {
        ctx.builder.const_i32(start_addr as i32);
        ctx.builder.call_fn1("enter_basic_block");
    }

    ctx.builder.get_local(&ctx.instruction_counter);
    ctx.builder.const_i32(block.number_of_instructions as i32);
    ctx.builder.add_i32();
    ctx.builder.set_local(&ctx.instruction_counter);

    ctx.cpu.eip = start_addr;
    ctx.current_instruction = Instruction::Other;
    ctx.previous_instruction = Instruction::Other;

    loop {
        let mut instruction = 0;
        if cfg!(feature = "profiler") {
            instruction = memory::read32s(ctx.cpu.eip) as u32;
            opstats::gen_opstats(ctx.builder, instruction);
            opstats::record_opstat_compiled(instruction);
        }

        if ctx.cpu.eip == last_instruction_addr {
            // Before the last instruction:
            // - Set eip to *after* the instruction
            // - Set previous_eip to *before* the instruction
            if needs_eip_updated {
                codegen::gen_set_previous_eip_offset_from_eip_with_low_bits(
                    ctx.builder,
                    last_instruction_addr as i32 & 0xFFF,
                );
                codegen::gen_set_eip_low_bits(ctx.builder, stop_addr as i32 & 0xFFF);
            }
        }

        let wasm_length_before = ctx.builder.instruction_body_length();

        ctx.start_of_current_instruction = ctx.cpu.eip;
        let start_eip = ctx.cpu.eip;
        let mut instruction_flags = 0;
        jit_instructions::jit_instruction(ctx, &mut instruction_flags);
        let end_eip = ctx.cpu.eip;

        let instruction_length = end_eip - start_eip;
        let was_block_boundary = instruction_flags & JIT_INSTR_BLOCK_BOUNDARY_FLAG != 0;

        let wasm_length = ctx.builder.instruction_body_length() - wasm_length_before;
        opstats::record_opstat_size_wasm(instruction, wasm_length as u64);

        dbg_assert!((end_eip == stop_addr) == (start_eip == last_instruction_addr));
        dbg_assert!(instruction_length < MAX_INSTRUCTION_LENGTH);

        let end_addr = ctx.cpu.eip;

        if end_addr == stop_addr {
            // no page was crossed
            dbg_assert!(Page::page_of(end_addr) == Page::page_of(start_addr));
            break;
        }

        if was_block_boundary || is_near_end_of_page(end_addr) || end_addr > stop_addr {
            dbg_log!(
                "Overlapping basic blocks start={:x} expected_end={:x} end={:x} was_block_boundary={} near_end_of_page={}",
                start_addr,
                stop_addr,
                end_addr,
                was_block_boundary,
                is_near_end_of_page(end_addr)
            );
            dbg_assert!(false);
            break;
        }

        ctx.previous_instruction = mem::replace(&mut ctx.current_instruction, Instruction::Other);
    }
}

pub fn jit_increase_hotness_and_maybe_compile(
    virt_address: i32,
    phys_address: u32,
    cs_offset: u32,
    state_flags: CachedStateFlags,
    heat: u32,
) {
    if unsafe { JIT_DISABLED } {
        return;
    }

    let mut ctx = get_jit_state();
    let is_compiling = ctx.compiling.is_some();
    let page = Page::page_of(phys_address);
    jit_code_bit_set(page);
    let (hotness, entry_points) = ctx.entry_points.entry(page).or_insert_with(|| {
        cpu::tlb_set_has_code(page, true);
        // que las escrituras del codigo de 64 bits en esta pagina tambien invaliden lo compilado
        #[cfg(feature = "x86_64")]
        unsafe {
            crate::paging::mmu64::tlb64_drop_phys_page(page.to_u32() << 12)
        };
        profiler::stat_increment(stat::RUN_INTERPRETED_NEW_PAGE);
        (0, HashSet::new())
    });

    if !is_near_end_of_page(phys_address) {
        entry_points.insert(phys_address as u16 & 0xFFF);
    }

    *hotness += heat;
    if *hotness >= JIT_THRESHOLD {
        if is_compiling {
            return;
        }
        if unsafe { JIT_COMPILATIONS_THIS_TICK >= MAX_JIT_COMPILATIONS_PER_TICK } {
            *hotness = JIT_THRESHOLD;
            return;
        }
        // only try generating if we're in the correct address space
        if cpu::translate_address_read_no_side_effects(virt_address) == Ok(phys_address) {
            *hotness = 0;
            unsafe {
                JIT_COMPILATIONS_THIS_TICK += 1;
            }
            jit_analyze_and_generate(&mut ctx, virt_address, phys_address, cs_offset, state_flags)
        }
        else {
            profiler::stat_increment(stat::COMPILE_WRONG_ADDRESS_SPACE);
        }
    }
}

fn free_wasm_table_index(ctx: &mut JitState, wasm_table_index: WasmTableIndex) {
    if CHECK_JIT_STATE_INVARIANTS {
        dbg_assert!(!ctx.wasm_table_index_free_list.contains(&wasm_table_index));

        match &ctx.compiling {
            Some((wasm_table_index_compiling, _)) => {
                dbg_assert!(
                    *wasm_table_index_compiling != wasm_table_index,
                    "Attempt to free wasm table index that is currently being compiled"
                );
            },
            _ => {},
        }

        dbg_assert!(!ctx
            .pages
            .values()
            .any(|info| info.wasm_table_index == wasm_table_index));

        dbg_assert!(!ctx
            .pages
            .values()
            .any(|info| info.hidden_wasm_table_indices.contains(&wasm_table_index)));

        for i in 0..unsafe { cpu::valid_tlb_entries_count } {
            let page = unsafe { cpu::valid_tlb_entries[i as usize] };
            unsafe {
                match cpu::tlb_code[page as usize] {
                    None => {},
                    Some(c) => {
                        let c = c.as_ref();
                        dbg_assert!(c.wasm_table_index != wasm_table_index);
                    },
                }
            }
        }
    }

    #[cfg(debug_assertions)]
    ctx.wasm_table_index_to_page.remove(&wasm_table_index);

    #[cfg(feature = "x86_64")]
    unsafe {
        JIT64_BLOCK_RIP[wasm_table_index.to_u16() as usize] = u64::MAX;
        JIT64_DISPATCH_EPOCH = JIT64_DISPATCH_EPOCH.wrapping_add(1).max(1);
        JIT64_BLOCK_SERIAL[wasm_table_index.to_u16() as usize] =
            JIT64_BLOCK_SERIAL[wasm_table_index.to_u16() as usize].wrapping_add(1);
    }
    ctx.wasm_table_index_free_list.push(wasm_table_index);

    // It is not strictly necessary to clear the function, but it will fail more predictably if we
    // accidentally use the function and may garbage collect unused modules earlier
    jit_clear_func(wasm_table_index);
}

/// Register a write in this page: Delete all present code
fn jit_dirty_page_ctx(ctx: &mut JitState, page: Page) {
    if !jit_code_bit_maybe(page) {
        return;
    }
    #[cfg(feature = "x86_64")]
    #[allow(static_mut_refs)]
    if unsafe { JIT64.is_some() } {
        // Solo paginas con bloques JIT64 (antes se recorria toda la cache de 64 bits en CADA
        // escritura a memoria: el 96% del tiempo con el JIT activado)
        let p = page.to_u32() as usize;
        unsafe {
            if p < 16384 * 64 && JIT64_PAGE_BITS[p >> 6] & (1u64 << (p & 63)) != 0 {
                JIT64_PAGE_BITS[p >> 6] &= !(1u64 << (p & 63));
                JIT64_INVALIDATIONS += 1;
                get_jit64().invalidate_page(crate::addr::PhysPage::from_u32(page.to_u32()));
            }
        }
    }
    #[cfg(feature = "x86_64")]
    unsafe {
        jit64_batch_invalidate_page(page.to_u32());
    }
    let mut did_have_code = false;

    if let Some(PageInfo {
        wasm_table_index,
        hidden_wasm_table_indices,
        state_flags: _,
        entry_points: _,
    }) = ctx.pages.remove(&page)
    {
        profiler::stat_increment(stat::INVALIDATE_PAGE_HAD_CODE);
        did_have_code = true;

        free(ctx, wasm_table_index);
        for wasm_table_index in hidden_wasm_table_indices {
            free(ctx, wasm_table_index);
        }

        fn free(ctx: &mut JitState, wasm_table_index: WasmTableIndex) {
            // Los bloques JIT64 son de una sola pagina y solo aparecen en la entrada de esa
            // pagina (ya retirada): liberar directamente, sin recorrer todas las paginas.
            #[cfg(feature = "x86_64")]
            if unsafe { JIT64_BLOCK_RIP[wasm_table_index.to_u16() as usize] != u64::MAX } {
                free_wasm_table_index(ctx, wasm_table_index);
                return;
            }
            ctx.pages.retain(|_, info| {
                if info.wasm_table_index != wasm_table_index {
                    return true;
                }
                match info.hidden_wasm_table_indices.pop() {
                    Some(new_primary) => {
                        info.wasm_table_index = new_primary;
                        info.entry_points.clear();
                        true
                    },
                    None => false,
                }
            });

            for info in ctx.pages.values_mut() {
                info.hidden_wasm_table_indices
                    .retain(|&w| w != wasm_table_index)
            }

            for i in 0..unsafe { cpu::valid_tlb_entries_count } {
                let page = unsafe { cpu::valid_tlb_entries[i as usize] };
                let entry = unsafe { cpu::tlb_data[page as usize] };
                if 0 != entry {
                    let tlb_physical_page = Page::of_u32(
                        (entry as u32 >> 12 ^ page as u32) - (unsafe { memory::mem8 } as u32 >> 12),
                    );
                    match unsafe { cpu::tlb_code[page as usize] } {
                        None => {},
                        Some(c) => unsafe {
                            let w = c.as_ref().wasm_table_index;
                            if wasm_table_index == w {
                                drop(Box::from_raw(c.as_ptr()));
                                cpu::tlb_code[page as usize] = None;
                                if !ctx.entry_points.contains_key(&tlb_physical_page)
                                    && !ctx.pages.contains_key(&tlb_physical_page)
                                {
                                    cpu::tlb_data[page as usize] &= !cpu::TLB_HAS_CODE;
                                }
                            }
                        },
                    }
                }
            }

            free_wasm_table_index(ctx, wasm_table_index);
        }
    }

    match ctx.entry_points.remove(&page) {
        None => {},
        Some(_) => {
            profiler::stat_increment(stat::INVALIDATE_PAGE_HAD_ENTRY_POINTS);
            did_have_code = true;

            match &ctx.compiling {
                Some((index, CompilingPageState::Compiling { pages })) => {
                    if pages.contains_key(&page) {
                        ctx.compiling = Some((*index, CompilingPageState::CompilingWritten));
                    }
                },
                _ => {},
            }
        },
    }

    match &ctx.compiling {
        Some((_, CompilingPageState::Compiling { pages })) => {
            dbg_assert!(!pages.contains_key(&page));
        },
        _ => {},
    }

    {
        let p = page.to_u32() as usize;
        if p < 16384 * 64 {
            unsafe { JIT_CODE_BITS[p >> 6] &= !(1u64 << (p & 63)) };
        }
    }

    check_jit_state_invariants(ctx);

    dbg_assert!(!jit_page_has_code_ctx(ctx, page));

    if did_have_code {
        cpu::tlb_set_has_code(page, false);
    }

    if !did_have_code {
        profiler::stat_increment(stat::DIRTY_PAGE_DID_NOT_HAVE_CODE);
    }
}

#[no_mangle]
pub fn jit_dirty_cache(start_addr: u32, end_addr: u32) {
    dbg_assert!(start_addr < end_addr);

    let start_page = Page::page_of(start_addr);
    let end_page = Page::page_of(end_addr - 1);

    for page in start_page.to_u32()..end_page.to_u32() + 1 {
        jit_dirty_page_ctx(&mut get_jit_state(), Page::page_of(page << 12));
    }
}

#[no_mangle]
pub fn jit_dirty_page(page: Page) { jit_dirty_page_ctx(&mut get_jit_state(), page) }

/// dirty pages in the range of start_addr and end_addr, which must span at most two pages
pub fn jit_dirty_cache_small(start_addr: u32, end_addr: u32) {
    dbg_assert!(start_addr < end_addr);

    let start_page = Page::page_of(start_addr);
    let end_page = Page::page_of(end_addr - 1);

    let mut ctx = get_jit_state();
    jit_dirty_page_ctx(&mut ctx, start_page);

    // Note: This can't happen when paging is enabled, as writes across
    //       boundaries are split up on two pages
    if start_page != end_page {
        dbg_assert!(start_page.to_u32() + 1 == end_page.to_u32());
        jit_dirty_page_ctx(&mut ctx, end_page);
    }
}

#[no_mangle]
pub fn jit_clear_cache_js() { jit_clear_cache(&mut get_jit_state()) }

fn jit_clear_cache(ctx: &mut JitState) {
    // Vaciado lineal. Antes se ensuciaba pagina a pagina y cada indice liberado recorria todas
    // las paginas y sus listas de indices ocultos: con ~16000 bloques la emulacion se paraba
    // varios segundos, el reloj del invitado (tiempo real) saltaba y en Ubuntu fallaban
    // procesos con plazos (xkbcomp, y con el Xorg entero).
    #[cfg(feature = "x86_64")]
    #[allow(static_mut_refs)]
    if unsafe { JIT64.is_some() } {
        get_jit64().cache.clear();
    }
    #[cfg(feature = "x86_64")]
    unsafe {
        JIT64_FIFO.clear();
        jit64_batch_invalidate_all();
        JIT64_DC_EPOCH = JIT64_DC_EPOCH.wrapping_add(1);
        JIT64_INVALIDATIONS += 1;
        JIT64_PAGE_BITS.fill(0);
    }

    let mut indices: HashSet<WasmTableIndex> = HashSet::new();
    let pages: Vec<(Page, PageInfo)> = ctx.pages.drain().collect();
    for (_, info) in pages {
        indices.insert(info.wasm_table_index);
        for w in info.hidden_wasm_table_indices {
            indices.insert(w);
        }
    }
    ctx.entry_points.clear();
    if let Some((index, CompilingPageState::Compiling { .. })) = &ctx.compiling {
        ctx.compiling = Some((*index, CompilingPageState::CompilingWritten));
    }

    // TLB clasica (modo de 32 bits): sin codigo en ninguna pagina
    for i in 0..unsafe { cpu::valid_tlb_entries_count } {
        let page = unsafe { cpu::valid_tlb_entries[i as usize] };
        unsafe {
            cpu::tlb_data[page as usize] &= !cpu::TLB_HAS_CODE;
        }
        cpu::clear_tlb_code(page);
    }

    for idx in indices {
        free_wasm_table_index(ctx, idx);
    }

    unsafe {
        JIT_CODE_BITS.fill(0);
    }
}

pub fn jit_page_has_code(page: Page) -> bool { jit_page_has_code_ctx(&mut get_jit_state(), page) }

fn jit_page_has_code_ctx(ctx: &mut JitState, page: Page) -> bool {
    if !jit_code_bit_maybe(page) {
        return false;
    }
    ctx.pages.contains_key(&page) || ctx.entry_points.contains_key(&page)
}

pub fn jit_page_has_wasm_table_index(page: Page, wasm_table_index: u16) -> bool {
    let ctx = get_jit_state();
    match ctx.pages.get(&page) {
        Some(info) => {
            info.wasm_table_index.to_u16() == wasm_table_index
                || info
                    .hidden_wasm_table_indices
                    .iter()
                    .any(|w| w.to_u16() == wasm_table_index)
        },
        None => false,
    }
}

#[no_mangle]
pub fn jit_get_wasm_table_index_free_list_count() -> u32 {
    if cfg!(feature = "profiler") {
        get_jit_state().wasm_table_index_free_list.len() as u32
    }
    else {
        0
    }
}
#[no_mangle]
pub fn jit_get_cache_size() -> u32 {
    if cfg!(feature = "profiler") {
        get_jit_state()
            .pages
            .values()
            .map(|p| p.entry_points.len() as u32)
            .sum()
    }
    else {
        0
    }
}

#[cfg(feature = "profiler")]
pub fn check_missed_entry_points(phys_address: u32, state_flags: CachedStateFlags) {
    let ctx = get_jit_state();

    if let Some(infos) = ctx.pages.get(&Page::page_of(phys_address)) {
        if infos.state_flags != state_flags {
            return;
        }

        #[allow(static_mut_refs)]
        let last_jump_type = unsafe { cpu::debug_last_jump.name() };
        #[allow(static_mut_refs)]
        let last_jump_addr = unsafe { cpu::debug_last_jump.phys_address() }.unwrap_or(0);
        let last_jump_opcode =
            if last_jump_addr != 0 { memory::read32s(last_jump_addr) } else { 0 };

        let opcode = memory::read32s(phys_address);
        dbg_log!(
            "Compiled exists, but no entry point, \
                 phys_addr={:x} opcode={:02x} {:02x} {:02x} {:02x}. \
                 Last jump at {:x} ({}) opcode={:02x} {:02x} {:02x} {:02x}",
            phys_address,
            opcode & 0xFF,
            opcode >> 8 & 0xFF,
            opcode >> 16 & 0xFF,
            opcode >> 16 & 0xFF,
            last_jump_addr,
            last_jump_type,
            last_jump_opcode & 0xFF,
            last_jump_opcode >> 8 & 0xFF,
            last_jump_opcode >> 16 & 0xFF,
            last_jump_opcode >> 16 & 0xFF,
        );
    }
}

#[no_mangle]
#[cfg(feature = "profiler")]
pub fn debug_set_dispatcher_target(_target_index: i32) {
    //dbg_log!("About to call dispatcher target_index={}", target_index);
}

#[no_mangle]
#[cfg(feature = "profiler")]
pub fn check_dispatcher_target(target_index: i32, max: i32) {
    //dbg_log!("Dispatcher called target={}", target_index);
    dbg_assert!(target_index >= 0);
    dbg_assert!(target_index < max);
}

#[no_mangle]
#[cfg(feature = "profiler")]
pub fn enter_basic_block(phys_eip: u32) {
    let eip =
        unsafe { cpu::translate_address_read(*global_pointers::instruction_pointer).unwrap() };
    if Page::page_of(eip) != Page::page_of(phys_eip) {
        dbg_log!(
            "enter basic block failed block=0x{:x} actual eip=0x{:x}",
            phys_eip,
            eip
        );
        panic!();
    }
}

#[no_mangle]
pub unsafe fn set_jit_config(index: u32, value: u32) {
    match index {
        0 => JIT_DISABLED = value != 0,
        1 => MAX_PAGES = value,
        2 => JIT_USE_LOOP_SAFETY = value != 0,
        3 => MAX_EXTRA_BASIC_BLOCKS = value,
        _ => dbg_assert!(false),
    }
}

#[no_mangle]
pub unsafe fn get_jit_config(index: u32) -> u32 {
    match index {
        0 => JIT_DISABLED as u32,
        1 => MAX_PAGES as u32,
        2 => JIT_USE_LOOP_SAFETY as u32,
        3 => MAX_EXTRA_BASIC_BLOCKS as u32,
        _ => 0,
    }
}
