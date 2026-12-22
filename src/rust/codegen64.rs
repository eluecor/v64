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
/// Longitud de una instruccion x86-64 y si termina el bloque (cambia el flujo de control
/// o el modo). `rd(i)` lee el byte i desde el inicio; None si no se reconoce.
pub fn insn_info64(rd: &dyn Fn(u32) -> u8) -> Option<(u32, bool)> {
    let mut i = 0u32;
    let mut osize16 = false;
    let mut asize32 = false;
    let mut rex_w = false;
    loop {
        let b = rd(i);
        match b {
            0x66 => osize16 = true,
            0x67 => asize32 = true,
            0xF0 | 0xF2 | 0xF3 | 0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65 => {},
            _ => break,
        }
        i += 1;
        if i > 14 {
            return None;
        }
    }
    let mut b = rd(i);
    if (0x40..=0x4F).contains(&b) {
        rex_w = b & 8 != 0;
        i += 1;
        b = rd(i);
    }
    let _ = asize32;
    // ModRM (+SIB +desplazamiento); devuelve bytes consumidos desde la ModRM
    let modrm_len = |at: u32| -> u32 {
        let m = rd(at);
        let md = m >> 6;
        let rm = m & 7;
        let mut n = 1;
        if md != 3 && rm == 4 {
            let sib = rd(at + 1);
            n += 1;
            if md == 0 && (sib & 7) == 5 {
                n += 4;
            }
        }
        match md {
            0 => {
                if rm == 5 {
                    n += 4
                }
            },
            1 => n += 1,
            2 => n += 4,
            _ => {},
        }
        n
    };
    let imm_z = if osize16 { 2 } else { 4 };
    // VEX / EVEX
    if b == 0xC4 || b == 0xC5 || b == 0x62 {
        let (map, op_at) = match b {
            0xC5 => (1, i + 2),
            0xC4 => (rd(i + 1) & 0x1F, i + 3),
            _ => (rd(i + 1) & 0x07, i + 4),
        };
        let op = rd(op_at);
        if b == 0xC5 || b == 0xC4 {
            if map == 1 && op == 0x77 {
                return Some((op_at + 1, false)); // VZEROUPPER/VZEROALL
            }
        }
        let mut len = op_at + 1 + modrm_len(op_at + 1);
        let has_imm = match map {
            3 => true,
            1 => matches!(op, 0x70..=0x73 | 0xC2 | 0xC4 | 0xC5 | 0xC6),
            2 | 5 | 6 => false,
            _ => return None,
        };
        if has_imm {
            len += 1;
        }
        return Some((len, false));
    }
    if b == 0x0F {
        let op = rd(i + 1);
        let at = i + 2;
        return match op {
            0x38 => Some((at + 1 + modrm_len(at + 1), false)),
            0x3A => Some((at + 1 + modrm_len(at + 1) + 1, false)),
            0x05 | 0x07 | 0x0B | 0x34 | 0x35 | 0xAA => Some((at, true)),
            0x06 | 0x08 | 0x09 | 0x0E | 0x31 | 0x33 | 0x37 | 0x77 | 0xA0 | 0xA1 | 0xA8 | 0xA9 | 0xC8..=0xCF => Some((at, false)),
            // CPUID, WRMSR, RDMSR: pueden cambiar mucho estado; terminan el bloque
            0xA2 | 0x30 | 0x32 => Some((at, true)),
            0x80..=0x8F => Some((at + 4, true)),
            // MOV CRn/DRn, LGDT/LIDT/INVLPG/SWAPGS, LLDT/LTR: terminan el bloque
            0x00 | 0x01 | 0x20..=0x23 => Some((at + modrm_len(at), true)),
            0x0F => Some((at + modrm_len(at) + 1, false)),
            0x70..=0x73 | 0xA4 | 0xAC | 0xBA | 0xC2 | 0xC4 | 0xC5 | 0xC6 => Some((at + modrm_len(at) + 1, false)),
            0x04 | 0x0A | 0x0C | 0x24..=0x27 | 0x36 | 0x39 | 0x3B..=0x3F | 0x7A | 0x7B | 0xFF => None,
            _ => Some((at + modrm_len(at), false)),
        };
    }
    let at = i + 1;
    let r = match b {
        0x00..=0x3F => match b & 7 {
            0..=3 => (at + modrm_len(at), false),
            4 => (at + 1, false),
            5 => (at + imm_z, false),
            _ => return None,
        },
        0x50..=0x5F | 0x90..=0x99 | 0x9B..=0x9F | 0xA4..=0xA7 | 0xAA..=0xAF | 0xC9 | 0xD7 | 0xEC..=0xEF | 0xF5 | 0xF8..=0xFD => (at, false),
        0x9D => (at, false),
        0x63 | 0x84..=0x8C | 0x8E | 0x8F | 0xD0..=0xD3 | 0xD8..=0xDF | 0xFE => {
            // MOV Sreg (8E) termina el bloque
            (at + modrm_len(at), b == 0x8E)
        },
        0x8D => (at + modrm_len(at), false),
        0x68 => (at + imm_z, false),
        0x6A => (at + 1, false),
        0x69 => (at + modrm_len(at) + imm_z, false),
        0x6B | 0x80 | 0x83 | 0xC0 | 0xC1 | 0xC6 => (at + modrm_len(at) + 1, false),
        0x81 | 0xC7 => (at + modrm_len(at) + imm_z, false),
        0x6C..=0x6F => (at, false),
        0x70..=0x7F | 0xE0..=0xE3 | 0xEB => (at + 1, true),
        0xE8 | 0xE9 => (at + 4, true),
        0xA0..=0xA3 => (at + if asize32 { 4 } else { 8 }, false),
        0xA8 | 0xB0..=0xB7 | 0xE4..=0xE7 => (at + 1, false),
        0xA9 => (at + imm_z, false),
        0xB8..=0xBF => (at + if rex_w { 8 } else { imm_z }, false),
        0xC2 | 0xCA => (at + 2, true),
        0xC3 | 0xCB | 0xCC | 0xCF | 0xF1 | 0xF4 => (at, true),
        0xC8 => (at + 3, false),
        0xCD => (at + 1, true),
        0xF6 => {
            let reg = (rd(at) >> 3) & 7;
            (at + modrm_len(at) + if reg < 2 { 1 } else { 0 }, false)
        },
        0xF7 => {
            let reg = (rd(at) >> 3) & 7;
            (at + modrm_len(at) + if reg < 2 { imm_z } else { 0 }, false)
        },
        0xFF => {
            let reg = (rd(at) >> 3) & 7;
            (at + modrm_len(at), (2..=5).contains(&reg))
        },
        // CLI/STI/POPF pueden habilitar interrupciones: terminan el bloque para entregarlas pronto
        0xFA | 0xFB => (at, true),
        _ => return None,
    };
    Some(r)
}

/// Puntero (i32, dentro de la memoria Wasm) a `size` bytes de memoria invitada en `vaddr`,
/// sin cruzar pagina ni tocar MMIO. Si no es posible (fallo de pagina, cruce, MMIO), sale
/// del bloque dejando que el interprete ejecute la instruccion actual.
unsafe fn gen_vec_ptr(
    builder: &mut WasmBuilder,
    vaddr_local: &WasmLocalI64,
    size: u32,
    write: bool,
    cpl3: bool,
) -> crate::wasmgen::wasm_builder::WasmLocal {
    let entry = emit_jtlb_check(builder, vaddr_local, size, write, cpl3);
    builder.if_i32();
    emit_jtlb_ptr(builder, &entry, vaddr_local, write, cpl3);
    builder.else_();
    builder.get_local_i64(vaddr_local);
    builder.const_i32((size as i32) | if write { 0x100 } else { 0 } | if cpl3 { 0x200 } else { 0 });
    builder.call_fn2_i64_i32_ret("jit64_vec_ptr_slow");
    // reutilizar el local de la entrada para el puntero del camino lento
    builder.tee_local(&entry);
    builder.eqz_i32();
    builder.if_void();
    emit_retry_in_interpreter(builder);
    builder.block_end();
    builder.get_local(&entry);
    builder.block_end();
    builder.free_local(entry);
    builder.set_new_local()
}

/// Direccion de la mitad baja (XMM) o alta (YMM[255:128]) de un registro vectorial.
unsafe fn vreg_addr(r: u32, hi: bool) -> u32 {
    if hi {
        (&CPU64.reg_ymm_hi[(r & 15) as usize] as *const crate::cpu::cpu::reg128) as u32
    }
    else {
        (&CPU64.reg_xmm[(r & 15) as usize] as *const crate::cpu::cpu::reg128) as u32
    }
}

/// Instrucciones VEX compiladas de forma nativa con WebAssembly SIMD. Devuelve None (sin
/// emitir nada) si la instruccion no esta soportada; el llamador la interpreta.
unsafe fn compile_vex(
    builder: &mut WasmBuilder,
    regs: &mut LazyRegLocals64,
    page_base: u32,
    off: &mut u32,
    cur_rip: u64,
    page_off: u32,
    cpl3: bool,
    first: u8,
) -> Option<()> {
    use crate::cpu::memory;
    use crate::cpu::x86_64::RexPrefix;
    let rd = |o: u32| -> u8 { if o < 0x1000 { memory::read8(page_base | o) as u8 } else { 0 } };
    let o = *off; // apunta al byte siguiente a C4/C5
    if o + 3 >= 0x1000 {
        return None;
    }
    let (r, x, b, map, w, vvvv, l, pp, op_at) = if first == 0xC5 {
        let b1 = rd(o);
        (b1 & 0x80 == 0, false, false, 1u8, false, ((!b1 >> 3) & 15) as u32, b1 & 4 != 0, b1 & 3, o + 1)
    }
    else {
        let b1 = rd(o);
        let b2 = rd(o + 1);
        (b1 & 0x80 == 0, b1 & 0x40 == 0, b1 & 0x20 == 0, b1 & 0x1F, b2 & 0x80 != 0, ((!b2 >> 3) & 15) as u32, b2 & 4 != 0, b2 & 3, o + 2)
    };
    let op = rd(op_at);
    let rex = RexPrefix { present: true, w, r, x, b };
    let size = if l { 32 } else { 16 };

    let dis = crate::jit::JIT64_DISABLE_MASK;
    // VZEROUPPER
    if map == 1 && op == 0x77 {
        if l || dis & (1 << 22) != 0 {
            return None;
        }
        for i in 0..16 {
            builder.const_i32(vreg_addr(i, true) as i32);
            builder.v128_const_zero();
            builder.v128_store(0);
        }
        *off = op_at + 1;
        return Some(());
    }

    // RORX (VEX.LZ.F2.0F3A F0 /r ib): rotacion a la derecha de un GPR, sin flags
    if map == 3 && pp == 3 && op == 0xF0 && dis & (1 << 23) == 0 {
        if op_at + 2 >= 0x1000 {
            return None;
        }
        let modrm = rd(op_at + 1);
        let md = modrm >> 6;
        if md == 0 && (modrm & 7) == 5 {
            return None; // RIP-relativo con inmediato detras: al interprete
        }
        let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
        let mut p = op_at + 2;
        let bits: u32 = if w { 64 } else { 32 };
        let val = if md == 3 {
            let l = regs.get(builder, rex.extend_rm((modrm & 7) as u32));
            builder.get_local_i64(&l);
            g_mask(builder, bits);
            builder.set_new_local_i64()
        }
        else {
            let ea = gen_mem64_ea(builder, regs, page_base, &mut p, &rex, modrm, cur_rip, page_off)?;
            let ptr = gen_vec_ptr(builder, &ea, bits / 8, false, cpl3);
            builder.free_local_i64(ea);
            builder.get_local(&ptr);
            if w {
                builder.load_unaligned_i64(0);
            }
            else {
                builder.load_unaligned_i32(0);
                builder.extend_unsigned_i32_to_i64();
            }
            builder.free_local(ptr);
            builder.set_new_local_i64()
        };
        if p >= 0x1000 {
            builder.free_local_i64(val);
            return None;
        }
        let c = (rd(p) as u32) & (bits - 1);
        p += 1;
        builder.get_local_i64(&val);
        if c != 0 {
            builder.const_i64(c as i64);
            builder.shr_u_i64();
            builder.get_local_i64(&val);
            builder.const_i64((bits - c) as i64);
            builder.shl_i64();
            builder.or_i64();
            g_mask(builder, bits);
        }
        regs.set_i64(builder, dst);
        builder.free_local_i64(val);
        *off = p;
        return Some(());
    }
    // SHLX/SARX/SHRX: dst = rm desplazado por (vvvv & (bits-1)), sin flags
    if map == 2 && op == 0xF7 && pp != 0 && dis & (1 << 23) == 0 {
        if op_at + 1 >= 0x1000 {
            return None;
        }
        let modrm = rd(op_at + 1);
        let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
        let mut p = op_at + 2;
        let bits: u32 = if w { 64 } else { 32 };
        let val = if modrm >> 6 == 3 {
            let l = regs.get(builder, rex.extend_rm((modrm & 7) as u32));
            builder.get_local_i64(&l);
            g_mask(builder, bits);
            builder.set_new_local_i64()
        }
        else {
            let ea = gen_mem64_ea(builder, regs, page_base, &mut p, &rex, modrm, cur_rip, page_off)?;
            let ptr = gen_vec_ptr(builder, &ea, bits / 8, false, cpl3);
            builder.free_local_i64(ea);
            builder.get_local(&ptr);
            if w {
                builder.load_unaligned_i64(0);
            }
            else {
                builder.load_unaligned_i32(0);
                builder.extend_unsigned_i32_to_i64();
            }
            builder.free_local(ptr);
            builder.set_new_local_i64()
        };
        builder.get_local_i64(&val);
        if pp == 2 && !w {
            // SARX de 32 bits: extender el signo antes
            builder.const_i64(32);
            builder.shl_i64();
            builder.const_i64(32);
            builder.shr_s_i64();
        }
        let cl = regs.get(builder, vvvv);
        builder.get_local_i64(&cl);
        builder.const_i64(bits as i64 - 1);
        builder.and_i64();
        match pp {
            1 => builder.shl_i64(),
            2 => builder.shr_s_i64(),
            _ => builder.shr_u_i64(),
        }
        g_mask(builder, bits);
        regs.set_i64(builder, dst);
        builder.free_local_i64(val);
        *off = p;
        return Some(());
    }
    // VPSRLDQ/VPSLLDQ (VEX.NDD 66 0F 73 /3 /7 ib, registro): desplaza bytes en cada carril
    if map == 1 && pp == 1 && matches!(op, 0x71 | 0x72 | 0x73) && dis & (1 << 24) == 0 {
        if op_at + 2 >= 0x1000 {
            return None;
        }
        let modrm = rd(op_at + 1);
        let sub = (modrm >> 3) & 7;
        if modrm >> 6 != 3 {
            return None;
        }
        let src = rex.extend_rm((modrm & 7) as u32);
        let n = rd(op_at + 2);
        // comprobar soporte antes de emitir nada
        {
            let ok = match op {
                0x73 => matches!(sub, 2 | 3 | 6 | 7),
                _ => matches!(sub, 2 | 4 | 6),
            };
            if !ok {
                return None;
            }
        }
        let halves: &[bool] = if l { &[false, true] } else { &[false] };
        for &hi in halves {
            builder.const_i32(vreg_addr(vvvv, hi) as i32);
            builder.const_i32(vreg_addr(src, hi) as i32);
            builder.v128_load(0);
            emit_vec_shift_imm(builder, op, sub, n);
            builder.v128_store(0);
        }
        if !l {
            builder.const_i32(vreg_addr(vvvv, true) as i32);
            builder.v128_const_zero();
            builder.v128_store(0);
        }
        *off = op_at + 3;
        return Some(());
    }
    // VPERM2F128/VPERM2I128 (VEX.256.66.0F3A 06/46 /r ib, registro)
    if map == 3 && pp == 1 && (op == 0x06 || op == 0x46) && l && dis & (1 << 25) == 0 {
        if op_at + 2 >= 0x1000 {
            return None;
        }
        let modrm = rd(op_at + 1);
        if modrm >> 6 != 3 {
            return None;
        }
        let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
        let src2 = rex.extend_rm((modrm & 7) as u32);
        let imm = rd(op_at + 2);
        let push_sel = |builder: &mut WasmBuilder, sel: u8| {
            if sel & 8 != 0 {
                builder.v128_const_zero();
            }
            else {
                let (r, hi) = match sel & 3 { 0 => (vvvv, false), 1 => (vvvv, true), 2 => (src2, false), _ => (src2, true) };
                builder.const_i32(vreg_addr(r, hi) as i32);
                builder.v128_load(0);
            }
        };
        // cargar ambos valores antes de escribir (dst puede coincidir con un origen)
        builder.const_i32(vreg_addr(dst, false) as i32);
        push_sel(builder, imm & 0xF);
        builder.const_i32(vreg_addr(dst, true) as i32);
        push_sel(builder, imm >> 4);
        builder.v128_store(0);
        builder.v128_store(0);
        *off = op_at + 3;
        return Some(());
    }

    #[derive(PartialEq, Clone, Copy)]
    enum K { Load, Store, Bin(u8), Movmsk, Bcast, MovdTo }
    let kind = match (map, pp, op) {
        (1, 1 | 2, 0x6F) | (1, 0 | 1, 0x10 | 0x28) => K::Load,
        (1, 1 | 2, 0x7F) | (1, 0 | 1, 0x11 | 0x29) => K::Store,
        (1, 1, o) if simd_bin_supported(o) => K::Bin(op),
        (1, 0, 0x57 | 0x54 | 0x56 | 0x55) => K::Bin(op),
        (1, 1, 0xD7) => K::Movmsk,
        (2, 1, 0x78) => K::Bcast,
        (1, 1, 0x6E) => K::MovdTo,
        _ => return None,
    };
    let kbit = match kind { K::Load => 16, K::Store => 17, K::Bin(_) => 18, K::Movmsk => 19, K::Bcast => 20, K::MovdTo => 21 };
    if dis & (1 << kbit) != 0 {
        return None;
    }
    if op_at + 1 >= 0x1000 {
        return None;
    }
    let modrm = rd(op_at + 1);
    let is_reg = (modrm >> 6) == 3;
    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
    let rm = rex.extend_rm((modrm & 7) as u32);
    if matches!(kind, K::Movmsk | K::Bcast) && !is_reg {
        return None;
    }
    if kind == K::MovdTo && (l || !is_reg) {
        return None;
    }
    let mut p = op_at + 2;
    // operando de memoria
    let mem = if !is_reg {
        let ea = gen_mem64_ea(builder, regs, page_base, &mut p, &rex, modrm, cur_rip, page_off)?;
        let ptr = gen_vec_ptr(builder, &ea, size, kind == K::Store, cpl3);
        builder.free_local_i64(ea);
        Some(ptr)
    }
    else {
        None
    };
    // empuja la direccion (i32) de la mitad `hi` del operando r/m
    let push_rm = |builder: &mut WasmBuilder, hi: bool| {
        match &mem {
            Some(ptr) => {
                builder.get_local(ptr);
                if hi {
                    builder.const_i32(16);
                    builder.add_i32();
                }
            },
            None => builder.const_i32(vreg_addr(rm, hi) as i32),
        }
    };
    let halves: &[bool] = if l { &[false, true] } else { &[false] };
    match kind {
        K::Load => {
            for &hi in halves {
                builder.const_i32(vreg_addr(reg, hi) as i32);
                push_rm(builder, hi);
                builder.v128_load(0);
                builder.v128_store(0);
            }
            if !l {
                builder.const_i32(vreg_addr(reg, true) as i32);
                builder.v128_const_zero();
                builder.v128_store(0);
            }
        },
        K::Store => {
            for &hi in halves {
                push_rm(builder, hi);
                builder.const_i32(vreg_addr(reg, hi) as i32);
                builder.v128_load(0);
                builder.v128_store(0);
            }
            if !l && mem.is_none() {
                builder.const_i32(vreg_addr(rm, true) as i32);
                builder.v128_const_zero();
                builder.v128_store(0);
            }
        },
        K::Bin(o) => {
            for &hi in halves {
                builder.const_i32(vreg_addr(reg, hi) as i32);
                if o == 0xDF || o == 0x55 {
                    // ANDN: (~vvvv) & rm  ==  andnot(rm, vvvv)
                    push_rm(builder, hi);
                    builder.v128_load(0);
                    builder.const_i32(vreg_addr(vvvv, hi) as i32);
                    builder.v128_load(0);
                    builder.v128_andnot();
                }
                else {
                    builder.const_i32(vreg_addr(vvvv, hi) as i32);
                    builder.v128_load(0);
                    push_rm(builder, hi);
                    builder.v128_load(0);
                    emit_simd_bin(builder, o);
                }
                builder.v128_store(0);
            }
            if !l {
                builder.const_i32(vreg_addr(reg, true) as i32);
                builder.v128_const_zero();
                builder.v128_store(0);
            }
        },
        K::Movmsk => {
            builder.const_i32(vreg_addr(rm, false) as i32);
            builder.v128_load(0);
            builder.i8x16_bitmask();
            if l {
                builder.const_i32(vreg_addr(rm, true) as i32);
                builder.v128_load(0);
                builder.i8x16_bitmask();
                builder.const_i32(16);
                builder.shl_i32();
                builder.or_i32();
            }
            regs.set_i32_zero_ext(builder, reg);
        },
        K::Bcast => {
            builder.const_i32(vreg_addr(rm, false) as i32);
            builder.load_aligned_i32(0);
            let v = builder.set_new_local();
            for &hi in &[false, true] {
                builder.const_i32(vreg_addr(reg, hi) as i32);
                if hi && !l {
                    builder.v128_const_zero();
                }
                else {
                    builder.get_local(&v);
                    builder.i8x16_splat();
                }
                builder.v128_store(0);
            }
            builder.free_local(v);
        },
        K::MovdTo => {
            let src = regs.get(builder, rm);
            builder.const_i32(vreg_addr(reg, false) as i32);
            builder.get_local_i64(&src);
            if !w {
                builder.const_i64(0xFFFF_FFFF);
                builder.and_i64();
            }
            builder.store_aligned_i64(0);
            builder.const_i32((vreg_addr(reg, false) + 8) as i32);
            builder.const_i64(0);
            builder.store_aligned_i64(0);
            builder.const_i32(vreg_addr(reg, true) as i32);
            builder.v128_const_zero();
            builder.v128_store(0);
        },
    }
    if let Some(ptr) = mem {
        builder.free_local(ptr);
    }
    *off = p;
    Some(())
}

