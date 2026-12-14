#![allow(dead_code)]
#![allow(static_mut_refs)]

use crate::cpu::x86_64::CPU64;
use crate::paging::mmu64::{
    TLB64, TLB64_GEN_MASK, TLB64_GEN_SHIFT, TLB64_GLOBAL, TLB64_MASK, TLB64_NONGLOBAL_GEN,
    TLB64_NOT_CODE, TLB64_NOT_MMIO, TLB64_USER_OK, TLB64_VALID, TLB64_WRITE_OK,
};
use crate::wasmgen::wasm_builder::{WasmBuilder, WasmLocalI64};

pub const OPSIZE_64: i32 = 64;

/// Lazy register allocator for x86-64 `RAX..R15` (`i64` locals).
/// Only allocates Wasm `i64` locals for registers actually referenced in the compiled module.
/// Contexto de compilacion para las salidas por fallo de pagina en los accesos a memoria.
static mut CUR_REGS: *const LazyRegLocals64 = std::ptr::null();
static mut CUR_INSTR_RIP: u64 = 0;

/// Tras un acceso lento: si JIT64_FAULT, guarda todos los registros cacheados, deja RIP en
/// la instruccion actual (sin completar) y sale del bloque.
unsafe fn emit_fault_exit(builder: &mut WasmBuilder) {
    let fault_addr = (&raw const crate::cpu::x86_64::JIT64_FAULT) as u32;
    builder.load_fixed_i32(fault_addr);
    builder.if_void();
    if !CUR_REGS.is_null() {
        (*CUR_REGS).emit_store_all(builder);
    }
    builder.const_i32((&CPU64.rip as *const u64) as i32);
    builder.const_i64(CUR_INSTR_RIP as i64);
    builder.store_aligned_i64(0);
    builder.return_();
    builder.block_end();
}

pub struct LazyRegLocals64 {
    locals: [Option<WasmLocalI64>; 16],
    dirty: [bool; 16],
}

impl LazyRegLocals64 {
    pub fn new() -> Self {
        Self {
            locals: Default::default(),
            dirty: [false; 16],
        }
    }

    #[inline(always)]
    pub unsafe fn reg_mem_addr(idx: u32) -> u32 {
        (&CPU64.reg64[(idx & 0xF) as usize] as *const u64) as u32
    }

    pub unsafe fn get(&mut self, builder: &mut WasmBuilder, idx: u32) -> WasmLocalI64 {
        let i = (idx & 0xF) as usize;
        if let Some(ref local) = self.locals[i] {
            return local.unsafe_clone();
        }
        builder.load_fixed_i64(Self::reg_mem_addr(idx));
        let local = builder.set_new_local_i64();
        let ret = local.unsafe_clone();
        self.locals[i] = Some(local);
        ret
    }

    /// Writes a 64-bit value from the top of the Wasm stack into `reg64[idx]`.
    pub unsafe fn set_i64(&mut self, builder: &mut WasmBuilder, idx: u32) {
        let i = (idx & 0xF) as usize;
        // Nota: el local pertenece a self.locals hasta flush_and_free; liberarlo aqui (como
        // se hacia antes) devolvia su indice al conjunto libre y el siguiente temporal lo
        // reutilizaba, mezclando el valor del registro con el temporal (p. ej. LEA rsi,[rcx+1]).
        if let Some(ref l) = self.locals[i] {
            let local = l.unsafe_clone();
            builder.set_local_i64(&local);
            std::mem::forget(local);
        }
        else {
            let l = builder.set_new_local_i64();
            self.locals[i] = Some(l);
        }
        self.dirty[i] = true;
    }

    /// Writes a 32-bit value from the top of the Wasm stack into `reg64[idx]`
    /// with automatic zero-extension to 64 bits.
    pub unsafe fn set_i32_zero_ext(&mut self, builder: &mut WasmBuilder, idx: u32) {
        builder.extend_unsigned_i32_to_i64();
        self.set_i64(builder, idx);
    }

    /// Guarda en memoria todos los registros cacheados (sin liberar los locales).
    pub unsafe fn emit_store_all(&self, builder: &mut WasmBuilder) {
        for i in 0..16 {
            if let Some(ref local) = self.locals[i] {
                builder.const_i32(Self::reg_mem_addr(i as u32) as i32);
                builder.get_local_i64(local);
                builder.store_aligned_i64(0);
            }
        }
    }

    pub unsafe fn flush_and_free(&mut self, builder: &mut WasmBuilder) {
        for i in 0..16 {
            if let Some(local) = self.locals[i].take() {
                if self.dirty[i] {
                    builder.const_i32(Self::reg_mem_addr(i as u32) as i32);
                    builder.get_local_i64(&local);
                    builder.store_aligned_i64(0);
                    self.dirty[i] = false;
                }
                builder.free_local_i64(local);
            }
        }
    }
}

/// Returns the linear memory address of `XMM0..XMM15` for `v128` SIMD loads/stores.
pub unsafe fn get_reg_xmm64_offset(r: u32) -> u32 {
    (&CPU64.reg_xmm[(r & 0xF) as usize] as *const crate::cpu::cpu::reg128) as u32
}

/// Emits 64-bit Zero Flag (`ZF`) check: `(res == 0)` -> `i32` (0 or 1).
pub fn gen_getzf_64(builder: &mut WasmBuilder, res: &WasmLocalI64) {
    builder.get_local_i64(res);
    builder.eqz_i64();
}

/// Emits 64-bit Sign Flag (`SF`) check: `((res >> 63) & 1)` -> `i32` (0 or 1).
pub fn gen_getsf_64(builder: &mut WasmBuilder, res: &WasmLocalI64) {
    builder.get_local_i64(res);
    builder.const_i64(63);
    builder.shr_u_i64();
    builder.wrap_i64_to_i32();
}

/// Emits 64-bit Carry Flag (`CF`) for `ADD`: `(res < op1)` unsigned -> `i32` (0 or 1).
pub fn gen_getcf_add_64(
    builder: &mut WasmBuilder,
    op1: &WasmLocalI64,
    res: &WasmLocalI64,
) {
    builder.get_local_i64(res);
    builder.get_local_i64(op1);
    builder.ltu_i64();
}

/// Emits 64-bit Carry Flag (`CF`) for `SUB`: `(op1 < op2)` unsigned -> `i32` (0 or 1).
pub fn gen_getcf_sub_64(
    builder: &mut WasmBuilder,
    op1: &WasmLocalI64,
    op2: &WasmLocalI64,
) {
    builder.get_local_i64(op1);
    builder.get_local_i64(op2);
    builder.ltu_i64();
}

/// Emits 64-bit Overflow Flag (`OF`) for `ADD`: `(((op1 ^ res) & (op2 ^ res)) >> 63)` -> `i32`.
pub fn gen_getof_add_64(
    builder: &mut WasmBuilder,
    op1: &WasmLocalI64,
    op2: &WasmLocalI64,
    res: &WasmLocalI64,
) {
    builder.get_local_i64(op1);
    builder.get_local_i64(res);
    builder.xor_i64();
    builder.get_local_i64(op2);
    builder.get_local_i64(res);
    builder.xor_i64();
    builder.and_i64();
    builder.const_i64(63);
    builder.shr_u_i64();
    builder.wrap_i64_to_i32();
}

/// Emits 64-bit Overflow Flag (`OF`) for `SUB`: `(((op1 ^ op2) & (op1 ^ res)) >> 63)` -> `i32`.
pub fn gen_getof_sub_64(
    builder: &mut WasmBuilder,
    op1: &WasmLocalI64,
    op2: &WasmLocalI64,
    res: &WasmLocalI64,
) {
    builder.get_local_i64(op1);
    builder.get_local_i64(op2);
    builder.xor_i64();
    builder.get_local_i64(op1);
    builder.get_local_i64(res);
    builder.xor_i64();
    builder.and_i64();
    builder.const_i64(63);
    builder.shr_u_i64();
    builder.wrap_i64_to_i32();
}

/// Emits the inline `TLB64` hash index calculation onto the Wasm stack (`i32`):
/// `((vaddr >> 12) ^ (vaddr >> 29)) & TLB64_MASK`.
fn emit_tlb64_index(builder: &mut WasmBuilder, vaddr_local: &WasmLocalI64) {
    builder.get_local_i64(vaddr_local);
    builder.const_i64(12);
    builder.shr_u_i64();
    builder.get_local_i64(vaddr_local);
    builder.const_i64(29);
    builder.shr_u_i64();
    builder.xor_i64();
    builder.wrap_i64_to_i32();
    builder.const_i32(TLB64_MASK as i32);
    builder.and_i32();
}

