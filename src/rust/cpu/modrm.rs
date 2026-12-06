use crate::cpu::cpu::*;
use crate::paging::OrPageFault;

pub unsafe fn resolve_modrm16(modrm_byte: i32) -> OrPageFault<i32> {
    match modrm_byte & !0o070 {
        0o000 => get_seg_prefix_ds(read_reg16(BX) + read_reg16(SI) & 0xFFFF),
        0o100 => get_seg_prefix_ds(read_reg16(BX) + read_reg16(SI) + read_imm8s()? & 0xFFFF),
        0o200 => get_seg_prefix_ds(read_reg16(BX) + read_reg16(SI) + read_imm16()? & 0xFFFF),
        0o001 => get_seg_prefix_ds(read_reg16(BX) + read_reg16(DI) & 0xFFFF),
        0o101 => get_seg_prefix_ds(read_reg16(BX) + read_reg16(DI) + read_imm8s()? & 0xFFFF),
        0o201 => get_seg_prefix_ds(read_reg16(BX) + read_reg16(DI) + read_imm16()? & 0xFFFF),
        0o002 => get_seg_prefix_ss(read_reg16(BP) + read_reg16(SI) & 0xFFFF),
        0o102 => get_seg_prefix_ss(read_reg16(BP) + read_reg16(SI) + read_imm8s()? & 0xFFFF),
        0o202 => get_seg_prefix_ss(read_reg16(BP) + read_reg16(SI) + read_imm16()? & 0xFFFF),
        0o003 => get_seg_prefix_ss(read_reg16(BP) + read_reg16(DI) & 0xFFFF),
        0o103 => get_seg_prefix_ss(read_reg16(BP) + read_reg16(DI) + read_imm8s()? & 0xFFFF),
        0o203 => get_seg_prefix_ss(read_reg16(BP) + read_reg16(DI) + read_imm16()? & 0xFFFF),
        0o004 => get_seg_prefix_ds(read_reg16(SI) & 0xFFFF),
        0o104 => get_seg_prefix_ds(read_reg16(SI) + read_imm8s()? & 0xFFFF),
        0o204 => get_seg_prefix_ds(read_reg16(SI) + read_imm16()? & 0xFFFF),
        0o005 => get_seg_prefix_ds(read_reg16(DI) & 0xFFFF),
        0o105 => get_seg_prefix_ds(read_reg16(DI) + read_imm8s()? & 0xFFFF),
        0o205 => get_seg_prefix_ds(read_reg16(DI) + read_imm16()? & 0xFFFF),
        0o006 => get_seg_prefix_ds(read_imm16()?),
        0o106 => get_seg_prefix_ss(read_reg16(BP) + read_imm8s()? & 0xFFFF),
        0o206 => get_seg_prefix_ss(read_reg16(BP) + read_imm16()? & 0xFFFF),
        0o007 => get_seg_prefix_ds(read_reg16(BX) & 0xFFFF),
        0o107 => get_seg_prefix_ds(read_reg16(BX) + read_imm8s()? & 0xFFFF),
        0o207 => get_seg_prefix_ds(read_reg16(BX) + read_imm16()? & 0xFFFF),
        _ => {
            dbg_assert!(false);
            std::hint::unreachable_unchecked()
        },
    }
}

pub unsafe fn resolve_modrm32_(modrm_byte: i32) -> OrPageFault<i32> {
    let r = (modrm_byte & 7) as u8;
    dbg_assert!(modrm_byte < 192);
    Ok(if r as i32 == 4 {
        if modrm_byte < 64 {
            resolve_sib(false)?
        }
        else {
            resolve_sib(true)? + if modrm_byte < 128 { read_imm8s()? } else { read_imm32s()? }
        }
    }
    else if r as i32 == 5 {
        if modrm_byte < 64 {
            get_seg_prefix_ds(read_imm32s()?)?
        }
        else {
            get_seg_prefix_ss(
                read_reg32(EBP) + if modrm_byte < 128 { read_imm8s()? } else { read_imm32s()? },
            )?
        }
    }
    else if modrm_byte < 64 {
        get_seg_prefix_ds(read_reg32(r as i32))?
    }
    else {
        get_seg_prefix_ds(
            read_reg32(r as i32) + if modrm_byte < 128 { read_imm8s()? } else { read_imm32s()? },
        )?
    })
}
unsafe fn resolve_sib(with_imm: bool) -> OrPageFault<i32> {
    let sib_byte = read_imm8()?;
    let r = sib_byte & 7;
    let m = sib_byte >> 3 & 7;
    let base;
    let seg;
    if r == 4 {
        base = read_reg32(ESP);
        seg = SS
    }
    else if r == 5 {
        if with_imm {
            base = read_reg32(EBP);
            seg = SS
        }
        else {
            base = read_imm32s()?;
            seg = DS
        }
    }
    else {
        base = read_reg32(r);
        seg = DS
    }
    let offset;
    if m == 4 {
        offset = 0
    }
    else {
        let s = sib_byte >> 6 & 3;
        offset = read_reg32(m) << s
    }
    Ok(get_seg_prefix(seg)? + base + offset)
}