/// Contexto de compilacion para las salidas por fallo de pagina en los accesos a memoria.
static mut CUR_REGS: *const LazyRegLocals64 = std::ptr::null();
static mut CUR_INSTR_RIP: u64 = 0;
/// RIP con el que se compilo el bloque y local con el RIP real a la entrada: todas las
/// direcciones de instruccion se emiten relativas (rip_entrada + (x - BLOCK_RIP0)), asi un
/// bloque sirve para cualquier direccion virtual que mapee la misma pagina fisica (las
/// bibliotecas compartidas estan en direcciones distintas en cada proceso por ASLR).
static mut BLOCK_RIP0: u64 = 0;
/// Instrucciones interpretadas en el ultimo bloque compilado.
pub static mut LAST_BLOCK_INTERP: u32 = 0;
static mut RIP_BASE: Option<WasmLocalI64> = None;

#[allow(static_mut_refs)]
unsafe fn emit_rip(builder: &mut WasmBuilder, rip: u64) {
    let l = RIP_BASE.as_ref().unwrap();
    builder.get_local_i64(l);
    let d = rip.wrapping_sub(BLOCK_RIP0) as i64;
    if d != 0 {
        builder.const_i64(d);
        builder.add_i64();
    }
}

/// Tras un acceso lento: si JIT64_FAULT, guarda todos los registros cacheados, deja RIP en
/// la instruccion actual (sin completar) y sale del bloque.
unsafe fn emit_fault_exit(builder: &mut WasmBuilder) {
    let fault_addr = (&raw const crate::cpu::x86_64::JIT64_FAULT) as u32;
    builder.load_fixed_i32(fault_addr);
    builder.if_void();
    if !CUR_REGS.is_null() {
        (*CUR_REGS).emit_store_dirty(builder);
    }
    builder.const_i32((&CPU64.rip as *const u64) as i32);
    emit_rip(builder, CUR_INSTR_RIP);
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

    /// Guarda en memoria los registros modificados sin cambiar el estado de la cache (para
    /// salidas laterales y saltos atras: el camino que sigue conserva sus locales).
    pub unsafe fn emit_store_dirty(&self, builder: &mut WasmBuilder) {
        emit_pending_flags(builder);
        for i in 0..16 {
            if self.dirty[i] {
                if let Some(ref local) = self.locals[i] {
                    builder.const_i32(Self::reg_mem_addr(i as u32) as i32);
                    builder.get_local_i64(local);
                    builder.store_aligned_i64(0);
                }
            }
        }
    }

    pub unsafe fn flush_and_free(&mut self, builder: &mut WasmBuilder) {
        flush_pending_flags(builder);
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

/// Direccion de la tabla JTLB que corresponde al acceso.
unsafe fn jtlb_base(write: bool, cpl3: bool) -> u32 {
    use crate::paging::mmu64::JTLB;
    (&raw const JTLB[write as usize | (cpl3 as usize) << 1]) as u32
}

/// Deja en la pila (i32) si la JTLB contiene la pagina de `vaddr` para este acceso y devuelve el
/// local con el desplazamiento de la entrada. Se compara la pagina del ULTIMO byte con la
/// etiqueta de la entrada del primero: un acceso que cruza de pagina falla la comparacion.
unsafe fn emit_jtlb_check(
    builder: &mut WasmBuilder,
    vaddr_local: &WasmLocalI64,
    size: u32,
    write: bool,
    cpl3: bool,
) -> crate::wasmgen::wasm_builder::WasmLocal {
    use crate::paging::mmu64::{JTLB_CTX, JTLB_SIZE};
    // indice = pagina & (JTLB_SIZE - 1), en bytes (entradas de 16)
    builder.get_local_i64(vaddr_local);
    builder.wrap_i64_to_i32();
    builder.const_i32(8);
    builder.shr_u_i32();
    builder.const_i32(((JTLB_SIZE - 1) << 4) as i32);
    builder.and_i32();
    let entry = builder.set_new_local();
    if crate::jit::JIT64_VERIFY && write {
        // verificacion: todas las escrituras por la via lenta (para registrarlas)
        builder.const_i32(0);
        return entry;
    }
    builder.get_local(&entry);
    builder.load_aligned_i64(jtlb_base(write, cpl3));
    builder.get_local_i64(vaddr_local);
    if size > 1 {
        builder.const_i64(size as i64 - 1);
        builder.add_i64();
    }
    builder.const_i64(!0xFFF_i64);
    builder.and_i64();
    builder.load_fixed_i64((&raw const JTLB_CTX) as u32);
    builder.or_i64();
    builder.eq_i64();
    entry
}

/// Deja en la pila (i32) el puntero en la memoria Wasm (tras una comprobacion con exito).
unsafe fn emit_jtlb_ptr(
    builder: &mut WasmBuilder,
    entry: &crate::wasmgen::wasm_builder::WasmLocal,
    vaddr_local: &WasmLocalI64,
    write: bool,
    cpl3: bool,
) {
    builder.get_local(entry);
    builder.load_aligned_i32(jtlb_base(write, cpl3) + 8);
    builder.get_local_i64(vaddr_local);
    builder.wrap_i64_to_i32();
    builder.add_i32();
}

/// Lectura de 64 bits de memoria invitada; deja el valor (i64) en la pila.
pub unsafe fn gen_safe_read64_tlb(
    builder: &mut WasmBuilder,
    vaddr_local: &WasmLocalI64,
    cpl3: bool,
) {
    let entry = emit_jtlb_check(builder, vaddr_local, 8, false, cpl3);
    builder.if_i64();
    emit_jtlb_ptr(builder, &entry, vaddr_local, false, cpl3);
    builder.load_unaligned_i64(0);
    builder.else_();
    builder.get_local_i64(vaddr_local);
    builder.const_i32(cpl3 as i32);
    builder.call_fn2_i64_i32_ret_i64("safe_read64_tlb_slow_jit");
    let v = builder.set_new_local_i64();
    emit_fault_exit(builder);
    builder.get_local_i64(&v);
    builder.free_local_i64(v);
    builder.block_end();
    builder.free_local(entry);
}

/// Escritura de 64 bits en memoria invitada.
pub unsafe fn gen_safe_write64_tlb(
    builder: &mut WasmBuilder,
    vaddr_local: &WasmLocalI64,
    value_local: &WasmLocalI64,
    cpl3: bool,
) {
    let entry = emit_jtlb_check(builder, vaddr_local, 8, true, cpl3);
    builder.if_void();
    emit_jtlb_ptr(builder, &entry, vaddr_local, true, cpl3);
    builder.get_local_i64(value_local);
    builder.store_unaligned_i64(0);
    builder.else_();
    builder.const_i32(cpl3 as i32);
    builder.get_local_i64(vaddr_local);
    builder.get_local_i64(value_local);
    builder.const_i32(0);
    builder.call_fn4_i32_i64_i64_i32_ret("safe_write64_tlb_slow_jit");
    builder.drop_();
    emit_fault_exit(builder);
    builder.block_end();
    builder.free_local(entry);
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
        emit_rip(builder, next_rip.wrapping_add(disp as u64));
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
/// Motivo del fin del ultimo bloque compilado (estadistica): 1 call, 2 ret, 3 jmp indirecto,
/// 4 jcc, 5 jmp directo, 6 otra nativa, 7 interpretada que corta (syscall...), 8 longitud o fin
/// de pagina, 9 no decodificable, 10 vuelta al inicio (bucle)
pub static mut LAST_BLOCK_EXIT: u8 = 0;

unsafe fn classify_exit(page_base: u32, insn_start: u32) -> u8 {
    use crate::cpu::memory;
    let mut o = insn_start;
    let mut b;
    loop {
        if o >= 0x1000 { return 6; }
        b = memory::read8(page_base | o) as u8;
        if matches!(b, 0x66 | 0x67 | 0xF0 | 0xF2 | 0xF3 | 0x2E | 0x3E | 0x26 | 0x36 | 0x64 | 0x65) || (0x40..=0x4F).contains(&b) {
            o += 1;
            continue;
        }
        break;
    }
    match b {
        0xE8 => 1,
        0xC3 | 0xC2 => 2,
        0xFF => {
            let m = if o + 1 < 0x1000 { memory::read8(page_base | (o + 1)) as u8 } else { 0 };
            match (m >> 3) & 7 { 2 | 3 => 1, 4 | 5 => 3, _ => 6 }
        },
        0x70..=0x7F | 0xE3 => 4,
        0x0F => {
            let m = if o + 1 < 0x1000 { memory::read8(page_base | (o + 1)) as u8 } else { 0 };
            if (0x80..=0x8F).contains(&m) { 4 } else { 6 }
        },
        0xEB | 0xE9 => 5,
        _ => 6,
    }
}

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

    builder.begin_function();
    BLOCK_RIP0 = rip;
    LAST_FLAGS = None;
    PREV_FLAGS = None;
    PENDING_FLAGS = None;
    PENDING_LOCALS = None;
    DEFER_FLAGS = false;
    builder.load_fixed_i64((&CPU64.rip as *const u64) as u32);
    RIP_BASE = Some(builder.set_new_local_i64());
    builder.const_i32(JIT64_LOOP_ITERS);
    LOOP_BUDGET = Some(builder.set_new_local());
    builder.load_fixed_i64((&raw const crate::jit::JIT64_INVALIDATIONS) as u32);
    LOOP_INV0 = Some(builder.set_new_local_i64());
    LOOP_LABEL = Some(builder.loop_void());
    // Zona: los saltos condicionales a otro punto ya visitado de la pagina no salen de la funcion,
    // saltan hacia delante a un tramo propio (`ZONE`), que empieza como un bloque nuevo: registros
    // en memoria y flags materializados. El primer tramo es el bloque de mas adentro.
    ZONE_LEN = 0;
    ZONE_CUR = 0;
    ZONE_USER = cpl3;
    ZONE_PAGE = page_base;
    ZONE_RIP_PAGE = rip & !0xFFF;
    let zone_max = if crate::jit::JIT64_DISABLE_MASK & (1 << 31) != 0 { 0 } else { ZONE_MAX };
    ZONE_CAP = zone_max;
    for k in (0..zone_max).rev() {
        ZONE_LABEL[k] = Some(builder.block_void());
    }
    TRACE_RIP0 = rip;
    TRACE_LABEL = LOOP_LABEL;
    let mut total = 0u32;
    let mut total_interp = 0u32;
    let mut limit = 160u32;
    let chain = crate::jit::JIT64_DISABLE_MASK & (1 << 28) == 0;

    // Seguir por dentro de la pagina: saltos directos en cualquier sentido, llamadas y sus
    // retornos. `visited` marca los inicios de instruccion ya compilados en este bloque (volver a
    // uno es un bucle: lo atiende su propio bloque) y `calls` las llamadas abiertas (RIP y
    // desplazamiento de retorno).
    let follow = chain && crate::jit::JIT64_DISABLE_MASK & (1 << 20) == 0;
    let mut visited = [0u64; 64];
    let mut calls: Vec<(u64, u32)> = Vec::new();

    let mut n_interp = 0u32;
    let mut main_exit = 8;
    'zone: loop {

    LAST_BLOCK_EXIT = 8;
    'outer: while count + n_interp < limit && page_off < 0xFF0 {
        CUR_INSTR_RIP = cur_rip;
        let count_before = count;
        let mut normal = false;
        let insn_start = page_off;
        visited[(insn_start >> 6) as usize] |= 1 << (insn_start & 63);
        // flags conocidos: los de la instruccion anterior; esta los fija o los deja en None
        #[allow(static_mut_refs)]
        if let Some(f) = &PENDING_FLAGS {
            LAST_FLAGS = Some((f.kind, f.size));
        }
        PREV_FLAGS = LAST_FLAGS;
        LAST_FLAGS = None;
        #[allow(unreachable_code)]
        loop {
        let mut off = page_off;
        let mut b0 = memory::read8(page_base | off) as u8;
        let mut has_66 = false;
        let mut has_f2 = false;
        let mut has_f3 = false;
        // LOCK se ignora (una sola CPU); FS/GS solo los entiende el emisor generico
        let mut has_lock = false;
        let mut seg: u8 = 0; // 0 ninguno, 1 FS, 2 GS
        let mut n_pfx = 0;
        loop {
            match b0 {
                0x66 => has_66 = true,
                0xF2 => has_f2 = true,
                0xF3 => has_f3 = true,
                0xF0 => has_lock = true,
                0x64 => seg = 1,
                0x65 => seg = 2,
                0x2E | 0x3E | 0x26 | 0x36 => {},
                _ => break,
            }
            n_pfx += 1;
            off += 1;
            if off >= 0x1000 || n_pfx > 4 {
                break;
            }
            b0 = memory::read8(page_base | off) as u8;
        }
        if off >= 0x1000 || n_pfx > 4 || (has_f2 && has_f3) {
            break;
        }
        // Compatibilidad con los emisores especificos: solo veian un prefijo 66/F2/F3
        let only_simple_pfx = n_pfx <= 1 && !has_lock && seg == 0;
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

        // Con varias vCPU, PAUSE cede el turno: lo ejecuta el interprete
        if has_f3 && op == 0x90 && crate::cpu::smp::num_cpus() > 1 {
            break;
        }

        // NOPs: 90 (sin REX.B), 66 90, F3 90 (PAUSE), 0F 1F /0 y 0F 1E (ENDBR64 y otros hints)
        if !has_f2 && !has_lock && crate::jit::JIT64_DISABLE_MASK & (1 << 14) == 0 {
            let nop_end = if op == 0x90 && !rex.b {
                Some(off)
            }
            else if op == 0x0F && off < 0x1000 {
                let o2 = memory::read8(page_base | off) as u8;
                if (o2 == 0x0D || (0x18..=0x1F).contains(&o2)) && off + 1 < 0x1000 {
                    let rd = |o: u32| -> u8 { if o < 0x1000 { memory::read8(page_base | o) as u8 } else { 0 } };
                    let e = off + 1 + g_modrm_len(&rd, off + 1);
                    if e <= 0x1000 { Some(e) } else { None }
                }
                else {
                    None
                }
            }
            else {
                None
            };
            if let Some(e) = nop_end {
                LAST_FLAGS = PREV_FLAGS;
                off = e;
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
                normal = true;
                break;
            }
        }

        // Emisor generico (todos los tamanos, operandos en memoria)
        if !has_f2 && !has_f3 && crate::jit::JIT64_DISABLE_MASK & (1 << 14) == 0 {
            let (gop, gat) = if op == 0x0F {
                if off >= 0x1000 {
                    break;
                }
                let o2 = memory::read8(page_base | off) as u16;
                if o2 == 0x38 && off + 1 < 0x1000 {
                    (0x3800u16 | memory::read8(page_base | (off + 1)) as u16, off + 2)
                }
                else {
                    (0x0F00u16 | o2, off + 1)
                }
            }
            else {
                (op as u16, off)
            };
            if let Some(plan) = g_plan(page_base, gat, gop, &rex, has_66) {
                let Some(end) = g_emit(builder, &mut regs, page_base, &plan, &rex, cur_rip, insn_start, cpl3, seg)
                else {
                    break;
                };
                off = end;
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
                if matches!(plan.kind, GKind::CallInd | GKind::JmpInd) {
                    // RIP ya escrito: fin del bloque
                    rip_already_written = true;
                    break;
                }
                normal = true;
                break;
            }
        }
        // Movimientos SSE sin VEX (no tocan los flags)
        if op == 0x0F && only_simple_pfx && off < 0x1000
            && matches!(memory::read8(page_base | off), 0x10 | 0x11 | 0x28 | 0x29 | 0x6F | 0x7F)
        {
            let o2 = memory::read8(page_base | off);
            let group = match o2 { 0x10 | 0x11 => 8, 0x28 | 0x29 => 9, _ => 10 };
            if crate::jit::JIT64_DISABLE_MASK & (1 << group) != 0 {
                break;
            }
            let pp = if has_f2 { 3 } else if has_f3 { 2 } else { has_66 as u8 };
            let mut o = off;
            if compile_sse_mov(builder, &mut regs, page_base, &mut o, &rex, cur_rip, insn_start, cpl3, pp).is_none() {
                break;
            }
            off = o;
            cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
            page_off = off;
            count += 1;
            normal = true;
            break;
        }
        // El resto de emisores lee o escribe los flags en memoria, salvo estos, que no los tocan
        // (saltos condicionales incluidos: emit_cc los toma de los locales)
        let keeps_flags = matches!(op, 0x50..=0x5F | 0x70..=0x7F | 0xB8..=0xBF | 0xC3 | 0xE8 | 0xE9 | 0xEB)
            || op == 0x0F && off < 0x1000 && matches!(memory::read8(page_base | off), 0x80..=0x8F);
        if !keeps_flags {
            flush_pending_flags(builder);
        }
        // SSE2 heredado: desplazamientos por inmediato 66 0F 71/72/73 (registro)
        if has_66 && !has_f2 && !has_f3 && !has_lock && seg == 0 && op == 0x0F
            && crate::jit::JIT64_DISABLE_MASK & (1 << 26) == 0 && off + 2 < 0x1000
        {
            let o2 = memory::read8(page_base | off) as u8;
            let m = memory::read8(page_base | (off + 1)) as u8;
            let sub = (m >> 3) & 7;
            let ok = match o2 {
                0x73 => matches!(sub, 2 | 3 | 6 | 7),
                0x71 | 0x72 => matches!(sub, 2 | 4 | 6),
                _ => false,
            };
            if ok && m >> 6 == 3 {
                let r = rex.extend_rm((m & 7) as u32);
                let n = memory::read8(page_base | (off + 2)) as u8;
                builder.const_i32(vreg_addr(r, false) as i32);
                builder.const_i32(vreg_addr(r, false) as i32);
                builder.v128_load(0);
                emit_vec_shift_imm(builder, o2, sub, n);
                builder.v128_store(0);
                off += 3;
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
                normal = true;
                break;
            }
        }
        // SSE2 heredado con prefijo 66: operaciones binarias enteras sobre xmm
        if has_66 && !has_f2 && !has_f3 && !has_lock && seg == 0 && op == 0x0F
            && crate::jit::JIT64_DISABLE_MASK & (1 << 26) == 0
        {
            let mut o2 = off;
            if o2 < 0x1000 && simd_bin_supported(memory::read8(page_base | o2) as u8) {
                if compile_sse66_bin(builder, &mut regs, page_base, &mut o2, &rex, cur_rip, insn_start, cpl3).is_none() {
                    break;
                }
                off = o2;
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
                normal = true;
                break;
            }
        }
        if !only_simple_pfx {
            // LOCK/segmento/varios prefijos: los emisores especificos no los tratan
            break;
        }

        // Prefijos 66/F2/F3: el emisor solo los entiende en ciertos opcodes. En el resto
        // (p. ej. "66 81 /4 imm16") se calculaba mal la longitud o la semantica (16 bits),
        // dejando RIP a mitad de instruccion. Esos casos se dejan al interprete.
        if has_66 || has_f2 || has_f3 {
            let op2 = if op == 0x0F && off < 0x1000 { memory::read8(page_base | off) as u8 } else { 0 };
            let ok = if has_66 {
                op == 0x0F && matches!(op2, 0x57 | 0xEF)
            }
            else if op == 0x0F {
                matches!(op2, 0x58 | 0x59 | 0x5C | 0x5E | 0xB8 | 0xBC | 0xBD)
                    && !(has_f2 && matches!(op2, 0xB8 | 0xBC | 0xBD))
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
                0x0F if matches!(op2, 0x57 | 0xEF | 0x58 | 0x59 | 0x5C | 0x5E) => 11,
                0x0F => 1,
                0x50..=0x5F | 0xE8 | 0xC3 => 2,
                0xC4 | 0xC5 => 12,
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
            0xC4 | 0xC5 if !has_66 && !has_f2 && !has_f3 && !rex.present => {
                if compile_vex(builder, &mut regs, page_base, &mut off, cur_rip, page_off, cpl3, op).is_none() {
                    break;
                }
                cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                page_off = off;
                count += 1;
            },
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
                // DF = 1: no soportado; salir del bloque y que el interprete ejecute esta
                // instruccion (antes se la saltaba)
                regs.emit_store_all(builder);
                builder.const_i32((&CPU64.rip as *const u64) as i32);
                emit_rip(builder, CUR_INSTR_RIP);
                builder.store_aligned_i64(0);
                builder.const_i32((&raw const crate::cpu::x86_64::JIT64_FAULT) as i32);
                builder.const_i32(1);
                builder.store_aligned_i32(0);
                builder.return_();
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
                if let Some((ret_rip, ret_off)) = calls.pop().filter(|_| count + n_interp + 1 < limit) {
                    // retorno de una llamada seguida dentro del bloque: si la direccion leida de
                    // la pila es la esperada, continuar tras la llamada; si no, salir hacia ella
                    builder.get_local_i64(&target_loc);
                    emit_rip(builder, ret_rip);
                    builder.ne_i64();
                    builder.if_void();
                    regs.emit_store_dirty(builder);
                    builder.const_i32(rip_addr as i32);
                    builder.get_local_i64(&target_loc);
                    builder.store_aligned_i64(0);
                    emit_ic_add(builder, count + 1);
                    emit_chain_exit(builder);
                    builder.block_end();
                    builder.free_local_i64(target_loc);
                    count += 1;
                    cur_rip = ret_rip;
                    page_off = ret_off;
                    LAST_FLAGS = PREV_FLAGS;
                    normal = true;
                    break;
                }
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
                emit_rip(builder, next_rip);
                let ret_loc = builder.set_new_local_i64();
                gen_safe_write64_tlb(builder, &new_rsp, &ret_loc, cpl3);
                builder.get_local_i64(&new_rsp);
                regs.set_i64(builder, 4);
                builder.free_local_i64(new_rsp);
                builder.free_local_i64(ret_loc);
                cur_rip = next_rip.wrapping_add(disp as u64);
                count += 1;
                let tgt_off = off as i64 + disp;
                if follow
                    && (0..0xFF0).contains(&tgt_off)
                    && visited[(tgt_off >> 6) as usize] & 1 << (tgt_off & 63) == 0
                    && calls.len() < 4
                    && count + n_interp < 120
                {
                    // funcion en la misma pagina: seguir compilando dentro de ella
                    calls.push((next_rip, off));
                    page_off = tgt_off as u32;
                    LAST_FLAGS = PREV_FLAGS;
                    normal = true;
                }
                break;
            },
            0x70..=0x7F => {
                // Jcc rel8
                let disp = (memory::read8(page_base | off) as i8) as i64;
                off += 1;
                let next_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                let taken_rip = next_rip.wrapping_add(disp as u64);
                if chain && off < 0xFF0 && count + n_interp + 1 < limit {
                    // salida lateral (o salto atras al inicio) y seguir por el camino no tomado
                    emit_cc(builder, op - 0x70);
                    builder.if_void();
                    emit_zone_exit(builder, &regs, taken_rip, count + 1);
                    builder.block_end();
                    count += 1;
                    cur_rip = next_rip;
                    page_off = off;
                    LAST_FLAGS = PREV_FLAGS;
                    normal = true;
                    break;
                }
                let rip_addr = (&CPU64.rip as *const u64) as u32;
                builder.const_i32(rip_addr as i32);
                emit_cc(builder, op - 0x70);
                builder.if_i64();
                emit_rip(builder, taken_rip);
                builder.else_();
                emit_rip(builder, next_rip);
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
                    if chain && off < 0xFF0 && count + n_interp + 1 < limit {
                        emit_cc(builder, op2 - 0x80);
                        builder.if_void();
                        emit_zone_exit(builder, &regs, taken_rip, count + 1);
                        builder.block_end();
                        count += 1;
                        cur_rip = next_rip;
                        page_off = off;
                        LAST_FLAGS = PREV_FLAGS;
                        normal = true;
                        break;
                    }
                    let rip_addr = (&CPU64.rip as *const u64) as u32;
                    builder.const_i32(rip_addr as i32);
                    emit_cc(builder, op2 - 0x80);
                    builder.if_i64();
                    emit_rip(builder, taken_rip);
                    builder.else_();
                    emit_rip(builder, next_rip);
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
                    emit_cc(builder, op2 - 0x40);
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
                    emit_cc(builder, op2 - 0x90);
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
                    // los flags (CF/OF) los calcula el ayudante, igual que el interprete
                    builder.const_i32((&raw const crate::cpu::x86_64::JIT64_MUL_B) as i32);
                    builder.get_local_i64(&src_loc);
                    builder.store_aligned_i64(0);
                    builder.get_local_i64(&dst_loc);
                    builder.const_i32(if rex.w { 64 } else { 32 });
                    builder.call_fn2_i64_i32_ret_i64("jit64_imul");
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
                    // POPCNT: ZF = (origen == 0), CF/OF/SF/AF/PF = 0 -> flags materializados
                    builder.load_fixed_i64((&CPU64.rflags as *const u64) as u32);
                    builder.const_i64(!0x8D5i64);
                    builder.and_i64();
                    builder.get_local_i64(&res_loc);
                    builder.eqz_i64();
                    builder.extend_unsigned_i32_to_i64();
                    builder.const_i64(6);
                    builder.shl_i64();
                    builder.or_i64();
                    let f_loc = builder.set_new_local_i64();
                    builder.const_i32((&CPU64.rflags as *const u64) as i32);
                    builder.get_local_i64(&f_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                    builder.get_local_i64(&f_loc);
                    builder.store_aligned_i64(0);
                    builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                    builder.const_i32(9); // Materialized
                    builder.store_aligned_i32(0);
                    builder.free_local_i64(f_loc);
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
                        // TZCNT/LZCNT: CF = (origen == 0), ZF = (resultado == 0); el resto se
                        // conserva (indefinido). Antes ZF salia del origen, como en BSF.
                        let r_loc = builder.set_new_local_i64();
                        builder.call_fn0_ret_i64("jit64_get_rflags_full");
                        builder.const_i64(!0x41i64);
                        builder.and_i64();
                        builder.get_local_i64(&val_loc);
                        builder.eqz_i64();
                        builder.extend_unsigned_i32_to_i64();
                        builder.or_i64();
                        builder.get_local_i64(&r_loc);
                        builder.eqz_i64();
                        builder.extend_unsigned_i32_to_i64();
                        builder.const_i64(6);
                        builder.shl_i64();
                        builder.or_i64();
                        let f_loc = builder.set_new_local_i64();
                        builder.const_i32((&CPU64.rflags as *const u64) as i32);
                        builder.get_local_i64(&f_loc);
                        builder.store_aligned_i64(0);
                        builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
                        builder.get_local_i64(&f_loc);
                        builder.store_aligned_i64(0);
                        builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
                        builder.const_i32(9); // Materialized
                        builder.store_aligned_i32(0);
                        builder.free_local_i64(f_loc);
                        builder.get_local_i64(&r_loc);
                        builder.free_local_i64(r_loc);
                        regs.set_i64(builder, dst);
                        builder.free_local_i64(val_loc);
                        cur_rip = cur_rip.wrapping_add(off.wrapping_sub(page_off) as u64);
                        page_off = off;
                        count += 1;
                        normal = true;
                        break;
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
                    // Materializar los flags perezosos y fijar CF (antes solo se tocaba rflags
                    // y jcc/pushf seguian viendo el CF de lazy_flags: `bt eax,9; jc` tras pushf
                    // fallaba y el kernel hacia STI con las interrupciones deshabilitadas)
                    builder.wrap_i64_to_i32();
                    builder.call_fn1("jit64_set_cf");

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
                let target = next_rip.wrapping_add(disp as u64);
                let tgt_off = off as i64 + disp;
                if chain && (target == BLOCK_RIP0 || target == TRACE_RIP0) {
                    // salto atras al inicio del bloque: bucle sin pasar por el despachador
                    emit_zone_exit(builder, &regs, target, count + 1);
                    count += 1;
                    cur_rip = target;
                    rip_already_written = true;
                    LAST_BLOCK_EXIT = 10;
                    break 'outer;
                }
                if chain
                    && (disp > 0 || follow && tgt_off >= 0
                        && visited[(tgt_off >> 6) as usize & 63] & 1 << (tgt_off & 63) == 0)
                    && tgt_off < 0xFF0
                    && count + n_interp + 1 < limit
                {
                    // destino en la misma pagina: seguir compilando alli
                    count += 1;
                    cur_rip = target;
                    page_off = tgt_off as u32;
                    LAST_FLAGS = PREV_FLAGS;
                    normal = true;
                    break;
                }
                cur_rip = target;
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
                let target = next_rip.wrapping_add(disp as u64);
                let tgt_off = off as i64 + disp;
                if chain && (target == BLOCK_RIP0 || target == TRACE_RIP0) {
                    // salto atras al inicio del bloque: bucle sin pasar por el despachador
                    emit_zone_exit(builder, &regs, target, count + 1);
                    count += 1;
                    cur_rip = target;
                    rip_already_written = true;
                    LAST_BLOCK_EXIT = 10;
                    break 'outer;
                }
                if chain
                    && (disp > 0 || follow && tgt_off >= 0
                        && visited[(tgt_off >> 6) as usize & 63] & 1 << (tgt_off & 63) == 0)
                    && tgt_off < 0xFF0
                    && count + n_interp + 1 < limit
                {
                    // destino en la misma pagina: seguir compilando alli
                    count += 1;
                    cur_rip = target;
                    page_off = tgt_off as u32;
                    LAST_FLAGS = PREV_FLAGS;
                    normal = true;
                    break;
                }
                cur_rip = target;
                count += 1;
                break;
            },
            _ => break,
        }
        normal = true;
        break;
        }
        if normal {
            continue 'outer;
        }
        if count > count_before {
            // instruccion nativa que termina el bloque
            LAST_BLOCK_EXIT = classify_exit(page_base, insn_start);
            break 'outer;
        }
        // Instruccion no compilada de forma nativa: llamar al interprete para ella y seguir
        // con el bloque si el flujo continua de forma secuencial.
        let rd = |k: u32| -> u8 {
            let a = insn_start + k;
            if a < 0x1000 { memory::read8(page_base | a) as u8 } else { 0xFF }
        };
        if crate::jit::JIT64_DISABLE_MASK & (1 << 13) != 0 {
            LAST_BLOCK_EXIT = 9;
            break 'outer;
        }
        let Some((len, ends)) = insn_info64(&rd) else { LAST_BLOCK_EXIT = 9; break 'outer };
        if insn_start + len > 0x1000 || len == 0 || len > 15 {
            LAST_BLOCK_EXIT = 9;
            break 'outer;
        }
        let next_rip = cur_rip.wrapping_add(len as u64);
        regs.flush_and_free(builder);
        let rip_addr = (&CPU64.rip as *const u64) as u32;
        builder.const_i32(rip_addr as i32);
        emit_rip(builder, cur_rip);
        builder.store_aligned_i64(0);
        emit_rip(builder, next_rip);
        builder.wrap_i64_to_i32();
        builder.call_fn1_ret("jit64_step_one");
        n_interp += 1;
        if ends {
            builder.drop_();
            rip_already_written = true;
            LAST_BLOCK_EXIT = 7;
            break 'outer;
        }
        builder.eqz_i32();
        builder.if_void();
        {
            // salida anticipada: contar las instrucciones nativas ya ejecutadas
            let ic_addr = instruction_counter as u32;
            builder.const_i32(ic_addr as i32);
            builder.load_fixed_i32(ic_addr);
            builder.const_i32(count as i32);
            builder.add_i32();
            builder.store_aligned_i32(0);
            builder.return_();
        }
        builder.block_end();
        cur_rip = next_rip;
        page_off = insn_start + len;
    }

    total += count;
    total_interp += n_interp;
    if ZONE_CUR == 0 {
        // un bloque de una sola instruccion interpretada no aporta nada
        if count == 0 && (n_interp == 0 || n_interp == 1 && rip_already_written) {
            CUR_REGS = std::ptr::null();
            LAST_BLOCK_INTERP = n_interp;
            return 0;
        }
        main_exit = LAST_BLOCK_EXIT;
    }

    regs.flush_and_free(builder);
    if !rip_already_written {
        // Update CPU64.rip = cur_rip
        let rip_addr = (&CPU64.rip as *const u64) as u32;
        builder.const_i32(rip_addr as i32);
        emit_rip(builder, cur_rip);
        builder.store_aligned_i64(0);
    }
    emit_ic_add(builder, count);

    // 7: instruccion interpretada que corta el bloque (syscall, iret, sti, hlt...): puede cambiar
    // de modo o de nivel de privilegio, asi que la siguiente la decide el bucle principal
    if LAST_BLOCK_EXIT == 7 {
        builder.return_();
    }
    else {
        emit_chain_exit(builder);
    }
    if ZONE_CUR != 0 {
        builder.block_end(); // `loop` del tramo
    }
    if ZONE_CUR == ZONE_LEN {
        break 'zone;
    }
    // Siguiente tramo de la zona
    builder.block_end();
    cur_rip = ZONE_RIP[ZONE_CUR];
    ZONE_CUR += 1;
    page_off = (cur_rip & 0xFFF) as u32;
    count = 0;
    n_interp = 0;
    rip_already_written = false;
    visited = [0; 64];
    calls.clear();
    limit = 64;
    LAST_FLAGS = None;
    PREV_FLAGS = None;
    PENDING_FLAGS = None;
    TRACE_RIP0 = cur_rip;
    TRACE_LABEL = Some(builder.loop_void());
    LAST_BLOCK_EXIT = 8;
    } // 'zone

    for _ in ZONE_LEN..zone_max {
        builder.block_end(); // tramos sin usar
    }
    builder.block_end(); // fin del `loop` del bloque
    builder.unreachable();
    CUR_REGS = std::ptr::null();
    LAST_BLOCK_INTERP = total_interp;
    LAST_BLOCK_EXIT = main_exit;
    #[allow(static_mut_refs)]
    if let Some(l) = RIP_BASE.take() {
        builder.free_local_i64(l);
    }
    #[allow(static_mut_refs)]
    {
        if let Some(ls) = PENDING_LOCALS.take() {
            for l in ls {
                builder.free_local_i64(l);
            }
        }
        if let Some(l) = LOOP_BUDGET.take() {
            builder.free_local(l);
        }
        if let Some(l) = LOOP_INV0.take() {
            builder.free_local_i64(l);
        }
        LOOP_LABEL = None;
    }
    builder.end_function();
    total + total_interp
}

// ---------------------------------------------------------------------------------------
// Emisor generico: ALU/MOV/MOVZX/MOVSX/TEST/INC/DEC/LEA en 8/16/32/64 bits, con operandos en
// registro o memoria. Primero se decodifica todo (sin emitir); si algo no se soporta devuelve
// None y el llamador sigue con los emisores especificos o el interprete.
// ---------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum GKind {
    Alu(u8), // 0 add, 1 or, 4 and, 5 sub, 6 xor, 7 cmp
    Test,
    Mov,
    MovZx,
    MovSx,
    IncDec(bool), // true = dec
    Lea,
    /// SHL/SAL(4/6), SHR(5), SAR(7); cuenta: Some(n) inmediata (incluye la forma de 1), None = CL
    Shift(u8, Option<u8>),
    Cmov(u8),
    Leave,
    Cbw, // 98: CBW/CWDE/CDQE
    Cwd, // 99: CWD/CDQ/CQO
    Xadd,
    Cmpxchg,
    /// BT(4)/BTS(5)/BTR(6)/BTC(7); desplazamiento inmediato o (None) en el registro reg
    Bt(u8, Option<u8>),
    Mul1(bool), // F6/F7 /4 (MUL) y /5 (IMUL)
    Imul3,      // 0F AF, 69, 6B (con p.imm)
    Setcc(u8),
    Rot(u8, Option<u8>), // ROL(0)/ROR(1), 32/64 bits
    Shxd(bool, Option<u8>), // SHLD(false)/SHRD(true), 32/64 bits
    Pushf,
    Push, // 6A/68 (p.imm) y FF /6 (r/m)
    CallInd, // FF /2: termina el bloque (RIP escrito)
    JmpInd,  // FF /4: termina el bloque (RIP escrito)
    MovXmm(bool), // 66 0F 6E (false: xmm <- r/m) y 66 0F 7E (true: r/m <- xmm)
    MovHalf(u8),  // 0F 12/13/16/17 y 66 0F D6 (mitades de 64 bits de un xmm)
    Movbe(bool),  // 0F 38 F0 (false: carga) y F1 (true: escritura)
    Bswap,
}

struct GPlan {
    kind: GKind,
    size: u32,      // tamano del destino (y de la operacion) en bits
    src_size: u32,  // tamano del origen (movzx/movsx)
    modrm: u8,
    rm_is_dst: bool, // true: r/m es destino (o primer operando); false: reg es destino
    reg: u32,        // registro del campo reg (o destino fijo para formas acumulador)
    imm: Option<u64>,
    acc_form: bool,  // AL/AX/EAX/RAX con inmediato (sin ModRM)
    modrm_at: u32,
    imm_len: u32,
    end: u32,        // desplazamiento tras la instruccion
}

/// Longitud de ModRM+SIB+desplazamiento (sin inmediato) en `at`.
fn g_modrm_len(rd: &dyn Fn(u32) -> u8, at: u32) -> u32 {
    let m = rd(at);
    let md = m >> 6;
    let rm = m & 7;
    if md == 3 {
        return 1;
    }
    let mut l = 1;
    if rm == 4 {
        let sib = rd(at + 1);
        l += 1;
        if md == 0 && (sib & 7) == 5 {
            l += 4;
        }
    }
    else if md == 0 && rm == 5 {
        l += 4;
    }
    match md {
        1 => l += 1,
        2 => l += 4,
        _ => {},
    }
    l
}

unsafe fn g_plan(
    page_base: u32,
    at: u32, // primer byte tras el opcode (o tras 0F xx)
    op: u16,
    rex: &crate::cpu::x86_64::RexPrefix,
    osize16: bool,
) -> Option<GPlan> {
    use crate::cpu::memory;
    let rd = |o: u32| -> u8 { if o < 0x1000 { memory::read8(page_base | o) as u8 } else { 0 } };
    let wsize = if rex.w { 64 } else if osize16 { 16 } else { 32 };
    let reg_of = |m: u8| rex.extend_reg(((m >> 3) & 7) as u32);
    let mut p = GPlan {
        kind: GKind::Mov,
        size: wsize,
        src_size: wsize,
        modrm: 0,
        rm_is_dst: true,
        reg: 0,
        imm: None,
        acc_form: false,
        modrm_at: at,
        imm_len: 0,
        end: at,
    };
    let read_imm = |o: u32, n: u32| -> u64 {
        match n {
            1 => rd(o) as i8 as i64 as u64,
            2 => (rd(o) as u16 | (rd(o + 1) as u16) << 8) as i16 as i64 as u64,
            _ => (rd(o) as u32 | (rd(o + 1) as u32) << 8 | (rd(o + 2) as u32) << 16 | (rd(o + 3) as u32) << 24) as i32
                as i64 as u64,
        }
    };
    let full_imm_len = |size: u32| -> u32 { match size { 8 => 1, 16 => 2, _ => 4 } };
    let with_modrm = |p: &mut GPlan| {
        p.modrm = rd(at);
        p.reg = reg_of(p.modrm);
        p.end = at + g_modrm_len(&rd, at);
    };
    match op {
        0x00..=0x3F if (op & 7) < 4 => {
            // ALU r/m, r  /  r, r/m
            p.kind = GKind::Alu((op >> 3) as u8);
            if op & 1 == 0 {
                p.size = 8;
            }
            p.rm_is_dst = op & 2 == 0;
            with_modrm(&mut p);
        },
        0x00..=0x3F if (op & 7) == 4 || (op & 7) == 5 => {
            p.kind = GKind::Alu((op >> 3) as u8);
            if op & 1 == 0 {
                p.size = 8;
            }
            p.acc_form = true;
            p.reg = 0;
            p.rm_is_dst = false;
            p.imm_len = full_imm_len(p.size);
            p.imm = Some(read_imm(at, p.imm_len));
            p.end = at + p.imm_len;
        },
        0x80 | 0x81 | 0x83 => {
            let m = rd(at);
            let r = (m >> 3) & 7;
            p.kind = GKind::Alu(r);
            if op == 0x80 {
                p.size = 8;
            }
            with_modrm(&mut p);
            p.imm_len = if op == 0x81 { full_imm_len(p.size) } else { 1 };
            p.imm = Some(read_imm(p.end, p.imm_len));
            p.end += p.imm_len;
        },
        0x84 | 0x85 => {
            p.kind = GKind::Test;
            if op == 0x84 {
                p.size = 8;
            }
            with_modrm(&mut p);
        },
        0xA8 | 0xA9 => {
            p.kind = GKind::Test;
            if op == 0xA8 {
                p.size = 8;
            }
            p.acc_form = true;
            p.reg = 0;
            p.rm_is_dst = false;
            p.imm_len = full_imm_len(p.size);
            p.imm = Some(read_imm(at, p.imm_len));
            p.end = at + p.imm_len;
        },
        0xF6 | 0xF7 if matches!((rd(at) >> 3) & 7, 4 | 5) => {
            p.kind = GKind::Mul1((rd(at) >> 3) & 7 == 5);
            if op == 0xF6 {
                p.size = 8;
            }
            with_modrm(&mut p);
        },
        0xF6 | 0xF7 => {
            let m = rd(at);
            if (m >> 3) & 7 > 1 {
                return None;
            }
            p.kind = GKind::Test;
            if op == 0xF6 {
                p.size = 8;
            }
            with_modrm(&mut p);
            p.imm_len = full_imm_len(p.size);
            p.imm = Some(read_imm(p.end, p.imm_len));
            p.end += p.imm_len;
        },
        0x88..=0x8B => {
            p.kind = GKind::Mov;
            if op & 1 == 0 {
                p.size = 8;
            }
            p.rm_is_dst = op & 2 == 0;
            with_modrm(&mut p);
        },
        0xC6 | 0xC7 => {
            let m = rd(at);
            if (m >> 3) & 7 != 0 {
                return None;
            }
            p.kind = GKind::Mov;
            if op == 0xC6 {
                p.size = 8;
            }
            with_modrm(&mut p);
            p.imm_len = full_imm_len(p.size);
            p.imm = Some(read_imm(p.end, p.imm_len));
            p.end += p.imm_len;
        },
        0xFE | 0xFF => {
            let m = rd(at);
            let r = (m >> 3) & 7;
            if r > 1 {
                return None;
            }
            p.kind = GKind::IncDec(r == 1);
            if op == 0xFE {
                p.size = 8;
            }
            with_modrm(&mut p);
        },
        0x8D => {
            if rd(at) >> 6 == 3 {
                return None;
            }
            p.kind = GKind::Lea;
            p.rm_is_dst = false;
            with_modrm(&mut p);
        },
        0xC0 | 0xC1 | 0xD0 | 0xD1 | 0xD2 | 0xD3 => {
            let m = rd(at);
            let r = (m >> 3) & 7;
            if r == 2 || r == 3 {
                return None; // RCL/RCR: al interprete
            }
            if op & 1 == 0 {
                p.size = 8;
            }
            if r < 2 && p.size < 32 {
                return None; // ROL/ROR de 8/16 bits: al interprete
            }
            with_modrm(&mut p);
            let cmask: u8 = if p.size == 64 { 63 } else { 31 };
            let cnt = match op {
                0xC0 | 0xC1 => {
                    let c = rd(p.end) & cmask;
                    p.imm_len = 1;
                    p.end += 1;
                    Some(c)
                },
                0xD0 | 0xD1 => Some(1),
                _ => None,
            };
            p.kind = if r < 2 { GKind::Rot(r, cnt) } else { GKind::Shift(r, cnt) };
        },
        0x0FC0 | 0x0FC1 | 0x0FB0 | 0x0FB1 => {
            p.kind = if op & 0xF0 == 0xC0 { GKind::Xadd } else { GKind::Cmpxchg };
            if op & 1 == 0 {
                p.size = 8;
            }
            with_modrm(&mut p);
        },
        0x0FA3 | 0x0FAB | 0x0FB3 | 0x0FBB => {
            if rd(at) >> 6 != 3 {
                return None; // BT con desplazamiento en registro sobre memoria: cadena de bits
            }
            let sub = match op & 0xFF { 0xA3 => 4, 0xAB => 5, 0xB3 => 6, _ => 7 };
            p.kind = GKind::Bt(sub, None);
            with_modrm(&mut p);
        },
        0x0FBA => {
            let r = (rd(at) >> 3) & 7;
            if r < 4 {
                return None;
            }
            with_modrm(&mut p);
            let bit = rd(p.end) & (p.size as u8 - 1);
            p.imm_len = 1;
            p.end += 1;
            p.kind = GKind::Bt(r, Some(bit));
        },
        0x0FAF => {
            p.kind = GKind::Imul3;
            p.rm_is_dst = false;
            with_modrm(&mut p);
        },
        0x69 | 0x6B => {
            p.kind = GKind::Imul3;
            p.rm_is_dst = false;
            with_modrm(&mut p);
            p.imm_len = if op == 0x69 { full_imm_len(p.size) } else { 1 };
            p.imm = Some(read_imm(p.end, p.imm_len));
            p.end += p.imm_len;
        },
        0x0F90..=0x0F9F => {
            p.kind = GKind::Setcc((op & 0xF) as u8);
            p.size = 8;
            with_modrm(&mut p);
        },
        0x0FA4 | 0x0FA5 | 0x0FAC | 0x0FAD => {
            if p.size == 16 {
                return None;
            }
            with_modrm(&mut p);
            let cmask: u8 = if p.size == 64 { 63 } else { 31 };
            let cnt = if op & 1 == 0 {
                let c = rd(p.end) & cmask;
                p.imm_len = 1;
                p.end += 1;
                Some(c)
            }
            else {
                None
            };
            p.kind = GKind::Shxd(op & 0xFF >= 0xAC, cnt);
        },
        0x63 => {
            if !rex.w {
                return None;
            }
            p.kind = GKind::MovSx;
            p.src_size = 32;
            p.rm_is_dst = false;
            with_modrm(&mut p);
        },
        0x6A | 0x68 => {
            if osize16 {
                return None;
            }
            p.kind = GKind::Push;
            p.size = 64;
            p.acc_form = true;
            p.imm_len = if op == 0x6A { 1 } else { 4 };
            p.imm = Some(read_imm(at, p.imm_len));
            p.end = at + p.imm_len;
        },
        0xFF if (rd(at) >> 3) & 7 == 6 => {
            if osize16 {
                return None;
            }
            p.kind = GKind::Push;
            p.size = 64;
            p.rm_is_dst = false;
            with_modrm(&mut p);
        },
        0xFF if matches!((rd(at) >> 3) & 7, 2 | 4) => {
            if osize16 || crate::jit::JIT64_DISABLE_MASK & (1 << 21) != 0 {
                return None;
            }
            p.kind = if (rd(at) >> 3) & 7 == 2 { GKind::CallInd } else { GKind::JmpInd };
            p.size = 64;
            p.rm_is_dst = false;
            with_modrm(&mut p);
        },
        0x0F6E | 0x0F7E if osize16 => {
            if crate::jit::JIT64_DISABLE_MASK & (1 << 21) != 0 {
                return None;
            }
            p.kind = GKind::MovXmm(op == 0x0F7E);
            p.size = if rex.w { 64 } else { 32 };
            p.rm_is_dst = op == 0x0F7E;
            with_modrm(&mut p);
        },
        0x0F12 | 0x0F13 | 0x0F16 | 0x0F17 | 0x0FD6 => {
            let reg_form = rd(at) >> 6 == 3;
            if crate::jit::JIT64_DISABLE_MASK & (1 << 21) != 0
                || (op == 0x0FD6) && !osize16
                || op != 0x0FD6 && reg_form && (osize16 || op & 1 != 0)
            {
                return None;
            }
            p.kind = GKind::MovHalf(op as u8);
            p.size = 64;
            p.rm_is_dst = matches!(op, 0x0F13 | 0x0F17 | 0x0FD6);
            with_modrm(&mut p);
        },
        // 0F 38 F0/F1: el llamador pasa 0x38F0/0x38F1
        0x38F0 | 0x38F1 => {
            if rd(at) >> 6 == 3 || crate::jit::JIT64_DISABLE_MASK & (1 << 21) != 0 {
                return None;
            }
            p.kind = GKind::Movbe(op == 0x38F1);
            p.rm_is_dst = op == 0x38F1;
            with_modrm(&mut p);
        },
        0x0FC8..=0x0FCF => {
            if osize16 || crate::jit::JIT64_DISABLE_MASK & (1 << 21) != 0 {
                return None;
            }
            p.kind = GKind::Bswap;
            p.acc_form = true;
            p.reg = rex.extend_rm((op & 7) as u32);
        },
        0x9C => {
            if osize16 {
                return None;
            }
            p.kind = GKind::Pushf;
            p.acc_form = true;
        },
        0x0F40..=0x0F4F => {
            p.kind = GKind::Cmov((op & 0xF) as u8);
            p.rm_is_dst = false;
            with_modrm(&mut p);
        },
        0xC9 => {
            if osize16 {
                return None;
            }
            p.kind = GKind::Leave;
            p.acc_form = true; // sin ModRM
        },
        0x98 | 0x99 => {
            p.kind = if op == 0x98 { GKind::Cbw } else { GKind::Cwd };
            p.acc_form = true;
        },
        0x0FB6 | 0x0FB7 | 0x0FBE | 0x0FBF => {
            p.kind = if op & 8 != 0 { GKind::MovSx } else { GKind::MovZx };
            p.src_size = if op & 1 == 0 { 8 } else { 16 };
            p.rm_is_dst = false;
            with_modrm(&mut p);
        },
        _ => return None,
    }
    if p.end > 0x1000 || p.end - at > 14 {
        return None;
    }
    Some(p)
}

/// Lee un registro de `size` bits (valor sin signo en i64 en la pila). Sin REX, los
/// registros de 8 bits 4..7 son AH/CH/DH/BH.
unsafe fn g_load_reg(builder: &mut WasmBuilder, regs: &mut LazyRegLocals64, r: u32, size: u32, rex_present: bool) {
    if size == 8 && !rex_present && (4..8).contains(&r) {
        let l = regs.get(builder, r - 4);
        builder.get_local_i64(&l);
        builder.const_i64(8);
        builder.shr_u_i64();
        builder.const_i64(0xFF);
        builder.and_i64();
        return;
    }
    let l = regs.get(builder, r);
    builder.get_local_i64(&l);
    g_mask(builder, size);
}

fn g_mask(builder: &mut WasmBuilder, size: u32) {
    match size {
        8 => {
            builder.const_i64(0xFF);
            builder.and_i64();
        },
        16 => {
            builder.const_i64(0xFFFF);
            builder.and_i64();
        },
        32 => {
            builder.const_i64(0xFFFF_FFFF);
            builder.and_i64();
        },
        _ => {},
    }
}

/// Escribe el valor (i64, ya enmascarado a `size`) de un local en un registro con la
/// semantica x86-64: 32 bits extiende con ceros, 8/16 conservan el resto.
unsafe fn g_store_reg(
    builder: &mut WasmBuilder,
    regs: &mut LazyRegLocals64,
    r: u32,
    size: u32,
    rex_present: bool,
    val: &WasmLocalI64,
) {
    if size == 8 && !rex_present && (4..8).contains(&r) {
        let old = regs.get(builder, r - 4);
        builder.get_local_i64(&old);
        builder.const_i64(!0xFF00i64);
        builder.and_i64();
        builder.get_local_i64(val);
        builder.const_i64(8);
        builder.shl_i64();
        builder.or_i64();
        regs.set_i64(builder, r - 4);
        return;
    }
    match size {
        64 | 32 => {
            builder.get_local_i64(val);
            regs.set_i64(builder, r);
        },
        _ => {
            let keep: i64 = if size == 8 { !0xFF } else { !0xFFFF };
            let old = regs.get(builder, r);
            builder.get_local_i64(&old);
            builder.const_i64(keep);
            builder.and_i64();
            builder.get_local_i64(val);
            builder.or_i64();
            regs.set_i64(builder, r);
        },
    }
}

fn g_mem_load(builder: &mut WasmBuilder, ptr: &crate::wasmgen::wasm_builder::WasmLocal, size: u32) {
    builder.get_local(ptr);
    match size {
        8 => {
            builder.load_u8(0);
            builder.extend_unsigned_i32_to_i64();
        },
        16 => {
            builder.load_unaligned_u16(0);
            builder.extend_unsigned_i32_to_i64();
        },
        32 => {
            builder.load_unaligned_i32(0);
            builder.extend_unsigned_i32_to_i64();
        },
        _ => builder.load_unaligned_i64(0),
    }
}

fn g_mem_store(
    builder: &mut WasmBuilder,
    ptr: &crate::wasmgen::wasm_builder::WasmLocal,
    size: u32,
    val: &WasmLocalI64,
) {
    builder.get_local(ptr);
    builder.get_local_i64(val);
    match size {
        64 => builder.store_unaligned_i64(0),
        _ => {
            builder.wrap_i64_to_i32();
            match size {
                8 => builder.store_u8(0),
                16 => builder.store_unaligned_u16(0),
                _ => builder.store_unaligned_i32(0),
            }
        },
    }
}

/// Registra los flags perezosos (op1, op2, res ya enmascarados al tamano).
unsafe fn g_lazy(
    builder: &mut WasmBuilder,
    kind: u32,
    size: u32,
    op1: &WasmLocalI64,
    op2: Option<&WasmLocalI64>,
    op2_const: u64,
    res: &WasmLocalI64,
) {
    LAST_FLAGS = Some((kind, size));
    if DEFER_FLAGS {
        #[allow(static_mut_refs)]
        if PENDING_LOCALS.is_none() {
            let mut new = || {
                builder.const_i64(0);
                builder.set_new_local_i64()
            };
            PENDING_LOCALS = Some([new(), new(), new()]);
        }
        #[allow(static_mut_refs)]
        let l = PENDING_LOCALS.as_ref().unwrap();
        builder.get_local_i64(op1);
        builder.set_local_i64(&l[0]);
        if let Some(o) = op2 {
            builder.get_local_i64(o);
            builder.set_local_i64(&l[1]);
        }
        builder.get_local_i64(res);
        builder.set_local_i64(&l[2]);
        PENDING_FLAGS = Some(PendingFlags {
            kind,
            size,
            op2_const: if op2.is_some() { None } else { Some(op2_const) },
        });
        return;
    }
    dbg_assert!(PENDING_FLAGS.is_none());
    builder.const_i32((&CPU64.lazy_flags.op1 as *const u64) as i32);
    builder.get_local_i64(op1);
    builder.store_aligned_i64(0);
    builder.const_i32((&CPU64.lazy_flags.op2 as *const u64) as i32);
    match op2 {
        Some(l) => builder.get_local_i64(l),
        None => builder.const_i64(op2_const as i64),
    }
    builder.store_aligned_i64(0);
    builder.const_i32((&CPU64.lazy_flags.res as *const u64) as i32);
    builder.get_local_i64(res);
    builder.store_aligned_i64(0);
    builder.const_i32((&CPU64.lazy_flags.op_kind as *const u32) as i32);
    builder.const_i32(kind as i32);
    builder.store_aligned_i32(0);
    builder.const_i32((&CPU64.lazy_flags.op_size as *const u32) as i32);
    builder.const_i32(size as i32);
    builder.store_aligned_i32(0);
}

/// Direccion efectiva con en cuenta el inmediato para RIP-relativo.
unsafe fn g_ea(
    builder: &mut WasmBuilder,
    regs: &mut LazyRegLocals64,
    page_base: u32,
    p: &GPlan,
    rex: &crate::cpu::x86_64::RexPrefix,
    insn_rip: u64,
    insn_start: u32,
    seg: u8,
) -> Option<WasmLocalI64> {
    use crate::cpu::memory;
    let md = p.modrm >> 6;
    let rm = p.modrm & 7;
    let ea = if md == 0 && rm == 5 {
        let disp = memory::read32s(page_base | (p.modrm_at + 1)) as i64;
        let next_rip = insn_rip.wrapping_add((p.end - insn_start) as u64);
        emit_rip(builder, next_rip.wrapping_add(disp as u64));
        builder.set_new_local_i64()
    }
    else {
        let mut off = p.modrm_at + 1;
        // gen_mem64_ea solo usa cur_rip/page_off para RIP-relativo, ya tratado arriba
        gen_mem64_ea(builder, regs, page_base, &mut off, rex, p.modrm, insn_rip, insn_start)?
    };
    if seg != 0 {
        // FS:/GS: base del segmento (TLS, canario de pila, datos por CPU del kernel)
        builder.get_local_i64(&ea);
        let base = if seg == 1 { &raw const CPU64.fs_base } else { &raw const CPU64.gs_base };
        builder.load_fixed_i64(base as u32);
        builder.add_i64();
        builder.set_local_i64(&ea);
    }
    Some(ea)
}

/// Emite la instruccion planificada. Devuelve el desplazamiento final.
unsafe fn g_emit(
    builder: &mut WasmBuilder,
    regs: &mut LazyRegLocals64,
    page_base: u32,
    p: &GPlan,
    rex: &crate::cpu::x86_64::RexPrefix,
    insn_rip: u64,
    insn_start: u32,
    cpl3: bool,
    seg: u8,
) -> Option<u32> {
    let mem = !p.acc_form && (p.modrm >> 6) != 3;
    let rm_reg = rex.extend_rm((p.modrm & 7) as u32);
    let size = p.size;
    let bytes = size / 8;

    if p.kind == GKind::Lea {
        // LEA no usa la base del segmento
        let ea = g_ea(builder, regs, page_base, p, rex, insn_rip, insn_start, 0)?;
        builder.get_local_i64(&ea);
        g_mask(builder, size);
        let v = builder.set_new_local_i64();
        g_store_reg(builder, regs, p.reg, size, rex.present, &v);
        builder.free_local_i64(v);
        builder.free_local_i64(ea);
        LAST_FLAGS = PREV_FLAGS; // LEA no toca los flags
        return Some(p.end);
    }

    // Puntero a memoria (antes de modificar ningun estado: puede salir por fallo de pagina)
    let writes_rm = p.rm_is_dst
        && match p.kind {
            GKind::Alu(k) => k != 7,
            GKind::Mov | GKind::IncDec(_) | GKind::Shift(..) | GKind::Rot(..) | GKind::Shxd(..) => true,
            GKind::Xadd | GKind::Cmpxchg | GKind::Setcc(_) => true,
            GKind::MovXmm(st) | GKind::Movbe(st) => st,
            GKind::MovHalf(op) => matches!(op, 0x13 | 0x17 | 0xD6),
            GKind::Bt(sub, _) => sub != 4,
            _ => false,
        };
    let neutral = matches!(
        p.kind,
        GKind::Mov | GKind::MovZx | GKind::MovSx | GKind::Lea | GKind::Cmov(_) | GKind::Setcc(_) | GKind::Leave
            | GKind::Cbw | GKind::Cwd | GKind::Push | GKind::CallInd | GKind::JmpInd | GKind::MovXmm(_)
            | GKind::MovHalf(_) | GKind::Movbe(_) | GKind::Bswap
    );
    DEFER_FLAGS = crate::jit::JIT64_DISABLE_MASK & (1 << 17) == 0
        && match p.kind {
            GKind::Alu(k) => k != 2 && k != 3,
            GKind::Test | GKind::IncDec(_) => true,
            _ => false,
        };
    if !neutral && !DEFER_FLAGS {
        flush_pending_flags(builder);
    }
    let mem_size = match p.kind {
        GKind::MovZx | GKind::MovSx => p.src_size,
        _ => size,
    };
    let ptr = if mem {
        let ea = g_ea(builder, regs, page_base, p, rex, insn_rip, insn_start, seg)?;
        let ptr = gen_vec_ptr(builder, &ea, mem_size / 8, writes_rm, cpl3);
        builder.free_local_i64(ea);
        Some(ptr)
    }
    else {
        None
    };
    let _ = bytes;

    // Operando r/m (o acumulador) y operando reg/inmediato
    let load_rm = |builder: &mut WasmBuilder, regs: &mut LazyRegLocals64, sz: u32| {
        if let Some(ref pt) = ptr {
            g_mem_load(builder, pt, sz);
        }
        else if p.acc_form {
            g_load_reg(builder, regs, 0, sz, rex.present);
        }
        else {
            g_load_reg(builder, regs, rm_reg, sz, rex.present);
        }
    };
    let store_rm = |builder: &mut WasmBuilder, regs: &mut LazyRegLocals64, v: &WasmLocalI64| {
        if let Some(ref pt) = ptr {
            g_mem_store(builder, pt, size, v);
        }
        else if p.acc_form {
            g_store_reg(builder, regs, 0, size, rex.present, v);
        }
        else {
            g_store_reg(builder, regs, rm_reg, size, rex.present, v);
        }
    };
    let imm = p.imm.map(|i| match size {
        8 => i & 0xFF,
        16 => i & 0xFFFF,
        32 => i & 0xFFFF_FFFF,
        _ => i,
    });

    match p.kind {
        GKind::Mov => {
            if p.rm_is_dst {
                match imm {
                    Some(i) => builder.const_i64(i as i64),
                    None => g_load_reg(builder, regs, p.reg, size, rex.present),
                }
                let v = builder.set_new_local_i64();
                store_rm(builder, regs, &v);
                builder.free_local_i64(v);
            }
            else {
                load_rm(builder, regs, size);
                let v = builder.set_new_local_i64();
                g_store_reg(builder, regs, p.reg, size, rex.present, &v);
                builder.free_local_i64(v);
            }
        },
        GKind::MovZx | GKind::MovSx => {
            load_rm(builder, regs, p.src_size);
            if p.kind == GKind::MovSx {
                let sh = 64 - p.src_size as i64;
                builder.const_i64(sh);
                builder.shl_i64();
                builder.const_i64(sh);
                builder.shr_s_i64();
                g_mask(builder, size);
            }
            let v = builder.set_new_local_i64();
            g_store_reg(builder, regs, p.reg, size, rex.present, &v);
            builder.free_local_i64(v);
        },
        GKind::Alu(_) | GKind::Test => {
            let k = match p.kind {
                GKind::Alu(k) => k,
                _ => 4,
            };
            // a = destino/primer operando, b = segundo
            let (a, b): (WasmLocalI64, Option<WasmLocalI64>);
            if p.rm_is_dst || p.acc_form {
                load_rm(builder, regs, size);
                a = builder.set_new_local_i64();
                b = match imm {
                    Some(_) => None,
                    None => {
                        g_load_reg(builder, regs, p.reg, size, rex.present);
                        Some(builder.set_new_local_i64())
                    },
                };
            }
            else {
                g_load_reg(builder, regs, p.reg, size, rex.present);
                a = builder.set_new_local_i64();
                load_rm(builder, regs, size);
                b = Some(builder.set_new_local_i64());
            }
            if k == 2 || k == 3 {
                // ADC/SBB: el CF de entrada queda en saved_cf (lo usan los flags perezosos)
                builder.call_fn0("jit64_save_cf");
            }
            builder.get_local_i64(&a);
            match &b {
                Some(l) => builder.get_local_i64(l),
                None => builder.const_i64(imm.unwrap() as i64),
            }
            match k {
                0 | 2 => builder.add_i64(),
                1 => builder.or_i64(),
                4 => builder.and_i64(),
                3 | 5 | 7 => builder.sub_i64(),
                _ => builder.xor_i64(),
            }
            if k == 2 || k == 3 {
                builder.load_fixed_i32((&raw const CPU64.lazy_flags.saved_cf) as u32);
                builder.extend_unsigned_i32_to_i64();
                if k == 2 { builder.add_i64() } else { builder.sub_i64() }
            }
            g_mask(builder, size);
            let res = builder.set_new_local_i64();
            let lk = match k {
                0 => 1,
                2 => 10,
                3 => 11,
                5 | 7 => 2,
                _ => 3,
            };
            g_lazy(builder, lk, size, &a, b.as_ref(), imm.unwrap_or(0), &res);
            let is_cmp = k == 7 || p.kind == GKind::Test;
            if !is_cmp {
                if p.rm_is_dst || p.acc_form {
                    store_rm(builder, regs, &res);
                }
                else {
                    g_store_reg(builder, regs, p.reg, size, rex.present, &res);
                }
            }
            builder.free_local_i64(res);
            builder.free_local_i64(a);
            if let Some(l) = b {
                builder.free_local_i64(l);
            }
        },
        GKind::IncDec(dec) => {
            emit_save_cf(builder);
            load_rm(builder, regs, size);
            let a = builder.set_new_local_i64();
            builder.get_local_i64(&a);
            builder.const_i64(1);
            if dec {
                builder.sub_i64();
            }
            else {
                builder.add_i64();
            }
            g_mask(builder, size);
            let res = builder.set_new_local_i64();
            g_lazy(builder, if dec { 5 } else { 4 }, size, &a, None, 1, &res);
            store_rm(builder, regs, &res);
            builder.free_local_i64(res);
            builder.free_local_i64(a);
        },
        GKind::Shift(sub, cnt) => {
            // SHL/SHR/SAR en cualquier tamano: se opera en 64 bits sobre el valor extendido
            // (con signo para SAR) y se enmascara; cuenta 0 = sin cambios de flags.
            load_rm(builder, regs, size);
            let a = builder.set_new_local_i64();
            let cnt_loc = match cnt {
                Some(_) => None,
                None => {
                    let rcx = regs.get(builder, 1);
                    builder.get_local_i64(&rcx);
                    builder.const_i64(if size == 64 { 63 } else { 31 });
                    builder.and_i64();
                    Some(builder.set_new_local_i64())
                },
            };
            if cnt == Some(0) {
                // sin efecto (salvo extender con ceros un registro de 32 bits)
                if size == 32 && ptr.is_none() {
                    g_store_reg(builder, regs, rm_reg, 32, rex.present, &a);
                }
            }
            else {
                builder.get_local_i64(&a);
                if sub == 7 && size < 64 {
                    let sh = 64 - size as i64;
                    builder.const_i64(sh);
                    builder.shl_i64();
                    builder.const_i64(sh);
                    builder.shr_s_i64();
                }
                match &cnt_loc {
                    Some(l) => builder.get_local_i64(l),
                    None => builder.const_i64(cnt.unwrap() as i64),
                }
                match sub {
                    5 => builder.shr_u_i64(),
                    7 => builder.shr_s_i64(),
                    _ => builder.shl_i64(),
                }
                g_mask(builder, size);
                let res = builder.set_new_local_i64();
                let kind = match sub {
                    5 => 7,
                    7 => 8,
                    _ => 6,
                };
                match &cnt_loc {
                    Some(l) => {
                        builder.get_local_i64(l);
                        builder.wrap_i64_to_i32();
                        builder.if_void();
                        g_lazy(builder, kind, size, &a, Some(l), 0, &res);
                        builder.block_end();
                    },
                    None => g_lazy(builder, kind, size, &a, None, cnt.unwrap() as u64, &res),
                }
                store_rm(builder, regs, &res);
                builder.free_local_i64(res);
            }
            if let Some(l) = cnt_loc {
                builder.free_local_i64(l);
            }
            builder.free_local_i64(a);
        },
        GKind::Cmov(cc) => {
            // el operando fuente se lee siempre (como en el hardware); 32 bits extiende con
            // ceros aunque la condicion sea falsa
            load_rm(builder, regs, size);
            let v = builder.set_new_local_i64();
            // Cargar el destino en la cache de registros ANTES de la rama: si se cargara
            // dentro (al escribirlo), en la rama no tomada el local quedaria a 0.
            let _ = regs.get(builder, p.reg);
            emit_cc(builder, cc);
            builder.if_void();
            g_store_reg(builder, regs, p.reg, size, rex.present, &v);
            if size == 32 {
                builder.else_();
                g_load_reg(builder, regs, p.reg, 32, rex.present);
                builder.set_local_i64(&v);
                g_store_reg(builder, regs, p.reg, 32, rex.present, &v);
            }
            builder.block_end();
            builder.free_local_i64(v);
        },
        GKind::Leave => {
            // RSP = RBP; RBP = pop()
            let rbp = regs.get(builder, 5);
            builder.get_local_i64(&rbp);
            let addr = builder.set_new_local_i64();
            let pt = gen_vec_ptr(builder, &addr, 8, false, cpl3);
            builder.get_local(&pt);
            builder.load_unaligned_i64(0);
            let v = builder.set_new_local_i64();
            builder.get_local_i64(&addr);
            builder.const_i64(8);
            builder.add_i64();
            regs.set_i64(builder, 4);
            builder.get_local_i64(&v);
            regs.set_i64(builder, 5);
            builder.free_local_i64(v);
            builder.free_local(pt);
            builder.free_local_i64(addr);
        },
        GKind::Xadd => {
            // TEMP = DEST + SRC; SRC = DEST; DEST = TEMP
            load_rm(builder, regs, size);
            let a = builder.set_new_local_i64();
            g_load_reg(builder, regs, p.reg, size, rex.present);
            let b = builder.set_new_local_i64();
            builder.get_local_i64(&a);
            builder.get_local_i64(&b);
            builder.add_i64();
            g_mask(builder, size);
            let res = builder.set_new_local_i64();
            g_lazy(builder, 1, size, &a, Some(&b), 0, &res);
            g_store_reg(builder, regs, p.reg, size, rex.present, &a);
            store_rm(builder, regs, &res);
            builder.free_local_i64(res);
            builder.free_local_i64(b);
            builder.free_local_i64(a);
        },
        GKind::Cmpxchg => {
            load_rm(builder, regs, size);
            let a = builder.set_new_local_i64();
            g_load_reg(builder, regs, 0, size, rex.present);
            let acc = builder.set_new_local_i64();
            builder.get_local_i64(&acc);
            builder.get_local_i64(&a);
            builder.sub_i64();
            g_mask(builder, size);
            let res = builder.set_new_local_i64();
            g_lazy(builder, 2, size, &acc, Some(&a), 0, &res);
            g_load_reg(builder, regs, p.reg, size, rex.present);
            let src = builder.set_new_local_i64();
            // registros que se escriben dentro de las ramas: cargarlos antes
            let _ = regs.get(builder, 0);
            if ptr.is_none() {
                // AH..BH (8 bits sin REX) viven en RAX..RBX
                let r = if size == 8 && !rex.present && (4..8).contains(&rm_reg) { rm_reg - 4 } else { rm_reg };
                let _ = regs.get(builder, r);
            }
            builder.get_local_i64(&acc);
            builder.get_local_i64(&a);
            builder.eq_i64();
            builder.if_void();
            store_rm(builder, regs, &src);
            builder.else_();
            if ptr.is_some() {
                store_rm(builder, regs, &a); // el hardware reescribe el valor leido
            }
            g_store_reg(builder, regs, 0, size, rex.present, &a);
            builder.block_end();
            builder.free_local_i64(src);
            builder.free_local_i64(res);
            builder.free_local_i64(acc);
            builder.free_local_i64(a);
        },
        GKind::Bt(sub, imm_bit) => {
            load_rm(builder, regs, size);
            let v = builder.set_new_local_i64();
            match imm_bit {
                Some(b) => builder.const_i64(b as i64),
                None => {
                    g_load_reg(builder, regs, p.reg, size, rex.present);
                    builder.const_i64(size as i64 - 1);
                    builder.and_i64();
                },
            }
            let bit = builder.set_new_local_i64();
            builder.get_local_i64(&v);
            builder.get_local_i64(&bit);
            builder.shr_u_i64();
            builder.const_i64(1);
            builder.and_i64();
            builder.wrap_i64_to_i32();
            builder.call_fn1("jit64_set_cf");
            if sub != 4 {
                builder.get_local_i64(&v);
                builder.const_i64(1);
                builder.get_local_i64(&bit);
                builder.shl_i64();
                match sub {
                    5 => builder.or_i64(),
                    6 => {
                        builder.const_i64(-1);
                        builder.xor_i64();
                        builder.and_i64();
                    },
                    _ => builder.xor_i64(),
                }
                let nv = builder.set_new_local_i64();
                store_rm(builder, regs, &nv);
                builder.free_local_i64(nv);
            }
            builder.free_local_i64(bit);
            builder.free_local_i64(v);
        },
        GKind::Mul1(signed) => {
            builder.const_i32((&raw const crate::cpu::x86_64::JIT64_MUL_B) as i32);
            load_rm(builder, regs, size);
            builder.store_aligned_i64(0);
            g_load_reg(builder, regs, 0, size, rex.present);
            builder.const_i32(size as i32 | if signed { 0x100 } else { 0 });
            builder.call_fn2_i64_i32_ret_i64("jit64_mul1");
            let lo = builder.set_new_local_i64();
            if size == 8 {
                g_store_reg(builder, regs, 0, 16, rex.present, &lo);
            }
            else {
                builder.load_fixed_i64((&raw const crate::cpu::x86_64::JIT64_MUL_HI) as u32);
                let hi = builder.set_new_local_i64();
                g_store_reg(builder, regs, 0, size, rex.present, &lo);
                g_store_reg(builder, regs, 2, size, rex.present, &hi);
                builder.free_local_i64(hi);
            }
            builder.free_local_i64(lo);
        },
        GKind::Imul3 => {
            builder.const_i32((&raw const crate::cpu::x86_64::JIT64_MUL_B) as i32);
            match imm {
                Some(i) => builder.const_i64(i as i64),
                None => load_rm(builder, regs, size),
            }
            builder.store_aligned_i64(0);
            if imm.is_some() {
                load_rm(builder, regs, size);
            }
            else {
                g_load_reg(builder, regs, p.reg, size, rex.present);
            }
            builder.const_i32(size as i32);
            builder.call_fn2_i64_i32_ret_i64("jit64_imul");
            let v = builder.set_new_local_i64();
            g_store_reg(builder, regs, p.reg, size, rex.present, &v);
            builder.free_local_i64(v);
        },
        GKind::Setcc(cc) => {
            emit_cc(builder, cc);
            builder.extend_unsigned_i32_to_i64();
            let v = builder.set_new_local_i64();
            store_rm(builder, regs, &v);
            builder.free_local_i64(v);
        },
        GKind::Rot(sub, cnt) => {
            load_rm(builder, regs, size);
            let a = builder.set_new_local_i64();
            if cnt == Some(0) {
                if size == 32 && ptr.is_none() {
                    g_store_reg(builder, regs, rm_reg, 32, rex.present, &a);
                }
            }
            else {
                let c = match cnt {
                    Some(c) => {
                        builder.const_i64(c as i64);
                        builder.set_new_local_i64()
                    },
                    None => {
                        let rcx = regs.get(builder, 1);
                        builder.get_local_i64(&rcx);
                        builder.const_i64(if size == 64 { 63 } else { 31 });
                        builder.and_i64();
                        builder.set_new_local_i64()
                    },
                };
                // (v << c) | (v >> (size - c)) (rol) o al reves (ror); c = 0 da v
                let (first_left, _) = (sub == 0, ());
                builder.get_local_i64(&a);
                builder.get_local_i64(&c);
                if first_left { builder.shl_i64() } else { builder.shr_u_i64() }
                builder.get_local_i64(&a);
                builder.const_i64(size as i64);
                builder.get_local_i64(&c);
                builder.sub_i64();
                if first_left { builder.shr_u_i64() } else { builder.shl_i64() }
                builder.or_i64();
                g_mask(builder, size);
                let res = builder.set_new_local_i64();
                if size == 32 {
                    // v >> 32 (c = 0) es 0 en i64, v << 32 se enmascara: correcto
                }
                // flags CF/OF (solo si c != 0)
                if cnt.is_none() {
                    builder.get_local_i64(&c);
                    builder.wrap_i64_to_i32();
                    builder.if_void();
                }
                let top = size as i64 - 1;
                if sub == 0 {
                    // CF = bit 0; OF = msb ^ CF
                    builder.get_local_i64(&res);
                    builder.const_i64(1);
                    builder.and_i64();
                    builder.get_local_i64(&res);
                    builder.const_i64(top);
                    builder.shr_u_i64();
                    builder.get_local_i64(&res);
                    builder.xor_i64();
                    builder.const_i64(1);
                    builder.and_i64();
                    builder.const_i64(1);
                    builder.shl_i64();
                    builder.or_i64();
                }
                else {
                    // CF = msb; OF = msb ^ bit(size-2)
                    builder.get_local_i64(&res);
                    builder.const_i64(top);
                    builder.shr_u_i64();
                    builder.const_i64(1);
                    builder.and_i64();
                    builder.get_local_i64(&res);
                    builder.const_i64(top);
                    builder.shr_u_i64();
                    builder.get_local_i64(&res);
                    builder.const_i64(top - 1);
                    builder.shr_u_i64();
                    builder.xor_i64();
                    builder.const_i64(1);
                    builder.and_i64();
                    builder.const_i64(1);
                    builder.shl_i64();
                    builder.or_i64();
                }
                builder.wrap_i64_to_i32();
                builder.call_fn1("jit64_set_cf_of");
                if cnt.is_none() {
                    builder.block_end();
                }
                store_rm(builder, regs, &res);
                builder.free_local_i64(res);
                builder.free_local_i64(c);
            }
            builder.free_local_i64(a);
        },
        GKind::Shxd(is_shrd, cnt) => {
            if cnt == Some(0) {
                // sin efecto
            }
            else {
                load_rm(builder, regs, size);
                let d = builder.set_new_local_i64();
                g_load_reg(builder, regs, p.reg, size, rex.present);
                let sv = builder.set_new_local_i64();
                let c = match cnt {
                    Some(c) => {
                        builder.const_i64(c as i64);
                        builder.set_new_local_i64()
                    },
                    None => {
                        let rcx = regs.get(builder, 1);
                        builder.get_local_i64(&rcx);
                        builder.const_i64(if size == 64 { 63 } else { 31 });
                        builder.and_i64();
                        builder.set_new_local_i64()
                    },
                };
                if cnt.is_none() {
                    if ptr.is_none() {
                        let _ = regs.get(builder, rm_reg);
                    }
                    builder.get_local_i64(&c);
                    builder.wrap_i64_to_i32();
                    builder.if_void();
                }
                builder.get_local_i64(&d);
                builder.get_local_i64(&c);
                if is_shrd { builder.shr_u_i64() } else { builder.shl_i64() }
                builder.get_local_i64(&sv);
                builder.const_i64(size as i64);
                builder.get_local_i64(&c);
                builder.sub_i64();
                if is_shrd { builder.shl_i64() } else { builder.shr_u_i64() }
                builder.or_i64();
                g_mask(builder, size);
                let res = builder.set_new_local_i64();
                g_lazy(builder, if is_shrd { 7 } else { 6 }, size, &d, Some(&c), 0, &res);
                store_rm(builder, regs, &res);
                if cnt.is_none() {
                    builder.block_end();
                }
                builder.free_local_i64(res);
                builder.free_local_i64(c);
                builder.free_local_i64(sv);
                builder.free_local_i64(d);
            }
        },
        GKind::Push => {
            // valor (inmediato o r/m leido antes de mover RSP), luego RSP -= 8 y escribir
            match imm {
                Some(i) => builder.const_i64(i as i64),
                None => load_rm(builder, regs, 64),
            }
            let v = builder.set_new_local_i64();
            let rsp = regs.get(builder, 4);
            builder.get_local_i64(&rsp);
            builder.const_i64(8);
            builder.sub_i64();
            let addr = builder.set_new_local_i64();
            let pt = gen_vec_ptr(builder, &addr, 8, true, cpl3);
            builder.get_local(&pt);
            builder.get_local_i64(&v);
            builder.store_unaligned_i64(0);
            builder.get_local_i64(&addr);
            regs.set_i64(builder, 4);
            builder.free_local(pt);
            builder.free_local_i64(addr);
            builder.free_local_i64(v);
        },
        GKind::CallInd | GKind::JmpInd => {
            load_rm(builder, regs, 64);
            let target = builder.set_new_local_i64();
            if p.kind == GKind::CallInd {
                let rsp = regs.get(builder, 4);
                builder.get_local_i64(&rsp);
                builder.const_i64(8);
                builder.sub_i64();
                let addr = builder.set_new_local_i64();
                let pt = gen_vec_ptr(builder, &addr, 8, true, cpl3);
                builder.get_local(&pt);
                emit_rip(builder, insn_rip.wrapping_add((p.end - insn_start) as u64));
                builder.store_unaligned_i64(0);
                builder.get_local_i64(&addr);
                regs.set_i64(builder, 4);
                builder.free_local(pt);
                builder.free_local_i64(addr);
            }
            builder.const_i32((&CPU64.rip as *const u64) as i32);
            builder.get_local_i64(&target);
            builder.store_aligned_i64(0);
            builder.free_local_i64(target);
        },
        GKind::MovXmm(store) => {
            let x = vreg_addr(p.reg, false);
            if store {
                builder.load_fixed_i64(x);
                g_mask(builder, size);
                let v = builder.set_new_local_i64();
                store_rm(builder, regs, &v);
                builder.free_local_i64(v);
            }
            else {
                load_rm(builder, regs, size);
                let v = builder.set_new_local_i64();
                builder.const_i32(x as i32);
                builder.get_local_i64(&v);
                builder.store_aligned_i64(0);
                builder.const_i32(x as i32 + 8);
                builder.const_i64(0);
                builder.store_aligned_i64(0);
                builder.free_local_i64(v);
            }
        },
        GKind::MovHalf(op) => {
            // registro xmm del campo reg y, en la forma de registro, el del campo r/m
            let x = vreg_addr(p.reg, false);
            let y = vreg_addr(rm_reg, false);
            match (op, &ptr) {
                (0x13 | 0x17 | 0xD6, Some(pt)) => {
                    builder.get_local(pt);
                    builder.load_fixed_i64(if op == 0x17 { x + 8 } else { x });
                    builder.store_unaligned_i64(0);
                },
                (0xD6, None) => {
                    builder.const_i32(y as i32);
                    builder.load_fixed_i64(x);
                    builder.store_aligned_i64(0);
                    builder.const_i32(y as i32 + 8);
                    builder.const_i64(0);
                    builder.store_aligned_i64(0);
                },
                (_, src) => {
                    // MOVLPS/MOVHPS (memoria), MOVHLPS (12) y MOVLHPS (16) entre registros
                    builder.const_i32(if op == 0x16 { x + 8 } else { x } as i32);
                    match src {
                        Some(pt) => {
                            builder.get_local(pt);
                            builder.load_unaligned_i64(0);
                        },
                        None => builder.load_fixed_i64(if op == 0x12 { y + 8 } else { y }),
                    }
                    builder.store_aligned_i64(0);
                },
            }
        },
        GKind::Movbe(_) | GKind::Bswap => {
            if p.kind == GKind::Movbe(false) {
                load_rm(builder, regs, size);
            }
            else {
                // rex.present = true: aqui el registro nunca es AH..BH (tamano >= 16)
                g_load_reg(builder, regs, p.reg, size, true);
            }
            emit_bswap(builder, size);
            let v = builder.set_new_local_i64();
            if p.kind == GKind::Movbe(true) {
                store_rm(builder, regs, &v);
            }
            else {
                g_store_reg(builder, regs, p.reg, size, true, &v);
            }
            builder.free_local_i64(v);
        },
        GKind::Pushf => {
            let rsp = regs.get(builder, 4);
            builder.get_local_i64(&rsp);
            builder.const_i64(8);
            builder.sub_i64();
            let addr = builder.set_new_local_i64();
            let pt = gen_vec_ptr(builder, &addr, 8, true, cpl3);
            builder.call_fn0_ret_i64("jit64_get_rflags");
            let f = builder.set_new_local_i64();
            builder.get_local(&pt);
            builder.get_local_i64(&f);
            builder.store_unaligned_i64(0);
            builder.get_local_i64(&addr);
            regs.set_i64(builder, 4);
            builder.free_local_i64(f);
            builder.free_local(pt);
            builder.free_local_i64(addr);
        },
        GKind::Cbw | GKind::Cwd => {
            let half = size / 2;
            g_load_reg(builder, regs, 0, if p.kind == GKind::Cbw { half } else { size }, rex.present);
            let sh = 64 - if p.kind == GKind::Cbw { half } else { size } as i64;
            builder.const_i64(sh);
            builder.shl_i64();
            builder.const_i64(sh);
            builder.shr_s_i64();
            if p.kind == GKind::Cwd {
                builder.const_i64(63);
                builder.shr_s_i64();
            }
            g_mask(builder, size);
            let v = builder.set_new_local_i64();
            g_store_reg(builder, regs, if p.kind == GKind::Cbw { 0 } else { 2 }, size, rex.present, &v);
            builder.free_local_i64(v);
        },
        _ => return None,
    }
    if let Some(pt) = ptr {
        builder.free_local(pt);
    }
    match p.kind {
        GKind::Mov | GKind::MovZx | GKind::MovSx | GKind::Lea | GKind::Cmov(_) | GKind::Setcc(_)
        | GKind::Leave | GKind::Cbw | GKind::Cwd | GKind::Push | GKind::MovXmm(_)
        | GKind::MovHalf(_) | GKind::Movbe(_) | GKind::Bswap => LAST_FLAGS = PREV_FLAGS,
        // fijados dentro de un `if` en tiempo de ejecucion (cuenta CL) o por ayudantes
        GKind::Shift(_, None) | GKind::Shxd(_, None) => LAST_FLAGS = None,
        GKind::Shift(_, Some(0)) | GKind::Shxd(_, Some(0)) => LAST_FLAGS = PREV_FLAGS,
        _ => {},
    }
    Some(p.end)
}

/// Invierte los bytes del i64 de la pila (valor de `size` bits sin signo)
fn emit_bswap(builder: &mut WasmBuilder, size: u32) {
    for (mask, sh) in [(0x00FF_00FF_00FF_00FFu64, 8), (0x0000_FFFF_0000_FFFF, 16), (0xFFFF_FFFF, 32)] {
        let v = builder.set_new_local_i64();
        builder.get_local_i64(&v);
        builder.const_i64(mask as i64);
        builder.and_i64();
        builder.const_i64(sh);
        builder.shl_i64();
        builder.get_local_i64(&v);
        builder.const_i64(sh);
        builder.shr_u_i64();
        builder.const_i64(mask as i64);
        builder.and_i64();
        builder.or_i64();
        builder.free_local_i64(v);
    }
    if size < 64 {
        builder.const_i64(64 - size as i64);
        builder.shr_u_i64();
    }
}

/// Operacion binaria SSE2/AVX2 sobre dos v128 en la pila (a = destino/vvvv, b = origen) ->
/// resultado en la pila. Devuelve false si el opcode (mapa 0F, prefijo 66) no se soporta.
/// Numeros de opcode Wasm SIMD: comparaciones i8x16 0x23.., i16x8 0x2D.., i32x4 0x37..
fn emit_simd_bin(builder: &mut WasmBuilder, op: u8) -> bool {
    // desempaquetados: shuffle de a(0..15) y b(16..31)
    let unpck = |lo: bool, w: usize| -> [u8; 16] {
        let mut l = [0u8; 16];
        let base = if lo { 0 } else { 8 };
        let mut i = 0;
        let mut k = 0;
        while i < 16 {
            for j in 0..w {
                l[i + j] = (base + k + j) as u8;
                l[i + w + j] = (16 + base + k + j) as u8;
            }
            i += 2 * w;
            k += w;
        }
        l
    };
    match op {
        0x60 => builder.i8x16_shuffle(&unpck(true, 1)),
        0x61 => builder.i8x16_shuffle(&unpck(true, 2)),
        0x62 => builder.i8x16_shuffle(&unpck(true, 4)),
        0x6C => builder.i8x16_shuffle(&unpck(true, 8)),
        0x68 => builder.i8x16_shuffle(&unpck(false, 1)),
        0x69 => builder.i8x16_shuffle(&unpck(false, 2)),
        0x6A => builder.i8x16_shuffle(&unpck(false, 4)),
        0x6D => builder.i8x16_shuffle(&unpck(false, 8)),
        // ANDN (DF/55) lo emiten los llamadores: necesita los operandos en otro orden
        0xDF | 0x55 => return false,
        _ => {
            let w = match op {
                0x74 => 0x23,
                0x75 => 0x2D,
                0x76 => 0x37,
                0x64 => 0x27,
                0x65 => 0x31,
                0x66 => 0x3B,
                0xDA => 0x77,
                0xDE => 0x79,
                0xEA => 0x96,
                0xEE => 0x98,
                0xDB | 0x54 => 0x4E,
                0xEB | 0x56 => 0x50,
                0xEF | 0x57 => 0x51,
                0xF8 => 0x71,
                0xF9 => 0x91,
                0xFA => 0xB1,
                0xFB => 0xD1,
                0xFC => 0x6E,
                0xFD => 0x8E,
                0xFE => 0xAE,
                0xD4 => 0xCE,
                0xD8 => 0x73,
                0xD9 => 0x93,
                0xDC => 0x70,
                0xDD => 0x90,
                0xE8 => 0x72,
                0xE9 => 0x92,
                0xEC => 0x6F,
                0xED => 0x8F,
                0xE0 => 0x7B,
                0xE3 => 0x9B,
                0xD5 => 0x95,
                _ => return false,
            };
            builder.simd_op(w);
        },
    }
    true
}

/// true si emit_simd_bin (o ANDN, tratado aparte) soporta el opcode 66 0F xx
fn simd_bin_supported(op: u8) -> bool {
    matches!(
        op,
        0x60 | 0x61 | 0x62 | 0x6C | 0x68 | 0x69 | 0x6A | 0x6D | 0xDF | 0x74 | 0x75 | 0x76 | 0x64 | 0x65
            | 0x66 | 0xDA | 0xDE | 0xEA | 0xEE | 0xDB | 0xEB | 0xEF | 0xF8 | 0xF9 | 0xFA | 0xFB | 0xFC
            | 0xFD | 0xFE | 0xD4 | 0xD8 | 0xD9 | 0xDC | 0xDD | 0xE8 | 0xE9 | 0xEC | 0xED | 0xE0 | 0xE3
            | 0xD5
    )
}

/// SSE2 heredado `66 [REX] 0F op /r` (destino xmm = destino op origen), 128 bits; la mitad
/// alta del YMM no cambia. El acceso a memoria no comprueba alineacion.
unsafe fn compile_sse66_bin(
    builder: &mut WasmBuilder,
    regs: &mut LazyRegLocals64,
    page_base: u32,
    off: &mut u32, // apunta al byte del opcode tras 0F
    rex: &crate::cpu::x86_64::RexPrefix,
    cur_rip: u64,
    insn_start: u32,
    cpl3: bool,
) -> Option<()> {
    use crate::cpu::memory;
    let rd = |o: u32| -> u8 { if o < 0x1000 { memory::read8(page_base | o) as u8 } else { 0 } };
    let op = rd(*off);
    if !simd_bin_supported(op) || *off + 1 >= 0x1000 {
        return None;
    }
    let modrm = rd(*off + 1);
    let md = modrm >> 6;
    if md == 0 && (modrm & 7) == 5 {
        // RIP-relativo: gen_mem64_ea calcula bien la siguiente RIP (no hay inmediato)
    }
    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
    let mut p = *off + 2;
    let ptr = if md != 3 {
        let ea = gen_mem64_ea(builder, regs, page_base, &mut p, rex, modrm, cur_rip, insn_start)?;
        let ptr = gen_vec_ptr(builder, &ea, 16, false, cpl3);
        builder.free_local_i64(ea);
        Some(ptr)
    }
    else {
        None
    };
    let push_src = |builder: &mut WasmBuilder| match &ptr {
        Some(pt) => {
            builder.get_local(pt);
            builder.v128_load(0);
        },
        None => {
            builder.const_i32(vreg_addr(rex.extend_rm((modrm & 7) as u32), false) as i32);
            builder.v128_load(0);
        },
    };
    builder.const_i32(vreg_addr(reg, false) as i32);
    if op == 0xDF {
        // PANDN: (~dst) & src == andnot(src, dst)
        push_src(builder);
        builder.const_i32(vreg_addr(reg, false) as i32);
        builder.v128_load(0);
        builder.v128_andnot();
    }
    else {
        builder.const_i32(vreg_addr(reg, false) as i32);
        builder.v128_load(0);
        push_src(builder);
        emit_simd_bin(builder, op);
    }
    builder.v128_store(0);
    if let Some(pt) = ptr {
        builder.free_local(pt);
    }
    *off = p;
    Some(())
}

/// MOVUPS/MOVUPD/MOVAPS/MOVAPD (0F 10/11/28/29), MOVSS/MOVSD y MOVDQA/MOVDQU (0F 6F/7F) sin VEX.
/// La mitad alta del YMM no cambia. Las formas alineadas dejan que el interprete de el #GP.
unsafe fn compile_sse_mov(
    builder: &mut WasmBuilder,
    regs: &mut LazyRegLocals64,
    page_base: u32,
    off: &mut u32, // apunta al byte del opcode tras 0F
    rex: &crate::cpu::x86_64::RexPrefix,
    cur_rip: u64,
    insn_start: u32,
    cpl3: bool,
    pp: u8, // 0 ninguno, 1 = 66, 2 = F3, 3 = F2
) -> Option<()> {
    use crate::cpu::memory;
    if *off + 1 >= 0x1000 {
        return None;
    }
    let op = memory::read8(page_base | *off) as u8;
    let (store, size, aligned) = match (op, pp) {
        (0x10 | 0x11, 0 | 1) => (op == 0x11, 16, false),
        (0x10 | 0x11, 2) => (op == 0x11, 4, false),
        (0x10 | 0x11, 3) => (op == 0x11, 8, false),
        (0x28 | 0x29, 0 | 1) => (op == 0x29, 16, true),
        (0x6F | 0x7F, 1 | 2) => (op == 0x7F, 16, pp == 1),
        _ => return None,
    };
    let modrm = memory::read8(page_base | (*off + 1)) as u8;
    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
    let rm = rex.extend_rm((modrm & 7) as u32);
    let mut p = *off + 2;
    let is_reg = modrm >> 6 == 3;
    let ptr = if is_reg {
        None
    }
    else {
        let ea = gen_mem64_ea(builder, regs, page_base, &mut p, rex, modrm, cur_rip, insn_start)?;
        if aligned {
            builder.get_local_i64(&ea);
            builder.wrap_i64_to_i32();
            builder.const_i32(15);
            builder.and_i32();
            builder.if_void();
            emit_retry_in_interpreter(builder);
            builder.block_end();
        }
        let ptr = gen_vec_ptr(builder, &ea, size, store, cpl3);
        builder.free_local_i64(ea);
        Some(ptr)
    };
    let push = |builder: &mut WasmBuilder, r: u32, mem: bool| match (&ptr, mem) {
        (Some(pt), true) => builder.get_local(pt),
        _ => builder.const_i32(vreg_addr(r, false) as i32),
    };
    let (dst, src) = if store { (rm, reg) } else { (reg, rm) };
    push(builder, dst, store);
    push(builder, src, !store);
    match size {
        16 => {
            builder.v128_load(0);
            builder.v128_store(0);
        },
        8 => {
            builder.load_unaligned_i64(0);
            builder.store_unaligned_i64(0);
        },
        _ => {
            builder.load_unaligned_i32(0);
            builder.store_unaligned_i32(0);
        },
    }
    if !store && !is_reg && size != 16 {
        // MOVSS/MOVSD desde memoria ponen a cero el resto del registro
        if size == 4 {
            builder.const_i32((vreg_addr(reg, false) + 4) as i32);
            builder.const_i32(0);
            builder.store_aligned_i32(0);
        }
        builder.const_i32((vreg_addr(reg, false) + 8) as i32);
        builder.const_i64(0);
        builder.store_aligned_i64(0);
    }
    if let Some(pt) = ptr {
        builder.free_local(pt);
    }
    *off = p;
    Some(())
}

/// Sale del bloque con RIP en la instruccion actual para que la ejecute el interprete.
unsafe fn emit_retry_in_interpreter(builder: &mut WasmBuilder) {
    if !CUR_REGS.is_null() {
        (*CUR_REGS).emit_store_dirty(builder);
    }
    builder.const_i32((&CPU64.rip as *const u64) as i32);
    emit_rip(builder, CUR_INSTR_RIP);
    builder.store_aligned_i64(0);
    builder.const_i32((&raw const crate::cpu::x86_64::JIT64_FAULT) as i32);
    builder.const_i32(1);
    builder.store_aligned_i32(0);
    builder.return_();
}

/// Desplazamiento por inmediato de grupo 12/13/14 (0F 71/72/73) sobre el v128 de la pila.
/// Devuelve false si no se soporta. Cuenta >= ancho: ceros (logicos) o signo (aritmeticos).
fn emit_vec_shift_imm(builder: &mut WasmBuilder, op: u8, sub: u8, n: u8) -> bool {
    let (bits, shl, shr_u, shr_s) = match op {
        0x71 => (16u32, 0x8B, 0x8D, Some(0x8C)),
        0x72 => (32, 0xAB, 0xAD, Some(0xAC)),
        0x73 => (64, 0xCB, 0xCD, None),
        _ => return false,
    };
    if op == 0x73 && (sub == 3 || sub == 7) {
        // PSRLDQ/PSLLDQ: bytes
        let n = n as usize;
        let mut lanes = [16u8; 16];
        for i in 0..16 {
            if sub == 3 {
                if i + n < 16 {
                    lanes[i] = (i + n) as u8;
                }
            }
            else if i >= n {
                lanes[i] = (i - n) as u8;
            }
        }
        builder.v128_const_zero();
        builder.i8x16_shuffle(&lanes);
        return true;
    }
    let w = match sub {
        2 => shr_u,
        6 => shl,
        4 => match shr_s {
            Some(x) => x,
            None => return false,
        },
        _ => return false,
    };
    if (n as u32) >= bits {
        if sub == 4 {
            builder.const_i32(bits as i32 - 1);
            builder.simd_op(w);
        }
        else {
            // resultado cero: AND con un vector nulo (sin necesitar `drop`)
            builder.v128_const_zero();
            builder.v128_and();
        }
        return true;
    }
    builder.const_i32(n as i32);
    builder.simd_op(w);
    true
}

/// Flags perezosos conocidos en tiempo de compilacion: (tipo, tamano) que dejo la ultima
/// instruccion que los fijo de forma incondicional (o None si no se sabe). PREV_FLAGS es el
/// estado al empezar la instruccion actual (lo que vera un Jcc/CMOVcc/SETcc).
static mut LAST_FLAGS: Option<(u32, u32)> = None;
static mut PREV_FLAGS: Option<(u32, u32)> = None;

/// Flags de la ultima operacion aritmetica guardados solo en locales de Wasm: la mayoria los pisa
/// la siguiente operacion sin que nadie los lea, y escribirlos en memoria eran cinco escrituras
/// por instruccion. Se vuelcan a CPU64.lazy_flags al salir del bloque (salidas laterales, fallos
/// de pagina, fin) y antes de cualquier instruccion que los lea por otra via.
struct PendingFlags {
    kind: u32,
    size: u32,
    op2_const: Option<u64>,
}
static mut PENDING_FLAGS: Option<PendingFlags> = None;
/// locales [op1, op2, res], reservados hasta el final de la funcion
static mut PENDING_LOCALS: Option<[WasmLocalI64; 3]> = None;
/// g_lazy puede dejar los flags pendientes (la instruccion los fija de forma incondicional)
static mut DEFER_FLAGS: bool = false;

/// Escribe los flags pendientes en memoria sin olvidarlos (salidas laterales y fallos).
#[allow(static_mut_refs)]
unsafe fn emit_pending_flags(builder: &mut WasmBuilder) {
    let Some(f) = &PENDING_FLAGS else { return };
    let l = PENDING_LOCALS.as_ref().unwrap();
    builder.const_i32((&raw const CPU64.lazy_flags.op1) as i32);
    builder.get_local_i64(&l[0]);
    builder.store_aligned_i64(0);
    builder.const_i32((&raw const CPU64.lazy_flags.op2) as i32);
    match f.op2_const {
        Some(c) => builder.const_i64(c as i64),
        None => builder.get_local_i64(&l[1]),
    }
    builder.store_aligned_i64(0);
    builder.const_i32((&raw const CPU64.lazy_flags.res) as i32);
    builder.get_local_i64(&l[2]);
    builder.store_aligned_i64(0);
    builder.const_i32((&raw const CPU64.lazy_flags.op_kind) as i32);
    builder.const_i32(f.kind as i32);
    builder.store_aligned_i32(0);
    builder.const_i32((&raw const CPU64.lazy_flags.op_size) as i32);
    builder.const_i32(f.size as i32);
    builder.store_aligned_i32(0);
}

/// Escribe los flags pendientes en memoria; desde aqui el valor bueno es el de la memoria.
unsafe fn flush_pending_flags(builder: &mut WasmBuilder) {
    emit_pending_flags(builder);
    PENDING_FLAGS = None;
}

/// Empuja op1 (0), op2 (1) o res (2) de los flags perezosos: del local si estan pendientes.
#[allow(static_mut_refs)]
unsafe fn push_flag_operand(builder: &mut WasmBuilder, which: usize) {
    if let Some(f) = &PENDING_FLAGS {
        if which == 1 {
            if let Some(c) = f.op2_const {
                builder.const_i64(c as i64);
                return;
            }
        }
        builder.get_local_i64(&PENDING_LOCALS.as_ref().unwrap()[which]);
        return;
    }
    let a = match which {
        0 => &raw const CPU64.lazy_flags.op1,
        1 => &raw const CPU64.lazy_flags.op2,
        _ => &raw const CPU64.lazy_flags.res,
    };
    builder.load_fixed_i64(a as u32);
}

/// Guarda el CF actual en saved_cf (antes de INC/DEC, que lo conservan).
unsafe fn emit_save_cf(builder: &mut WasmBuilder) {
    match PREV_FLAGS {
        // INC/DEC anterior: saved_cf ya es el CF actual
        Some((4 | 5, _)) => {},
        Some((1 | 2 | 3, _)) if crate::jit::JIT64_DISABLE_MASK & (1 << 17) == 0 => {
            builder.const_i32((&raw const CPU64.lazy_flags.saved_cf) as i32);
            emit_cc(builder, 2);
            builder.store_aligned_i32(0);
        },
        _ => {
            flush_pending_flags(builder);
            builder.call_fn0("jit64_save_cf");
        },
    }
}

/// Empuja (i32) la condicion `cc` evaluada en linea a partir de lazy_flags si el tipo de la
/// ultima operacion es conocido; si no, llama a jit64_eval_cc.
unsafe fn emit_cc(builder: &mut WasmBuilder, cc: u8) {
    if crate::jit::JIT64_DISABLE_MASK & (1 << 27) == 0 {
        if let Some((kind, size)) = PREV_FLAGS {
            if emit_cc_inline(builder, cc, kind, size) {
                return;
            }
        }
    }
    flush_pending_flags(builder);
    builder.const_i32(cc as i32);
    builder.call_fn1_ret("jit64_eval_cc");
}

unsafe fn emit_cc_inline(builder: &mut WasmBuilder, cc: u8, kind: u32, size: u32) -> bool {
    let (op1, op2, res) = (0, 1, 2);
    let top = size as i64 - 1;
    let zero = |b: &mut WasmBuilder| {
        push_flag_operand(b, res);
        b.eqz_i64();
    };
    let sign = |b: &mut WasmBuilder| {
        push_flag_operand(b, res);
        b.const_i64(top);
        b.shr_u_i64();
        b.wrap_i64_to_i32();
        b.const_i32(1);
        b.and_i32();
    };
    let not = |b: &mut WasmBuilder| b.eqz_i32();
    let supported = match kind {
        2 => !matches!(cc, 0 | 1 | 0xA | 0xB),
        3 => !matches!(cc, 0 | 1 | 0xA | 0xB),
        1 => matches!(cc, 2..=9),
        4 | 5 => matches!(cc, 4 | 5 | 8 | 9),
        _ => false,
    };
    if !supported {
        return false;
    }
    match (kind, cc) {
        (_, 4) => zero(builder),
        (_, 5) => {
            zero(builder);
            not(builder);
        },
        (_, 8) => sign(builder),
        (_, 9) => {
            sign(builder);
            not(builder);
        },
        // SUB/CMP
        (2, 2..=7) | (2, 0xC..=0xF) => {
            let signed = cc >= 0xC;
            let sh = 64 - size as i64;
            push_flag_operand(builder, op1);
            if signed && sh != 0 {
                builder.const_i64(sh);
                builder.shl_i64();
            }
            push_flag_operand(builder, op2);
            if signed && sh != 0 {
                builder.const_i64(sh);
                builder.shl_i64();
            }
            match cc {
                2 => builder.ltu_i64(),
                3 => builder.geu_i64(),
                6 => builder.leu_i64(),
                7 => builder.gtu_i64(),
                0xC => builder.lt_i64(),
                0xD => {
                    builder.lt_i64();
                    not(builder);
                },
                0xE => {
                    builder.gt_i64();
                    not(builder);
                },
                _ => builder.gt_i64(),
            }
        },
        // AND/OR/XOR/TEST: CF = OF = 0
        (3, 2) => builder.const_i32(0),
        (3, 3) => builder.const_i32(1),
        (3, 6) => zero(builder),
        (3, 7) => {
            zero(builder);
            not(builder);
        },
        (3, 0xC) => sign(builder),
        (3, 0xD) => {
            sign(builder);
            not(builder);
        },
        (3, 0xE) => {
            zero(builder);
            sign(builder);
            builder.or_i32();
        },
        (3, 0xF) => {
            zero(builder);
            sign(builder);
            builder.or_i32();
            not(builder);
        },
        // ADD: CF = res < op1 (sin signo)
        (1, 2) | (1, 3) | (1, 6) | (1, 7) => {
            push_flag_operand(builder, res);
            push_flag_operand(builder, op1);
            builder.ltu_i64();
            if cc == 6 || cc == 7 {
                zero(builder);
                builder.or_i32();
            }
            if cc == 3 || cc == 7 {
                not(builder);
            }
        },
        _ => return false,
    }
    true
}

/// Bucle del bloque (salto atras a su inicio sin volver al despachador)
// Zona: tramos de la misma pagina dentro de una funcion (ver compile_block64)
const ZONE_MAX: usize = 6;
static mut ZONE_LABEL: [Option<crate::wasmgen::wasm_builder::Label>; ZONE_MAX] = [None; ZONE_MAX];
static mut ZONE_RIP: [u64; ZONE_MAX] = [0; ZONE_MAX];
static mut ZONE_LEN: usize = 0;
static mut ZONE_CAP: usize = 0;
/// 0 en el primer tramo; k en el que empieza en ZONE_RIP[k - 1]
static mut ZONE_CUR: usize = 0;
static mut ZONE_USER: bool = false;
static mut ZONE_PAGE: u32 = 0;
static mut ZONE_RIP_PAGE: u64 = 0;
static mut TRACE_RIP0: u64 = 0;
static mut TRACE_LABEL: Option<crate::wasmgen::wasm_builder::Label> = None;

/// Salto a `target`: vuelta al inicio del tramo o del bloque, otro tramo de la zona o salida.
unsafe fn emit_zone_exit(builder: &mut WasmBuilder, regs: &LazyRegLocals64, target: u64, n: u32) {
    if target == TRACE_RIP0 {
        emit_back_edge(builder, regs, n, TRACE_LABEL.unwrap(), target);
        return;
    }
    if target == BLOCK_RIP0 {
        emit_back_edge(builder, regs, n, LOOP_LABEL.unwrap(), target);
        return;
    }
    // solo se puede saltar hacia delante: a tramos aun no emitidos
    let mut k = (ZONE_CUR..ZONE_LEN).find(|&k| ZONE_RIP[k] == target);
    let off = (target & 0xFFF) as u32;
    if k.is_none()
        && ZONE_LEN < ZONE_CAP
        && target & !0xFFF == ZONE_RIP_PAGE
        && off < 0xFF0
        && crate::jit::jit64_target_seen(ZONE_PAGE | off, ZONE_USER)
    {
        ZONE_RIP[ZONE_LEN] = target;
        k = Some(ZONE_LEN);
        ZONE_LEN += 1;
    }
    match k {
        Some(k) => {
            regs.emit_store_dirty(builder);
            emit_ic_add(builder, n);
            builder.br(ZONE_LABEL[k].unwrap());
        },
        None => emit_side_exit(builder, regs, target, n),
    }
}

static mut LOOP_LABEL: Option<crate::wasmgen::wasm_builder::Label> = None;
static mut LOOP_BUDGET: Option<crate::wasmgen::wasm_builder::WasmLocal> = None;
static mut LOOP_INV0: Option<WasmLocalI64> = None;
/// Vueltas maximas por entrada al bloque (las interrupciones se atienden entre bloques)
const JIT64_LOOP_ITERS: i32 = 256;

#[allow(static_mut_refs)]
unsafe fn emit_ic_add(builder: &mut WasmBuilder, n: u32) {
    let ic_addr = crate::cpu::global_pointers::instruction_counter as u32;
    builder.const_i32(ic_addr as i32);
    builder.load_fixed_i32(ic_addr);
    builder.const_i32(n as i32);
    builder.add_i32();
    builder.store_aligned_i32(0);
}

/// Fin de una salida del bloque (registros, RIP y contador ya guardados): salta directamente al
/// siguiente bloque con una llamada de cola. `jit64_chain` devuelve el indice de tabla del bloque
/// de CPU64.rip, o el de una funcion vacia si hay que volver al bucle principal. Cada salida tiene
/// asi su propio salto indirecto (la CPU anfitriona lo predice; el del despachador era uno solo
/// para todos los bloques). Solo se activa con el bit 18 de la mascara: medido con programas
/// reales de Ubuntu era un 20 % mas lento que volver al despachador.
unsafe fn emit_chain_exit(builder: &mut WasmBuilder) {
    if crate::jit::JIT64_TAILCALL && crate::jit::JIT64_DISABLE_MASK & (1 << 18) != 0 {
        builder.const_i32(0);
        builder.const_i32((*crate::cpu::global_pointers::cpl == 3) as i32);
        builder.call_fn1_ret("jit64_chain");
        builder.return_call_indirect_fn1();
    }
    else {
        builder.return_();
    }
}

/// Salida del bloque hacia `target` (registros sucios guardados, contador sumado, return)
unsafe fn emit_side_exit(builder: &mut WasmBuilder, regs: &LazyRegLocals64, target: u64, n: u32) {
    regs.emit_store_dirty(builder);
    builder.const_i32((&CPU64.rip as *const u64) as i32);
    emit_rip(builder, target);
    builder.store_aligned_i64(0);
    emit_ic_add(builder, n);
    emit_chain_exit(builder);
}

/// Salto atras al inicio del bloque: guarda registros, suma el contador y vuelve al principio
/// del bucle si quedan vueltas, no hay interrupciones pendientes y no se ha invalidado codigo;
/// si no, sale con RIP = inicio del bloque.
#[allow(static_mut_refs)]
unsafe fn emit_back_edge(builder: &mut WasmBuilder, regs: &LazyRegLocals64, n: u32, label: crate::wasmgen::wasm_builder::Label, target: u64) {
    regs.emit_store_dirty(builder);
    emit_ic_add(builder, n);
    let budget = LOOP_BUDGET.as_ref().unwrap();
    builder.get_local(budget);
    builder.const_i32(1);
    builder.sub_i32();
    builder.tee_local(budget);
    builder.load_fixed_i64((&raw const crate::jit::JIT64_INVALIDATIONS) as u32);
    builder.get_local_i64(LOOP_INV0.as_ref().unwrap());
    builder.eq_i64();
    builder.and_i32();
    builder.load_fixed_u8((&raw const crate::cpu::cpu::IRQ_CHECK_PENDING) as u32);
    builder.eqz_i32();
    builder.and_i32();
    builder.br_if(label);
    builder.const_i32((&CPU64.rip as *const u64) as i32);
    emit_rip(builder, target);
    builder.store_aligned_i64(0);
    builder.return_();
}