/// Emits inline `TLB64` tag, permission, generation/global, and 4KB page-boundary check (`i32` 0/1).
unsafe fn emit_tlb64_fast_check(
    builder: &mut WasmBuilder,
    entry_ptr_local: &crate::wasmgen::wasm_builder::WasmLocal,
    vaddr_local: &WasmLocalI64,
    tlb_base: u32,
    required_perms: u64,
) {
    let gen_addr = (&TLB64_NONGLOBAL_GEN as *const u64) as u32;

    // Load entry.tag_and_perms
    builder.get_local(entry_ptr_local);
    builder.load_aligned_i64(tlb_base);
    let tag_local = builder.tee_new_local_i64();

    // Base match: (tag & (!0xFFF | required_perms)) == (vaddr & !0xFFF) | required_perms
    builder.const_i64((!0xFFF_u64 | required_perms) as i64);
    builder.and_i64();
    builder.get_local_i64(vaddr_local);
    builder.const_i64(!0xFFF_i64);
    builder.and_i64();
    builder.const_i64(required_perms as i64);
    builder.or_i64();
    builder.eq_i64();

    // Generation or global check: (tag & TLB64_GLOBAL) != 0 || ((tag & TLB64_GEN_MASK) >> TLB64_GEN_SHIFT) == TLB64_NONGLOBAL_GEN
    builder.get_local_i64(&tag_local);
    builder.const_i64(TLB64_GLOBAL as i64);
    builder.and_i64();
    builder.const_i64(0);
    builder.ne_i64();

    builder.get_local_i64(&tag_local);
    builder.const_i64(TLB64_GEN_MASK as i64);
    builder.and_i64();
    builder.const_i64(TLB64_GEN_SHIFT as i64);
    builder.shr_u_i64();
    builder.load_fixed_i64(gen_addr);
    builder.eq_i64();
    builder.or_i32();
    builder.and_i32();

    // Page-boundary check: (vaddr & 0xFFF) <= 4096 - 8
    builder.get_local_i64(vaddr_local);
    builder.wrap_i64_to_i32();
    builder.const_i32(0xFFF);
    builder.and_i32();
    builder.const_i32(0x1000 - 8);
    builder.leu_i32();
    builder.and_i32();

    builder.free_local_i64(tag_local);
}

/// Emits an inline 64-bit memory read via `TLB64` fast-path with slow-path trampoline fallback.
/// Leaves the loaded `i64` on the Wasm stack.
pub unsafe fn gen_safe_read64_tlb(
    builder: &mut WasmBuilder,
    vaddr_local: &WasmLocalI64,
    cpl3: bool,
) {
    let required_perms = TLB64_VALID | TLB64_NOT_MMIO | if cpl3 { TLB64_USER_OK } else { 0 };
    let tlb_base = (&TLB64[0] as *const _) as u32;

    emit_tlb64_index(builder, vaddr_local);
    builder.const_i32(4); // * 16 bytes per TlbEntry64
    builder.shl_i32();
    let entry_ptr_local = builder.set_new_local();

    emit_tlb64_fast_check(builder, &entry_ptr_local, vaddr_local, tlb_base, required_perms);

    builder.if_i64();
    // Fast-path: load mem8_page_addr (offset 12 in TlbEntry64) + (vaddr & 0xFFF)
    builder.get_local(&entry_ptr_local);
    builder.load_aligned_i32(tlb_base + 12);
    builder.get_local_i64(vaddr_local);
    builder.wrap_i64_to_i32();
    builder.const_i32(0xFFF);
    builder.and_i32();
    builder.add_i32();
    builder.load_unaligned_i64(0);
    builder.else_();
    // Slow-path trampoline
    builder.get_local_i64(vaddr_local);
    builder.const_i32(if cpl3 { 1 } else { 0 });
    builder.call_fn2_i64_i32_ret_i64("safe_read64_tlb_slow_jit");
    builder.block_end();
    {
        // el valor leido queda en la pila: guardarlo, comprobar fallo y volver a ponerlo
        let v = builder.set_new_local_i64();
        emit_fault_exit(builder);
        builder.get_local_i64(&v);
        builder.free_local_i64(v);
    }

    builder.free_local(entry_ptr_local);
}

/// Emits an inline 64-bit memory write via `TLB64` fast-path with slow-path trampoline fallback.
pub unsafe fn gen_safe_write64_tlb(
    builder: &mut WasmBuilder,
    vaddr_local: &WasmLocalI64,
    value_local: &WasmLocalI64,
    cpl3: bool,
) {
    let required_perms =
        TLB64_VALID | TLB64_WRITE_OK | TLB64_NOT_MMIO | TLB64_NOT_CODE | if cpl3 {
            TLB64_USER_OK
        }
        else {
            0
        };
    let tlb_base = (&TLB64[0] as *const _) as u32;

    emit_tlb64_index(builder, vaddr_local);
    builder.const_i32(4);
    builder.shl_i32();
    let entry_ptr_local = builder.set_new_local();

    emit_tlb64_fast_check(builder, &entry_ptr_local, vaddr_local, tlb_base, required_perms);

    builder.if_void();
    builder.get_local(&entry_ptr_local);
    builder.load_aligned_i32(tlb_base + 12);
    builder.get_local_i64(vaddr_local);
    builder.wrap_i64_to_i32();
    builder.const_i32(0xFFF);
    builder.and_i32();
    builder.add_i32();
    builder.get_local_i64(value_local);
    builder.store_unaligned_i64(0);
    builder.else_();
    builder.const_i32(if cpl3 { 1 } else { 0 });
    builder.get_local_i64(vaddr_local);
    builder.get_local_i64(value_local);
    builder.const_i32(0);
    builder.call_fn4_i32_i64_i64_i32_ret("safe_write64_tlb_slow_jit");
    builder.drop_();
    builder.block_end();
    emit_fault_exit(builder);

    builder.free_local(entry_ptr_local);
}

unsafe fn gen_mem64_ea(
    builder: &mut WasmBuilder,
    regs: &mut LazyRegLocals64,
    page_base: u32,
    off: &mut u32,
    rex: &crate::cpu::x86_64::RexPrefix,
    modrm: u8,
    cur_rip: u64,
    page_off: u32,
) -> Option<WasmLocalI64> {
    use crate::cpu::memory;
    let md = modrm >> 6;
    let rm_low = modrm & 7;
    if md == 3 {
        return None;
    }

    if md == 0 && rm_low == 5 {
        // RIP-relative: [next_rip + disp32]
        if *off + 4 > 0x1000 {
            return None;
        }
        let disp = memory::read32s(page_base | *off) as i64;
        *off += 4;
        let next_rip = cur_rip.wrapping_add((*off).wrapping_sub(page_off) as u64);
        builder.const_i64(next_rip.wrapping_add(disp as u64) as i64);
        return Some(builder.set_new_local_i64());
    }

    if rm_low == 4 {
        // SIB byte
        if *off + 1 > 0x1000 {
            return None;
        }
        let sib = memory::read8(page_base | *off) as u8;
        *off += 1;
        let scale = (sib >> 6) & 3;
        let idx_low = (sib >> 3) & 7;
        let base_low = sib & 7;
        let has_base = !(md == 0 && base_low == 5);
        let has_index = !(idx_low == 4 && !rex.x);

        let disp: i64 = match md {
            1 => {
                if *off + 1 > 0x1000 { return None; }
                let d = (memory::read8(page_base | *off) as i8) as i64;
                *off += 1;
                d
            },
            2 | 0 if !has_base || md == 2 => {
                if *off + 4 > 0x1000 { return None; }
                let d = memory::read32s(page_base | *off) as i64;
                *off += 4;
                d
            },
            _ => 0,
        };

        if has_base {
            let base = rex.extend_rm(base_low as u32);
            let base_loc = regs.get(builder, base);
            builder.get_local_i64(&base_loc);
        }
        else {
            builder.const_i64(0);
        }
        if has_index {
            let idx = rex.extend_index(idx_low as u32);
            let idx_loc = regs.get(builder, idx);
            builder.get_local_i64(&idx_loc);
            if scale != 0 {
                builder.const_i64(scale as i64);
                builder.shl_i64();
            }
            builder.add_i64();
        }
        if disp != 0 {
            builder.const_i64(disp);
            builder.add_i64();
        }
        return Some(builder.set_new_local_i64());
    }

    let disp: i64 = match md {
        1 => {
            if *off + 1 > 0x1000 { return None; }
            let d = (memory::read8(page_base | *off) as i8) as i64;
            *off += 1;
            d
        },
        2 => {
            if *off + 4 > 0x1000 { return None; }
            let d = memory::read32s(page_base | *off) as i64;
            *off += 4;
            d
        },
        _ => 0,
    };
    let base = rex.extend_rm(rm_low as u32);
    let base_loc = regs.get(builder, base);
    builder.get_local_i64(&base_loc);
    if disp != 0 {
        builder.const_i64(disp);
        builder.add_i64();
    }
    Some(builder.set_new_local_i64())
}