pub unsafe fn resolve_modrm32(modrm_byte: i32) -> OrPageFault<i32> {
    match modrm_byte & !0o070 {
        0o000 => get_seg_prefix_ds(read_reg32(EAX)),
        0o100 => get_seg_prefix_ds(read_reg32(EAX) + read_imm8s()?),
        0o200 => get_seg_prefix_ds(read_reg32(EAX) + read_imm32s()?),
        0o001 => get_seg_prefix_ds(read_reg32(ECX)),
        0o101 => get_seg_prefix_ds(read_reg32(ECX) + read_imm8s()?),
        0o201 => get_seg_prefix_ds(read_reg32(ECX) + read_imm32s()?),
        0o002 => get_seg_prefix_ds(read_reg32(EDX)),
        0o102 => get_seg_prefix_ds(read_reg32(EDX) + read_imm8s()?),
        0o202 => get_seg_prefix_ds(read_reg32(EDX) + read_imm32s()?),
        0o003 => get_seg_prefix_ds(read_reg32(EBX)),
        0o103 => get_seg_prefix_ds(read_reg32(EBX) + read_imm8s()?),
        0o203 => get_seg_prefix_ds(read_reg32(EBX) + read_imm32s()?),
        0o004 => resolve_sib(false),
        0o104 => Ok(resolve_sib(true)? + read_imm8s()?),
        0o204 => Ok(resolve_sib(true)? + read_imm32s()?),
        0o005 => get_seg_prefix_ds(read_imm32s()?),
        0o105 => get_seg_prefix_ss(read_reg32(EBP) + read_imm8s()?),
        0o205 => get_seg_prefix_ss(read_reg32(EBP) + read_imm32s()?),
        0o006 => get_seg_prefix_ds(read_reg32(ESI)),
        0o106 => get_seg_prefix_ds(read_reg32(ESI) + read_imm8s()?),
        0o206 => get_seg_prefix_ds(read_reg32(ESI) + read_imm32s()?),
        0o007 => get_seg_prefix_ds(read_reg32(EDI)),
        0o107 => get_seg_prefix_ds(read_reg32(EDI) + read_imm8s()?),
        0o207 => get_seg_prefix_ds(read_reg32(EDI) + read_imm32s()?),
        _ => {
            dbg_assert!(false);
            std::hint::unreachable_unchecked()
        },
    }
}

/// Resolves a 64-bit ModR/M memory operand (handling REX.B/REX.X, SIB, RIP-relative,
/// 0x67 address-size override, and FS/GS segment bases).
#[cfg(feature = "x86_64")]
#[allow(static_mut_refs)]
pub unsafe fn resolve_modrm64(
    modrm_byte: i32,
    rex: crate::cpu::x86_64::RexPrefix,
    addr32: bool,
    seg_override: Option<u32>,
    trailing_imm_bytes: u64,
) -> OrPageFault<u64> {
    use crate::cpu::x86_64::CPU64;
    let mod_bits = (modrm_byte >> 6) & 3;
    dbg_assert!(mod_bits < 3);
    let rm_low = (modrm_byte & 7) as u32;

    let mut addr = if rm_low == 4 {
        let base_addr = resolve_sib64(mod_bits != 0, rex, addr32)?;
        let disp = match mod_bits {
            0 => 0i64,
            1 => read_imm8s()? as i64,
            2 => read_imm32s()? as i64,
            _ => std::hint::unreachable_unchecked(),
        };
        base_addr.wrapping_add(disp as u64)
    }
    else if rm_low == 5 && mod_bits == 0 {
        let disp = read_imm32s()? as i64;
        // RIP-relative: RIP points to the next instruction (after ModR/M + disp32 + trailing imms)
        let next_rip = CPU64.rip.wrapping_add(trailing_imm_bytes);
        let target = next_rip.wrapping_add(disp as u64);
        if addr32 {
            target & 0xFFFF_FFFF
        }
        else {
            target
        }
    }
    else {
        let reg = rex.extend_rm(rm_low);
        let base = if addr32 {
            CPU64.read_reg32(reg) as u64
        }
        else {
            CPU64.read_reg64(reg)
        };
        let disp = match mod_bits {
            0 => 0i64,
            1 => read_imm8s()? as i64,
            2 => read_imm32s()? as i64,
            _ => std::hint::unreachable_unchecked(),
        };
        base.wrapping_add(disp as u64)
    };

    if addr32 {
        addr &= 0xFFFF_FFFF;
    }

    // In 64-bit mode, CS/DS/ES/SS bases are forced to 0; only FS and GS add a base.
    match seg_override {
        Some(s) if s == FS as u32 => addr = addr.wrapping_add(CPU64.fs_base),
        Some(s) if s == GS as u32 => addr = addr.wrapping_add(CPU64.gs_base),
        _ => {},
    }

    Ok(addr)
}

#[cfg(feature = "x86_64")]
#[allow(static_mut_refs)]
unsafe fn resolve_sib64(
    with_disp: bool,
    rex: crate::cpu::x86_64::RexPrefix,
    addr32: bool,
) -> OrPageFault<u64> {
    use crate::cpu::x86_64::CPU64;
    let sib = read_imm8()? as u32;
    let base_low = sib & 7;
    let index_low = (sib >> 3) & 7;
    let scale = (sib >> 6) & 3;

    let base_reg = rex.extend_rm(base_low);
    let base = if base_low == 5 && !with_disp {
        read_imm32s()? as i64 as u64
    }
    else if addr32 {
        CPU64.read_reg32(base_reg) as u64
    }
    else {
        CPU64.read_reg64(base_reg)
    };

    let index_reg = rex.extend_index(index_low);
    let offset = if index_reg == 4 {
        // RSP (index_low == 4 with REX.X == 0) encodes no index; R12 (REX.X == 1) IS a valid index!
        0u64
    }
    else if addr32 {
        (CPU64.read_reg32(index_reg) as u64) << scale
    }
    else {
        CPU64.read_reg64(index_reg) << scale
    };

    Ok(base.wrapping_add(offset))
}