/// Compiles a straight-line 64-bit basic block starting at `(phys_addr, rip)` into
/// `builder`, returning the number of x86-64 instructions compiled (0 if the first
/// instruction is not supported by the fast 64-bit JIT emitter).
pub unsafe fn compile_block64(builder: &mut WasmBuilder, phys_addr: u32, rip: u64) -> u32 {
    use crate::cpu::global_pointers::instruction_counter;
    use crate::cpu::memory;
    use crate::cpu::x86_64::RexPrefix;

    let mut page_off = phys_addr & 0xFFF;
    let page_base = phys_addr & !0xFFF;
    let mut cur_rip = rip;
    let mut count = 0u32;
    let mut rip_already_written = false;
    let cpl3 = *crate::cpu::global_pointers::cpl == 3;
    let mut regs = LazyRegLocals64::new();
    CUR_REGS = &regs as *const LazyRegLocals64;

    builder.reset();

    while count < 64 && page_off < 0xFF0 {
        CUR_INSTR_RIP = cur_rip;
        let mut off = page_off;
        let mut b0 = memory::read8(page_base | off) as u8;
        let mut has_66 = false;
        let mut has_f2 = false;
        let mut has_f3 = false;
        if b0 == 0x66 || b0 == 0xF2 || b0 == 0xF3 {
            has_66 = b0 == 0x66;
            has_f2 = b0 == 0xF2;
            has_f3 = b0 == 0xF3;
            off += 1;
            if off >= 0x1000 {
                break;
            }
            b0 = memory::read8(page_base | off) as u8;
        }
        let (rex, op) = if (0x40..=0x4F).contains(&b0) {
            off += 1;
            (
                RexPrefix::decode(b0).unwrap_or(RexPrefix::NONE),
                memory::read8(page_base | off) as u8,
            )
        }
        else {
            (RexPrefix::NONE, b0)
        };
        off += 1;

        // Prefijos 66/F2/F3: el emisor solo los entiende en ciertos opcodes. En el resto
        // (p. ej. "66 81 /4 imm16") se calculaba mal la longitud o la semantica (16 bits),
        // dejando RIP a mitad de instruccion. Esos casos se dejan al interprete.
        if has_66 || has_f2 || has_f3 {
            let op2 = if op == 0x0F && off < 0x1000 { memory::read8(page_base | off) as u8 } else { 0 };
            let ok = if has_66 {
                op == 0x0F && matches!(op2, 0x10 | 0x11 | 0x28 | 0x29 | 0x57 | 0x6F | 0x7F | 0xEF)
            }
            else if op == 0x0F {
                matches!(op2, 0x10 | 0x11 | 0x58 | 0x59 | 0x5C | 0x5E | 0x6F | 0x7F | 0xB8 | 0xBC | 0xBD)
                    && !(has_f2 && matches!(op2, 0x6F | 0x7F | 0xB8 | 0xBC | 0xBD))
            }
            else {
                matches!(op, 0xC3 | 0x90 | 0xA5 | 0xAB)
            };
            if !ok {
                break;
            }
        }

        // Depuracion: grupos de instrucciones que el JIT64 no debe compilar (bitmask)
        if crate::jit::JIT64_DISABLE_MASK != 0 {
            let op2 = if op == 0x0F && off < 0x1000 { memory::read8(page_base | off) as u8 } else { 0 };
            let group = match op {
                0x0F if matches!(op2, 0x10 | 0x11) => 8,
                0x0F if matches!(op2, 0x28 | 0x29) => 9,
                0x0F if matches!(op2, 0x6F | 0x7F) => 10,
                0x0F if matches!(op2, 0x57 | 0xEF | 0x58 | 0x59 | 0x5C | 0x5E) => 11,
                0x0F => 1,
                0x50..=0x5F | 0xE8 | 0xC3 => 2,
                0xA5 | 0xAB => 3,
                0x89 | 0x8B | 0x8D => 4,
                0x03 | 0x0B | 0x23 | 0x2B | 0x33 | 0x3B => 5,
                0x70..=0x7F | 0x90 | 0xB8..=0xBF | 0x63 => 7,
                _ => 6,
            };
            if crate::jit::JIT64_DISABLE_MASK & (1 << group) != 0 {
                break;
            }
        }

        match op {
            0x90 if !rex.b => {
                // NOP
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0xB8..=0xBF => {
                // MOV r64, imm64 (rex.w) or MOV r32, imm32 (!rex.w, zero-extended)
                let reg = rex.extend_rm((op - 0xB8) as u32);
                if rex.w {
                    if off + 8 > 0x1000 {
                        break;
                    }
                    let imm = memory::read64s(page_base | off);
                    off += 8;
                    builder.const_i64(imm);
                    regs.set_i64(builder, reg);
                }
                else {
                    if off + 4 > 0x1000 {
                        break;
                    }
                    let imm = memory::read32s(page_base | off) as u32 as u64 as i64;
                    off += 4;
                    builder.const_i64(imm);
                    regs.set_i64(builder, reg);
                }
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0x50..=0x57 => {
                // PUSH r64
                let reg = rex.extend_rm((op - 0x50) as u32);
                let rsp_loc = regs.get(builder, 4);
                let val_loc = regs.get(builder, reg);
                builder.get_local_i64(&rsp_loc);
                builder.const_i64(8);
                builder.sub_i64();
                let new_rsp = builder.set_new_local_i64();
                gen_safe_write64_tlb(builder, &new_rsp, &val_loc, cpl3);
                builder.get_local_i64(&new_rsp);
                regs.set_i64(builder, 4);
                builder.free_local_i64(new_rsp);
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0x58..=0x5F => {
                // POP r64
                let reg = rex.extend_rm((op - 0x58) as u32);
                let rsp_loc = regs.get(builder, 4);
                gen_safe_read64_tlb(builder, &rsp_loc, cpl3);
                let val_loc = builder.set_new_local_i64();
                builder.get_local_i64(&rsp_loc);
                builder.const_i64(8);
                builder.add_i64();
                regs.set_i64(builder, 4);
                if reg != 4 {
                    builder.get_local_i64(&val_loc);
                    regs.set_i64(builder, reg);
                }
                else {
                    builder.get_local_i64(&val_loc);
                    regs.set_i64(builder, 4);
                }
                builder.free_local_i64(val_loc);
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0x89 | 0x8B => {
                // MOV r64/32, r64/32 (reg-reg) or MOV r64, [base+disp] / [base+disp], r64 (rex.w)
                let modrm = memory::read8(page_base | off) as u8;
                let md = modrm >> 6;
                let rm_low = modrm & 7;
                if md == 3 {
                    off += 1;
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let rm = rex.extend_rm(rm_low as u32);
                    let (dst, src) = if op == 0x8B { (reg, rm) } else { (rm, reg) };
                    let src_loc = regs.get(builder, src);
                    builder.get_local_i64(&src_loc);
                    if !rex.w {
                        builder.const_i64(0xFFFF_FFFF);
                        builder.and_i64();
                    }
                    regs.set_i64(builder, dst);
                }
                else if rex.w {
                    off += 1;
                    let Some(addr_loc) = gen_mem64_ea(
                        builder, &mut regs, page_base, &mut off, &rex, modrm, cur_rip, page_off,
                    ) else {
                        break;
                    };
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    if op == 0x8B {
                        gen_safe_read64_tlb(builder, &addr_loc, cpl3);
                        regs.set_i64(builder, reg);
                    }
                    else {
                        let val_loc = regs.get(builder, reg);
                        gen_safe_write64_tlb(builder, &addr_loc, &val_loc, cpl3);
                    }
                    builder.free_local_i64(addr_loc);
                }
                else {
                    break;
                }
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0x8D if rex.w => {
                // LEA r64, [mem] (including SIB & RIP-relative)
                let modrm = memory::read8(page_base | off) as u8;
                if (modrm >> 6) == 3 {
                    break;
                }
                off += 1;
                let Some(addr_loc) = gen_mem64_ea(
                    builder, &mut regs, page_base, &mut off, &rex, modrm, cur_rip, page_off,
                ) else {
                    break;
                };
                let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                builder.get_local_i64(&addr_loc);
                regs.set_i64(builder, dst);
                builder.free_local_i64(addr_loc);
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0x03 | 0x0B | 0x23 | 0x2B | 0x33 | 0x3B if rex.w => {
                // ADD(03), OR(0B), AND(23), SUB(2B), XOR(33), CMP(3B) r64, [mem]
                let modrm = memory::read8(page_base | off) as u8;
                if (modrm >> 6) == 3 {
                    break;
                }
                off += 1;
                let Some(addr_loc) = gen_mem64_ea(
                    builder, &mut regs, page_base, &mut off, &rex, modrm, cur_rip, page_off,
                ) else {
                    break;
                };
                let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                let dst_loc = regs.get(builder, dst);
                gen_safe_read64_tlb(builder, &addr_loc, cpl3);
                let src_loc = builder.set_new_local_i64();
                builder.free_local_i64(addr_loc);
                let op_kind: i32 = match op {
                    0x03 => 1,
                    0x2B | 0x3B => 2,
                    _ => 3,
                };
                builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                builder.get_local_i64(&dst_loc);
                builder.store_aligned_i64(0);
                builder.const_i32((&CPU64.lazy_flags.op2 as *const u64) as i32);
                builder.get_local_i64(&src_loc);
                builder.store_aligned_i64(0);
                builder.get_local_i64(&dst_loc);
                builder.get_local_i64(&src_loc);
                match op {
                    0x03 => builder.add_i64(),
                    0x0B => builder.or_i64(),
                    0x23 => builder.and_i64(),
                    0x2B | 0x3B => builder.sub_i64(),
                    _ => builder.xor_i64(),
                }
                let res_loc = builder.set_new_local_i64();
                builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                builder.get_local_i64(&res_loc);
                builder.store_aligned_i64(0);
                builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                builder.const_i32(op_kind);
                builder.store_aligned_i32(0);
                builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                builder.const_i32(64);
                builder.store_aligned_i32(0);
                if op != 0x3B {
                    builder.get_local_i64(&res_loc);
                    regs.set_i64(builder, dst);
                }
                builder.free_local_i64(res_loc);
                builder.free_local_i64(src_loc);
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0xA5 | 0xAB if rex.w && has_f3 => {
                // REP MOVSQ (A5) / REP STOSQ (AB) fast-path when DF == 0
                let rcx_loc = regs.get(builder, 1);
                let rdi_loc = regs.get(builder, 7);
                let rsi_loc = if op == 0xA5 { Some(regs.get(builder, 6)) } else { None };
                let rax_loc = if op == 0xAB { Some(regs.get(builder, 0)) } else { None };
                builder.load_fixed_i64((&CPU64.rflags as *const u64) as u32);
                builder.const_i64(1 << 10);
                builder.and_i64();
                builder.eqz_i64();
                builder.if_void();
                let loop_lbl = builder.loop_void();
                builder.get_local_i64(&rcx_loc);
                builder.eqz_i64();
                builder.eqz_i32();
                builder.if_void();
                if let Some(ref rsi_l) = rsi_loc {
                    gen_safe_read64_tlb(builder, rsi_l, cpl3);
                    let tmp_v = builder.set_new_local_i64();
                    gen_safe_write64_tlb(builder, &rdi_loc, &tmp_v, cpl3);
                    builder.free_local_i64(tmp_v);
                    builder.get_local_i64(rsi_l);
                    builder.const_i64(8);
                    builder.add_i64();
                    builder.set_local_i64(rsi_l);
                }
                else if let Some(ref rax_l) = rax_loc {
                    gen_safe_write64_tlb(builder, &rdi_loc, rax_l, cpl3);
                }
                builder.get_local_i64(&rdi_loc);
                builder.const_i64(8);
                builder.add_i64();
                builder.set_local_i64(&rdi_loc);
                builder.get_local_i64(&rcx_loc);
                builder.const_i64(1);
                builder.sub_i64();
                builder.set_local_i64(&rcx_loc);
                builder.br(loop_lbl);
                builder.block_end();
                builder.block_end();
                builder.get_local_i64(&rcx_loc);
                regs.set_i64(builder, 1);
                builder.get_local_i64(&rdi_loc);
                regs.set_i64(builder, 7);
                if let Some(rsi_l) = rsi_loc {
                    builder.get_local_i64(&rsi_l);
                    regs.set_i64(builder, 6);
                }
                builder.else_();
                // DF != 0: fall back at next instruction boundary if needed (no-op exit)
                builder.block_end();
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0x01 | 0x09 | 0x21 | 0x29 | 0x31 | 0x39 => {
                // ADD(01), OR(09), AND(21), SUB(29), XOR(31), CMP(39) r64/32, r64/32 with lazy_flags
                let modrm = memory::read8(page_base | off) as u8;
                if (modrm >> 6) != 3 {
                    break;
                }
                off += 1;
                let src = rex.extend_reg(((modrm >> 3) & 7) as u32);
                let dst = rex.extend_rm((modrm & 7) as u32);
                let dst_loc = regs.get(builder, dst);
                let src_loc = regs.get(builder, src);
                let op_kind: i32 = match op {
                    0x01 => 1, // Add
                    0x29 | 0x39 => 2, // Sub
                    _ => 3, // Logic
                };
                if rex.w {
                    builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                    builder.get_local_i64(&dst_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op2 as *const u64) as i32);
                    builder.get_local_i64(&src_loc);
                    builder.store_aligned_i64(0);
                    builder.get_local_i64(&dst_loc);
                    builder.get_local_i64(&src_loc);
                    match op {
                        0x01 => builder.add_i64(),
                        0x09 => builder.or_i64(),
                        0x21 => builder.and_i64(),
                        0x29 | 0x39 => builder.sub_i64(),
                        _ => builder.xor_i64(),
                    }
                    let res_loc = builder.set_new_local_i64();
                    builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                    builder.get_local_i64(&res_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                    builder.const_i32(op_kind);
                    builder.store_aligned_i32(0);
                    builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                    builder.const_i32(64);
                    builder.store_aligned_i32(0);
                    if op != 0x39 {
                        builder.get_local_i64(&res_loc);
                        regs.set_i64(builder, dst);
                    }
                    builder.free_local_i64(res_loc);
                }
                else {
                    builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                    builder.get_local_i64(&dst_loc);
                    builder.const_i64(0xFFFF_FFFF);
                    builder.and_i64();
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op2 as *const u64) as i32);
                    builder.get_local_i64(&src_loc);
                    builder.const_i64(0xFFFF_FFFF);
                    builder.and_i64();
                    builder.store_aligned_i64(0);
                    builder.get_local_i64(&dst_loc);
                    builder.get_local_i64(&src_loc);
                    match op {
                        0x01 => builder.add_i64(),
                        0x09 => builder.or_i64(),
                        0x21 => builder.and_i64(),
                        0x29 | 0x39 => builder.sub_i64(),
                        _ => builder.xor_i64(),
                    }
                    builder.const_i64(0xFFFF_FFFF);
                    builder.and_i64();
                    let res_loc = builder.set_new_local_i64();
                    builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                    builder.get_local_i64(&res_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                    builder.const_i32(op_kind);
                    builder.store_aligned_i32(0);
                    builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                    builder.const_i32(32);
                    builder.store_aligned_i32(0);
                    if op != 0x39 {
                        builder.get_local_i64(&res_loc);
                        regs.set_i64(builder, dst);
                    }
                    builder.free_local_i64(res_loc);
                }
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0xFF if rex.w => {
                // INC(0) / DEC(1) r64
                let modrm = memory::read8(page_base | off) as u8;
                let subop = (modrm >> 3) & 7;
                if (modrm >> 6) != 3 || subop > 1 {
                    break;
                }
                off += 1;
                let dst = rex.extend_rm((modrm & 7) as u32);
                let dst_loc = regs.get(builder, dst);
                // INC/DEC conservan CF: guardarlo antes de sobrescribir los flags perezosos
                builder.call_fn0("jit64_save_cf");
                builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                builder.get_local_i64(&dst_loc);
                builder.store_aligned_i64(0);
                builder.const_i32((&CPU64.lazy_flags.op2 as *const u64) as i32);
                builder.const_i64(1);
                builder.store_aligned_i64(0);
                builder.get_local_i64(&dst_loc);
                builder.const_i64(1);
                if subop == 0 {
                    builder.add_i64();
                }
                else {
                    builder.sub_i64();
                }
                let res_loc = builder.set_new_local_i64();
                builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                builder.get_local_i64(&res_loc);
                builder.store_aligned_i64(0);
                builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                builder.const_i32(if subop == 0 { 4 } else { 5 });
                builder.store_aligned_i32(0);
                builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                builder.const_i32(64);
                builder.store_aligned_i32(0);
                builder.get_local_i64(&res_loc);
                regs.set_i64(builder, dst);
                builder.free_local_i64(res_loc);
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0x63 if rex.w => {
                // MOVSXD r64, r32 (reg-reg)
                let modrm = memory::read8(page_base | off) as u8;
                if (modrm >> 6) != 3 {
                    break;
                }
                off += 1;
                let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                let src = rex.extend_rm((modrm & 7) as u32);
                let src_loc = regs.get(builder, src);
                builder.get_local_i64(&src_loc);
                builder.wrap_i64_to_i32();
                builder.extend_signed_i32_to_i64();
                regs.set_i64(builder, dst);
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0x81 | 0x83 => {
                // ADD(0), OR(1), AND(4), SUB(5), XOR(6), CMP(7) r64/32, imm32s/imm8s
                let modrm = memory::read8(page_base | off) as u8;
                let subop = (modrm >> 3) & 7;
                if (modrm >> 6) != 3 || subop == 2 || subop == 3 {
                    break;
                }
                off += 1;
                let imm: i64 = if op == 0x83 {
                    let v = (memory::read8(page_base | off) as i8) as i64;
                    off += 1;
                    v
                }
                else {
                    if off + 4 > 0x1000 {
                        break;
                    }
                    let v = memory::read32s(page_base | off) as i64;
                    off += 4;
                    v
                };
                let dst = rex.extend_rm((modrm & 7) as u32);
                let dst_loc = regs.get(builder, dst);
                let op_kind: i32 = match subop {
                    0 => 1, // Add
                    5 | 7 => 2, // Sub
                    _ => 3, // Logic
                };
                if rex.w {
                    builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                    builder.get_local_i64(&dst_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op2 as *const u64) as i32);
                    builder.const_i64(imm);
                    builder.store_aligned_i64(0);
                    builder.get_local_i64(&dst_loc);
                    builder.const_i64(imm);
                    match subop {
                        0 => builder.add_i64(),
                        1 => builder.or_i64(),
                        4 => builder.and_i64(),
                        5 | 7 => builder.sub_i64(),
                        _ => builder.xor_i64(),
                    }
                    let res_loc = builder.set_new_local_i64();
                    builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                    builder.get_local_i64(&res_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                    builder.const_i32(op_kind);
                    builder.store_aligned_i32(0);
                    builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                    builder.const_i32(64);
                    builder.store_aligned_i32(0);
                    if subop != 7 {
                        builder.get_local_i64(&res_loc);
                        regs.set_i64(builder, dst);
                    }
                    builder.free_local_i64(res_loc);
                }
                else {
                    let imm32 = (imm as u32) as u64 as i64;
                    builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                    builder.get_local_i64(&dst_loc);
                    builder.const_i64(0xFFFF_FFFF);
                    builder.and_i64();
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op2 as *const u64) as i32);
                    builder.const_i64(imm32);
                    builder.store_aligned_i64(0);
                    builder.get_local_i64(&dst_loc);
                    builder.const_i64(imm32);
                    match subop {
                        0 => builder.add_i64(),
                        1 => builder.or_i64(),
                        4 => builder.and_i64(),
                        5 | 7 => builder.sub_i64(),
                        _ => builder.xor_i64(),
                    }
                    builder.const_i64(0xFFFF_FFFF);
                    builder.and_i64();
                    let res_loc = builder.set_new_local_i64();
                    builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                    builder.get_local_i64(&res_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                    builder.const_i32(op_kind);
                    builder.store_aligned_i32(0);
                    builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                    builder.const_i32(32);
                    builder.store_aligned_i32(0);
                    if subop != 7 {
                        builder.get_local_i64(&res_loc);
                        regs.set_i64(builder, dst);
                    }
                    builder.free_local_i64(res_loc);
                }
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0x85 => {
                // TEST r64/32, r64/32
                let modrm = memory::read8(page_base | off) as u8;
                if (modrm >> 6) != 3 {
                    break;
                }
                off += 1;
                let src = rex.extend_reg(((modrm >> 3) & 7) as u32);
                let dst = rex.extend_rm((modrm & 7) as u32);
                let dst_loc = regs.get(builder, dst);
                let src_loc = regs.get(builder, src);
                builder.get_local_i64(&dst_loc);
                builder.get_local_i64(&src_loc);
                builder.and_i64();
                if !rex.w {
                    builder.const_i64(0xFFFF_FFFF);
                    builder.and_i64();
                }
                let res_loc = builder.set_new_local_i64();
                builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                builder.get_local_i64(&res_loc);
                builder.store_aligned_i64(0);
                builder.const_i32((&CPU64.lazy_flags.op2 as *const u64) as i32);
                builder.get_local_i64(&res_loc);
                builder.store_aligned_i64(0);
                builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                builder.get_local_i64(&res_loc);
                builder.store_aligned_i64(0);
                builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                builder.const_i32(3); // Logic
                builder.store_aligned_i32(0);
                builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                builder.const_i32(if rex.w { 64 } else { 32 });
                builder.store_aligned_i32(0);
                builder.free_local_i64(res_loc);
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0x91..=0x97 => {
                // XCHG r64/32, RAX
                let other = rex.extend_rm((op - 0x90) as u32);
                let rax_loc = regs.get(builder, 0);
                let other_loc = regs.get(builder, other);
                builder.get_local_i64(&other_loc);
                if !rex.w {
                    builder.const_i64(0xFFFF_FFFF);
                    builder.and_i64();
                }
                let tmp_loc = builder.set_new_local_i64();
                builder.get_local_i64(&rax_loc);
                if !rex.w {
                    builder.const_i64(0xFFFF_FFFF);
                    builder.and_i64();
                }
                regs.set_i64(builder, other);
                builder.get_local_i64(&tmp_loc);
                regs.set_i64(builder, 0);
                builder.free_local_i64(tmp_loc);
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0x87 => {
                // XCHG r64/32, r64/32 (mod=3)
                let modrm = memory::read8(page_base | off) as u8;
                if (modrm >> 6) != 3 {
                    break;
                }
                off += 1;
                let r1 = rex.extend_reg(((modrm >> 3) & 7) as u32);
                let r2 = rex.extend_rm((modrm & 7) as u32);
                if r1 != r2 {
                    let l1 = regs.get(builder, r1);
                    let l2 = regs.get(builder, r2);
                    builder.get_local_i64(&l2);
                    if !rex.w {
                        builder.const_i64(0xFFFF_FFFF);
                        builder.and_i64();
                    }
                    let tmp_loc = builder.set_new_local_i64();
                    builder.get_local_i64(&l1);
                    if !rex.w {
                        builder.const_i64(0xFFFF_FFFF);
                        builder.and_i64();
                    }
                    regs.set_i64(builder, r2);
                    builder.get_local_i64(&tmp_loc);
                    regs.set_i64(builder, r1);
                    builder.free_local_i64(tmp_loc);
                }
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0xF7 => {
                // NOT (/2), NEG (/3) r64/32 (mod=3)
                let modrm = memory::read8(page_base | off) as u8;
                let subop = (modrm >> 3) & 7;
                if (modrm >> 6) != 3 || (subop != 2 && subop != 3) {
                    break;
                }
                off += 1;
                let dst = rex.extend_rm((modrm & 7) as u32);
                let dst_loc = regs.get(builder, dst);
                if subop == 2 {
                    builder.get_local_i64(&dst_loc);
                    builder.const_i64(-1);
                    builder.xor_i64();
                    if !rex.w {
                        builder.const_i64(0xFFFF_FFFF);
                        builder.and_i64();
                    }
                    regs.set_i64(builder, dst);
                }
                else {
                    builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                    builder.const_i64(0);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op2 as *const u64) as i32);
                    builder.get_local_i64(&dst_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i64(0);
                    builder.get_local_i64(&dst_loc);
                    builder.sub_i64();
                    if !rex.w {
                        builder.const_i64(0xFFFF_FFFF);
                        builder.and_i64();
                    }
                    let res_loc = builder.set_new_local_i64();
                    builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                    builder.get_local_i64(&res_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                    builder.const_i32(2); // Sub
                    builder.store_aligned_i32(0);
                    builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                    builder.const_i32(if rex.w { 64 } else { 32 });
                    builder.store_aligned_i32(0);
                    builder.get_local_i64(&res_loc);
                    regs.set_i64(builder, dst);
                    builder.free_local_i64(res_loc);
                }
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0xD3 if rex.w => {
                // SHL(4) / SHR(5) / SAR(7) r64, CL
                let modrm = memory::read8(page_base | off) as u8;
                let subop = (modrm >> 3) & 7;
                if (modrm >> 6) != 3 || (subop != 4 && subop != 5 && subop != 7) {
                    break;
                }
                off += 1;
                let dst = rex.extend_rm((modrm & 7) as u32);
                let dst_loc = regs.get(builder, dst);
                let rcx_loc = regs.get(builder, 1);
                builder.get_local_i64(&rcx_loc);
                builder.const_i64(63);
                builder.and_i64();
                let cnt_loc = builder.set_new_local_i64();
                builder.get_local_i64(&cnt_loc);
                builder.wrap_i64_to_i32(); // la condicion de `if` en Wasm es i32
                builder.if_i64();
                builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                builder.get_local_i64(&dst_loc);
                builder.store_aligned_i64(0);
                builder.const_i32((&CPU64.lazy_flags.op2 as *const u64) as i32);
                builder.get_local_i64(&cnt_loc);
                builder.store_aligned_i64(0);
                builder.get_local_i64(&dst_loc);
                builder.get_local_i64(&cnt_loc);
                match subop {
                    4 => builder.shl_i64(),
                    5 => builder.shr_u_i64(),
                    _ => builder.shr_s_i64(),
                }
                let res_loc = builder.set_new_local_i64();
                builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                builder.get_local_i64(&res_loc);
                builder.store_aligned_i64(0);
                builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                builder.const_i32(match subop { 4 => 6, 5 => 7, _ => 8 });
                builder.store_aligned_i32(0);
                builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                builder.const_i32(64);
                builder.store_aligned_i32(0);
                builder.get_local_i64(&res_loc);
                builder.free_local_i64(res_loc);
                builder.else_();
                builder.get_local_i64(&dst_loc);
                builder.block_end();
                regs.set_i64(builder, dst);
                builder.free_local_i64(cnt_loc);
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0xC1 if rex.w => {
                // SHL(4) / SHR(5) / SAR(7) r64, imm8
                let modrm = memory::read8(page_base | off) as u8;
                let subop = (modrm >> 3) & 7;
                if (modrm >> 6) != 3 || (subop != 4 && subop != 5 && subop != 7) {
                    break;
                }
                off += 1;
                let imm = (memory::read8(page_base | off) & 63) as i64;
                off += 1;
                if imm != 0 {
                    let dst = rex.extend_rm((modrm & 7) as u32);
                    let dst_loc = regs.get(builder, dst);
                    builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                    builder.get_local_i64(&dst_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op2 as *const u64) as i32);
                    builder.const_i64(imm);
                    builder.store_aligned_i64(0);
                    builder.get_local_i64(&dst_loc);
                    builder.const_i64(imm);
                    match subop {
                        4 => builder.shl_i64(),
                        5 => builder.shr_u_i64(),
                        _ => builder.shr_s_i64(),
                    }
                    let res_loc = builder.set_new_local_i64();
                    builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                    builder.get_local_i64(&res_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                    builder.const_i32(match subop { 4 => 6, 5 => 7, _ => 8 });
                    builder.store_aligned_i32(0);
                    builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                    builder.const_i32(64);
                    builder.store_aligned_i32(0);
                    builder.get_local_i64(&res_loc);
                    regs.set_i64(builder, dst);
                    builder.free_local_i64(res_loc);
                }
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
            0xC3 => {
                // RET (near64)
                let rsp_loc = regs.get(builder, 4);
                gen_safe_read64_tlb(builder, &rsp_loc, cpl3);
                let target_loc = builder.set_new_local_i64();
                builder.get_local_i64(&rsp_loc);
                builder.const_i64(8);
                builder.add_i64();
                regs.set_i64(builder, 4);
                let rip_addr = (&CPU64.rip as *const u64) as u32;
                builder.const_i32(rip_addr as i32);
                builder.get_local_i64(&target_loc);
                builder.store_aligned_i64(0);
                builder.free_local_i64(target_loc);
                rip_already_written = true;
                count += 1;
                break;
            },
            0xE8 => {
                // CALL rel32
                if off + 4 > 0x1000 {
                    break;
                }
                let disp = memory::read32s(page_base | off) as i64;
                off += 4;
                let next_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                let rsp_loc = regs.get(builder, 4);
                builder.get_local_i64(&rsp_loc);
                builder.const_i64(8);
                builder.sub_i64();
                let new_rsp = builder.set_new_local_i64();
                builder.const_i64(next_rip as i64);
                let ret_loc = builder.set_new_local_i64();
                gen_safe_write64_tlb(builder, &new_rsp, &ret_loc, cpl3);
                builder.get_local_i64(&new_rsp);
                regs.set_i64(builder, 4);
                builder.free_local_i64(new_rsp);
                builder.free_local_i64(ret_loc);
                cur_rip = next_rip.wrapping_add(disp as u64);
                count += 1;
                break;
            },
            0x70..=0x7F => {
                // Jcc rel8
                let disp = (memory::read8(page_base | off) as i8) as i64;
                off += 1;
                let next_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                let taken_rip = next_rip.wrapping_add(disp as u64);
                let rip_addr = (&CPU64.rip as *const u64) as u32;
                builder.const_i32(rip_addr as i32);
                builder.const_i32((op - 0x70) as i32);
                builder.call_fn1_ret("jit64_eval_cc");
                builder.if_i64();
                builder.const_i64(taken_rip as i64);
                builder.else_();
                builder.const_i64(next_rip as i64);
                builder.block_end();
                builder.store_aligned_i64(0);
                rip_already_written = true;
                count += 1;
                break;
            },
            0x0F => {
                let op2 = memory::read8(page_base | off) as u8;
                if (0x80..=0x8F).contains(&op2) {
                    off += 1;
                    if off + 4 > 0x1000 {
                        break;
                    }
                    let disp = memory::read32s(page_base | off) as i64;
                    off += 4;
                    let next_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    let taken_rip = next_rip.wrapping_add(disp as u64);
                    let rip_addr = (&CPU64.rip as *const u64) as u32;
                    builder.const_i32(rip_addr as i32);
                    builder.const_i32((op2 - 0x80) as i32);
                    builder.call_fn1_ret("jit64_eval_cc");
                    builder.if_i64();
                    builder.const_i64(taken_rip as i64);
                    builder.else_();
                    builder.const_i64(next_rip as i64);
                    builder.block_end();
                    builder.store_aligned_i64(0);
                    rip_already_written = true;
                    count += 1;
                    break;
                }
                else if (0x40..=0x4F).contains(&op2) {
                    // CMOVcc r64/32, r64/32 (mod=3)
                    off += 1;
                    let modrm = memory::read8(page_base | off) as u8;
                    if (modrm >> 6) != 3 {
                        break;
                    }
                    off += 1;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = rex.extend_rm((modrm & 7) as u32);
                    let dst_loc = regs.get(builder, dst);
                    let src_loc = regs.get(builder, src);
                    builder.const_i32((op2 - 0x40) as i32);
                    builder.call_fn1_ret("jit64_eval_cc");
                    builder.if_i64();
                    builder.get_local_i64(&src_loc);
                    builder.else_();
                    builder.get_local_i64(&dst_loc);
                    builder.block_end();
                    if !rex.w {
                        builder.const_i64(0xFFFF_FFFF);
                        builder.and_i64();
                    }
                    regs.set_i64(builder, dst);
                    cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    page_off = off;
                    count += 1;
                }
                else if (0x90..=0x9F).contains(&op2) {
                    // SETcc r8 (mod=3, low byte)
                    off += 1;
                    let modrm = memory::read8(page_base | off) as u8;
                    if (modrm >> 6) != 3 || (((modrm & 7) >= 4) && !rex.present) {
                        break;
                    }
                    off += 1;
                    let dst = rex.extend_rm((modrm & 7) as u32);
                    let dst_loc = regs.get(builder, dst);
                    builder.get_local_i64(&dst_loc);
                    builder.const_i64(!0xFFi64);
                    builder.and_i64();
                    builder.const_i32((op2 - 0x90) as i32);
                    builder.call_fn1_ret("jit64_eval_cc");
                    builder.extend_unsigned_i32_to_i64();
                    builder.or_i64();
                    regs.set_i64(builder, dst);
                    cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    page_off = off;
                    count += 1;
                }
                else if op2 == 0xAF {
                    // IMUL r64/32, r64/32 (mod=3)
                    off += 1;
                    let modrm = memory::read8(page_base | off) as u8;
                    if (modrm >> 6) != 3 {
                        break;
                    }
                    off += 1;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = rex.extend_rm((modrm & 7) as u32);
                    let dst_loc = regs.get(builder, dst);
                    let src_loc = regs.get(builder, src);
                    builder.get_local_i64(&dst_loc);
                    builder.get_local_i64(&src_loc);
                    builder.mul_i64();
                    if !rex.w {
                        builder.const_i64(0xFFFF_FFFF);
                        builder.and_i64();
                    }
                    regs.set_i64(builder, dst);
                    cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    page_off = off;
                    count += 1;
                }
                else if op2 == 0xB6 || op2 == 0xB7 {
                    // MOVZX r64/32, r8/16 (mod=3)
                    off += 1;
                    let modrm = memory::read8(page_base | off) as u8;
                    if (modrm >> 6) != 3 || (op2 == 0xB6 && ((modrm & 7) >= 4) && !rex.present) {
                        break;
                    }
                    off += 1;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = rex.extend_rm((modrm & 7) as u32);
                    let src_loc = regs.get(builder, src);
                    builder.get_local_i64(&src_loc);
                    builder.const_i64(if op2 == 0xB6 { 0xFF } else { 0xFFFF });
                    builder.and_i64();
                    regs.set_i64(builder, dst);
                    cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    page_off = off;
                    count += 1;
                }
                else if op2 == 0xBE || op2 == 0xBF {
                    // MOVSX r64/32, r8/16 (mod=3)
                    off += 1;
                    let modrm = memory::read8(page_base | off) as u8;
                    if (modrm >> 6) != 3 || (op2 == 0xBE && ((modrm & 7) >= 4) && !rex.present) {
                        break;
                    }
                    off += 1;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = rex.extend_rm((modrm & 7) as u32);
                    let src_loc = regs.get(builder, src);
                    let shift = if op2 == 0xBE { 56 } else { 48 };
                    builder.get_local_i64(&src_loc);
                    builder.const_i64(shift);
                    builder.shl_i64();
                    builder.const_i64(shift);
                    builder.shr_s_i64();
                    if !rex.w {
                        builder.const_i64(0xFFFF_FFFF);
                        builder.and_i64();
                    }
                    regs.set_i64(builder, dst);
                    cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    page_off = off;
                    count += 1;
                }
                else if op2 == 0x28 || op2 == 0x29 || op2 == 0x10 || op2 == 0x11 {
                    // (MOVDQA/MOVDQU 66/F3 0F 6F/7F desactivados en el JIT64: provocaban corrupcion en
                    // las pruebas diferenciales; los ejecuta el interprete)
                    // SSE/SSE2 reg-reg & reg-mem move: MOVAPS/UPS/APD/UPD/DQA/DQU/SD
                    off += 1;
                    let modrm = memory::read8(page_base | off) as u8;
                    let is_store = op2 == 0x29 || op2 == 0x11 || op2 == 0x7F;
                    // MOVSS (F3 0F 10/11) es de 4 bytes: no soportado aqui. MOVDQU (F3 0F 6F/7F)
                    // es de 16 bytes. Solo MOVSD (F2 0F 10/11) es escalar de 8 bytes.
                    if has_f3 && (op2 == 0x10 || op2 == 0x11) {
                        break;
                    }
                    let scalar8 = has_f2 && (op2 == 0x10 || op2 == 0x11);
                    if (modrm >> 6) == 3 {
                        off += 1;
                        let r1 = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                        let r2 = rex.extend_rm((modrm & 7) as u32) as usize;
                        let (dst, src) = if is_store { (r2, r1) } else { (r1, r2) };
                        let dst_addr = &CPU64.reg_xmm[dst] as *const _ as u32;
                        let src_addr = &CPU64.reg_xmm[src] as *const _ as u32;
                        builder.const_i32(dst_addr as i32);
                        builder.load_fixed_i64(src_addr);
                        builder.store_aligned_i64(0);
                        if !scalar8 {
                            builder.const_i32((dst_addr + 8) as i32);
                            builder.load_fixed_i64(src_addr + 8);
                            builder.store_aligned_i64(0);
                        }
                    }
                    else {
                        off += 1;
                        let Some(addr_loc) = gen_mem64_ea(
                            builder, &mut regs, page_base, &mut off, &rex, modrm, cur_rip, page_off,
                        ) else {
                            break;
                        };
                        let reg = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                        let xmm_addr = &CPU64.reg_xmm[reg] as *const _ as u32;
                        if is_store {
                            builder.load_fixed_i64(xmm_addr);
                            let v0 = builder.set_new_local_i64();
                            gen_safe_write64_tlb(builder, &addr_loc, &v0, cpl3);
                            builder.free_local_i64(v0);
                            if !scalar8 {
                                builder.get_local_i64(&addr_loc);
                                builder.const_i64(8);
                                builder.add_i64();
                                let addr_hi = builder.set_new_local_i64();
                                builder.load_fixed_i64(xmm_addr + 8);
                                let v1 = builder.set_new_local_i64();
                                gen_safe_write64_tlb(builder, &addr_hi, &v1, cpl3);
                                builder.free_local_i64(v1);
                                builder.free_local_i64(addr_hi);
                            }
                        }
                        else {
                            builder.const_i32(xmm_addr as i32);
                            gen_safe_read64_tlb(builder, &addr_loc, cpl3);
                            builder.store_aligned_i64(0);
                            if !scalar8 {
                                builder.get_local_i64(&addr_loc);
                                builder.const_i64(8);
                                builder.add_i64();
                                let addr_hi = builder.set_new_local_i64();
                                builder.const_i32((xmm_addr + 8) as i32);
                                gen_safe_read64_tlb(builder, &addr_hi, cpl3);
                                builder.store_aligned_i64(0);
                                builder.free_local_i64(addr_hi);
                            }
                            else {
                                // MOVSD xmm, m64 pone a cero la mitad alta
                                builder.const_i32((xmm_addr + 8) as i32);
                                builder.const_i64(0);
                                builder.store_aligned_i64(0);
                            }
                        }
                        builder.free_local_i64(addr_loc);
                    }
                    cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    page_off = off;
                    count += 1;
                }
                else if (has_f2 || has_f3) && (op2 == 0x58 || op2 == 0x59 || op2 == 0x5C || op2 == 0x5E) {
                    // ADDSD/SUBSD/MULSD/DIVSD (F2) and ADDSS/SUBSS/MULSS/DIVSS (F3) reg-reg
                    off += 1;
                    let modrm = memory::read8(page_base | off) as u8;
                    if (modrm >> 6) != 3 {
                        break;
                    }
                    off += 1;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let src = rex.extend_rm((modrm & 7) as u32) as usize;
                    let dst_addr = &CPU64.reg_xmm[dst] as *const _ as u32;
                    let src_addr = &CPU64.reg_xmm[src] as *const _ as u32;
                    if has_f2 {
                        builder.const_i32(dst_addr as i32);
                        builder.load_fixed_i64(dst_addr);
                        builder.reinterpret_i64_as_f64();
                        builder.load_fixed_i64(src_addr);
                        builder.reinterpret_i64_as_f64();
                        match op2 {
                            0x58 => builder.add_f64(),
                            0x59 => builder.mul_f64(),
                            0x5C => builder.sub_f64(),
                            _ => builder.div_f64(),
                        }
                        builder.reinterpret_f64_as_i64();
                        builder.store_aligned_i64(0);
                    }
                    else {
                        builder.const_i32(dst_addr as i32);
                        builder.load_fixed_i32(dst_addr);
                        builder.reinterpret_i32_as_f32();
                        builder.load_fixed_i32(src_addr);
                        builder.reinterpret_i32_as_f32();
                        match op2 {
                            0x58 => builder.add_f32(),
                            0x59 => builder.mul_f32(),
                            0x5C => builder.sub_f32(),
                            _ => builder.div_f32(),
                        }
                        builder.reinterpret_f32_as_i32();
                        builder.store_aligned_i32(0);
                    }
                    cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    page_off = off;
                    count += 1;
                }
                else if op2 == 0xB8 && has_f3 {
                    // POPCNT r64/32, r64/32 (mod=3)
                    off += 1;
                    let modrm = memory::read8(page_base | off) as u8;
                    if (modrm >> 6) != 3 {
                        break;
                    }
                    off += 1;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = rex.extend_rm((modrm & 7) as u32);
                    let src_loc = regs.get(builder, src);
                    builder.get_local_i64(&src_loc);
                    if !rex.w {
                        builder.const_i64(0xFFFF_FFFF);
                        builder.and_i64();
                    }
                    builder.popcnt_i64();
                    let res_loc = builder.set_new_local_i64();
                    builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                    builder.get_local_i64(&res_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                    builder.const_i32(3); // Logic
                    builder.store_aligned_i32(0);
                    builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                    builder.const_i32(if rex.w { 64 } else { 32 });
                    builder.store_aligned_i32(0);
                    builder.get_local_i64(&res_loc);
                    regs.set_i64(builder, dst);
                    builder.free_local_i64(res_loc);
                    cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    page_off = off;
                    count += 1;
                }
                else if op2 == 0xBC || op2 == 0xBD {
                    // BSF/TZCNT (BC) and BSR/LZCNT (BD) r64/32, r64/32 (mod=3)
                    off += 1;
                    let modrm = memory::read8(page_base | off) as u8;
                    if (modrm >> 6) != 3 {
                        break;
                    }
                    off += 1;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = rex.extend_rm((modrm & 7) as u32);
                    let src_loc = regs.get(builder, src);
                    builder.get_local_i64(&src_loc);
                    if !rex.w {
                        builder.const_i64(0xFFFF_FFFF);
                        builder.and_i64();
                    }
                    let val_loc = builder.set_new_local_i64();
                    if has_f3 {
                        if op2 == 0xBC {
                            // TZCNT
                            builder.get_local_i64(&val_loc);
                            if !rex.w {
                                builder.const_i64(0x1_0000_0000);
                                builder.or_i64();
                            }
                            builder.ctz_i64();
                        }
                        else {
                            // LZCNT
                            builder.get_local_i64(&val_loc);
                            if !rex.w {
                                builder.const_i64(32);
                                builder.shl_i64();
                                builder.const_i64(0xFFFF_FFFF);
                                builder.or_i64();
                            }
                            builder.clz_i64();
                        }
                        regs.set_i64(builder, dst);
                    }
                    else {
                        let dst_loc = regs.get(builder, dst);
                        builder.get_local_i64(&val_loc);
                        builder.eqz_i64();
                        builder.if_i64();
                        builder.get_local_i64(&dst_loc);
                        builder.else_();
                        if op2 == 0xBC {
                            builder.get_local_i64(&val_loc);
                            builder.ctz_i64();
                        }
                        else {
                            builder.const_i64(63);
                            builder.get_local_i64(&val_loc);
                            builder.clz_i64();
                            builder.sub_i64();
                        }
                        builder.block_end();
                        regs.set_i64(builder, dst);
                    }
                    builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
                    builder.get_local_i64(&val_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                    builder.const_i32(3);
                    builder.store_aligned_i32(0);
                    builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
                    builder.const_i32(if rex.w { 64 } else { 32 });
                    builder.store_aligned_i32(0);
                    builder.free_local_i64(val_loc);
                    cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    page_off = off;
                    count += 1;
                }
                else if op2 == 0xA3 || op2 == 0xAB || op2 == 0xB3 || op2 == 0xBB || op2 == 0xBA {
                    // BT/BTS/BTR/BTC r64/32, r64/32 or imm8 (mod=3)
                    off += 1;
                    let modrm = memory::read8(page_base | off) as u8;
                    let subop = (modrm >> 3) & 7;
                    if (modrm >> 6) != 3 || (op2 == 0xBA && subop < 4) {
                        break;
                    }
                    off += 1;
                    let dst = rex.extend_rm((modrm & 7) as u32);
                    let dst_loc = regs.get(builder, dst);
                    let mask_bits: i64 = if rex.w { 63 } else { 31 };
                    if op2 == 0xBA {
                        let bit = (memory::read8(page_base | off) as i64) & mask_bits;
                        off += 1;
                        builder.const_i64(bit);
                    }
                    else {
                        let bit_reg = rex.extend_reg(subop as u32);
                        let bit_loc = regs.get(builder, bit_reg);
                        builder.get_local_i64(&bit_loc);
                        builder.const_i64(mask_bits);
                        builder.and_i64();
                    }
                    let bit_idx = builder.set_new_local_i64();
                    // Save CF = (dst >> bit_idx) & 1 into rflags bit 0 & lazy_flags.saved_cf
                    builder.get_local_i64(&dst_loc);
                    builder.get_local_i64(&bit_idx);
                    builder.shr_u_i64();
                    builder.const_i64(1);
                    builder.and_i64();
                    let cf_loc = builder.set_new_local_i64();
                    builder.const_i32((&CPU64.rflags as *const u64) as i32);
                    builder.load_fixed_i64((&CPU64.rflags as *const u64) as u32);
                    builder.const_i64(!1i64);
                    builder.and_i64();
                    builder.get_local_i64(&cf_loc);
                    builder.or_i64();
                    builder.store_aligned_i64(0);
                    builder.free_local_i64(cf_loc);

                    let kind = if op2 == 0xBA { subop } else { match op2 { 0xA3 => 4, 0xAB => 5, 0xB3 => 6, _ => 7 } };
                    if kind != 4 {
                        builder.const_i64(1);
                        builder.get_local_i64(&bit_idx);
                        builder.shl_i64();
                        let bit_mask = builder.set_new_local_i64();
                        builder.get_local_i64(&dst_loc);
                        match kind {
                            5 => {
                                builder.get_local_i64(&bit_mask);
                                builder.or_i64();
                            },
                            6 => {
                                builder.get_local_i64(&bit_mask);
                                builder.const_i64(-1);
                                builder.xor_i64();
                                builder.and_i64();
                            },
                            _ => {
                                builder.get_local_i64(&bit_mask);
                                builder.xor_i64();
                            },
                        }
                        if !rex.w {
                            builder.const_i64(0xFFFF_FFFF);
                            builder.and_i64();
                        }
                        regs.set_i64(builder, dst);
                        builder.free_local_i64(bit_mask);
                    }
                    builder.free_local_i64(bit_idx);
                    cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    page_off = off;
                    count += 1;
                }
                else if op2 == 0x57 || (has_66 && op2 == 0xEF) {
                    // XORPS / XORPD / PXOR xmm, xmm (mod=3)
                    off += 1;
                    let modrm = memory::read8(page_base | off) as u8;
                    if (modrm >> 6) != 3 {
                        break;
                    }
                    off += 1;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let src = rex.extend_rm((modrm & 7) as u32) as usize;
                    let dst_addr = &CPU64.reg_xmm[dst] as *const _ as u32;
                    let src_addr = &CPU64.reg_xmm[src] as *const _ as u32;
                    for half in [0u32, 8u32] {
                        builder.const_i32((dst_addr + half) as i32);
                        if dst == src {
                            builder.const_i64(0);
                        }
                        else {
                            builder.load_fixed_i64(dst_addr + half);
                            builder.load_fixed_i64(src_addr + half);
                            builder.xor_i64();
                        }
                        builder.store_aligned_i64(0);
                    }
                    cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                    page_off = off;
                    count += 1;
                }
                else {
                    break;
                }
            },
            0xEB => {
                // JMP rel8
                let disp = (memory::read8(page_base | off) as i8) as i64;
                off += 1;
                let next_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                cur_rip = next_rip.wrapping_add(disp as u64);
                count += 1;
                break;
            },
            0xE9 => {
                // JMP rel32
                if off + 4 > 0x1000 {
                    break;
                }
                let disp = memory::read32s(page_base | off) as i64;
                off += 4;
                let next_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                cur_rip = next_rip.wrapping_add(disp as u64);
                count += 1;
                break;
            },
            _ => break,
        }
    }

    CUR_REGS = std::ptr::null();
    if count == 0 {
        return 0;
    }

    regs.flush_and_free(builder);

    if !rip_already_written {
        // Update CPU64.rip = cur_rip
        let rip_addr = (&CPU64.rip as *const u64) as u32;
        builder.const_i32(rip_addr as i32);
        builder.const_i64(cur_rip as i64);
        builder.store_aligned_i64(0);
    }

    // Update *instruction_counter += count
    let ic_addr = instruction_counter as u32;
    builder.const_i32(ic_addr as i32);
    builder.load_fixed_i32(ic_addr);
    builder.const_i32(count as i32);
    builder.add_i32();
    builder.store_aligned_i32(0);

    builder.return_();
    let _ = builder.finish();
    count
}
