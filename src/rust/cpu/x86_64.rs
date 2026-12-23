#![allow(dead_code)]
#![allow(static_mut_refs)]

use crate::cpu::cpu::reg128;
use crate::jit64::flags64::{FlagOpSize, LazyFlagOp, LazyFlags64};

/// Decoded x86-64 REX prefix (`0x40`..`0x4F`).
#[derive(Copy, Clone, Default, Debug, PartialEq, Eq)]
pub struct RexPrefix {
    pub present: bool,
    pub w: bool,
    pub r: bool,
    pub x: bool,
    pub b: bool,
}

impl RexPrefix {
    pub const NONE: RexPrefix = RexPrefix {
        present: false,
        w: false,
        r: false,
        x: false,
        b: false,
    };

    #[inline(always)]
    pub fn decode(byte: u8) -> Option<RexPrefix> {
        if byte & 0xF0 == 0x40 {
            Some(RexPrefix {
                present: true,
                w: byte & 0x08 != 0,
                r: byte & 0x04 != 0,
                x: byte & 0x02 != 0,
                b: byte & 0x01 != 0,
            })
        }
        else {
            None
        }
    }

    #[inline(always)]
    pub fn extend_reg(self, reg: u32) -> u32 { reg | if self.r { 8 } else { 0 } }

    #[inline(always)]
    pub fn extend_index(self, index: u32) -> u32 { index | if self.x { 8 } else { 0 } }

    #[inline(always)]
    pub fn extend_rm(self, rm: u32) -> u32 { rm | if self.b { 8 } else { 0 } }
}

/// Architectural x86-64 (Long Mode) processor state.
pub struct Cpu64State {
    pub reg64: [u64; 16],
    pub rip: u64,
    pub rflags: u64,
    pub reg_xmm: [reg128; 16],
    pub reg_ymm_hi: [reg128; 16],

    pub cr8: u64,
    pub star: u64,
    pub lstar: u64,
    pub cstar: u64,
    pub sfmask: u64,
    pub fs_base: u64,
    pub gs_base: u64,
    pub kernel_gs_base: u64,
    pub tsc_aux: u64,

    /// CS.L descriptor bit (1 = 64-bit mode when EFER.LMA == 1, 0 = Compatibility mode)
    pub cs_l: bool,
    pub rex: RexPrefix,

    pub gdtr_base: u64,
    pub idtr_base: u64,
    pub tr_base: u64,
    pub ldtr_base: u64,

    pub mtrr_def_type: u64,
    pub mtrr_phys: [u64; 16],
    pub mtrr_fix: [u64; 11],
    pub xcr0: u64,
    pub pkru: u32,
    pub reg_zmm_hi: [[reg128; 2]; 32],
    pub reg_xmm16_31: [reg128; 16],
    pub reg_ymm16_31_hi: [reg128; 16],
    pub opmask: [u64; 8],
    pub ssp: u64,
    pub u_cet: u64,
    pub s_cet: u64,
    pub pl0_ssp: u64,
    pub pl1_ssp: u64,
    pub pl2_ssp: u64,
    pub pl3_ssp: u64,
    pub isst_addr: u64,
    pub dr: [u64; 8],
    pub vmxon: bool,
    pub vmxon_ptr: u64,
    pub vmcs_ptr: u64,
    pub vmcs_fields: [u64; 128],
    pub svm_gif: bool,
    pub svm_vmcb_ptr: u64,
    pub amx_tilecfg: [u8; 64],
    pub amx_tiles: [[u8; 1024]; 8],
    pub lazy_flags: LazyFlags64,
    pub fault_rip: u64,
    pub in_instruction: bool,
    pub rip_cache_page: u64,
    pub rip_cache_phys_base: u32,
    pub rip_cache_cpl: u8,
    pub rip_cache_valid: bool,
    pub stack_cache_page: u64,
    pub stack_cache_phys_base: u32,
    pub stack_cache_cpl: u8,
    pub stack_cache_valid: bool,
    pub data_read_cache_page: u64,
    pub data_read_cache_phys_base: u32,
    pub data_read_cache_cpl: u8,
    pub data_read_cache_valid: bool,
    pub data_write_cache_page: u64,
    pub data_write_cache_phys_base: u32,
    pub data_write_cache_cpl: u8,
    pub data_write_cache_valid: bool,
}

impl Cpu64State {
    pub const fn new() -> Self {
        Self {
            reg64: [0; 16],
            rip: 0,
            rflags: 2,
            reg_xmm: [reg128 { i32: [0; 4] }; 16],
            reg_ymm_hi: [reg128 { i32: [0; 4] }; 16],
            cr8: 0,
            star: 0,
            lstar: 0,
            cstar: 0,
            sfmask: 0,
            fs_base: 0,
            gs_base: 0,
            kernel_gs_base: 0,
            tsc_aux: 0,
            cs_l: false,
            rex: RexPrefix::NONE,
            gdtr_base: 0,
            idtr_base: 0,
            tr_base: 0,
            ldtr_base: 0,
            mtrr_def_type: 0xC00, // MTRR enabled + fixed MTRRs enabled, default UC
            mtrr_phys: [0; 16],
            mtrr_fix: [0; 11],
            xcr0: 0x1, // x87 enabled by default
            pkru: 0,
            reg_zmm_hi: [[reg128 { i32: [0; 4] }; 2]; 32],
            reg_xmm16_31: [reg128 { i32: [0; 4] }; 16],
            reg_ymm16_31_hi: [reg128 { i32: [0; 4] }; 16],
            opmask: [0; 8],
            ssp: 0,
            u_cet: 0,
            s_cet: 0,
            pl0_ssp: 0,
            pl1_ssp: 0,
            pl2_ssp: 0,
            pl3_ssp: 0,
            isst_addr: 0,
            dr: [0, 0, 0, 0, 0, 0, 0xFFFF_0FF0, 0x400],
            vmxon: false,
            vmxon_ptr: 0,
            vmcs_ptr: u64::MAX,
            vmcs_fields: [0; 128],
            svm_gif: true,
            svm_vmcb_ptr: 0,
            amx_tilecfg: [0; 64],
            amx_tiles: [[0; 1024]; 8],
            lazy_flags: LazyFlags64 {
                op1: 0,
                op2: 0,
                res: 0,
                op_kind: 0,
                op_size: 64,
                saved_cf: 0,
                _pad: 0,
            },
            fault_rip: 0,
            in_instruction: false,
            rip_cache_page: 0,
            rip_cache_phys_base: 0,
            rip_cache_cpl: 0,
            rip_cache_valid: false,
            stack_cache_page: 0,
            stack_cache_phys_base: 0,
            stack_cache_cpl: 0,
            stack_cache_valid: false,
            data_read_cache_page: 0,
            data_read_cache_phys_base: 0,
            data_read_cache_cpl: 0,
            data_read_cache_valid: false,
            data_write_cache_page: 0,
            data_write_cache_phys_base: 0,
            data_write_cache_cpl: 0,
            data_write_cache_valid: false,
        }
    }

    pub fn reset(&mut self) { *self = Self::new(); }

    #[inline(always)]
    pub fn read_reg64(&self, idx: u32) -> u64 { self.reg64[(idx & 0xF) as usize] }

    #[inline(always)]
    pub fn write_reg64(&mut self, idx: u32, val: u64) { self.reg64[(idx & 0xF) as usize] = val; }

    #[inline(always)]
    pub fn read_reg32(&self, idx: u32) -> u32 { self.reg64[(idx & 0xF) as usize] as u32 }

    /// In x86-64, any 32-bit write to a GPR zero-extends bits 32..63.
    #[inline(always)]
    pub fn write_reg32(&mut self, idx: u32, val: u32) {
        self.reg64[(idx & 0xF) as usize] = val as u64;
    }

    #[inline(always)]
    pub fn read_reg16(&self, idx: u32) -> u16 { self.reg64[(idx & 0xF) as usize] as u16 }

    /// 16-bit writes preserve bits 16..63.
    #[inline(always)]
    pub fn write_reg16(&mut self, idx: u32, val: u16) {
        let r = &mut self.reg64[(idx & 0xF) as usize];
        *r = (*r & !0xFFFF) | (val as u64);
    }

    /// 8-bit register read:
    /// Without REX, indices 4..7 address AH, CH, DH, BH.
    /// With REX, indices 4..7 address SPL, BPL, SIL, DIL, and 8..15 address R8B..R15B.
    #[inline(always)]
    pub fn read_reg8(&self, idx: u32, has_rex: bool) -> u8 {
        let idx = idx & 0xF;
        if !has_rex && idx >= 4 && idx < 8 {
            ((self.reg64[(idx - 4) as usize] >> 8) & 0xFF) as u8
        }
        else {
            (self.reg64[idx as usize] & 0xFF) as u8
        }
    }

    /// 8-bit writes preserve all other bits of the 64-bit register.
    #[inline(always)]
    pub fn write_reg8(&mut self, idx: u32, has_rex: bool, val: u8) {
        let idx = idx & 0xF;
        if !has_rex && idx >= 4 && idx < 8 {
            let r = &mut self.reg64[(idx - 4) as usize];
            *r = (*r & !0xFF00) | ((val as u64) << 8);
        }
        else {
            let r = &mut self.reg64[idx as usize];
            *r = (*r & !0xFF) | (val as u64);
        }
    }

    #[inline(always)]
    pub fn swapgs(&mut self) { std::mem::swap(&mut self.gs_base, &mut self.kernel_gs_base); }

    #[inline(always)]
    pub fn read_zmm(&self, idx: usize) -> [reg128; 4] {
        let i = idx & 31;
        let (l0, l1) = if i < 16 {
            (self.reg_xmm[i], self.reg_ymm_hi[i])
        }
        else {
            (self.reg_xmm16_31[i - 16], self.reg_ymm16_31_hi[i - 16])
        };
        [l0, l1, self.reg_zmm_hi[i][0], self.reg_zmm_hi[i][1]]
    }

    #[inline(always)]
    pub fn write_zmm(&mut self, idx: usize, val: [reg128; 4], vec_bytes: usize) {
        let i = idx & 31;
        let zero = reg128 { i32: [0; 4] };
        let l1 = if vec_bytes >= 32 { val[1] } else { zero };
        let l2 = if vec_bytes >= 64 { val[2] } else { zero };
        let l3 = if vec_bytes >= 64 { val[3] } else { zero };
        if i < 16 {
            self.reg_xmm[i] = val[0];
            self.reg_ymm_hi[i] = l1;
        }
        else {
            self.reg_xmm16_31[i - 16] = val[0];
            self.reg_ymm16_31_hi[i - 16] = l1;
        }
        self.reg_zmm_hi[i] = [l2, l3];
    }
}

pub static mut CPU64: Cpu64State = Cpu64State::new();

/// Checks if a 64-bit virtual address is canonical: 48-bit sign-extended, or 57-bit when
/// CR4.LA57 (5-level paging) is on. Linux enables LA57 when CPUID offers it and then writes
/// 57-bit addresses to GS_BASE etc.; a 48-bit-only check made those WRMSRs fail.
#[inline(always)]
pub fn is_canonical_addr(addr: u64) -> bool {
    let la57 = unsafe { (*crate::cpu::global_pointers::cr.offset(4) & (1 << 12)) != 0 };
    if la57 {
        ((addr as i64) << 7 >> 7) as u64 == addr
    }
    else {
        ((addr as i64) << 16 >> 16) as u64 == addr
    }
}

/// 128-bit unsigned multiplication: returns (low64 = RAX, high64 = RDX).
#[inline(always)]
pub fn mul64_128(a: u64, b: u64) -> (u64, u64) {
    let res = (a as u128) * (b as u128);
    (res as u64, (res >> 64) as u64)
}

/// 128-bit signed multiplication: returns (low64 = RAX, high64 = RDX).
#[inline(always)]
pub fn imul64_128(a: i64, b: i64) -> (u64, u64) {
    let res = (a as i128) * (b as i128);
    (res as u64, (res >> 64) as u64)
}

/// 128-bit / 64-bit unsigned division: returns Some((quotient, remainder)) or None on #DE.
#[inline(always)]
pub fn div64_128(rdx: u64, rax: u64, divisor: u64) -> Option<(u64, u64)> {
    if divisor == 0 {
        return None;
    }
    let dividend = ((rdx as u128) << 64) | (rax as u128);
    let q = dividend / (divisor as u128);
    let r = dividend % (divisor as u128);
    if q > u64::MAX as u128 {
        return None;
    }
    Some((q as u64, r as u64))
}

/// 128-bit / 64-bit signed division: returns Some((quotient, remainder)) or None on #DE.
#[inline(always)]
pub fn idiv64_128(rdx: u64, rax: u64, divisor: i64) -> Option<(i64, i64)> {
    if divisor == 0 {
        return None;
    }
    let dividend = (((rdx as u128) << 64) | (rax as u128)) as i128;
    let d = divisor as i128;
    // Check for overflow (including i128::MIN / -1)
    if dividend == i128::MIN && d == -1 {
        return None;
    }
    let q = dividend / d;
    let r = dividend % d;
    if q < i64::MIN as i128 || q > i64::MAX as i128 {
        return None;
    }
    Some((q as i64, r as i64))
}

/// 16-byte IDT Gate Descriptor in x86-64 Long Mode.
#[derive(Copy, Clone, Debug)]
pub struct InterruptDescriptor64 {
    pub low: u64,
    pub high: u64,
}

impl InterruptDescriptor64 {
    pub const INTERRUPT_GATE: u8 = 0b1110;
    pub const TRAP_GATE: u8 = 0b1111;

    #[inline(always)]
    pub fn from_u64s(low: u64, high: u64) -> Self { Self { low, high } }

    #[inline(always)]
    pub fn offset(&self) -> u64 {
        let off_low = self.low & 0xFFFF;
        let off_mid = (self.low >> 48) & 0xFFFF;
        let off_high = self.high & 0xFFFF_FFFF;
        off_low | (off_mid << 16) | (off_high << 32)
    }

    #[inline(always)]
    pub fn selector(&self) -> u16 { ((self.low >> 16) & 0xFFFF) as u16 }

    #[inline(always)]
    pub fn ist(&self) -> u8 { ((self.low >> 32) & 0x7) as u8 }

    #[inline(always)]
    pub fn gate_type(&self) -> u8 { ((self.low >> 40) & 0xF) as u8 }

    #[inline(always)]
    pub fn dpl(&self) -> u8 { ((self.low >> 45) & 0x3) as u8 }

    #[inline(always)]
    pub fn is_present(&self) -> bool { (self.low >> 47) & 1 != 0 }

    #[inline(always)]
    pub fn reserved_valid(&self) -> bool {
        (self.low >> 44) & 1 == 0 && (self.high >> 32) == 0
    }
}

/// Byte offsets inside the 64-bit Task State Segment (TSS64).
pub mod tss64_offset {
    pub const RSP0: u64 = 4;
    pub const RSP1: u64 = 12;
    pub const RSP2: u64 = 20;
    pub const IST1: u64 = 36;
    pub const IST_STRIDE: u64 = 8;
}

use crate::cpu::cpu::{
    is_64bit_mode, read_tsc, translate_address_vaddr, trigger_gp, trigger_np, EFER_SCE,
    FLAG_DIRECTION, FLAG_INTERRUPT, FLAG_TRAP,
};
use crate::cpu::global_pointers::{cpl, efer, sreg};
use crate::cpu::memory;
use crate::paging::OrPageFault;
use crate::regs::{CS, R11, RAX, RBP, RCX, RDX, RSP, SS};

/// Executes `SYSCALL` in Long Mode.
pub unsafe fn syscall64() {
    evt64("SYSCALL", CPU64.read_reg64(RAX));
    if *efer & EFER_SCE == 0 {
        crate::cpu::cpu::trigger_ud();
        return;
    }

    let next_rip = CPU64.rip;
    let rflags_mat = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
    CPU64.rflags = rflags_mat;
    CPU64.write_reg64(RCX, next_rip);
    CPU64.write_reg64(R11, rflags_mat);

    let target_rip = if is_64bit_mode() {
        CPU64.lstar
    }
    else {
        CPU64.cstar
    };
    CPU64.rip = target_rip;
    CPU64.rflags &= !CPU64.sfmask;
    CPU64.lazy_flags.set_materialized(CPU64.rflags);
    sync_x64_if_to_legacy();

    let star_cs = ((CPU64.star >> 32) & 0xFFFF) as u16;
    *sreg.offset(CS as isize) = star_cs & !3;
    *sreg.offset(SS as isize) = (star_cs + 8) & !3;
    *cpl = 0;
    set_cs_l(true);
}

/// Executes `SYSRET` in Long Mode (`is_64bit_return`: true for `REX.W` -> 64-bit user, false -> 32-bit compat).
pub unsafe fn sysret64(is_64bit_return: bool) {
    evt64("SYSRET", CPU64.read_reg64(RCX));
    if *efer & EFER_SCE == 0 || *cpl != 0 {
        trigger_gp(0);
        return;
    }

    let return_rip = CPU64.read_reg64(RCX);
    if !is_canonical_addr(return_rip) {
        trigger_gp(0);
        return;
    }

    CPU64.rip = return_rip;
    // Preserve reserved bit 1, restore user-modifiable RFLAGS bits from R11
    CPU64.rflags = (CPU64.read_reg64(R11) & 0x3C7FD7) | 2;
    CPU64.lazy_flags.set_materialized(CPU64.rflags);

    let star_user = ((CPU64.star >> 48) & 0xFFFF) as u16;
    let cs_sel = if is_64bit_return {
        star_user.wrapping_add(16) | 3
    }
    else {
        star_user | 3
    };
    let ss_sel = star_user.wrapping_add(8) | 3;

    *sreg.offset(CS as isize) = cs_sel;
    *sreg.offset(SS as isize) = ss_sel;
    *cpl = 3;
    set_cs_l(is_64bit_return);
    sync_x64_if_to_legacy();
    if !is_64bit_return {
        CPU64.rip &= 0xFFFF_FFFF;
        enter_compat_mode();
    }
}

/// Executes `RDTSCP`: reads TSC into EDX:EAX and IA32_TSC_AUX into ECX (zero-extended).
pub unsafe fn rdtscp64() {
    let tsc = read_tsc();
    CPU64.write_reg32(RAX, tsc as u32);
    CPU64.write_reg32(RDX, (tsc >> 32) as u32);
    CPU64.write_reg32(RCX, CPU64.tsc_aux as u32);
}

/// Executes `LAHF` in 64-bit mode (required by Windows 7 x64).
#[inline(always)]
pub unsafe fn lahf64() {
    let mat = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
    let low_flags = ((mat as u8) & 0xD5) | 0x02;
    CPU64.write_reg8(4, false, low_flags);
}

/// Executes `SAHF` in 64-bit mode.
#[inline(always)]
pub unsafe fn sahf64() {
    let ah = CPU64.read_reg8(4, false) as u64;
    let mat = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
    CPU64.rflags = (mat & !0xD5) | (ah & 0xD5) | 0x02;
    CPU64.lazy_flags.set_materialized(CPU64.rflags);
}

/// Updates `CR8` (Task Priority Register) and synchronizes APIC TPR (`0x80`).
pub unsafe fn write_cr8(val: u64) {
    if *cpl != 0 || (val & !0xF) != 0 {
        trigger_gp(0);
        return;
    }
    let lower = val < CPU64.cr8;
    CPU64.cr8 = val;
    crate::cpu::apic::write32(0x80, (val as u32) << 4);
    if lower {
        // Las interrupciones que retenia la prioridad anterior entran ya, antes de la instruccion siguiente.
        // Windows baja asi el IRQL y cuenta con que sus interrupciones de software (APC, DPC) se atiendan.
        crate::cpu::cpu::IRQ_CHECK_PENDING = true;
    }
}

/// Executes `CMPXCHG16B m128` (`REX.W + 0F C7 /1`, required by Windows 7 x64).
/// Enforces strict 16-byte alignment (`#GP(0)` if unaligned). Returns `true` if swapped (ZF=1).
pub unsafe fn cmpxchg16b64(vaddr: u64, user: bool) -> OrPageFault<bool> {
    if (vaddr & 0xF) != 0 {
        trigger_gp(0);
        return Ok(false);
    }
    let phys_lo = translate_address_vaddr(vaddr, true, user, false, true, false)?;
    let phys_hi = translate_address_vaddr(vaddr.wrapping_add(8), true, user, false, true, false)?;
    let mem_lo = memory::read64s(phys_lo) as u64;
    let mem_hi = memory::read64s(phys_hi) as u64;

    if mem_lo == CPU64.read_reg64(RAX) && mem_hi == CPU64.read_reg64(RDX) {
        let new_lo = CPU64.read_reg64(crate::regs::RBX);
        let new_hi = CPU64.read_reg64(RCX);
        mem64_write64(phys_lo, new_lo);
        mem64_write64(phys_hi, new_hi);
        CPU64.rflags |= 1 << 6; // ZF = 1
        Ok(true)
    }
    else {
        CPU64.write_reg64(RAX, mem_lo);
        CPU64.write_reg64(RDX, mem_hi);
        CPU64.rflags &= !(1 << 6); // ZF = 0
        Ok(false)
    }
}

/// Executes `FXSAVE64 m512byte` (`REX.W + 0F AE /0`).
/// Saves FCW, FSW, MXCSR, and XMM0..XMM15 in 64-bit layout (64-bit FPU IP/DP at 0x08/0x10).
/// Enforces 16-byte alignment (`#GP(0)` if unaligned).
pub unsafe fn fxsave64(vaddr: u64, user: bool) -> OrPageFault<()> {
    if (vaddr & 0xF) != 0 {
        trigger_gp(0);
        return Ok(());
    }
    let write_u64 = |off: u64, val: u64| -> OrPageFault<()> {
        let phys = translate_address_vaddr(vaddr.wrapping_add(off), true, user, false, true, false)?;
        mem64_write64(phys, val);
        Ok(())
    };

    let fcw = *crate::cpu::global_pointers::fpu_control_word as u64;
    let fsw = *crate::cpu::global_pointers::fpu_status_word as u64;
    let mxcsr = (*crate::cpu::global_pointers::mxcsr as u32) as u64;

    write_u64(0x00, fcw | (fsw << 16))?;
    write_u64(0x08, (*crate::cpu::global_pointers::fpu_ip as u32) as u64)?;
    write_u64(0x10, (*crate::cpu::global_pointers::fpu_dp as u32) as u64)?;
    write_u64(0x18, mxcsr | (0xFFFF_u64 << 32))?; // MXCSR + MXCSR_MASK

    for i in 0..16u64 {
        let xmm = CPU64.reg_xmm[i as usize];
        let lo = (xmm.i32[0] as u32 as u64) | ((xmm.i32[1] as u32 as u64) << 32);
        let hi = (xmm.i32[2] as u32 as u64) | ((xmm.i32[3] as u32 as u64) << 32);
        write_u64(0xA0 + i * 16, lo)?;
        write_u64(0xA0 + i * 16 + 8, hi)?;
    }
    Ok(())
}

/// Executes `FXRSTOR64 m512byte` (`REX.W + 0F AE /1`).
pub unsafe fn fxrstor64(vaddr: u64, user: bool) -> OrPageFault<()> {
    if (vaddr & 0xF) != 0 {
        trigger_gp(0);
        return Ok(());
    }
    let read_u64 = |off: u64| -> OrPageFault<u64> {
        let phys =
            translate_address_vaddr(vaddr.wrapping_add(off), false, user, false, true, false)?;
        Ok(memory::read64s(phys) as u64)
    };

    let hdr0 = read_u64(0x00)?;
    *crate::cpu::global_pointers::fpu_control_word = hdr0 as u16;
    *crate::cpu::global_pointers::fpu_status_word = (hdr0 >> 16) as u16;
    let mxcsr_val = (read_u64(0x18)? as u32) & (crate::cpu::cpu::MXCSR_MASK as u32);
    *crate::cpu::global_pointers::mxcsr = mxcsr_val as i32;

    for i in 0..16u64 {
        let lo = read_u64(0xA0 + i * 16)?;
        let hi = read_u64(0xA0 + i * 16 + 8)?;
        CPU64.reg_xmm[i as usize] = reg128 {
            i32: [lo as i32, (lo >> 32) as i32, hi as i32, (hi >> 32) as i32],
        };
    }
    Ok(())
}

#[inline(always)]
pub unsafe fn invalidate_rip_cache() {
    crate::jit::JIT64_DC_EPOCH = crate::jit::JIT64_DC_EPOCH.wrapping_add(1);
    invalidate_rip_cache_keep_dc();
}

/// Como invalidate_rip_cache pero sin invalidar la cache de despacho del JIT64 (cambio de
/// CR3 con PCID sin vaciado: las traducciones no cambian, las entradas de usuario llevan CR3).
pub unsafe fn invalidate_rip_cache_keep_dc() {
    CPU64.rip_cache_valid = false;
    CPU64.stack_cache_valid = false;
    CPU64.data_read_cache_valid = false;
    CPU64.data_write_cache_valid = false;
}

#[inline(always)]
unsafe fn rip_phys_fast() -> OrPageFault<u32> {
    let rip = CPU64.rip;
    let page = rip & !0xFFF;
    let cur_cpl = *cpl;
    if CPU64.rip_cache_valid && CPU64.rip_cache_page == page && CPU64.rip_cache_cpl == cur_cpl {
        return Ok(CPU64.rip_cache_phys_base | (rip as u32 & 0xFFF));
    }
    let phys = translate_address_vaddr(rip, false, cur_cpl == 3, false, true, true)?;
    let phys_base = phys & !0xFFF;
    if !memory::in_mapped_range(phys_base) {
        CPU64.rip_cache_page = page;
        CPU64.rip_cache_phys_base = phys_base;
        CPU64.rip_cache_cpl = cur_cpl;
        CPU64.rip_cache_valid = true;
    }
    Ok(phys)
}

#[inline(always)]
unsafe fn fetch_u8_rip() -> OrPageFault<u8> {
    let phys = rip_phys_fast()?;
    CPU64.rip = CPU64.rip.wrapping_add(1);
    Ok(memory::read8(phys) as u8)
}

#[inline(always)]
unsafe fn fetch_u16_rip() -> OrPageFault<u16> {
    if (CPU64.rip & 0xFFF) <= 0xFFE {
        let phys = rip_phys_fast()?;
        CPU64.rip = CPU64.rip.wrapping_add(2);
        Ok(memory::read16(phys) as u16)
    }
    else {
        let lo = fetch_u8_rip()? as u16;
        let hi = fetch_u8_rip()? as u16;
        Ok(lo | (hi << 8))
    }
}

#[inline(always)]
unsafe fn fetch_u32_rip() -> OrPageFault<u32> {
    if (CPU64.rip & 0xFFF) <= 0xFFC {
        let phys = rip_phys_fast()?;
        CPU64.rip = CPU64.rip.wrapping_add(4);
        Ok(memory::read32s(phys) as u32)
    }
    else {
        let mut val = 0u32;
        for i in 0..4u32 {
            val |= (fetch_u8_rip()? as u32) << (i * 8);
        }
        Ok(val)
    }
}

#[inline(always)]
unsafe fn fetch_u64_rip() -> OrPageFault<u64> {
    if (CPU64.rip & 0xFFF) <= 0xFF8 {
        let phys = rip_phys_fast()?;
        CPU64.rip = CPU64.rip.wrapping_add(8);
        Ok(memory::read64s(phys) as u64)
    }
    else {
        let mut val = 0u64;
        for i in 0..8u64 {
            let b = fetch_u8_rip()? as u64;
            val |= b << (i * 8);
        }
        Ok(val)
    }
}

#[inline(always)]
unsafe fn stack_phys_fast(vaddr: u64, for_writing: bool) -> OrPageFault<u32> {
    let page = vaddr & !0xFFF;
    let cur_cpl = *cpl;
    if CPU64.stack_cache_valid && CPU64.stack_cache_page == page && CPU64.stack_cache_cpl == cur_cpl
    {
        return Ok(CPU64.stack_cache_phys_base | (vaddr as u32 & 0xFFF));
    }
    let phys = translate_address_vaddr(vaddr, for_writing, cur_cpl == 3, false, true, false)?;
    // Only populate stack cache after a write-checked translation so read-only pages still fault on PUSH
    if for_writing {
        let phys_base = phys & !0xFFF;
        if !memory::in_mapped_range(phys_base) {
            CPU64.stack_cache_page = page;
            CPU64.stack_cache_phys_base = phys_base;
            CPU64.stack_cache_cpl = cur_cpl;
            CPU64.stack_cache_valid = true;
        }
    }
    Ok(phys)
}

#[inline(always)]
unsafe fn push64_user(val: u64) -> OrPageFault<()> {
    let new_rsp = CPU64.read_reg64(RSP).wrapping_sub(8);
    if (new_rsp & 0xFFF) <= 0xFF8 {
        let phys = stack_phys_fast(new_rsp, true)?;
        mem64_write64(phys, val);
    }
    else {
        write_u64_vaddr_with_user(new_rsp, val, *cpl == 3)?;
    }
    CPU64.write_reg64(RSP, new_rsp);
    Ok(())
}

unsafe fn push16_user(val: u16) -> OrPageFault<()> {
    let new_rsp = CPU64.read_reg64(RSP).wrapping_sub(2);
    write_u16_vaddr_with_user(new_rsp, val, *cpl == 3)?;
    CPU64.write_reg64(RSP, new_rsp);
    Ok(())
}
unsafe fn pop16_user() -> OrPageFault<u16> {
    let rsp = CPU64.read_reg64(RSP);
    let val = read_u16_vaddr_with_user(rsp, *cpl == 3)?;
    CPU64.write_reg64(RSP, rsp.wrapping_add(2));
    Ok(val)
}

#[inline(always)]
unsafe fn pop64_user() -> OrPageFault<u64> {
    let rsp = CPU64.read_reg64(RSP);
    let val = if (rsp & 0xFFF) <= 0xFF8 {
        let phys = stack_phys_fast(rsp, false)?;
        memory::read64s(phys) as u64
    }
    else {
        read_u64_vaddr_with_user(rsp, *cpl == 3)?
    };
    CPU64.write_reg64(RSP, rsp.wrapping_add(8));
    Ok(val)
}

/// Instruccion VEX/EVEX sin implementar: #UD. No puede caer a la via clasica, donde
/// C4/C5 son LES/LDS y 62 es BOUND.
#[cold]
/// Emulacion de instrucciones SSE heredadas (sin VEX) a traves de la implementacion VEX.128:
/// "op xmm1, xmm2/m128" == "vop xmm1, xmm1, xmm2/m128" salvo que SSE conserva los bits 255:128.
static mut LEGACY_VEX: Option<(u8, u8, RexPrefix)> = None;
static mut LEGACY_VEX_START: u64 = 0;
static mut LEGACY_VEX_ACTIVE: bool = false;

fn legacy_sse_vexable(map: u8, op: u8, pp: u8) -> bool {
    match map {
        1 => match op {
            0x10..=0x17 | 0x28 | 0x29 | 0x50..=0x5F | 0xC2 => true,
            0x2B | 0x2E | 0x2F | 0xC6 => pp <= 1,
            0x2A | 0x2C | 0x2D => pp >= 2,
            0x7C | 0x7D | 0xD0 => pp == 1 || pp == 3,
            0xE6 => pp != 0,
            0x6F | 0x7F | 0x7E => pp == 1 || pp == 2,
            0x70 => pp != 0,
            0xF0 => pp == 3,
            0x60..=0x6E | 0x71..=0x76 | 0xC4 | 0xC5 | 0xD1..=0xEF | 0xF1..=0xFE => pp == 1,
            _ => false,
        },
        2 => pp == 1 && matches!(op, 0x00..=0x0B | 0x17 | 0x1C..=0x1E | 0x20..=0x25 | 0x28..=0x2B | 0x30..=0x35 | 0x37..=0x41 | 0xDB..=0xDF),
        3 => pp == 1 && matches!(op, 0x08..=0x0F | 0x14..=0x17 | 0x20..=0x22 | 0x40..=0x42 | 0x44 | 0x60..=0x63 | 0xDF),
        _ => false,
    }
}

/// Formas MMX de SSSE3 (0F 38 00..0B, 1C..1E y PALIGNR)
#[cold]
unsafe fn ssse3_mmx(op: u8, palignr: bool, rex: RexPrefix, addr_size_67: bool, seg_override: Option<u32>) -> OrPageFault<bool> {
    let modrm = fetch_u8_rip()?;
    let dst = ((modrm >> 3) & 7) as i32;
    let b = if modrm >> 6 == 3 {
        crate::cpu::cpu::read_mmx64s((modrm & 7) as i32)
    }
    else {
        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
        read_u64_vaddr_with_user(addr, *cpl == 3)?
    };
    let a = crate::cpu::cpu::read_mmx64s(dst);
    let r = if palignr {
        let sh = fetch_u8_rip()? as u32 * 8;
        if sh < 128 { (((a as u128) << 64 | b as u128) >> sh) as u64 } else { 0 }
    }
    else {
        let (ab, bb) = (a.to_le_bytes(), b.to_le_bytes());
        let w = |x: u64, i: usize| (x >> (i * 16)) as i16;
        let d = |x: u64, i: usize| (x >> (i * 32)) as i32;
        let words = |f: &dyn Fn(usize) -> i16| (0..4).fold(0u64, |r, i| r | (f(i) as u16 as u64) << (i * 16));
        let dwords = |f: &dyn Fn(usize) -> i32| (0..2).fold(0u64, |r, i| r | (f(i) as u32 as u64) << (i * 32));
        let bytes = |f: &dyn Fn(usize) -> u8| (0..8).fold(0u64, |r, i| r | (f(i) as u64) << (i * 8));
        let src = |i: usize, n: usize| if i < n { a } else { b };
        let sat = |x: i32| x.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        match op {
            0x00 => bytes(&|i| if bb[i] & 0x80 != 0 { 0 } else { ab[(bb[i] & 7) as usize] }),
            0x01 => words(&|i| w(src(i, 2), i * 2 & 3).wrapping_add(w(src(i, 2), i * 2 + 1 & 3))),
            0x02 => dwords(&|i| d(src(i, 1), 0).wrapping_add(d(src(i, 1), 1))),
            0x03 => words(&|i| w(src(i, 2), i * 2 & 3).saturating_add(w(src(i, 2), i * 2 + 1 & 3))),
            0x04 => words(&|i| sat(ab[i * 2] as i32 * bb[i * 2] as i8 as i32 + ab[i * 2 + 1] as i32 * bb[i * 2 + 1] as i8 as i32)),
            0x05 => words(&|i| w(src(i, 2), i * 2 & 3).wrapping_sub(w(src(i, 2), i * 2 + 1 & 3))),
            0x06 => dwords(&|i| d(src(i, 1), 0).wrapping_sub(d(src(i, 1), 1))),
            0x07 => words(&|i| w(src(i, 2), i * 2 & 3).saturating_sub(w(src(i, 2), i * 2 + 1 & 3))),
            0x08 => bytes(&|i| (ab[i] as i8).wrapping_mul((bb[i] as i8).signum()) as u8),
            0x09 => words(&|i| w(a, i).wrapping_mul(w(b, i).signum())),
            0x0A => dwords(&|i| d(a, i).wrapping_mul(d(b, i).signum())),
            0x0B => words(&|i| ((w(a, i) as i32 * w(b, i) as i32 + 0x4000) >> 15) as i16),
            0x1C => bytes(&|i| (bb[i] as i8).wrapping_abs() as u8),
            0x1D => words(&|i| w(b, i).wrapping_abs()),
            _ => dwords(&|i| d(b, i).wrapping_abs()),
        }
    };
    crate::cpu::cpu::transition_fpu_to_mmx();
    crate::cpu::cpu::write_mmx_reg64(dst, r);
    Ok(true)
}

/// Llamado cuando la ruta de 64 bits no implementa un opcode SSE heredado (rip justo tras el opcode).
unsafe fn try_legacy_sse_as_vex(map: u8, op: u8, op_size_66: bool, rep_f2: bool, rep_f3: bool, rex: RexPrefix, saved_rip: u64) -> OrPageFault<bool> {
    let pp = if rep_f2 { 3 } else if rep_f3 { 2 } else if op_size_66 { 1 } else { 0 };
    if LEGACY_VEX_ACTIVE || !legacy_sse_vexable(map, op, pp) {
        CPU64.rip = saved_rip;
        return Ok(false);
    }
    CPU64.rip = CPU64.rip.wrapping_sub(1);
    LEGACY_VEX = Some((map, pp, rex));
    LEGACY_VEX_START = saved_rip;
    LEGACY_VEX_ACTIVE = true;
    let saved_hi = CPU64.reg_ymm_hi;
    let r = step64_exclusive_opcode();
    LEGACY_VEX_ACTIVE = false;
    LEGACY_VEX = None;
    CPU64.reg_ymm_hi = saved_hi;
    if let Ok(false) = r {
        CPU64.rip = saved_rip;
    }
    r
}


unsafe fn vex_unimplemented(saved_rip: u64) -> OrPageFault<bool> {
    CPU64.rip = saved_rip;
    if LEGACY_VEX_ACTIVE {
        // SSE heredado emulado via VEX sin implementacion VEX: que lo intente el interprete clasico
        return Ok(false);
    }
    // Registrar (tambien en release) una vez por mapa/opcode, con los bytes.
    static mut SEEN: [u64; 64] = [0; 64];
    let key = ((CUR_MAP as usize & 7) << 8 | CUR_OP as usize) & 0xFFF;
    if SEEN[key / 64] & (1 << (key % 64)) == 0 {
        SEEN[key / 64] |= 1 << (key % 64);
        let mut b = [0u8; 10];
        for (j, x) in b.iter_mut().enumerate() {
            *x = match translate_address_vaddr(saved_rip + j as u64, false, *cpl == 3, false, false, false) {
                Ok(p) => memory::read8(p) as u8,
                Err(()) => 0xEE,
            };
        }
        console_log!(
            "VEX/EVEX SIN IMPLEMENTAR mapa={} op={:#04x} rip={:#x} bytes={:02x?} -> #UD",
            CUR_MAP, CUR_OP, saved_rip, b
        );
    }
    crate::cpu::cpu::trigger_ud();
    Err(())
}

/// Opcode en decodificacion (mapa: 0 = un byte, 1 = 0F, 2 = 0F38, 3 = 0F3A; tambien
/// para VEX/EVEX) y si hay prefijo 0x66. Lo usa el direccionamiento relativo a RIP, que
/// se calcula desde el final de la instruccion completa, inmediato incluido.
static mut CUR_MAP: u8 = 0;
static mut CUR_OP: u8 = 0;
static mut CUR_OPSIZE16: bool = false;

#[inline(always)]
unsafe fn set_cur_opcode(map: u8, op: u8) {
    CUR_MAP = map;
    CUR_OP = op;
}

/// Tamano del inmediato que sigue al ModRM/SIB/desplazamiento (Intel SDM vol. 2, apendice A).
#[inline(always)]
unsafe fn imm_size_after_modrm(reg: u8) -> u64 {
    let wide = if CUR_OPSIZE16 { 2 } else { 4 };
    match (CUR_MAP, CUR_OP) {
        (0, 0x69) | (0, 0x81) | (0, 0xC7) => wide,
        (0, 0x6B) | (0, 0x80) | (0, 0x82) | (0, 0x83) | (0, 0xC0) | (0, 0xC1) | (0, 0xC6) => 1,
        (0, 0xF6) if reg <= 1 => 1,
        (0, 0xF7) if reg <= 1 => wide,
        (1, 0x70..=0x73) | (1, 0xA4) | (1, 0xAC) | (1, 0xBA) | (1, 0xC2) | (1, 0xC4) | (1, 0xC5)
        | (1, 0xC6) => 1,
        (3, _) => 1,
        _ => 0,
    }
}

#[inline(always)]
unsafe fn resolve_modrm64_with_op(
    modrm: u8,
    rex: RexPrefix,
    addr32: bool,
    seg_override: Option<u32>,
) -> OrPageFault<u64> {
    if COMPAT_EXEC {
        return resolve_modrm32(modrm, addr32, seg_override);
    }
    // Sync legacy eip/CPU64.rip for resolve_modrm64 imm reads
    let saved_eip = *crate::cpu::global_pointers::instruction_pointer;
    let virt_rip = CPU64.rip;
    let _ = saved_eip;
    let mod_bits = modrm >> 6;
    let rm_low = (modrm & 7) as u32;
    let mut addr = if rm_low == 4 {
        let sib = fetch_u8_rip()? as u32;
        let base_low = sib & 7;
        let index_low = (sib >> 3) & 7;
        let scale = (sib >> 6) & 3;
        let base_reg = rex.extend_rm(base_low);
        let base = if base_low == 5 && mod_bits == 0 {
            fetch_u32_rip()? as i32 as i64 as u64
        }
        else if addr32 {
            CPU64.read_reg32(base_reg) as u64
        }
        else {
            CPU64.read_reg64(base_reg)
        };
        let index_reg = rex.extend_index(index_low);
        let idx = if index_reg == 4 {
            0
        }
        else if addr32 {
            (CPU64.read_reg32(index_reg) as u64) << scale
        }
        else {
            CPU64.read_reg64(index_reg) << scale
        };
        let disp = match mod_bits {
            0 => 0i64,
            1 => (fetch_u8_rip()? as i8) as i64,
            2 => (fetch_u32_rip()? as i32) as i64,
            _ => 0,
        };
        base.wrapping_add(idx).wrapping_add(disp as u64)
    }
    else if rm_low == 5 && mod_bits == 0 {
        // RIP-relativo: respecto al final de la instruccion, incluido el inmediato que
        // todavia no se ha leido.
        let disp = (fetch_u32_rip()? as i32) as i64 as u64;
        CPU64
            .rip
            .wrapping_add(imm_size_after_modrm((modrm >> 3) & 7))
            .wrapping_add(disp)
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
            1 => (fetch_u8_rip()? as i8) as i64,
            2 => (fetch_u32_rip()? as i32) as i64,
            _ => 0,
        };
        base.wrapping_add(disp as u64)
    };
    if addr32 {
        addr &= 0xFFFF_FFFF;
    }
    match seg_override {
        Some(s) if s == crate::regs::FS => addr = addr.wrapping_add(CPU64.fs_base),
        Some(s) if s == crate::regs::GS => addr = addr.wrapping_add(CPU64.gs_base),
        _ => {},
    }
    let _ = virt_rip;
    Ok(addr)
}

#[inline(always)]
unsafe fn alu_op_val(op_kind: u8, a: u64, b: u64, is_64: bool) -> (u64, LazyFlagOp) {
    let size = if is_64 {
        FlagOpSize::Size64
    }
    else {
        FlagOpSize::Size32
    };
    let cf_in = if op_kind == 2 || op_kind == 3 {
        CPU64.lazy_flags.eval_cf() as u64
    }
    else {
        0
    };
    let (res, lazy_op) = match op_kind {
        0 => (a.wrapping_add(b), LazyFlagOp::Add), // ADD
        1 => (a | b, LazyFlagOp::Logic),          // OR
        2 => (a.wrapping_add(b).wrapping_add(cf_in), LazyFlagOp::Adc), // ADC
        3 => (a.wrapping_sub(b).wrapping_sub(cf_in), LazyFlagOp::Sbb), // SBB
        4 => (a & b, LazyFlagOp::Logic),          // AND
        5 => (a.wrapping_sub(b), LazyFlagOp::Sub), // SUB
        6 => (a ^ b, LazyFlagOp::Logic),          // XOR
        7 => (a.wrapping_sub(b), LazyFlagOp::Sub), // CMP
        _ => (a, LazyFlagOp::None),
    };
    let masked = if is_64 { res } else { res as u32 as u64 };
    CPU64
        .lazy_flags
        .record_with_cf(lazy_op, size, a, b, masked, cf_in as u32);
    (masked, lazy_op)
}

const AES_SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

const AES_INV_SBOX: [u8; 256] = [
    0x52, 0x09, 0x6a, 0xd5, 0x30, 0x36, 0xa5, 0x38, 0xbf, 0x40, 0xa3, 0x9e, 0x81, 0xf3, 0xd7, 0xfb,
    0x7c, 0xe3, 0x39, 0x82, 0x9b, 0x2f, 0xff, 0x87, 0x34, 0x8e, 0x43, 0x44, 0xc4, 0xde, 0xe9, 0xcb,
    0x54, 0x7b, 0x94, 0x32, 0xa6, 0xc2, 0x23, 0x3d, 0xee, 0x4c, 0x95, 0x0b, 0x42, 0xfa, 0xc3, 0x4e,
    0x08, 0x2e, 0xa1, 0x66, 0x28, 0xd9, 0x24, 0xb2, 0x76, 0x5b, 0xa2, 0x49, 0x6d, 0x8b, 0xd1, 0x25,
    0x72, 0xf8, 0xf6, 0x64, 0x86, 0x68, 0x98, 0x16, 0xd4, 0xa4, 0x5c, 0xcc, 0x5d, 0x65, 0xb6, 0x92,
    0x6c, 0x70, 0x48, 0x50, 0xfd, 0xed, 0xb9, 0xda, 0x5e, 0x15, 0x46, 0x57, 0xa7, 0x8d, 0x9d, 0x84,
    0x90, 0xd8, 0xab, 0x00, 0x8c, 0xbc, 0xd3, 0x0a, 0xf7, 0xe4, 0x58, 0x05, 0xb8, 0xb3, 0x45, 0x06,
    0xd0, 0x2c, 0x1e, 0x8f, 0xca, 0x3f, 0x0f, 0x02, 0xc1, 0xaf, 0xbd, 0x03, 0x01, 0x13, 0x8a, 0x6b,
    0x3a, 0x91, 0x11, 0x41, 0x4f, 0x67, 0xdc, 0xea, 0x97, 0xf2, 0xcf, 0xce, 0xf0, 0xb4, 0xe6, 0x73,
    0x96, 0xac, 0x74, 0x22, 0xe7, 0xad, 0x35, 0x85, 0xe2, 0xf9, 0x37, 0xe8, 0x1c, 0x75, 0xdf, 0x6e,
    0x47, 0xf1, 0x1a, 0x71, 0x1d, 0x29, 0xc5, 0x89, 0x6f, 0xb7, 0x62, 0x0e, 0xaa, 0x18, 0xbe, 0x1b,
    0xfc, 0x56, 0x3e, 0x4b, 0xc6, 0xd2, 0x79, 0x20, 0x9a, 0xdb, 0xc0, 0xfe, 0x78, 0xcd, 0x5a, 0xf4,
    0x1f, 0xdd, 0xa8, 0x33, 0x88, 0x07, 0xc7, 0x31, 0xb1, 0x12, 0x10, 0x59, 0x27, 0x80, 0xec, 0x5f,
    0x60, 0x51, 0x7f, 0xa9, 0x19, 0xb5, 0x4a, 0x0d, 0x2d, 0xe5, 0x7a, 0x9f, 0x93, 0xc9, 0x9c, 0xef,
    0xa0, 0xe0, 0x3b, 0x4d, 0xae, 0x2a, 0xf5, 0xb0, 0xc8, 0xeb, 0xbb, 0x3c, 0x83, 0x53, 0x99, 0x61,
    0x17, 0x2b, 0x04, 0x7e, 0xba, 0x77, 0xd6, 0x26, 0xe1, 0x69, 0x14, 0x63, 0x55, 0x21, 0x0c, 0x7d,
];

#[inline(always)]
fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    p
}

#[inline(always)]
fn reg128_to_bytes(r: reg128) -> [u8; 16] {
    let mut out = [0u8; 16];
    let dwords = unsafe { r.i32 };
    for i in 0..4 {
        out[i * 4..i * 4 + 4].copy_from_slice(&dwords[i].to_le_bytes());
    }
    out
}

#[inline(always)]
fn bytes_to_reg128(b: [u8; 16]) -> reg128 {
    reg128 {
        i32: [
            i32::from_le_bytes(b[0..4].try_into().unwrap()),
            i32::from_le_bytes(b[4..8].try_into().unwrap()),
            i32::from_le_bytes(b[8..12].try_into().unwrap()),
            i32::from_le_bytes(b[12..16].try_into().unwrap()),
        ],
    }
}

fn round_f64_imm(v: f64, imm: u8, mxcsr: u32) -> f64 {
    let mode = if (imm & 0x04) != 0 { (mxcsr >> 13) & 3 } else { (imm & 3) as u32 };
    match mode {
        0 => v.round_ties_even(),
        1 => v.floor(),
        2 => v.ceil(),
        _ => v.trunc(),
    }
}

#[inline(always)]
unsafe fn xmm_q(r: &reg128, i: usize) -> u64 {
    (r.i32[i * 2] as u32 as u64) | ((r.i32[i * 2 + 1] as u32 as u64) << 32)
}

#[inline(always)]
unsafe fn xmm_set_q(r: &mut reg128, i: usize, v: u64) {
    r.i32[i * 2] = v as i32;
    r.i32[i * 2 + 1] = (v >> 32) as i32;
}

/// Conversion x86 a entero de 32 bits: NaN o fuera de rango -> 0x80000000 (indefinido)
fn f64_to_i32_x86(v: f64, imm: u8, mxcsr: u32) -> u32 {
    let r = round_f64_imm(v, imm, mxcsr);
    if r.is_nan() || r >= 2147483648.0 || r < -2147483648.0 { 0x8000_0000 } else { r as i32 as u32 }
}

/// Conversion x86 a entero de 64 bits: NaN o fuera de rango -> 0x8000000000000000
fn f64_to_i64_x86(v: f64, imm: u8, mxcsr: u32) -> u64 {
    let r = round_f64_imm(v, imm, mxcsr);
    if r.is_nan() || r >= 9223372036854775808.0 || r < -9223372036854775808.0 { 1u64 << 63 } else { r as i64 as u64 }
}

fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h as u32) & 0x8000) << 16;
    let exp = (h >> 10) & 0x1F;
    let mant = (h & 0x3FF) as u32;
    let bits = if exp == 0 {
        if mant == 0 {
            sign
        }
        else {
            let mut m = mant;
            let mut e = 127 - 15 + 1;
            while (m & 0x400) == 0 {
                m <<= 1;
                e -= 1;
            }
            sign | (e << 23) | ((m & 0x3FF) << 13)
        }
    }
    else if exp == 31 {
        sign | 0x7F80_0000 | (mant << 13)
    }
    else {
        sign | (((exp as u32) + (127 - 15)) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

fn f32_to_f16(v: f32, imm: u8, mxcsr: u32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let mant = bits & 0x7F_FFFF;
    if exp == 255 {
        return sign | 0x7C00 | if mant != 0 { ((mant >> 13) as u16) | 1 } else { 0 };
    }
    let unbiased = exp - 127;
    if unbiased > 15 {
        return sign | 0x7C00;
    }
    if unbiased < -24 {
        return sign;
    }
    let mode = if (imm & 0x04) != 0 { (mxcsr >> 13) & 3 } else { (imm & 3) as u32 };
    let _ = mode;
    if unbiased < -14 {
        let shift = (-14 - unbiased) + 13;
        let m = (0x80_0000 | mant) >> shift;
        return sign | (m as u16);
    }
    let hexp = ((unbiased + 15) as u16) << 10;
    let hmant = (mant >> 13) as u16;
    let rem = mant & 0x1FFF;
    let round_up = if mode == 0 {
        rem > 0x1000 || (rem == 0x1000 && (hmant & 1) != 0)
    }
    else if mode == 1 {
        sign != 0 && rem != 0
    }
    else if mode == 2 {
        sign == 0 && rem != 0
    }
    else {
        false
    };
    let res = (sign | hexp | hmant) + if round_up { 1 } else { 0 };
    res
}

fn pcmp_str_exec(
    a_bytes: [u8; 16],
    b_bytes: [u8; 16],
    imm: u8,
    explicit_len: bool,
    is_mask: bool,
    eax_len: i64,
    edx_len: i64,
    is_64: bool,
) -> (u64, reg128, bool, bool, bool, bool) {
    let is_words = (imm & 0x01) != 0;
    let is_signed = (imm & 0x02) != 0;
    let agg = (imm >> 2) & 0x03;
    let pol = (imm >> 4) & 0x03;
    let max_lanes = if is_words { 8usize } else { 16usize };

    let elem_a = |idx: usize| -> i32 {
        if is_words {
            let v = u16::from_le_bytes([a_bytes[idx * 2], a_bytes[idx * 2 + 1]]);
            if is_signed { (v as i16) as i32 } else { v as i32 }
        }
        else if is_signed {
            (a_bytes[idx] as i8) as i32
        }
        else {
            a_bytes[idx] as i32
        }
    };
    let elem_b = |idx: usize| -> i32 {
        if is_words {
            let v = u16::from_le_bytes([b_bytes[idx * 2], b_bytes[idx * 2 + 1]]);
            if is_signed { (v as i16) as i32 } else { v as i32 }
        }
        else if is_signed {
            (b_bytes[idx] as i8) as i32
        }
        else {
            b_bytes[idx] as i32
        }
    };

    let (len_a, len_b) = if explicit_len {
        let a = (eax_len.unsigned_abs().min(max_lanes as u64)) as usize;
        let b = (edx_len.unsigned_abs().min(max_lanes as u64)) as usize;
        (a, b)
    }
    else {
        let mut a = max_lanes;
        for i in 0..max_lanes {
            if elem_a(i) == 0 {
                a = i;
                break;
            }
        }
        let mut b = max_lanes;
        for i in 0..max_lanes {
            if elem_b(i) == 0 {
                b = i;
                break;
            }
        }
        (a, b)
    };

    let mut int_res1 = 0u32;
    match agg {
        0 => {
            // Equal any
            for j in 0..len_b {
                let bj = elem_b(j);
                for i in 0..len_a {
                    if elem_a(i) == bj {
                        int_res1 |= 1 << j;
                        break;
                    }
                }
            }
        },
        1 => {
            // Ranges
            let pairs = len_a & !1;
            for j in 0..len_b {
                let bj = elem_b(j);
                let mut i = 0;
                while i < pairs {
                    if bj >= elem_a(i) && bj <= elem_a(i + 1) {
                        int_res1 |= 1 << j;
                        break;
                    }
                    i += 2;
                }
            }
        },
        2 => {
            // Equal each
            for j in 0..max_lanes {
                let a_inv = j >= len_a;
                let b_inv = j >= len_b;
                let eq = if a_inv && b_inv {
                    true
                }
                else if !a_inv && !b_inv {
                    elem_a(j) == elem_b(j)
                }
                else {
                    false
                };
                if eq {
                    int_res1 |= 1 << j;
                }
            }
        },
        _ => {
            // Equal ordered (substring)
            for j in 0..max_lanes {
                let mut ok = true;
                for i in 0..len_a {
                    let k = i + j;
                    if k >= max_lanes {
                        break;
                    }
                    if k >= len_b || elem_a(i) != elem_b(k) {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    int_res1 |= 1 << j;
                }
            }
        },
    }

    let full_mask = (1u32 << max_lanes) - 1;
    let valid_b_mask = if len_b >= max_lanes { full_mask } else { (1u32 << len_b) - 1 };
    let int_res2 = match pol {
        1 => int_res1 ^ full_mask,
        2 => int_res1,
        3 => int_res1 ^ valid_b_mask,
        _ => int_res1,
    } & full_mask;

    let cf = int_res2 != 0;
    let zf = len_b < max_lanes;
    let sf = len_a < max_lanes;
    let of = (int_res2 & 1) != 0;

    if is_mask {
        let xmm0 = if (imm & 0x40) == 0 {
            reg128 { i32: [int_res2 as i32, 0, 0, 0] }
        }
        else if is_words {
            let mut out = [0u8; 16];
            for i in 0..8 {
                let v = if ((int_res2 >> i) & 1) != 0 { 0xFFu8 } else { 0 };
                out[i * 2] = v;
                out[i * 2 + 1] = v;
            }
            bytes_to_reg128(out)
        }
        else {
            let mut out = [0u8; 16];
            for i in 0..16 {
                out[i] = if ((int_res2 >> i) & 1) != 0 { 0xFF } else { 0 };
            }
            bytes_to_reg128(out)
        };
        (0, xmm0, cf, zf, sf, of)
    }
    else {
        let idx = if int_res2 == 0 {
            max_lanes as u64
        }
        else if (imm & 0x40) != 0 {
            31 - int_res2.leading_zeros() as u64
        }
        else {
            int_res2.trailing_zeros() as u64
        };
        let _ = is_64;
        (idx, reg128 { i32: [0; 4] }, cf, zf, sf, of)
    }
}

fn aes_inv_mix_columns(s: [u8; 16]) -> [u8; 16] {
    let mut out = [0u8; 16];
    for c in 0..4 {
        let i = c * 4;
        let (s0, s1, s2, s3) = (s[i], s[i + 1], s[i + 2], s[i + 3]);
        out[i] = gf_mul(s0, 0x0e) ^ gf_mul(s1, 0x0b) ^ gf_mul(s2, 0x0d) ^ gf_mul(s3, 0x09);
        out[i + 1] = gf_mul(s0, 0x09) ^ gf_mul(s1, 0x0e) ^ gf_mul(s2, 0x0b) ^ gf_mul(s3, 0x0d);
        out[i + 2] = gf_mul(s0, 0x0d) ^ gf_mul(s1, 0x09) ^ gf_mul(s2, 0x0e) ^ gf_mul(s3, 0x0b);
        out[i + 3] = gf_mul(s0, 0x0b) ^ gf_mul(s1, 0x0d) ^ gf_mul(s2, 0x09) ^ gf_mul(s3, 0x0e);
    }
    out
}

fn aes_enc_round(state: reg128, key: reg128, last: bool) -> reg128 {
    let b = reg128_to_bytes(state);
    let k = reg128_to_bytes(key);
    // ShiftRows + SubBytes
    let sr = [
        AES_SBOX[b[0] as usize], AES_SBOX[b[5] as usize], AES_SBOX[b[10] as usize], AES_SBOX[b[15] as usize],
        AES_SBOX[b[4] as usize], AES_SBOX[b[9] as usize], AES_SBOX[b[14] as usize], AES_SBOX[b[3] as usize],
        AES_SBOX[b[8] as usize], AES_SBOX[b[13] as usize], AES_SBOX[b[2] as usize], AES_SBOX[b[7] as usize],
        AES_SBOX[b[12] as usize], AES_SBOX[b[1] as usize], AES_SBOX[b[6] as usize], AES_SBOX[b[11] as usize],
    ];
    let mut mc = sr;
    if !last {
        for c in 0..4 {
            let i = c * 4;
            let (s0, s1, s2, s3) = (sr[i], sr[i + 1], sr[i + 2], sr[i + 3]);
            mc[i] = gf_mul(s0, 2) ^ gf_mul(s1, 3) ^ s2 ^ s3;
            mc[i + 1] = s0 ^ gf_mul(s1, 2) ^ gf_mul(s2, 3) ^ s3;
            mc[i + 2] = s0 ^ s1 ^ gf_mul(s2, 2) ^ gf_mul(s3, 3);
            mc[i + 3] = gf_mul(s0, 3) ^ s1 ^ s2 ^ gf_mul(s3, 2);
        }
    }
    for i in 0..16 {
        mc[i] ^= k[i];
    }
    bytes_to_reg128(mc)
}

fn aes_dec_round(state: reg128, key: reg128, last: bool) -> reg128 {
    let b = reg128_to_bytes(state);
    let k = reg128_to_bytes(key);
    // InvShiftRows + InvSubBytes
    let sr = [
        AES_INV_SBOX[b[0] as usize], AES_INV_SBOX[b[13] as usize], AES_INV_SBOX[b[10] as usize], AES_INV_SBOX[b[7] as usize],
        AES_INV_SBOX[b[4] as usize], AES_INV_SBOX[b[1] as usize], AES_INV_SBOX[b[14] as usize], AES_INV_SBOX[b[11] as usize],
        AES_INV_SBOX[b[8] as usize], AES_INV_SBOX[b[5] as usize], AES_INV_SBOX[b[2] as usize], AES_INV_SBOX[b[15] as usize],
        AES_INV_SBOX[b[12] as usize], AES_INV_SBOX[b[9] as usize], AES_INV_SBOX[b[6] as usize], AES_INV_SBOX[b[3] as usize],
    ];
    let mut mc = if last { sr } else { aes_inv_mix_columns(sr) };
    for i in 0..16 {
        mc[i] ^= k[i];
    }
    bytes_to_reg128(mc)
}

#[inline(always)]
unsafe fn alu_op16(op_kind: u8, a: u64, b: u64) -> u64 {
    let cf_in = if op_kind == 2 || op_kind == 3 {
        CPU64.lazy_flags.eval_cf() as u64
    }
    else {
        0
    };
    let (res, lazy_op) = match op_kind {
        0 => (a.wrapping_add(b) & 0xFFFF, LazyFlagOp::Add),
        1 => ((a | b) & 0xFFFF, LazyFlagOp::Logic),
        2 => (a.wrapping_add(b).wrapping_add(cf_in) & 0xFFFF, LazyFlagOp::Adc),
        3 => (a.wrapping_sub(b).wrapping_sub(cf_in) & 0xFFFF, LazyFlagOp::Sbb),
        4 => ((a & b) & 0xFFFF, LazyFlagOp::Logic),
        5 => (a.wrapping_sub(b) & 0xFFFF, LazyFlagOp::Sub),
        6 => ((a ^ b) & 0xFFFF, LazyFlagOp::Logic),
        _ => (a.wrapping_sub(b) & 0xFFFF, LazyFlagOp::Sub),
    };
    CPU64
        .lazy_flags
        .record_with_cf(lazy_op, FlagOpSize::Size16, a, b, res, cf_in as u32);
    res
}

#[inline(always)]
/// Lectura de 128 bits en una direccion virtual; si cruza un limite de pagina se divide
/// en dos accesos de 64 bits (cada uno con su propia traduccion).
#[inline(always)]
/// MUL/IMUL: CF = OF = 1 si el resultado no cabe en la mitad baja.
/// SF, ZF, AF y PF quedan indefinidos (se conservan).
#[inline(always)]
unsafe fn set_mul_flags(overflow: bool) {
    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
    if overflow {
        f |= 0x801;
    }
    else {
        f &= !0x801;
    }
    CPU64.rflags = f;
    CPU64.lazy_flags.set_materialized(f);
}

/// MUL/IMUL de un operando compilados por el JIT64: `a` = AL/AX/EAX/RAX, segundo operando en
/// JIT64_MUL_B, modo = tamano | 0x100 si es IMUL. Devuelve la parte baja; la alta queda en
/// JIT64_MUL_HI. Flags CF/OF como el interprete.
pub static mut JIT64_MUL_HI: u64 = 0;
#[no_mangle]
pub unsafe extern "C" fn jit64_mul1(a: u64, mode: i32) -> u64 {
    let b = JIT64_MUL_B;
    let signed = mode & 0x100 != 0;
    let size = (mode & 0xFF) as u32;
    let (lo, hi, of) = match (size, signed) {
        (64, false) => {
            let f = (a as u128) * (b as u128);
            (f as u64, (f >> 64) as u64, (f >> 64) != 0)
        },
        (64, true) => {
            let f = (a as i64 as i128) * (b as i64 as i128);
            (f as u64, (f >> 64) as u64, f != (f as i64) as i128)
        },
        (32, false) => {
            let f = (a as u32 as u64) * (b as u32 as u64);
            (f & 0xFFFF_FFFF, f >> 32, (f >> 32) != 0)
        },
        (32, true) => {
            let f = (a as i32 as i64) * (b as i32 as i64);
            (f as u64 & 0xFFFF_FFFF, (f >> 32) as u64 & 0xFFFF_FFFF, f != (f as i32) as i64)
        },
        (16, false) => {
            let f = (a as u16 as u32) * (b as u16 as u32);
            ((f & 0xFFFF) as u64, (f >> 16) as u64, (f >> 16) != 0)
        },
        (16, true) => {
            let f = (a as i16 as i32) * (b as i16 as i32);
            ((f & 0xFFFF) as u64, ((f >> 16) & 0xFFFF) as u64, f != (f as i16) as i32)
        },
        (_, false) => {
            let f = (a as u8 as u16) * (b as u8 as u16);
            (f as u64, 0, (f >> 8) != 0)
        },
        (_, true) => {
            let f = (a as i8 as i16) * (b as i8 as i16);
            (f as u16 as u64, 0, f != (f as i8) as i16)
        },
    };
    set_mul_flags(of);
    JIT64_MUL_HI = hi;
    lo
}

/// Fija CF (bit 0) y OF (bit 1 de `v`) conservando el resto de flags (ROL/ROR compilados).
#[no_mangle]
pub unsafe extern "C" fn jit64_set_cf_of(v: i32) {
    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
    f = (f & !0x801) | (v as u64 & 1) | (((v as u64 >> 1) & 1) << 11);
    CPU64.rflags = f;
    CPU64.lazy_flags.set_materialized(f);
}

/// RFLAGS completo materializado (para combinar flags en codigo compilado).
#[no_mangle]
pub unsafe extern "C" fn jit64_get_rflags_full() -> u64 {
    let f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
    CPU64.rflags = f;
    CPU64.lazy_flags.set_materialized(f);
    f
}

/// RFLAGS materializado para PUSHF compilado (como el interprete).
#[no_mangle]
pub unsafe extern "C" fn jit64_get_rflags() -> u64 {
    let f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
    CPU64.rflags = f;
    CPU64.lazy_flags.set_materialized(f);
    f & 0x3F_FFFF
}

/// IMUL r,r/m compilado por el JIT64: segundo operando en JIT64_MUL_B; calcula el producto
/// truncado al tamano y fija CF/OF como el interprete (antes el JIT no tocaba los flags y
/// `imul; jo` de las comprobaciones de desbordamiento de glibc fallaba).
pub static mut JIT64_MUL_B: u64 = 0;
#[no_mangle]
pub unsafe extern "C" fn jit64_imul(a: u64, size: i32) -> u64 {
    let b = JIT64_MUL_B;
    let (res, overflow) = match size {
        64 => {
            let full = (a as i64 as i128) * (b as i64 as i128);
            (full as u64, full != (full as i64) as i128)
        },
        16 => {
            let full = (a as i16 as i32) * (b as i16 as i32);
            (full as u16 as u64, full != (full as i16) as i32)
        },
        _ => {
            let full = (a as i32 as i64) * (b as i32 as i64);
            (full as u32 as u64, full != (full as i32) as i64)
        },
    };
    set_mul_flags(overflow);
    res
}

/// DPPS: producto escalar condicionado por imm8[7:4], difundido segun imm8[3:0].
fn dpps128(a: reg128, b: reg128, imm: u8) -> reg128 {
    unsafe {
        let mut t = [0f32; 4];
        for i in 0..4 {
            if imm & (0x10 << i) != 0 {
                t[i] = f32::from_bits(a.u32[i]) * f32::from_bits(b.u32[i]);
            }
        }
        let sum = (t[0] + t[1]) + (t[2] + t[3]);
        let mut o = reg128 { u64: [0, 0] };
        for i in 0..4 {
            if imm & (1 << i) != 0 {
                o.u32[i] = sum.to_bits();
            }
        }
        o
    }
}

/// MPSADBW: 8 sumas de diferencias absolutas de bloques de 4 bytes.
fn mpsadbw128(a: reg128, b: reg128, imm: u8) -> reg128 {
    unsafe {
        let off_a = ((imm >> 2) & 1) as usize * 4;
        let off_b = (imm & 3) as usize * 4;
        let mut o = reg128 { u64: [0, 0] };
        for i in 0..8 {
            let mut s = 0u16;
            for j in 0..4 {
                s += (a.u8[off_a + i + j] as i16 - b.u8[off_b + j] as i16).unsigned_abs();
            }
            o.u16[i] = s;
        }
        o
    }
}

unsafe fn read_u128_vaddr(addr: u64, user: bool) -> OrPageFault<reg128> {
    if (addr & 0xFFF) <= 0xFF0 {
        let p = translate_address_vaddr(addr, false, user, false, true, false)?;
        Ok(memory::read128(p))
    }
    else {
        let lo = read_u64_vaddr_with_user(addr, user)?;
        let hi = read_u64_vaddr_with_user(addr.wrapping_add(8), user)?;
        Ok(reg128 { u64: [lo, hi] })
    }
}

/// Escritura de 128 bits en una direccion virtual, segura entre paginas: se traducen ambas
/// paginas antes de escribir para no dejar una escritura a medias si la segunda falla.
#[inline(always)]
unsafe fn write_u128_vaddr(addr: u64, v: reg128, user: bool) -> OrPageFault<()> {
    if (addr & 0xFFF) <= 0xFF0 {
        let p = translate_address_vaddr(addr, true, user, false, true, false)?;
        mem64_write128(p, v);
    }
    else {
        translate_address_vaddr(addr, true, user, false, true, false)?;
        translate_address_vaddr(addr.wrapping_add(15), true, user, false, true, false)?;
        write_u64_vaddr_with_user(addr, v.u64[0], user)?;
        write_u64_vaddr_with_user(addr.wrapping_add(8), v.u64[1], user)?;
    }
    Ok(())
}

unsafe fn read_xmm_operand(
    modrm: u8,
    rex: RexPrefix,
    addr_size_67: bool,
    seg_override: Option<u32>,
    require_aligned: bool,
) -> OrPageFault<Option<reg128>> {
    if (modrm >> 6) == 3 {
        Ok(Some(CPU64.reg_xmm[rex.extend_rm((modrm & 7) as u32) as usize]))
    }
    else {
        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
        if require_aligned && (addr & 0xF) != 0 {
            trigger_gp(0);
            return Ok(None);
        }
        Ok(Some(read_u128_vaddr(addr, *cpl == 3)?))
    }
}

#[inline(always)]
unsafe fn alu_op8(op_kind: u8, a: u64, b: u64) -> u64 {
    let cf_in = if op_kind == 2 || op_kind == 3 {
        CPU64.lazy_flags.eval_cf() as u64
    }
    else {
        0
    };
    let (res, lazy_op) = match op_kind {
        0 => (a.wrapping_add(b) & 0xFF, LazyFlagOp::Add),
        1 => ((a | b) & 0xFF, LazyFlagOp::Logic),
        2 => (a.wrapping_add(b).wrapping_add(cf_in) & 0xFF, LazyFlagOp::Adc),
        3 => (a.wrapping_sub(b).wrapping_sub(cf_in) & 0xFF, LazyFlagOp::Sbb),
        4 => ((a & b) & 0xFF, LazyFlagOp::Logic),
        5 => (a.wrapping_sub(b) & 0xFF, LazyFlagOp::Sub),
        6 => ((a ^ b) & 0xFF, LazyFlagOp::Logic),
        _ => (a.wrapping_sub(b) & 0xFF, LazyFlagOp::Sub),
    };
    CPU64
        .lazy_flags
        .record_with_cf(lazy_op, FlagOpSize::Size8, a, b, res, cf_in as u32);
    res
}

/// Core 64-bit mode prefix + instruction dispatcher for exclusive x86-64 opcodes.
/// Returns `Ok(true)` if handled by the 64-bit fast dispatcher, `Ok(false)` to fall back
/// to the standard decoder.
#[inline(never)]
pub unsafe fn step64_exclusive_opcode() -> OrPageFault<bool> {
    struct Step64Guard;
    impl Drop for Step64Guard {
        fn drop(&mut self) {
            unsafe {
                CPU64.in_instruction = false;
            }
        }
    }

    let legacy_vex = LEGACY_VEX.is_some();
    let saved_rip = if legacy_vex { LEGACY_VEX_START } else { CPU64.rip };
    CPU64.fault_rip = saved_rip;
    CPU64.in_instruction = true;
    let _guard = Step64Guard;
    let mut rex = RexPrefix::NONE;
    let mut op_size_66 = false;
    let mut addr_size_67 = false;
    let mut rep_f2 = false;
    let mut rep_f3 = false;
    let mut seg_override: Option<u32> = None;
    let mut count = 0u8;

    let opcode = if legacy_vex { 0xC4 } else { loop {
        if count >= 15 {
            CPU64.rip = saved_rip;
            trigger_gp(0);
            return Ok(true);
        }
        let b = fetch_u8_rip()?;
        match b {
            0x26 | 0x2E | 0x36 | 0x3E | 0xF0 => {
                rex = RexPrefix::NONE;
                if COMPAT_EXEC && b != 0xF0 {
                    seg_override = Some((b as u32 >> 3) & 3); // ES, CS, SS, DS
                }
            },
            0xF2 => {
                rep_f2 = true;
                rex = RexPrefix::NONE;
            },
            0xF3 => {
                rep_f3 = true;
                rex = RexPrefix::NONE;
            },
            0x64 => {
                seg_override = Some(crate::regs::FS);
                rex = RexPrefix::NONE;
            },
            0x65 => {
                seg_override = Some(crate::regs::GS);
                rex = RexPrefix::NONE;
            },
            0x66 => {
                op_size_66 = true;
                rex = RexPrefix::NONE;
            },
            0x67 => {
                addr_size_67 = true;
                rex = RexPrefix::NONE;
            },
            0x40..=0x4F => {
                rex = RexPrefix::decode(b).unwrap_or(RexPrefix::NONE);
            },
            op => break op,
        }
        count += 1;
    } };

    CPU64.rex = rex;
    CUR_OPSIZE16 = op_size_66;
    set_cur_opcode(0, opcode);

    match opcode {
        0x6C..=0x6F => {
            // INS (6C/6D) y OUTS (6E/6F), con REP; direcciones de 64 bits en RDI/RSI.
            let is_out = opcode >= 0x6E;
            let size: u64 = if opcode & 1 == 0 { 1 } else if op_size_66 { 2 } else { 4 };
            let port = CPU64.read_reg16(RDX) as i32;
            let step = if CPU64.rflags & (1 << 10) != 0 { size.wrapping_neg() } else { size };
            let user = *cpl == 3;
            let rep = rep_f3 || rep_f2;
            let mut count = if rep { CPU64.read_reg64(RCX) } else { 1 };
            while count > 0 {
                if is_out {
                    let rsi = CPU64.read_reg64(crate::regs::RSI);
                    match size {
                        1 => {
                            let p = translate_address_vaddr(rsi, false, user, false, true, false)?;
                            crate::cpu::cpu::io_port_write8(port, memory::read8(p));
                        },
                        2 => crate::cpu::cpu::io_port_write16(port, read_u16_vaddr_with_user(rsi, user)? as i32),
                        _ => crate::cpu::cpu::io_port_write32(port, read_u32_vaddr_with_user(rsi, user)? as i32),
                    }
                    CPU64.write_reg64(crate::regs::RSI, rsi.wrapping_add(step));
                }
                else {
                    let rdi = CPU64.read_reg64(crate::regs::RDI);
                    match size {
                        1 => {
                            let p = translate_address_vaddr(rdi, true, user, false, true, false)?;
                            memory::write8(p, crate::cpu::cpu::io_port_read8(port));
                        },
                        2 => write_u16_vaddr_with_user(rdi, crate::cpu::cpu::io_port_read16(port) as u16, user)?,
                        _ => write_u32_vaddr_with_user(rdi, crate::cpu::cpu::io_port_read32(port) as u32, user)?,
                    }
                    CPU64.write_reg64(crate::regs::RDI, rdi.wrapping_add(step));
                }
                count -= 1;
                if rep {
                    CPU64.write_reg64(RCX, count);
                }
            }
            Ok(true)
        },
        0xAC | 0xAD => {
            // LODSB / LODSW / LODSD / LODSQ, con REP; direccion de 64 bits en RSI.
            let size: u64 = if opcode == 0xAC { 1 } else if rex.w { 8 } else if op_size_66 { 2 } else { 4 };
            let step = if CPU64.rflags & (1 << 10) != 0 { size.wrapping_neg() } else { size };
            let user = *cpl == 3;
            let rep = rep_f3 || rep_f2;
            let mut count = if rep { CPU64.read_reg64(RCX) } else { 1 };
            while count > 0 {
                let rsi = CPU64.read_reg64(crate::regs::RSI);
                match size {
                    1 => {
                        let p = translate_address_vaddr(rsi, false, user, false, true, false)?;
                        CPU64.write_reg8(RAX, false, memory::read8(p) as u8);
                    },
                    2 => CPU64.write_reg16(RAX, read_u16_vaddr_with_user(rsi, user)?),
                    4 => CPU64.write_reg32(RAX, read_u32_vaddr_with_user(rsi, user)?),
                    _ => CPU64.write_reg64(RAX, read_u64_vaddr_with_user(rsi, user)?),
                }
                CPU64.write_reg64(crate::regs::RSI, rsi.wrapping_add(step));
                count -= 1;
                if rep {
                    CPU64.write_reg64(RCX, count);
                }
            }
            Ok(true)
        },
        0x86 => {
            // XCHG r/m8, r8 (con memoria es implicitamente atomico)
            let modrm = fetch_u8_rip()?;
            let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
            let rv = CPU64.read_reg8(reg, rex.present);
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let mv = CPU64.read_reg8(rm, rex.present);
                CPU64.write_reg8(rm, rex.present, rv);
                CPU64.write_reg8(reg, rex.present, mv);
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let p = translate_address_vaddr(addr, true, *cpl == 3, false, true, false)?;
                let mv = memory::read8(p) as u8;
                memory::write8(p, rv as i32);
                CPU64.write_reg8(reg, rex.present, mv);
            }
            Ok(true)
        },
        // ---- Formas de 16 bits (prefijo 0x66 sin REX.W) que antes caian a la via
        // clasica, donde la direccion se truncaba a 32 bits y se ignoraba REX. ----
        0x90..=0x97 if op_size_66 && !rex.w && !rep_f3 => {
            // XCHG AX, r16 (66 90 = NOP de 2 bytes)
            let reg = rex.extend_rm((opcode - 0x90) as u32);
            if reg != 0 {
                let a = CPU64.read_reg16(0);
                let b = CPU64.read_reg16(reg);
                CPU64.write_reg16(0, b);
                CPU64.write_reg16(reg, a);
            }
            Ok(true)
        },
        0xC7 if op_size_66 && !rex.w => {
            // MOV r/m16, imm16
            let modrm = fetch_u8_rip()?;
            if (modrm >> 6) == 3 {
                let imm = fetch_u16_rip()?;
                CPU64.write_reg16(rex.extend_rm((modrm & 7) as u32), imm);
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let imm = fetch_u16_rip()?;
                write_u16_vaddr_with_user(addr, imm, *cpl == 3)?;
            }
            Ok(true)
        },
        0x05 | 0x0D | 0x15 | 0x1D | 0x25 | 0x2D | 0x35 | 0x3D if op_size_66 && !rex.w => {
            // ALU AX, imm16
            let imm = fetch_u16_rip()? as u64;
            let kind = (opcode >> 3) & 7;
            let res = alu_op16(kind, CPU64.read_reg16(0) as u64, imm);
            if kind != 7 {
                CPU64.write_reg16(0, res as u16);
            }
            Ok(true)
        },
        0x87 if op_size_66 && !rex.w => {
            // XCHG r/m16, r16
            let modrm = fetch_u8_rip()?;
            let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
            let rv = CPU64.read_reg16(reg);
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let mv = CPU64.read_reg16(rm);
                CPU64.write_reg16(rm, rv);
                CPU64.write_reg16(reg, mv);
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let user = *cpl == 3;
                let mv = read_u16_vaddr_with_user(addr, user)?;
                write_u16_vaddr_with_user(addr, rv, user)?;
                CPU64.write_reg16(reg, mv);
            }
            Ok(true)
        },
        0xF7 if op_size_66 && !rex.w => {
            // Grupo 3 de 16 bits: TEST, NOT, NEG, MUL, IMUL, DIV, IDIV
            let modrm = fetch_u8_rip()?;
            let subop = (modrm >> 3) & 7;
            let user = *cpl == 3;
            let (val, addr_opt, rm_opt) = if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                (CPU64.read_reg16(rm) as u64, None, Some(rm))
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                (read_u16_vaddr_with_user(addr, user)? as u64, Some(addr), None)
            };
            let store = |v: u16| -> OrPageFault<()> {
                if let Some(rm) = rm_opt {
                    CPU64.write_reg16(rm, v);
                }
                else if let Some(addr) = addr_opt {
                    write_u16_vaddr_with_user(addr, v, user)?;
                }
                Ok(())
            };
            match subop {
                0 | 1 => {
                    let imm = fetch_u16_rip()? as u64;
                    alu_op16(4, val, imm);
                },
                2 => store(!(val as u16))?,
                3 => {
                    let res = alu_op16(5, 0, val);
                    store(res as u16)?;
                },
                4 => {
                    let prod = (CPU64.read_reg16(0) as u32) * (val as u32);
                    CPU64.write_reg16(0, prod as u16);
                    CPU64.write_reg16(2, (prod >> 16) as u16);
                    set_mul_flags((prod >> 16) != 0);
                },
                5 => {
                    let prod = (CPU64.read_reg16(0) as i16 as i32) * (val as i16 as i32);
                    CPU64.write_reg16(0, prod as u16);
                    CPU64.write_reg16(2, (prod >> 16) as u16);
                    set_mul_flags(prod != (prod as i16) as i32);
                },
                6 => {
                    let dividend = (CPU64.read_reg16(2) as u32) << 16 | CPU64.read_reg16(0) as u32;
                    let d = val as u32;
                    if d == 0 || dividend / d > 0xFFFF {
                        crate::cpu::cpu::trigger_de();
                        return Err(());
                    }
                    CPU64.write_reg16(0, (dividend / d) as u16);
                    CPU64.write_reg16(2, (dividend % d) as u16);
                },
                _ => {
                    let dividend = ((CPU64.read_reg16(2) as u32) << 16 | CPU64.read_reg16(0) as u32) as i32;
                    let d = val as i16 as i32;
                    if d == 0 {
                        crate::cpu::cpu::trigger_de();
                        return Err(());
                    }
                    let q = dividend.wrapping_div(d);
                    if q > i16::MAX as i32 || q < i16::MIN as i32 {
                        crate::cpu::cpu::trigger_de();
                        return Err(());
                    }
                    CPU64.write_reg16(0, q as u16);
                    CPU64.write_reg16(2, dividend.wrapping_rem(d) as u16);
                },
            }
            Ok(true)
        },
        0x50..=0x57 if op_size_66 && !rex.w => {
            // PUSH r16
            let val = CPU64.read_reg16(rex.extend_rm((opcode - 0x50) as u32));
            push16_user(val)?;
            Ok(true)
        },
        0x58..=0x5F if op_size_66 && !rex.w => {
            // POP r16
            let val = pop16_user()?;
            CPU64.write_reg16(rex.extend_rm((opcode - 0x58) as u32), val);
            Ok(true)
        },
        0x50..=0x57 => {
            // PUSH r64 (default 64-bit operand size in 64-bit mode)
            let reg = rex.extend_rm((opcode - 0x50) as u32);
            let val = CPU64.read_reg64(reg);
            push64_user(val)?;
            Ok(true)
        },
        0x58..=0x5F => {
            // POP r64
            let reg = rex.extend_rm((opcode - 0x58) as u32);
            let val = pop64_user()?;
            CPU64.write_reg64(reg, val);
            Ok(true)
        },
        0x63 if !op_size_66 => {
            // MOVSXD r64/32, r/m32
            let modrm = fetch_u8_rip()?;
            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
            let val32 = if (modrm >> 6) == 3 {
                CPU64.read_reg32(rex.extend_rm((modrm & 7) as u32))
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                read_u32_vaddr_with_user(addr, *cpl == 3)?
            };
            if rex.w {
                CPU64.write_reg64(dst, (val32 as i32 as i64) as u64);
            }
            else {
                CPU64.write_reg32(dst, val32);
            }
            Ok(true)
        },
        0x69 | 0x6B => {
            // IMUL r16/32/64, r/m16/32/64, imm8s/imm16/imm32s
            let is_16 = op_size_66 && !rex.w;
            let modrm = fetch_u8_rip()?;
            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
            let src = if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                if rex.w {
                    CPU64.read_reg64(rm)
                }
                else if is_16 {
                    CPU64.read_reg16(rm) as u64
                }
                else {
                    CPU64.read_reg32(rm) as u64
                }
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let user = *cpl == 3;
                if rex.w {
                    read_u64_vaddr_with_user(addr, user)?
                }
                else if is_16 {
                    read_u16_vaddr_with_user(addr, user)? as u64
                }
                else {
                    read_u32_vaddr_with_user(addr, user)? as u64
                }
            };
            let imm = if opcode == 0x6B {
                (fetch_u8_rip()? as i8) as i64
            }
            else if is_16 {
                (fetch_u16_rip()? as i16) as i64
            }
            else {
                (fetch_u32_rip()? as i32) as i64
            };
            let overflow = if rex.w {
                let (lo, hi) = imul64_128(src as i64, imm);
                CPU64.write_reg64(dst, lo);
                (hi as i64) != ((lo as i64) >> 63)
            }
            else if is_16 {
                let full = (src as i16 as i32).wrapping_mul(imm as i32);
                let lo = full as i16 as u16;
                CPU64.write_reg16(dst, lo);
                full != (lo as i16 as i32)
            }
            else {
                let full = (src as i32 as i64).wrapping_mul(imm);
                let lo = full as i32 as u32;
                CPU64.write_reg64(dst, lo as u64);
                full != (lo as i32 as i64)
            };
            let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
            if overflow {
                f |= (1 << 0) | (1 << 11);
            }
            else {
                f &= !((1 << 0) | (1 << 11));
            }
            CPU64.rflags = f;
            CPU64.lazy_flags.set_materialized(f);
            Ok(true)
        },
        0x70..=0x7F => {
            // Jcc rel8
            let disp = (fetch_u8_rip()? as i8) as i64 as u64;
            if CPU64.lazy_flags.eval_cc(opcode & 0xF) {
                CPU64.rip = CPU64.rip.wrapping_add(disp);
            }
            Ok(true)
        },
        0xE0..=0xE3 => {
            // LOOPNE, LOOPE, LOOP y JRCXZ (con 67, sobre ECX). No tocan los indicadores
            let disp = (fetch_u8_rip()? as i8) as i64 as u64;
            let mask = if addr_size_67 { 0xFFFF_FFFF } else { u64::MAX };
            let mut count = CPU64.read_reg64(1) & mask;
            let taken = if opcode == 0xE3 {
                count == 0
            }
            else {
                count = count.wrapping_sub(1) & mask;
                CPU64.write_reg64(1, count);
                count != 0
                    && match opcode {
                        0xE0 => !CPU64.lazy_flags.eval_cc(4),
                        0xE1 => CPU64.lazy_flags.eval_cc(4),
                        _ => true,
                    }
            };
            if taken {
                CPU64.rip = CPU64.rip.wrapping_add(disp);
            }
            Ok(true)
        },
        0x81 | 0x83 => {
            // ALU r/m16/32/64, imm16/32s (0x81) or imm8s (0x83)
            let is_16 = op_size_66 && !rex.w;
            let modrm = fetch_u8_rip()?;
            let alu_kind = (modrm >> 3) & 7;
            let read_imm = || -> OrPageFault<u64> {
                if opcode == 0x83 {
                    Ok((fetch_u8_rip()? as i8) as i64 as u64)
                }
                else if is_16 {
                    Ok(fetch_u16_rip()? as u64)
                }
                else {
                    Ok((fetch_u32_rip()? as i32) as i64 as u64)
                }
            };
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let imm = read_imm()?;
                if is_16 {
                    let a = CPU64.read_reg16(rm) as u64;
                    let res = alu_op16(alu_kind, a, imm & 0xFFFF);
                    if alu_kind != 7 {
                        CPU64.write_reg16(rm, res as u16);
                    }
                }
                else {
                    let a = if rex.w {
                        CPU64.read_reg64(rm)
                    }
                    else {
                        CPU64.read_reg32(rm) as u64
                    };
                    let (res, _) = alu_op_val(alu_kind, a, imm, rex.w);
                    if alu_kind != 7 {
                        if rex.w {
                            CPU64.write_reg64(rm, res);
                        }
                        else {
                            CPU64.write_reg32(rm, res as u32);
                        }
                    }
                }
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let imm = read_imm()?;
                let user = *cpl == 3;
                if is_16 {
                    let a = read_u16_vaddr_with_user(addr, user)? as u64;
                    let res = alu_op16(alu_kind, a, imm & 0xFFFF);
                    if alu_kind != 7 {
                        write_u16_vaddr_with_user(addr, res as u16, user)?;
                    }
                }
                else {
                    let a = if rex.w {
                        read_u64_vaddr_with_user(addr, user)?
                    }
                    else {
                        read_u32_vaddr_with_user(addr, user)? as u64
                    };
                    let (res, _) = alu_op_val(alu_kind, a, imm, rex.w);
                    if alu_kind != 7 {
                        if rex.w {
                            write_u64_vaddr_with_user(addr, res, user)?;
                        }
                        else {
                            write_u32_vaddr_with_user(addr, res as u32, user)?;
                        }
                    }
                }
            }
            Ok(true)
        },
        0x62 if !op_size_66 && !rex.present => {
            // EVEX 4-byte prefix (AVX-512)
            let p1 = fetch_u8_rip()?;
            let p2 = fetch_u8_rip()?;
            let p3 = fetch_u8_rip()?;
            let op = fetch_u8_rip()?;
            let evex_r = (p1 & 0x80) == 0;
            let evex_x = (p1 & 0x40) == 0;
            let evex_b = (p1 & 0x20) == 0;
            let evex_rp = (p1 & 0x10) == 0;
            let map_sel = p1 & 0x07;
            set_cur_opcode(map_sel as u8, op);
            let evex_w = (p2 & 0x80) != 0;
            let vvvv_lo = ((!p2) >> 3) & 0xF;
            let evex_pp = p2 & 0x03;
            let z_mask = (p3 & 0x80) != 0;
            let ll = (p3 >> 5) & 0x03;
            let bcast = (p3 & 0x10) != 0;
            let vp = (p3 & 0x08) == 0;
            let k_idx = (p3 & 0x07) as usize;
            let vec_bytes = match ll {
                0 => 16usize,
                1 => 32usize,
                2 => 64usize,
                _ => {
                    crate::cpu::cpu::trigger_ud();
                    return Ok(true);
                },
            };
            let v_rex = RexPrefix {
                present: true,
                w: evex_w,
                r: evex_r,
                x: evex_x,
                b: evex_b,
            };
            let modrm = fetch_u8_rip()?;
            let reg = (((modrm >> 3) & 7) as usize)
                | if evex_r { 8 } else { 0 }
                | if evex_rp { 16 } else { 0 };
            let vvvv = (vvvv_lo as usize) | if vp { 16 } else { 0 };
            let kmask = if k_idx == 0 { u64::MAX } else { CPU64.opmask[k_idx] };
            let user = *cpl == 3;
            let read_vec = |m: u8| -> OrPageFault<[reg128; 4]> {
                let zero = reg128 { i32: [0; 4] };
                if (m >> 6) == 3 {
                    let rm = ((m & 7) as usize)
                        | if evex_b { 8 } else { 0 }
                        | if evex_x { 16 } else { 0 };
                    Ok(CPU64.read_zmm(rm))
                }
                else {
                    let addr = resolve_modrm64_with_op(m, v_rex, addr_size_67, seg_override)?;
                    if bcast {
                        let lane = if evex_w {
                            let q = read_u64_vaddr_with_user(addr, user)?;
                            reg128 { i32: [q as i32, (q >> 32) as i32, q as i32, (q >> 32) as i32] }
                        }
                        else {
                            let d = read_u32_vaddr_with_user(addr, user)? as i32;
                            reg128 { i32: [d, d, d, d] }
                        };
                        Ok([lane, lane, lane, lane])
                    }
                    else {
                        let mut out = [zero; 4];
                        let n128 = vec_bytes / 16;
                        for l in 0..n128 {
                            let p = translate_address_vaddr(addr.wrapping_add((l as u64) * 16), false, user, false, true, false)?;
                            out[l] = memory::read128(p);
                        }
                        Ok(out)
                    }
                }
            };
            let merge_masked = |old_v: [reg128; 4], new_v: [reg128; 4], is_64: bool| -> [reg128; 4] {
                if k_idx == 0 {
                    return new_v;
                }
                let mut out = if z_mask { [reg128 { i32: [0; 4] }; 4] } else { old_v };
                let n128 = vec_bytes / 16;
                if is_64 {
                    for l in 0..n128 {
                        for h in 0..2 {
                            let bit = l * 2 + h;
                            if ((kmask >> bit) & 1) != 0 {
                                out[l].i32[h * 2] = new_v[l].i32[h * 2];
                                out[l].i32[h * 2 + 1] = new_v[l].i32[h * 2 + 1];
                            }
                        }
                    }
                }
                else {
                    for l in 0..n128 {
                        for d in 0..4 {
                            let bit = l * 4 + d;
                            if ((kmask >> bit) & 1) != 0 {
                                out[l].i32[d] = new_v[l].i32[d];
                            }
                        }
                    }
                }
                out
            };
            match (map_sel, op) {
                (1, 0x10 | 0x11 | 0x28 | 0x29 | 0x6F | 0x7F) => {
                    // EVEX VMOVUPS/UPD/APS/APD/DQA32/64/DQU32/64
                    let is_store = matches!(op, 0x11 | 0x29 | 0x7F); // 0x6F es carga aunque sea impar
                    if is_store {
                        let s = CPU64.read_zmm(reg);
                        if (modrm >> 6) == 3 {
                            let rm = ((modrm & 7) as usize)
                                | if evex_b { 8 } else { 0 }
                                | if evex_x { 16 } else { 0 };
                            let merged = merge_masked(CPU64.read_zmm(rm), s, evex_w);
                            CPU64.write_zmm(rm, merged, vec_bytes);
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            let n128 = vec_bytes / 16;
                            if k_idx == 0 {
                                for l in 0..n128 {
                                    let p = translate_address_vaddr(addr.wrapping_add((l as u64) * 16), true, user, false, true, false)?;
                                    mem64_write128(p, s[l]);
                                }
                            }
                            else if evex_w {
                                for bit in 0..(n128 * 2) {
                                    if ((kmask >> bit) & 1) != 0 {
                                        let r = s[bit / 2];
                                        let h = (bit & 1) * 2;
                                        let q = (r.i32[h] as u32 as u64) | ((r.i32[h + 1] as u32 as u64) << 32);
                                        write_u64_vaddr_with_user(addr.wrapping_add((bit as u64) * 8), q, user)?;
                                    }
                                }
                            }
                            else {
                                for bit in 0..(n128 * 4) {
                                    if ((kmask >> bit) & 1) != 0 {
                                        write_u32_vaddr_with_user(addr.wrapping_add((bit as u64) * 4), s[bit / 4].i32[bit & 3] as u32, user)?;
                                    }
                                }
                            }
                        }
                    }
                    else {
                        let s = read_vec(modrm)?;
                        let merged = merge_masked(CPU64.read_zmm(reg), s, evex_w);
                        CPU64.write_zmm(reg, merged, vec_bytes);
                    }
                    Ok(true)
                },
                (1, 0x54 | 0x55 | 0x56 | 0x57 | 0xDB | 0xDF | 0xEB | 0xEF | 0xD4 | 0xFA | 0xFB | 0xFE) => {
                    // EVEX bitwise & integer add/sub (32/64-bit lanes)
                    let a = CPU64.read_zmm(vvvv);
                    let b = read_vec(modrm)?;
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    let n128 = vec_bytes / 16;
                    for l in 0..n128 {
                        if matches!(op, 0xD4 | 0xFB) || (evex_w && matches!(op, 0x54..=0x57 | 0xDB | 0xDF | 0xEB | 0xEF)) {
                            for h in 0..2 {
                                let av = (a[l].i32[h * 2] as u32 as u64) | ((a[l].i32[h * 2 + 1] as u32 as u64) << 32);
                                let bv = (b[l].i32[h * 2] as u32 as u64) | ((b[l].i32[h * 2 + 1] as u32 as u64) << 32);
                                let r = match op {
                                    0xD4 => av.wrapping_add(bv),
                                    0xFB => av.wrapping_sub(bv),
                                    0x54 | 0xDB => av & bv,
                                    0x55 | 0xDF => (!av) & bv,
                                    0x56 | 0xEB => av | bv,
                                    _ => av ^ bv,
                                };
                                res[l].i32[h * 2] = r as i32;
                                res[l].i32[h * 2 + 1] = (r >> 32) as i32;
                            }
                        }
                        else {
                            for d in 0..4 {
                                let av = a[l].i32[d];
                                let bv = b[l].i32[d];
                                res[l].i32[d] = match op {
                                    0xFE => av.wrapping_add(bv),
                                    0xFA => av.wrapping_sub(bv),
                                    0x54 | 0xDB => av & bv,
                                    0x55 | 0xDF => (!av) & bv,
                                    0x56 | 0xEB => av | bv,
                                    _ => av ^ bv,
                                };
                            }
                        }
                    }
                    let merged = merge_masked(CPU64.read_zmm(reg), res, evex_w);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (1, 0x58 | 0x59 | 0x5C | 0x5D | 0x5E | 0x5F) => {
                    // EVEX VADD/VMUL/VSUB/VMIN/VDIV/VMAX PS/PD
                    let a = CPU64.read_zmm(vvvv);
                    let b = read_vec(modrm)?;
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    let n128 = vec_bytes / 16;
                    let is_pd = evex_pp == 1;
                    for l in 0..n128 {
                        if is_pd {
                            for h in 0..2 {
                                let x = f64::from_bits((a[l].i32[h * 2] as u32 as u64) | ((a[l].i32[h * 2 + 1] as u32 as u64) << 32));
                                let y = f64::from_bits((b[l].i32[h * 2] as u32 as u64) | ((b[l].i32[h * 2 + 1] as u32 as u64) << 32));
                                let r = match op { 0x58 => x + y, 0x59 => x * y, 0x5C => x - y, 0x5D => if x < y { x } else { y }, 0x5E => x / y, _ => if x > y { x } else { y } }.to_bits();
                                res[l].i32[h * 2] = r as i32;
                                res[l].i32[h * 2 + 1] = (r >> 32) as i32;
                            }
                        }
                        else {
                            for d in 0..4 {
                                let x = f32::from_bits(a[l].i32[d] as u32);
                                let y = f32::from_bits(b[l].i32[d] as u32);
                                res[l].i32[d] = match op { 0x58 => x + y, 0x59 => x * y, 0x5C => x - y, 0x5D => if x < y { x } else { y }, 0x5E => x / y, _ => if x > y { x } else { y } }.to_bits() as i32;
                            }
                        }
                    }
                    let merged = merge_masked(CPU64.read_zmm(reg), res, is_pd);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (2, 0x58 | 0x59) if evex_pp == 1 => {
                    // EVEX VPBROADCASTD (58) / VPBROADCASTQ (59)
                    let lane = if (modrm >> 6) == 3 {
                        let rm = ((modrm & 7) as usize) | if evex_b { 8 } else { 0 } | if evex_x { 16 } else { 0 };
                        let s = CPU64.read_zmm(rm)[0];
                        if op == 0x58 {
                            reg128 { i32: [s.i32[0], s.i32[0], s.i32[0], s.i32[0]] }
                        }
                        else {
                            reg128 { i32: [s.i32[0], s.i32[1], s.i32[0], s.i32[1]] }
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        if op == 0x58 {
                            let d = read_u32_vaddr_with_user(addr, user)? as i32;
                            reg128 { i32: [d, d, d, d] }
                        }
                        else {
                            let q = read_u64_vaddr_with_user(addr, user)?;
                            reg128 { i32: [q as i32, (q >> 32) as i32, q as i32, (q >> 32) as i32] }
                        }
                    };
                    let merged = merge_masked(CPU64.read_zmm(reg), [lane; 4], op == 0x59);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (2, 0x16) if evex_pp == 1 => {
                    // EVEX VPERMPS / VPERMPD (identical bitwise lane permutation to VPERMD/VPERMQ)
                    let idx = CPU64.read_zmm(vvvv);
                    let src = read_vec(modrm)?;
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    let n128 = vec_bytes / 16;
                    if evex_w {
                        let total_q = n128 * 2;
                        let qmask = (total_q - 1) as u64;
                        for q in 0..total_q {
                            let i_r = idx[q / 2];
                            let h = (q & 1) * 2;
                            let sel = ((i_r.i32[h] as u32 as u64) & qmask) as usize;
                            let s_r = src[sel / 2];
                            let sh = (sel & 1) * 2;
                            res[q / 2].i32[h] = s_r.i32[sh];
                            res[q / 2].i32[h + 1] = s_r.i32[sh + 1];
                        }
                    }
                    else {
                        let total_d = n128 * 4;
                        let dmask = (total_d - 1) as u32;
                        for d in 0..total_d {
                            let sel = ((idx[d / 4].i32[d & 3] as u32) & dmask) as usize;
                            res[d / 4].i32[d & 3] = src[sel / 4].i32[sel & 3];
                        }
                    }
                    let merged = merge_masked(CPU64.read_zmm(reg), res, evex_w);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (2, 0x20..=0x25 | 0x30..=0x35) if evex_pp == 1 => {
                    // EVEX VPMOVSX* / VPMOVZX* (128/256/512-bit)
                    let kind = op & 0x0F;
                    let sign_ext = (op & 0x10) == 0;
                    let n128 = vec_bytes / 16;
                    let half_in = match kind { 0 | 3 | 5 => 8, 1 | 4 => 4, _ => 2 };
                    let total_in = half_in * n128;
                    let mut src_bytes = [0u8; 32];
                    if (modrm >> 6) == 3 {
                        let rm = ((modrm & 7) as usize) | if evex_b { 8 } else { 0 } | if evex_x { 16 } else { 0 };
                        let s = CPU64.read_zmm(rm);
                        src_bytes[0..16].copy_from_slice(&reg128_to_bytes(s[0]));
                        src_bytes[16..32].copy_from_slice(&reg128_to_bytes(s[1]));
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        match total_in {
                            32 => {
                                let p0 = translate_address_vaddr(addr, false, user, false, true, false)?;
                                let p1 = translate_address_vaddr(addr.wrapping_add(16), false, user, false, true, false)?;
                                src_bytes[0..16].copy_from_slice(&reg128_to_bytes(memory::read128(p0)));
                                src_bytes[16..32].copy_from_slice(&reg128_to_bytes(memory::read128(p1)));
                            },
                            16 => {
                                let p0 = translate_address_vaddr(addr, false, user, false, true, false)?;
                                src_bytes[0..16].copy_from_slice(&reg128_to_bytes(memory::read128(p0)));
                            },
                            8 => src_bytes[0..8].copy_from_slice(&read_u64_vaddr_with_user(addr, user)?.to_le_bytes()),
                            4 => src_bytes[0..4].copy_from_slice(&read_u32_vaddr_with_user(addr, user)?.to_le_bytes()),
                            _ => src_bytes[0..2].copy_from_slice(&read_u16_vaddr_with_user(addr, user)?.to_le_bytes()),
                        }
                    }
                    let ext_lane = |slice: &[u8]| -> reg128 {
                        let mut out = [0u8; 16];
                        match kind {
                            0 => for i in 0..8 {
                                let v = if sign_ext { (slice[i] as i8) as i16 as u16 } else { slice[i] as u16 };
                                out[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
                            },
                            1 => for i in 0..4 {
                                let v = if sign_ext { (slice[i] as i8) as i32 as u32 } else { slice[i] as u32 };
                                out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                            },
                            2 => for i in 0..2 {
                                let v = if sign_ext { (slice[i] as i8) as i64 as u64 } else { slice[i] as u64 };
                                out[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                            },
                            3 => for i in 0..4 {
                                let w = u16::from_le_bytes([slice[i * 2], slice[i * 2 + 1]]);
                                let v = if sign_ext { (w as i16) as i32 as u32 } else { w as u32 };
                                out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                            },
                            4 => for i in 0..2 {
                                let w = u16::from_le_bytes([slice[i * 2], slice[i * 2 + 1]]);
                                let v = if sign_ext { (w as i16) as i64 as u64 } else { w as u64 };
                                out[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                            },
                            _ => for i in 0..2 {
                                let d = u32::from_le_bytes(slice[i * 4..i * 4 + 4].try_into().unwrap());
                                let v = if sign_ext { (d as i32) as i64 as u64 } else { d as u64 };
                                out[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                            },
                        }
                        bytes_to_reg128(out)
                    };
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    for l in 0..n128 {
                        res[l] = ext_lane(&src_bytes[l * half_in..(l + 1) * half_in]);
                    }
                    let merged = merge_masked(CPU64.read_zmm(reg), res, kind == 2 || kind == 4 || kind == 5);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (2, 0x78 | 0x79) if evex_pp == 1 => {
                    // EVEX VPBROADCASTB (78) / VPBROADCASTW (79)
                    let lane = if op == 0x78 {
                        let b = if (modrm >> 6) == 3 {
                            let rm = ((modrm & 7) as usize) | if evex_b { 8 } else { 0 } | if evex_x { 16 } else { 0 };
                            CPU64.read_zmm(rm)[0].i32[0] as u8
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            let p = translate_address_vaddr(addr, false, user, false, true, false)?;
                            memory::read8(p) as u8
                        };
                        let w = i32::from_le_bytes([b, b, b, b]);
                        reg128 { i32: [w, w, w, w] }
                    }
                    else {
                        let w = if (modrm >> 6) == 3 {
                            let rm = ((modrm & 7) as usize) | if evex_b { 8 } else { 0 } | if evex_x { 16 } else { 0 };
                            CPU64.read_zmm(rm)[0].i32[0] as u16
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            read_u16_vaddr_with_user(addr, user)?
                        };
                        let d = ((w as u32) | ((w as u32) << 16)) as i32;
                        reg128 { i32: [d, d, d, d] }
                    };
                    CPU64.write_zmm(reg, [lane; 4], vec_bytes);
                    Ok(true)
                },
                (2, 0x7A | 0x7B | 0x7C) if evex_pp == 1 && (modrm >> 6) == 3 => {
                    // EVEX GPR->vector VPBROADCASTB (7A), W (7B), D/Q (7C)
                    let gpr = (modrm & 7) as u32 | if evex_b { 8 } else { 0 };
                    let v = CPU64.read_reg64(gpr);
                    let lane = match op {
                        0x7A => {
                            let b = v as u8;
                            let d = i32::from_le_bytes([b, b, b, b]);
                            reg128 { i32: [d, d, d, d] }
                        },
                        0x7B => {
                            let w = v as u16 as u32;
                            let d = (w | (w << 16)) as i32;
                            reg128 { i32: [d, d, d, d] }
                        },
                        _ if evex_w => reg128 { i32: [v as i32, (v >> 32) as i32, v as i32, (v >> 32) as i32] },
                        _ => {
                            let d = v as i32;
                            reg128 { i32: [d, d, d, d] }
                        },
                    };
                    let merged = merge_masked(CPU64.read_zmm(reg), [lane; 4], op == 0x7C && evex_w);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (2, 0x40) if evex_pp == 1 => {
                    // EVEX VPMULLD
                    let a = CPU64.read_zmm(vvvv);
                    let b = read_vec(modrm)?;
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    for l in 0..(vec_bytes / 16) {
                        for d in 0..4 {
                            res[l].i32[d] = a[l].i32[d].wrapping_mul(b[l].i32[d]);
                        }
                    }
                    let merged = merge_masked(CPU64.read_zmm(reg), res, false);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (2, 0x36) if evex_pp == 1 => {
                    // EVEX VPERMD / VPERMQ
                    let idx = CPU64.read_zmm(vvvv);
                    let src = read_vec(modrm)?;
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    let n128 = vec_bytes / 16;
                    if evex_w {
                        let total_q = n128 * 2;
                        let qmask = (total_q - 1) as u64;
                        for q in 0..total_q {
                            let i_r = idx[q / 2];
                            let h = (q & 1) * 2;
                            let sel = ((i_r.i32[h] as u32 as u64) & qmask) as usize;
                            let s_r = src[sel / 2];
                            let sh = (sel & 1) * 2;
                            res[q / 2].i32[h] = s_r.i32[sh];
                            res[q / 2].i32[h + 1] = s_r.i32[sh + 1];
                        }
                    }
                    else {
                        let total_d = n128 * 4;
                        let dmask = (total_d - 1) as u32;
                        for d in 0..total_d {
                            let sel = ((idx[d / 4].i32[d & 3] as u32) & dmask) as usize;
                            res[d / 4].i32[d & 3] = src[sel / 4].i32[sel & 3];
                        }
                    }
                    let merged = merge_masked(CPU64.read_zmm(reg), res, evex_w);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (2, 0x27) if evex_pp == 1 => {
                    // EVEX VPTESTMD / VPTESTMQ -> k_dst
                    let a = CPU64.read_zmm(vvvv);
                    let b = read_vec(modrm)?;
                    let n128 = vec_bytes / 16;
                    let mut out_k = 0u64;
                    if evex_w {
                        for bit in 0..(n128 * 2) {
                            if ((kmask >> bit) & 1) != 0 {
                                let h = (bit & 1) * 2;
                                let av = (a[bit / 2].i32[h] as u32 as u64) | ((a[bit / 2].i32[h + 1] as u32 as u64) << 32);
                                let bv = (b[bit / 2].i32[h] as u32 as u64) | ((b[bit / 2].i32[h + 1] as u32 as u64) << 32);
                                if (av & bv) != 0 { out_k |= 1u64 << bit; }
                            }
                        }
                    }
                    else {
                        for bit in 0..(n128 * 4) {
                            if ((kmask >> bit) & 1) != 0 && (a[bit / 4].i32[bit & 3] & b[bit / 4].i32[bit & 3]) != 0 {
                                out_k |= 1u64 << bit;
                            }
                        }
                    }
                    CPU64.opmask[reg & 7] = out_k;
                    Ok(true)
                },
                (3, 0x25) if evex_pp == 1 => {
                    // EVEX VPTERNLOGD / VPTERNLOGQ
                    let a = CPU64.read_zmm(reg);
                    let b = CPU64.read_zmm(vvvv);
                    let c = read_vec(modrm)?;
                    let imm = fetch_u8_rip()?;
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    let n128 = vec_bytes / 16;
                    for l in 0..n128 {
                        if evex_w {
                            for h in 0..2 {
                                let av = (a[l].i32[h * 2] as u32 as u64) | ((a[l].i32[h * 2 + 1] as u32 as u64) << 32);
                                let bv = (b[l].i32[h * 2] as u32 as u64) | ((b[l].i32[h * 2 + 1] as u32 as u64) << 32);
                                let cv = (c[l].i32[h * 2] as u32 as u64) | ((c[l].i32[h * 2 + 1] as u32 as u64) << 32);
                                let mut r = 0u64;
                                for bit in 0..64u32 {
                                    let idx = ((((av >> bit) & 1) << 2) | (((bv >> bit) & 1) << 1) | ((cv >> bit) & 1)) as u8;
                                    if ((imm >> idx) & 1) != 0 { r |= 1u64 << bit; }
                                }
                                res[l].i32[h * 2] = r as i32;
                                res[l].i32[h * 2 + 1] = (r >> 32) as i32;
                            }
                        }
                        else {
                            for d in 0..4 {
                                let av = a[l].i32[d] as u32;
                                let bv = b[l].i32[d] as u32;
                                let cv = c[l].i32[d] as u32;
                                let mut r = 0u32;
                                for bit in 0..32u32 {
                                    let idx = ((((av >> bit) & 1) << 2) | (((bv >> bit) & 1) << 1) | ((cv >> bit) & 1)) as u8;
                                    if ((imm >> idx) & 1) != 0 { r |= 1u32 << bit; }
                                }
                                res[l].i32[d] = r as i32;
                            }
                        }
                    }
                    let merged = merge_masked(a, res, evex_w);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (3, 0x0F) if evex_pp == 1 => {
                    // EVEX VPALIGNR
                    let a = CPU64.read_zmm(vvvv);
                    let b = read_vec(modrm)?;
                    let imm = fetch_u8_rip()? as usize;
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    for l in 0..(vec_bytes / 16) {
                        let ab = reg128_to_bytes(a[l]);
                        let bb = reg128_to_bytes(b[l]);
                        let mut buf = [0u8; 32];
                        buf[0..16].copy_from_slice(&bb);
                        buf[16..32].copy_from_slice(&ab);
                        let mut out = [0u8; 16];
                        if imm < 32 {
                            let take = (32 - imm).min(16);
                            out[..take].copy_from_slice(&buf[imm..imm + take]);
                        }
                        res[l] = bytes_to_reg128(out);
                    }
                    let merged = merge_masked(CPU64.read_zmm(reg), res, false);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (3, 0x18 | 0x38) if evex_pp == 1 && vec_bytes >= 32 => {
                    // EVEX VINSERTF32X4/64X2 (18) / VINSERTI32X4/64X2 (38)
                    let mut res = CPU64.read_zmm(vvvv);
                    let s = read_vec(modrm)?[0];
                    let imm = fetch_u8_rip()? as usize;
                    let lane = if vec_bytes == 64 { imm & 3 } else { imm & 1 };
                    res[lane] = s;
                    let merged = merge_masked(CPU64.read_zmm(reg), res, evex_w);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (3, 0x19 | 0x39) if evex_pp == 1 && vec_bytes >= 32 => {
                    // EVEX VEXTRACTF32X4/64X2 (19) / VEXTRACTI32X4/64X2 (39)
                    let s = CPU64.read_zmm(reg);
                    let mem_addr = if (modrm >> 6) != 3 { resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)? } else { 0 };
                    let imm = fetch_u8_rip()? as usize;
                    let lane = s[if vec_bytes == 64 { imm & 3 } else { imm & 1 }];
                    if (modrm >> 6) == 3 {
                        let rm = ((modrm & 7) as usize) | if evex_b { 8 } else { 0 } | if evex_x { 16 } else { 0 };
                        CPU64.write_zmm(rm, [lane, reg128 { i32: [0; 4] }, reg128 { i32: [0; 4] }, reg128 { i32: [0; 4] }], 16);
                    }
                    else {
                        let addr = mem_addr;
                        let p = translate_address_vaddr(addr, true, user, false, true, false)?;
                        mem64_write128(p, lane);
                    }
                    Ok(true)
                },
                (2, 0x28 | 0x38) if evex_pp == 2 && (modrm >> 6) == 3 => {
                    // EVEX VPMOVM2B/W/D/Q (28=B/W, 38=D/Q)
                    let k = CPU64.opmask[(modrm & 7) as usize];
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    let n128 = vec_bytes / 16;
                    for l in 0..n128 {
                        if op == 0x28 && !evex_w {
                            let mut ob = [0u8; 16];
                            for i in 0..16 {
                                ob[i] = if ((k >> (l * 16 + i)) & 1) != 0 { 0xFF } else { 0 };
                            }
                            res[l] = bytes_to_reg128(ob);
                        }
                        else if op == 0x28 {
                            let mut ob = [0u8; 16];
                            for i in 0..8 {
                                let v = if ((k >> (l * 8 + i)) & 1) != 0 { 0xFF } else { 0 };
                                ob[i * 2] = v;
                                ob[i * 2 + 1] = v;
                            }
                            res[l] = bytes_to_reg128(ob);
                        }
                        else if !evex_w {
                            for d in 0..4 {
                                res[l].i32[d] = if ((k >> (l * 4 + d)) & 1) != 0 { -1 } else { 0 };
                            }
                        }
                        else {
                            for h in 0..2 {
                                let v = if ((k >> (l * 2 + h)) & 1) != 0 { -1 } else { 0 };
                                res[l].i32[h * 2] = v;
                                res[l].i32[h * 2 + 1] = v;
                            }
                        }
                    }
                    CPU64.write_zmm(reg, res, vec_bytes);
                    Ok(true)
                },
                (2, 0x29 | 0x39) if evex_pp == 2 && (modrm >> 6) == 3 => {
                    // EVEX VPMOVB2M/W2M/D2M/Q2M (29=B/W, 39=D/Q)
                    let rm = ((modrm & 7) as usize) | if evex_b { 8 } else { 0 } | if evex_x { 16 } else { 0 };
                    let s = CPU64.read_zmm(rm);
                    let mut out_k = 0u64;
                    let n128 = vec_bytes / 16;
                    for l in 0..n128 {
                        if op == 0x29 && !evex_w {
                            let sb = reg128_to_bytes(s[l]);
                            for i in 0..16 {
                                if (sb[i] & 0x80) != 0 { out_k |= 1u64 << (l * 16 + i); }
                            }
                        }
                        else if op == 0x29 {
                            let sb = reg128_to_bytes(s[l]);
                            for i in 0..8 {
                                if (sb[i * 2 + 1] & 0x80) != 0 { out_k |= 1u64 << (l * 8 + i); }
                            }
                        }
                        else if !evex_w {
                            for d in 0..4 {
                                if (s[l].i32[d] as u32 & 0x8000_0000) != 0 { out_k |= 1u64 << (l * 4 + d); }
                            }
                        }
                        else {
                            for h in 0..2 {
                                if (s[l].i32[h * 2 + 1] as u32 & 0x8000_0000) != 0 { out_k |= 1u64 << (l * 2 + h); }
                            }
                        }
                    }
                    CPU64.opmask[reg & 7] = out_k;
                    Ok(true)
                },
                (2, 0x44) if evex_pp == 1 => {
                    // EVEX AVX-512CD: VPLZCNTD / VPLZCNTQ
                    let s = read_vec(modrm)?;
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    for l in 0..(vec_bytes / 16) {
                        if evex_w {
                            for h in 0..2 {
                                let q = (s[l].i32[h * 2] as u32 as u64) | ((s[l].i32[h * 2 + 1] as u32 as u64) << 32);
                                res[l].i32[h * 2] = q.leading_zeros() as i32;
                                res[l].i32[h * 2 + 1] = 0;
                            }
                        }
                        else {
                            for d in 0..4 {
                                res[l].i32[d] = (s[l].i32[d] as u32).leading_zeros() as i32;
                            }
                        }
                    }
                    let merged = merge_masked(CPU64.read_zmm(reg), res, evex_w);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (2, 0x50 | 0x51 | 0x52 | 0x53) => {
                    // EVEX AVX-512 VNNI (VPDPBUSD/DS, VPDPWSSD/DS) & BF16 (VDPBF16PS when pp=2)
                    let a = CPU64.read_zmm(vvvv);
                    let b = read_vec(modrm)?;
                    let cur = CPU64.read_zmm(reg);
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    for l in 0..(vec_bytes / 16) {
                        for d in 0..4 {
                            let acc = cur[l].i32[d];
                            if op == 0x52 && evex_pp == 2 {
                                // VDPBF16PS: 2x bf16 pairs -> f32
                                let av = a[l].i32[d] as u32;
                                let bv = b[l].i32[d] as u32;
                                let a0 = f32::from_bits((av & 0xFFFF) << 16);
                                let a1 = f32::from_bits(av & 0xFFFF_0000);
                                let b0 = f32::from_bits((bv & 0xFFFF) << 16);
                                let b1 = f32::from_bits(bv & 0xFFFF_0000);
                                let sum = f32::from_bits(acc as u32) + a0 * b0 + a1 * b1;
                                res[l].i32[d] = sum.to_bits() as i32;
                            }
                            else if op == 0x50 || op == 0x51 {
                                let ab = a[l].i32[d].to_le_bytes();
                                let bb = b[l].i32[d].to_le_bytes();
                                let mut dot = 0i32;
                                for k in 0..4 {
                                    dot += (ab[k] as u8 as i32) * (bb[k] as i8 as i32);
                                }
                                res[l].i32[d] = if op == 0x51 {
                                    acc.saturating_add(dot)
                                }
                                else {
                                    acc.wrapping_add(dot)
                                };
                            }
                            else {
                                let av = a[l].i32[d] as u32;
                                let bv = b[l].i32[d] as u32;
                                let dot = ((av as i16) as i32) * ((bv as i16) as i32)
                                    + (((av >> 16) as i16) as i32) * (((bv >> 16) as i16) as i32);
                                res[l].i32[d] = if op == 0x53 {
                                    acc.saturating_add(dot)
                                }
                                else {
                                    acc.wrapping_add(dot)
                                };
                            }
                        }
                    }
                    let merged = merge_masked(cur, res, evex_w);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (2, 0x72) if evex_pp == 2 || evex_pp == 3 => {
                    // EVEX AVX-512 BF16: VCVTNEPS2BF16 (pp=2) / VCVTNE2PS2BF16 (pp=3)
                    let s = read_vec(modrm)?;
                    let a = CPU64.read_zmm(vvvv);
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    let n128 = vec_bytes / 16;
                    for l in 0..n128 {
                        let out_idx = l / 2;
                        let half = (l & 1) * 2;
                        for p in 0..2 {
                            let f0 = f32::from_bits(s[l].i32[p * 2] as u32).to_bits() >> 16;
                            let f1 = f32::from_bits(s[l].i32[p * 2 + 1] as u32).to_bits() >> 16;
                            res[out_idx].i32[half + p] = ((f0 & 0xFFFF) | ((f1 & 0xFFFF) << 16)) as i32;
                        }
                        if evex_pp == 3 {
                            let a_idx = l / 2 + (n128 / 2);
                            if a_idx < 4 {
                                for p in 0..2 {
                                    let f0 = f32::from_bits(a[l].i32[p * 2] as u32).to_bits() >> 16;
                                    let f1 = f32::from_bits(a[l].i32[p * 2 + 1] as u32).to_bits() >> 16;
                                    res[a_idx].i32[half + p] = ((f0 & 0xFFFF) | ((f1 & 0xFFFF) << 16)) as i32;
                                }
                            }
                        }
                    }
                    CPU64.write_zmm(reg, res, if evex_pp == 3 { vec_bytes } else { (vec_bytes / 2).max(16) });
                    Ok(true)
                },
                (2, 0xDC | 0xDD | 0xDE | 0xDF) if evex_pp == 1 => {
                    // EVEX VAESENC/ENCLAST/DEC/DECLAST (128/256/512-bit)
                    let a = CPU64.read_zmm(vvvv);
                    let b = read_vec(modrm)?;
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    for l in 0..(vec_bytes / 16) {
                        res[l] = match op {
                            0xDC => aes_enc_round(a[l], b[l], false),
                            0xDD => aes_enc_round(a[l], b[l], true),
                            0xDE => aes_dec_round(a[l], b[l], false),
                            _ => aes_dec_round(a[l], b[l], true),
                        };
                    }
                    CPU64.write_zmm(reg, res, vec_bytes);
                    Ok(true)
                },
                (3, 0x44) if evex_pp == 1 => {
                    // EVEX VPCLMULQDQ (128/256/512-bit)
                    let a = CPU64.read_zmm(vvvv);
                    let b = read_vec(modrm)?;
                    let imm = fetch_u8_rip()?;
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    for l in 0..(vec_bytes / 16) {
                        let a_idx = if (imm & 0x01) != 0 { 2 } else { 0 };
                        let b_idx = if (imm & 0x10) != 0 { 2 } else { 0 };
                        let av = (a[l].i32[a_idx] as u32 as u64) | ((a[l].i32[a_idx + 1] as u32 as u64) << 32);
                        let bv = (b[l].i32[b_idx] as u32 as u64) | ((b[l].i32[b_idx + 1] as u32 as u64) << 32);
                        let mut lo = 0u64;
                        let mut hi = 0u64;
                        for bit in 0..64u32 {
                            if ((bv >> bit) & 1) != 0 {
                                lo ^= av << bit;
                                if bit > 0 { hi ^= av >> (64 - bit); }
                            }
                        }
                        res[l] = reg128 { i32: [lo as i32, (lo >> 32) as i32, hi as i32, (hi >> 32) as i32] };
                    }
                    CPU64.write_zmm(reg, res, vec_bytes);
                    Ok(true)
                },
                (2, 0x98..=0x9F | 0xA8..=0xAF | 0xB8..=0xBF) if evex_pp == 1 => {
                    // EVEX FMA3: VFMADD/VFMSUB/VFNMADD/VFNMSUB 132/213/231 PS/PD (with {k1}{z})
                    let a_zmm = CPU64.read_zmm(reg);
                    let v_zmm = CPU64.read_zmm(vvvv);
                    let m_zmm = read_vec(modrm)?;
                    let order = (op >> 4) & 3;
                    let kind = op & 0x06;
                    let n128 = vec_bytes / 16;
                    let mut res = [reg128 { i32: [0; 4] }; 4];
                    for l in 0..n128 {
                        if evex_w {
                            for h in 0..2 {
                                let df = f64::from_bits((a_zmm[l].i32[h * 2] as u32 as u64) | ((a_zmm[l].i32[h * 2 + 1] as u32 as u64) << 32));
                                let vf = f64::from_bits((v_zmm[l].i32[h * 2] as u32 as u64) | ((v_zmm[l].i32[h * 2 + 1] as u32 as u64) << 32));
                                let mf = f64::from_bits((m_zmm[l].i32[h * 2] as u32 as u64) | ((m_zmm[l].i32[h * 2 + 1] as u32 as u64) << 32));
                                let (x, y, z) = match order { 1 => (df, mf, vf), 2 => (vf, df, mf), _ => (vf, mf, df) };
                                let r = match kind {
                                    0 => x.mul_add(y, z),
                                    2 => x.mul_add(y, -z),
                                    4 => (-x).mul_add(y, z),
                                    _ => (-x).mul_add(y, -z),
                                }.to_bits();
                                res[l].i32[h * 2] = r as i32;
                                res[l].i32[h * 2 + 1] = (r >> 32) as i32;
                            }
                        }
                        else {
                            for d in 0..4 {
                                let df = f32::from_bits(a_zmm[l].i32[d] as u32);
                                let vf = f32::from_bits(v_zmm[l].i32[d] as u32);
                                let mf = f32::from_bits(m_zmm[l].i32[d] as u32);
                                let (x, y, z) = match order { 1 => (df, mf, vf), 2 => (vf, df, mf), _ => (vf, mf, df) };
                                let r = match kind {
                                    0 => x.mul_add(y, z),
                                    2 => x.mul_add(y, -z),
                                    4 => (-x).mul_add(y, z),
                                    _ => (-x).mul_add(y, -z),
                                }.to_bits();
                                res[l].i32[d] = r as i32;
                            }
                        }
                    }
                    let merged = merge_masked(a_zmm, res, evex_w);
                    CPU64.write_zmm(reg, merged, vec_bytes);
                    Ok(true)
                },
                (3, 0x1E | 0x1F) if evex_pp == 1 => {
                    // EVEX VPCMPUD/UQ (1E) / VPCMPD/Q (1F) -> k_dst
                    let a = CPU64.read_zmm(vvvv);
                    let b = read_vec(modrm)?;
                    let imm = fetch_u8_rip()? & 7;
                    let n128 = vec_bytes / 16;
                    let mut mask_out = 0u64;
                    let is_u = op == 0x1E;
                    if evex_w {
                        for bit in 0..(n128 * 2) {
                            if ((kmask >> bit) & 1) != 0 {
                                let r_a = a[bit / 2];
                                let r_b = b[bit / 2];
                                let h = (bit & 1) * 2;
                                let av = (r_a.i32[h] as u32 as u64) | ((r_a.i32[h + 1] as u32 as u64) << 32);
                                let bv = (r_b.i32[h] as u32 as u64) | ((r_b.i32[h + 1] as u32 as u64) << 32);
                                let c = if is_u { av.cmp(&bv) } else { (av as i64).cmp(&(bv as i64)) };
                                let ok = match imm {
                                    0 => c == core::cmp::Ordering::Equal,
                                    1 => c == core::cmp::Ordering::Less,
                                    2 => c != core::cmp::Ordering::Greater,
                                    3 => false,
                                    4 => c != core::cmp::Ordering::Equal,
                                    5 => c != core::cmp::Ordering::Less,
                                    6 => c == core::cmp::Ordering::Greater,
                                    _ => true,
                                };
                                if ok { mask_out |= 1u64 << bit; }
                            }
                        }
                    }
                    else {
                        for bit in 0..(n128 * 4) {
                            if ((kmask >> bit) & 1) != 0 {
                                let av = a[bit / 4].i32[bit & 3] as u32;
                                let bv = b[bit / 4].i32[bit & 3] as u32;
                                let c = if is_u { av.cmp(&bv) } else { (av as i32).cmp(&(bv as i32)) };
                                let ok = match imm {
                                    0 => c == core::cmp::Ordering::Equal,
                                    1 => c == core::cmp::Ordering::Less,
                                    2 => c != core::cmp::Ordering::Greater,
                                    3 => false,
                                    4 => c != core::cmp::Ordering::Equal,
                                    5 => c != core::cmp::Ordering::Less,
                                    6 => c == core::cmp::Ordering::Greater,
                                    _ => true,
                                };
                                if ok { mask_out |= 1u64 << bit; }
                            }
                        }
                    }
                    CPU64.opmask[reg & 7] = mask_out;
                    Ok(true)
                },
                _ => {
                    vex_unimplemented(saved_rip)
                },
            }
        },
        0xC4 | 0xC5 if !op_size_66 && !rex.present => {
            // VEX 3-byte (0xC4) and 2-byte (0xC5) AVX prefix decoder
            let (vex_r, vex_x, vex_b, map_sel, vex_w, vvvv, vex_l, vex_pp) = if let Some((lm, lpp, lrex)) = LEGACY_VEX.take() {
                // SSE heredado: vvvv = registro destino (o r/m para los desplazamientos 71-73 con inmediato)
                let op_pos = CPU64.rip;
                let lop = fetch_u8_rip()?;
                let lmodrm = fetch_u8_rip()?;
                CPU64.rip = op_pos;
                let v = if lm == 1 && matches!(lop, 0x71 | 0x72 | 0x73) {
                    lrex.extend_rm((lmodrm & 7) as u32)
                }
                else {
                    lrex.extend_reg(((lmodrm >> 3) & 7) as u32)
                };
                (lrex.r, lrex.x, lrex.b, lm, lrex.w, v as usize, false, lpp)
            }
            else if opcode == 0xC5 {
                let b1 = fetch_u8_rip()?;
                (
                    (b1 & 0x80) == 0,
                    false,
                    false,
                    1u8,
                    false,
                    ((!b1 >> 3) & 0xF) as usize,
                    (b1 & 0x04) != 0,
                    b1 & 0x03,
                )
            }
            else {
                let b1 = fetch_u8_rip()?;
                let b2 = fetch_u8_rip()?;
                (
                    (b1 & 0x80) == 0,
                    (b1 & 0x40) == 0,
                    (b1 & 0x20) == 0,
                    b1 & 0x1F,
                    (b2 & 0x80) != 0,
                    ((!b2 >> 3) & 0xF) as usize,
                    (b2 & 0x04) != 0,
                    b2 & 0x03,
                )
            };
            let op = fetch_u8_rip()?;
            // Fuera de 64 bits solo hay 8 registros y VEX.W no elige registros generales de 64 bits
            let (vex_b, vvvv, vex_w) = if COMPAT_EXEC {
                let gpr = match map_sel {
                    1 => matches!(op, 0x2A | 0x2C | 0x2D) || op == 0x6E || op == 0x7E && vex_pp == 1,
                    2 => op >= 0xF0,
                    3 => matches!(op, 0x14..=0x17 | 0x20 | 0x22 | 0x60 | 0x61 | 0xF0),
                    _ => false,
                };
                (false, vvvv & 7, vex_w && !gpr)
            }
            else {
                (vex_b, vvvv, vex_w)
            };
            let v_rex = RexPrefix {
                present: true,
                w: vex_w,
                r: vex_r,
                x: vex_x,
                b: vex_b,
            };
            set_cur_opcode(map_sel as u8, op);
            let zero_hi = reg128 { i32: [0; 4] };
            let read_256 = |m: u8| -> OrPageFault<(reg128, reg128)> {
                if (m >> 6) == 3 {
                    let rm = v_rex.extend_rm((m & 7) as u32) as usize;
                    Ok((CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm]))
                }
                else {
                    let user = *cpl == 3;
                    let addr = resolve_modrm64_with_op(m, v_rex, addr_size_67, seg_override)?;
                    let lo = read_u128_vaddr(addr, user)?;
                    let hi = if vex_l { read_u128_vaddr(addr.wrapping_add(16), user)? } else { zero_hi };
                    Ok((lo, hi))
                }
            };
            match (map_sel, op) {
                (2, 0x49) if !vex_l => {
                    // AMX: LDTILECFG (pp=0, m!=3), STTILECFG (pp=1, m!=3), TILEZERO (pp=3, m=3), TILERELEASE (pp=0, modrm=C0)
                    let modrm = fetch_u8_rip()?;
                    let tmm = ((modrm >> 3) & 7) as usize;
                    let user = *cpl == 3;
                    if vex_pp == 0 && modrm == 0xC0 {
                        CPU64.amx_tilecfg = [0; 64];
                        CPU64.amx_tiles = [[0; 1024]; 8];
                    }
                    else if vex_pp == 3 && (modrm >> 6) == 3 {
                        CPU64.amx_tiles[tmm] = [0; 1024];
                    }
                    else if (modrm >> 6) != 3 {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        if vex_pp == 0 {
                            for i in 0..64 {
                                let p = translate_address_vaddr(addr + i as u64, false, user, false, true, false)?;
                                CPU64.amx_tilecfg[i] = memory::read8(p) as u8;
                            }
                        }
                        else if vex_pp == 1 {
                            for i in 0..64 {
                                let p = translate_address_vaddr(addr + i as u64, true, user, false, true, false)?;
                                memory::write8(p, CPU64.amx_tilecfg[i] as i32);
                            }
                        }
                    }
                    Ok(true)
                },
                (2, 0x4B) if !vex_l && (vex_pp == 1 || vex_pp == 2 || vex_pp == 3) => {
                    // AMX: TILELOADD / TILELOADDT1 / TILESTORED (m != 3)
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) == 3 {
                        crate::cpu::cpu::trigger_ud();
                        return Ok(true);
                    }
                    let tmm = ((modrm >> 3) & 7) as usize;
                    let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                    let user = *cpl == 3;
                    let rows = (CPU64.amx_tilecfg[48 + tmm] as usize).clamp(1, 16);
                    let colsb = (u16::from_le_bytes([CPU64.amx_tilecfg[16 + tmm * 2], CPU64.amx_tilecfg[17 + tmm * 2]]) as usize).clamp(4, 64);
                    let stride = 64u64;
                    for r in 0..rows {
                        for c in 0..colsb {
                            let va = addr.wrapping_add((r as u64) * stride + c as u64);
                            if vex_pp == 1 {
                                let p = translate_address_vaddr(va, true, user, false, true, false)?;
                                memory::write8(p, CPU64.amx_tiles[tmm][r * 64 + c] as i32);
                            }
                            else {
                                let p = translate_address_vaddr(va, false, user, false, true, false)?;
                                CPU64.amx_tiles[tmm][r * 64 + c] = memory::read8(p) as u8;
                            }
                        }
                    }
                    Ok(true)
                },
                (2, 0x5C | 0x5E) if !vex_l => {
                    // AMX: TDPBF16PS (5C) / TDPB*D (5E)
                    let modrm = fetch_u8_rip()?;
                    let dst = ((modrm >> 3) & 7) as usize;
                    let src1 = (modrm & 7) as usize;
                    let src2 = vvvv & 7;
                    let rows = (CPU64.amx_tilecfg[48 + dst] as usize).clamp(1, 16);
                    for r in 0..rows {
                        for c in 0..16 {
                            let off = r * 64 + c * 4;
                            let mut acc = i32::from_le_bytes(CPU64.amx_tiles[dst][off..off + 4].try_into().unwrap());
                            if op == 0x5C {
                                let mut f = f32::from_bits(acc as u32);
                                for k in 0..16 {
                                    let a_off = r * 64 + k * 4;
                                    let b_off = k * 64 + c * 4;
                                    let av = u32::from_le_bytes(CPU64.amx_tiles[src1][a_off..a_off + 4].try_into().unwrap());
                                    let bv = u32::from_le_bytes(CPU64.amx_tiles[src2][b_off..b_off + 4].try_into().unwrap());
                                    f += f32::from_bits((av & 0xFFFF) << 16) * f32::from_bits((bv & 0xFFFF) << 16);
                                    f += f32::from_bits(av & 0xFFFF_0000) * f32::from_bits(bv & 0xFFFF_0000);
                                }
                                acc = f.to_bits() as i32;
                            }
                            else {
                                for k in 0..16 {
                                    let a_off = r * 64 + k * 4;
                                    let b_off = k * 64 + c * 4;
                                    for b in 0..4 {
                                        let av = CPU64.amx_tiles[src1][a_off + b] as i8 as i32;
                                        let bv = CPU64.amx_tiles[src2][b_off + b] as i8 as i32;
                                        acc = acc.wrapping_add(av * bv);
                                    }
                                }
                            }
                            CPU64.amx_tiles[dst][off..off + 4].copy_from_slice(&acc.to_le_bytes());
                        }
                    }
                    Ok(true)
                },
                (1, 0x90 | 0x91 | 0x92 | 0x93 | 0x98 | 0x41 | 0x45 | 0x47 | 0x44) if !vex_l => {
                    // AVX-512 Opmask instructions: KMOVW/B/D/Q (90..93), KORTESTW (98), KAND/KOR/KXOR/KNOT (41/45/47/44)
                    let modrm = fetch_u8_rip()?;
                    let kdst = (((modrm >> 3) & 7) as usize) & 7;
                    let user = *cpl == 3;
                    match op {
                        0x90 => {
                            let val = if (modrm >> 6) == 3 {
                                CPU64.opmask[(modrm & 7) as usize]
                            }
                            else {
                                let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                                match (vex_pp, vex_w) {
                                    (1, false) => {
                                        let p = translate_address_vaddr(addr, false, user, false, true, false)?;
                                        memory::read8(p) as u8 as u64
                                    },
                                    (0, false) => read_u16_vaddr_with_user(addr, user)? as u64,
                                    (1, true) => read_u32_vaddr_with_user(addr, user)? as u64,
                                    _ => read_u64_vaddr_with_user(addr, user)?,
                                }
                            };
                            CPU64.opmask[kdst] = val;
                            Ok(true)
                        },
                        0x91 => {
                            if (modrm >> 6) == 3 {
                                crate::cpu::cpu::trigger_ud();
                                return Ok(true);
                            }
                            let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            let v = CPU64.opmask[kdst];
                            match (vex_pp, vex_w) {
                                (1, false) => {
                                    let p = translate_address_vaddr(addr, true, user, false, true, false)?;
                                    memory::write8(p, v as u8 as i32);
                                },
                                (0, false) => write_u16_vaddr_with_user(addr, v as u16, user)?,
                                (1, true) => write_u32_vaddr_with_user(addr, v as u32, user)?,
                                _ => write_u64_vaddr_with_user(addr, v, user)?,
                            }
                            Ok(true)
                        },
                        0x92 => {
                            let rm = v_rex.extend_rm((modrm & 7) as u32);
                            let v = CPU64.read_reg64(rm);
                            CPU64.opmask[kdst] = match (vex_pp, vex_w) {
                                (1, _) => (v as u8) as u64,
                                (0, _) => (v as u16) as u64,
                                (2, _) => (v as u32) as u64,
                                _ => v,
                            };
                            Ok(true)
                        },
                        0x93 => {
                            let gpr = v_rex.extend_reg(((modrm >> 3) & 7) as u32);
                            let v = CPU64.opmask[(modrm & 7) as usize];
                            match (vex_pp, vex_w) {
                                (1, _) => CPU64.write_reg32(gpr, (v as u8) as u32),
                                (0, _) => CPU64.write_reg32(gpr, (v as u16) as u32),
                                (2, _) => CPU64.write_reg32(gpr, v as u32),
                                _ => CPU64.write_reg64(gpr, v),
                            }
                            Ok(true)
                        },
                        0x98 => {
                            let a = CPU64.opmask[kdst];
                            let b = CPU64.opmask[(modrm & 7) as usize];
                            let mask = match (vex_pp, vex_w) {
                                (1, false) => 0xFFu64,
                                (0, false) => 0xFFFFu64,
                                (1, true) => 0xFFFF_FFFFu64,
                                _ => u64::MAX,
                            };
                            let or_v = (a | b) & mask;
                            let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                            f &= !((1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 11));
                            if or_v == 0 { f |= 1 << 6; }
                            if or_v == mask { f |= 1 << 0; }
                            CPU64.rflags = f;
                            CPU64.lazy_flags.set_materialized(f);
                            Ok(true)
                        },
                        0x44 => {
                            let b = CPU64.opmask[(modrm & 7) as usize];
                            CPU64.opmask[kdst] = !b;
                            Ok(true)
                        },
                        _ => {
                            let a = CPU64.opmask[vvvv & 7];
                            let b = CPU64.opmask[(modrm & 7) as usize];
                            CPU64.opmask[kdst] = match op {
                                0x41 => a & b,
                                0x45 => a | b,
                                _ => a ^ b,
                            };
                            Ok(true)
                        },
                    }
                },
                (1, 0x77) => {
                    // VZEROUPPER (L=0) / VZEROALL (L=1)
                    for i in 0..16 {
                        if vex_l {
                            CPU64.reg_xmm[i] = zero_hi;
                        }
                        CPU64.reg_ymm_hi[i] = zero_hi;
                    }
                    Ok(true)
                },
                (1, 0x10 | 0x11) if vex_pp >= 2 => {
                    // VMOVSS (F3) / VMOVSD (F2): escalares, NO movimientos de vector completo
                    let modrm = fetch_u8_rip()?;
                    let reg = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let sd = vex_pp == 3;
                    let user = *cpl == 3;
                    if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        let (dst, src) = if op == 0x10 { (reg, rm) } else { (rm, reg) };
                        let mut res = CPU64.reg_xmm[vvvv];
                        res.i32[0] = CPU64.reg_xmm[src].i32[0];
                        if sd { res.i32[1] = CPU64.reg_xmm[src].i32[1]; }
                        CPU64.reg_xmm[dst] = res;
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        if op == 0x10 {
                            let mut res = reg128 { i32: [0; 4] };
                            if sd {
                                let v = read_u64_vaddr_with_user(addr, user)?;
                                res.i32[0] = v as i32;
                                res.i32[1] = (v >> 32) as i32;
                            }
                            else {
                                res.i32[0] = read_u32_vaddr_with_user(addr, user)? as i32;
                            }
                            CPU64.reg_xmm[reg] = res;
                            CPU64.reg_ymm_hi[reg] = zero_hi;
                        }
                        else if sd {
                            write_u64_vaddr_with_user(addr, xmm_q(&CPU64.reg_xmm[reg], 0), user)?;
                        }
                        else {
                            write_u32_vaddr_with_user(addr, CPU64.reg_xmm[reg].i32[0] as u32, user)?;
                        }
                    }
                    Ok(true)
                },
                (1, 0xF7) if vex_pp == 1 && !vex_l => {
                    // VMASKMOVDQU / MASKMOVDQU: escribe en [RDI] los bytes con el bit 7 de la mascara
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) != 3 {
                        return vex_unimplemented(saved_rip);
                    }
                    let src = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let msk = v_rex.extend_rm((modrm & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let mut base = CPU64.read_reg64(7);
                    if addr_size_67 { base &= 0xFFFF_FFFF; }
                    if let Some(seg) = seg_override {
                        if seg == crate::regs::FS { base = base.wrapping_add(CPU64.fs_base); }
                        else if seg == crate::regs::GS { base = base.wrapping_add(CPU64.gs_base); }
                    }
                    let d = CPU64.reg_xmm[src].u8;
                    let m = CPU64.reg_xmm[msk].u8;
                    for i in 0..16 {
                        if m[i] & 0x80 != 0 {
                            let phys = data_phys_fast(base.wrapping_add(i as u64), true, user)?;
                            memory::write8(phys, d[i] as i32);
                        }
                    }
                    Ok(true)
                },
                (1, 0x12 | 0x13 | 0x16 | 0x17) => {
                    // VMOVLPS/LPD/HPS/HPD, VMOVHLPS/LHPS, VMOVDDUP, VMOVSLDUP/SHDUP
                    let modrm = fetch_u8_rip()?;
                    let reg = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let is_reg = (modrm >> 6) == 3;
                    let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                    if (op == 0x12 || op == 0x16) && vex_pp >= 2 {
                        // fuente vectorial completa (o m64 para DDUP de 128 bits)
                        let (lo, hi) = if is_reg {
                            (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            if vex_pp == 3 && !vex_l {
                                let v = read_u64_vaddr_with_user(addr, user)?;
                                (reg128 { i32: [v as i32, (v >> 32) as i32, 0, 0] }, zero_hi)
                            }
                            else {
                                let lo = read_u128_vaddr(addr, user)?;
                                let hi = if vex_l { read_u128_vaddr(addr.wrapping_add(16), user)? } else { zero_hi };
                                (lo, hi)
                            }
                        };
                        let f = |s: reg128| -> reg128 {
                            if vex_pp == 3 { reg128 { i32: [s.i32[0], s.i32[1], s.i32[0], s.i32[1]] } }
                            else if op == 0x12 { reg128 { i32: [s.i32[0], s.i32[0], s.i32[2], s.i32[2]] } }
                            else { reg128 { i32: [s.i32[1], s.i32[1], s.i32[3], s.i32[3]] } }
                        };
                        CPU64.reg_xmm[reg] = f(lo);
                        CPU64.reg_ymm_hi[reg] = if vex_l { f(hi) } else { zero_hi };
                        return Ok(true);
                    }
                    if vex_pp >= 2 || vex_l {
                        return vex_unimplemented(saved_rip);
                    }
                    if op == 0x13 || op == 0x17 {
                        if is_reg {
                            return vex_unimplemented(saved_rip);
                        }
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let v = xmm_q(&CPU64.reg_xmm[reg], if op == 0x13 { 0 } else { 1 });
                        write_u64_vaddr_with_user(addr, v, user)?;
                        return Ok(true);
                    }
                    let a = CPU64.reg_xmm[vvvv];
                    let mut res = a;
                    if is_reg {
                        if vex_pp != 0 {
                            return vex_unimplemented(saved_rip);
                        }
                        let s = CPU64.reg_xmm[rm];
                        if op == 0x12 {
                            // VMOVHLPS: q0 = src.q1, q1 = vvvv.q1
                            xmm_set_q(&mut res, 0, xmm_q(&s, 1));
                        }
                        else {
                            // VMOVLHPS: q0 = vvvv.q0, q1 = src.q0
                            xmm_set_q(&mut res, 1, xmm_q(&s, 0));
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let v = read_u64_vaddr_with_user(addr, user)?;
                        xmm_set_q(&mut res, if op == 0x12 { 0 } else { 1 }, v);
                    }
                    CPU64.reg_xmm[reg] = res;
                    CPU64.reg_ymm_hi[reg] = zero_hi;
                    Ok(true)
                },
                (1, 0xE6) if vex_pp != 0 => {
                    // VCVTDQ2PD (F3), VCVTTPD2DQ (66), VCVTPD2DQ (F2)
                    let modrm = fetch_u8_rip()?;
                    let reg = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let mxcsr = *crate::cpu::global_pointers::mxcsr as u32;
                    if vex_pp == 2 {
                        let mut d = [0i32; 4];
                        let n = if vex_l { 4 } else { 2 };
                        if (modrm >> 6) == 3 {
                            let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                            d = CPU64.reg_xmm[rm].i32;
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            if vex_l { d = read_u128_vaddr(addr, user)?.i32; }
                            else {
                                let v = read_u64_vaddr_with_user(addr, user)?;
                                d[0] = v as i32;
                                d[1] = (v >> 32) as i32;
                            }
                        }
                        let mut out = [0u64; 4];
                        for i in 0..n { out[i] = (d[i] as f64).to_bits(); }
                        let mut lo = reg128 { i32: [0; 4] };
                        let mut hi = zero_hi;
                        xmm_set_q(&mut lo, 0, out[0]);
                        xmm_set_q(&mut lo, 1, out[1]);
                        if vex_l {
                            xmm_set_q(&mut hi, 0, out[2]);
                            xmm_set_q(&mut hi, 1, out[3]);
                        }
                        CPU64.reg_xmm[reg] = lo;
                        CPU64.reg_ymm_hi[reg] = hi;
                    }
                    else {
                        let (lo, hi) = if (modrm >> 6) == 3 {
                            let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                            (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            let lo = read_u128_vaddr(addr, user)?;
                            let hi = if vex_l { read_u128_vaddr(addr.wrapping_add(16), user)? } else { zero_hi };
                            (lo, hi)
                        };
                        let mode = if vex_pp == 1 { 3 } else { 4 };
                        let mut res = reg128 { i32: [0; 4] };
                        let srcs = [xmm_q(&lo, 0), xmm_q(&lo, 1), xmm_q(&hi, 0), xmm_q(&hi, 1)];
                        let n = if vex_l { 4 } else { 2 };
                        for i in 0..n {
                            res.i32[i] = f64_to_i32_x86(f64::from_bits(srcs[i]), mode, mxcsr) as i32;
                        }
                        CPU64.reg_xmm[reg] = res;
                        CPU64.reg_ymm_hi[reg] = zero_hi;
                    }
                    Ok(true)
                },
                (3, 0x14 | 0x15 | 0x16 | 0x17) if vex_pp == 1 && !vex_l => {
                    // VPEXTRB/W/D/Q, VEXTRACTPS
                    let modrm = fetch_u8_rip()?;
                    let src = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let is_reg = (modrm >> 6) == 3;
                    let addr = if is_reg { 0 } else { resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)? };
                    let imm = fetch_u8_rip()? as usize;
                    let x = CPU64.reg_xmm[src];
                    let (val, size): (u64, u32) = match op {
                        0x14 => ((x.i32[(imm & 15) / 4] as u32 >> ((imm & 3) * 8)) as u64 & 0xFF, 1),
                        0x15 => ((x.i32[(imm & 7) / 2] as u32 >> ((imm & 1) * 16)) as u64 & 0xFFFF, 2),
                        0x16 if vex_w => (xmm_q(&x, imm & 1), 8),
                        _ => (x.i32[imm & 3] as u32 as u64, 4),
                    };
                    if is_reg {
                        let rm = v_rex.extend_rm((modrm & 7) as u32);
                        if size == 8 { CPU64.write_reg64(rm, val); } else { CPU64.write_reg32(rm, val as u32); }
                    }
                    else {
                        match size {
                            1 => {
                                let phys = data_phys_fast(addr, true, user)?;
                                memory::write8(phys, val as i32);
                            },
                            2 => write_u16_vaddr_with_user(addr, val as u16, user)?,
                            4 => write_u32_vaddr_with_user(addr, val as u32, user)?,
                            _ => write_u64_vaddr_with_user(addr, val, user)?,
                        }
                    }
                    Ok(true)
                },
                (3, 0x20 | 0x21 | 0x22) if vex_pp == 1 && !vex_l => {
                    // VPINSRB/D/Q, VINSERTPS
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let is_reg = (modrm >> 6) == 3;
                    let rm = v_rex.extend_rm((modrm & 7) as u32);
                    let addr = if is_reg { 0 } else { resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)? };
                    let imm = fetch_u8_rip()? as usize;
                    let mut res = CPU64.reg_xmm[vvvv];
                    match op {
                        0x20 => {
                            let b = if is_reg { CPU64.read_reg32(rm) & 0xFF } else {
                                let phys = data_phys_fast(addr, false, user)?;
                                memory::read8(phys) as u32 & 0xFF
                            };
                            let i = imm & 15;
                            let sh = (i & 3) * 8;
                            let d = res.i32[i / 4] as u32;
                            res.i32[i / 4] = ((d & !(0xFFu32 << sh)) | (b << sh)) as i32;
                        },
                        0x22 if vex_w => {
                            let v = if is_reg { CPU64.read_reg64(rm) } else { read_u64_vaddr_with_user(addr, user)? };
                            xmm_set_q(&mut res, imm & 1, v);
                        },
                        0x22 => {
                            let v = if is_reg { CPU64.read_reg32(rm) } else { read_u32_vaddr_with_user(addr, user)? };
                            res.i32[imm & 3] = v as i32;
                        },
                        _ => {
                            let v = if is_reg {
                                CPU64.reg_xmm[rm as usize].i32[(imm >> 6) & 3]
                            } else {
                                read_u32_vaddr_with_user(addr, user)? as i32
                            };
                            res.i32[(imm >> 4) & 3] = v;
                            for k in 0..4 {
                                if (imm >> k) & 1 != 0 { res.i32[k] = 0; }
                            }
                        },
                    }
                    CPU64.reg_xmm[dst] = res;
                    CPU64.reg_ymm_hi[dst] = zero_hi;
                    Ok(true)
                },
                (1, 0xC4 | 0xC5) if vex_pp == 1 && !vex_l => {
                    // VPINSRW / VPEXTRW (forma registro)
                    let modrm = fetch_u8_rip()?;
                    let reg = v_rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    let is_reg = (modrm >> 6) == 3;
                    let rm = v_rex.extend_rm((modrm & 7) as u32);
                    if op == 0xC5 {
                        if !is_reg { return vex_unimplemented(saved_rip); }
                        let imm = fetch_u8_rip()? as usize & 7;
                        let w = (CPU64.reg_xmm[rm as usize].i32[imm / 2] as u32 >> ((imm & 1) * 16)) & 0xFFFF;
                        CPU64.write_reg32(reg, w);
                        return Ok(true);
                    }
                    let addr = if is_reg { 0 } else { resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)? };
                    let imm = fetch_u8_rip()? as usize & 7;
                    let w = if is_reg { CPU64.read_reg32(rm) & 0xFFFF } else { read_u16_vaddr_with_user(addr, user)? as u32 };
                    let mut res = CPU64.reg_xmm[vvvv];
                    let sh = (imm & 1) * 16;
                    let d = res.i32[imm / 2] as u32;
                    res.i32[imm / 2] = ((d & !(0xFFFFu32 << sh)) | (w << sh)) as i32;
                    CPU64.reg_xmm[reg as usize] = res;
                    CPU64.reg_ymm_hi[reg as usize] = zero_hi;
                    Ok(true)
                },
                (1, 0x10 | 0x11 | 0x28 | 0x29 | 0x6F | 0x7F) => {
                    // VMOVUPS/UPD/APS/APD/DQA/DQU (128-bit & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let reg = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let is_store = matches!(op, 0x11 | 0x29 | 0x7F); // 0x6F es carga aunque sea impar
                    if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        let (dst, src) = if is_store { (rm, reg) } else { (reg, rm) };
                        CPU64.reg_xmm[dst] = CPU64.reg_xmm[src];
                        CPU64.reg_ymm_hi[dst] = if vex_l { CPU64.reg_ymm_hi[src] } else { zero_hi };
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let user = *cpl == 3;
                        if is_store {
                            if vex_l {
                                // Comprobar ambas mitades antes de escribir
                                translate_address_vaddr(addr.wrapping_add(31), true, user, false, true, false)?;
                            }
                            write_u128_vaddr(addr, CPU64.reg_xmm[reg], user)?;
                            if vex_l {
                                write_u128_vaddr(addr.wrapping_add(16), CPU64.reg_ymm_hi[reg], user)?;
                            }
                        }
                        else {
                            let lo = read_u128_vaddr(addr, user)?;
                            let hi = if vex_l { read_u128_vaddr(addr.wrapping_add(16), user)? } else { zero_hi };
                            CPU64.reg_xmm[reg] = lo;
                            CPU64.reg_ymm_hi[reg] = hi;
                        }
                    }
                    Ok(true)
                },
                (1, 0x54 | 0x55 | 0x56 | 0x57 | 0xDB | 0xDF | 0xEB | 0xEF) => {
                    // VAND/VANDN/VOR/VXOR PS/PD (54..57), VPAND/VPANDN/VPOR/VPXOR (DB/DF/EB/EF)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let user = *cpl == 3;
                        let lo = read_u128_vaddr(addr, user)?;
                        let hi = if vex_l {
                            read_u128_vaddr(addr.wrapping_add(16), user)?
                        }
                        else {
                            zero_hi
                        };
                        (lo, hi)
                    };
                    let a_lo = CPU64.reg_xmm[vvvv];
                    let a_hi = CPU64.reg_ymm_hi[vvvv];
                    let _ = vex_pp;
                    let bitop = |a: i32, b: i32| -> i32 {
                        match op {
                            0x54 | 0xDB => a & b,
                            0x55 | 0xDF => (!a) & b,
                            0x56 | 0xEB => a | b,
                            _ => a ^ b,
                        }
                    };
                    for i in 0..4 {
                        CPU64.reg_xmm[dst].i32[i] = bitop(a_lo.i32[i], s_lo.i32[i]);
                        CPU64.reg_ymm_hi[dst].i32[i] = if vex_l {
                            bitop(a_hi.i32[i], s_hi.i32[i])
                        }
                        else {
                            0
                        };
                    }
                    Ok(true)
                },
                (1, 0x58 | 0x59 | 0x5C | 0x5D | 0x5E | 0x5F) => {
                    // VADD/VMUL/VSUB/VMIN/VDIV/VMAX SS/SD/PS/PD
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    if vex_pp == 2 {
                        // Scalar f32 (F3)
                        let s = if (modrm >> 6) == 3 {
                            CPU64.reg_xmm[v_rex.extend_rm((modrm & 7) as u32) as usize].i32[0]
                                as u32
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            read_u32_vaddr_with_user(addr, user)?
                        };
                        let a = f32::from_bits(CPU64.reg_xmm[vvvv].i32[0] as u32);
                        let b = f32::from_bits(s);
                        let r = match op {
                            0x58 => a + b,
                            0x59 => a * b,
                            0x5C => a - b,
                            0x5D => if a < b { a } else { b },
                            0x5E => a / b,
                            _ => if a > b { a } else { b },
                        };
                        CPU64.reg_xmm[dst] = CPU64.reg_xmm[vvvv];
                        CPU64.reg_xmm[dst].i32[0] = r.to_bits() as i32;
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    else if vex_pp == 3 {
                        // Scalar f64 (F2)
                        let s = if (modrm >> 6) == 3 {
                            let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                            (CPU64.reg_xmm[rm].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        let a = f64::from_bits(
                            (CPU64.reg_xmm[vvvv].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[vvvv].i32[1] as u32 as u64) << 32),
                        );
                        let b = f64::from_bits(s);
                        let r = match op {
                            0x58 => a + b,
                            0x59 => a * b,
                            0x5C => a - b,
                            0x5D => if a < b { a } else { b },
                            0x5E => a / b,
                            _ => if a > b { a } else { b },
                        }
                        .to_bits();
                        CPU64.reg_xmm[dst] = CPU64.reg_xmm[vvvv];
                        CPU64.reg_xmm[dst].i32[0] = r as i32;
                        CPU64.reg_xmm[dst].i32[1] = (r >> 32) as i32;
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    else {
                        let (s_lo, s_hi) = read_256(modrm)?;
                        let a_lo = CPU64.reg_xmm[vvvv];
                        let a_hi = CPU64.reg_ymm_hi[vvvv];
                        let apply128 = |a: reg128, b: reg128| -> reg128 {
                            if vex_pp == 1 {
                                let d0 = f64::from_bits((a.i32[0] as u32 as u64) | ((a.i32[1] as u32 as u64) << 32));
                                let d1 = f64::from_bits((a.i32[2] as u32 as u64) | ((a.i32[3] as u32 as u64) << 32));
                                let e0 = f64::from_bits((b.i32[0] as u32 as u64) | ((b.i32[1] as u32 as u64) << 32));
                                let e1 = f64::from_bits((b.i32[2] as u32 as u64) | ((b.i32[3] as u32 as u64) << 32));
                                let r0 = match op { 0x58 => d0 + e0, 0x59 => d0 * e0, 0x5C => d0 - e0, 0x5D => if d0 < e0 { d0 } else { e0 }, 0x5E => d0 / e0, _ => if d0 > e0 { d0 } else { e0 } }.to_bits();
                                let r1 = match op { 0x58 => d1 + e1, 0x59 => d1 * e1, 0x5C => d1 - e1, 0x5D => if d1 < e1 { d1 } else { e1 }, 0x5E => d1 / e1, _ => if d1 > e1 { d1 } else { e1 } }.to_bits();
                                reg128 { i32: [r0 as i32, (r0 >> 32) as i32, r1 as i32, (r1 >> 32) as i32] }
                            }
                            else {
                                let mut out = [0i32; 4];
                                for i in 0..4 {
                                    let x = f32::from_bits(a.i32[i] as u32);
                                    let y = f32::from_bits(b.i32[i] as u32);
                                    out[i] = match op { 0x58 => x + y, 0x59 => x * y, 0x5C => x - y, 0x5D => if x < y { x } else { y }, 0x5E => x / y, _ => if x > y { x } else { y } }.to_bits() as i32;
                                }
                                reg128 { i32: out }
                            }
                        };
                        CPU64.reg_xmm[dst] = apply128(a_lo, s_lo);
                        CPU64.reg_ymm_hi[dst] = if vex_l { apply128(a_hi, s_hi) } else { zero_hi };
                    }
                    Ok(true)
                },
                (1, 0x51) => {
                    // VSQRT PS/PD/SS/SD
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let user = *cpl == 3;
                        if vex_pp == 2 {
                            let d = read_u32_vaddr_with_user(addr, user)? as i32;
                            (reg128 { i32: [d, 0, 0, 0] }, zero_hi)
                        }
                        else if vex_pp == 3 {
                            let q = read_u64_vaddr_with_user(addr, user)?;
                            (reg128 { i32: [q as i32, (q >> 32) as i32, 0, 0] }, zero_hi)
                        }
                        else {
                            let lo = read_u128_vaddr(addr, user)?;
                            let hi = if vex_l {
                                read_u128_vaddr(addr.wrapping_add(16), user)?
                            }
                            else {
                                zero_hi
                            };
                            (lo, hi)
                        }
                    };
                    if vex_pp == 2 {
                        let r = f32::from_bits(s_lo.i32[0] as u32).sqrt().to_bits() as i32;
                        CPU64.reg_xmm[dst] = CPU64.reg_xmm[vvvv];
                        CPU64.reg_xmm[dst].i32[0] = r;
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    else if vex_pp == 3 {
                        let b = (s_lo.i32[0] as u32 as u64) | ((s_lo.i32[1] as u32 as u64) << 32);
                        let r = f64::from_bits(b).sqrt().to_bits();
                        CPU64.reg_xmm[dst] = CPU64.reg_xmm[vvvv];
                        CPU64.reg_xmm[dst].i32[0] = r as i32;
                        CPU64.reg_xmm[dst].i32[1] = (r >> 32) as i32;
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    else {
                        let sqrt128 = |s: reg128| -> reg128 {
                            if vex_pp == 1 {
                                let mut out = reg128 { i32: [0; 4] };
                                for lane in 0..2 {
                                    let b = (s.i32[lane * 2] as u32 as u64) | ((s.i32[lane * 2 + 1] as u32 as u64) << 32);
                                    let r = f64::from_bits(b).sqrt().to_bits();
                                    out.i32[lane * 2] = r as i32;
                                    out.i32[lane * 2 + 1] = (r >> 32) as i32;
                                }
                                out
                            }
                            else {
                                reg128 {
                                    i32: [
                                        f32::from_bits(s.i32[0] as u32).sqrt().to_bits() as i32,
                                        f32::from_bits(s.i32[1] as u32).sqrt().to_bits() as i32,
                                        f32::from_bits(s.i32[2] as u32).sqrt().to_bits() as i32,
                                        f32::from_bits(s.i32[3] as u32).sqrt().to_bits() as i32,
                                    ],
                                }
                            }
                        };
                        CPU64.reg_xmm[dst] = sqrt128(s_lo);
                        CPU64.reg_ymm_hi[dst] = if vex_l { sqrt128(s_hi) } else { zero_hi };
                    }
                    Ok(true)
                },
                (1, 0xC2) => {
                    // VCMP PS/PD/SS/SD
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        if vex_pp == 2 {
                            let d = read_u32_vaddr_with_user(addr, user)? as i32;
                            (reg128 { i32: [d, 0, 0, 0] }, zero_hi)
                        }
                        else if vex_pp == 3 {
                            let q = read_u64_vaddr_with_user(addr, user)?;
                            (reg128 { i32: [q as i32, (q >> 32) as i32, 0, 0] }, zero_hi)
                        }
                        else {
                            let lo = read_u128_vaddr(addr, user)?;
                            let hi = if vex_l {
                                read_u128_vaddr(addr.wrapping_add(16), user)?
                            }
                            else {
                                zero_hi
                            };
                            (lo, hi)
                        }
                    };
                    let imm = fetch_u8_rip()?;
                    let cmp_f64 = |a: f64, b: f64| -> bool {
                        let ord = a.partial_cmp(&b);
                        match imm & 0x1F {
                            0x00 | 0x08 | 0x10 | 0x18 => ord == Some(core::cmp::Ordering::Equal),
                            0x01 | 0x09 | 0x11 | 0x19 => ord == Some(core::cmp::Ordering::Less),
                            0x02 | 0x0A | 0x12 | 0x1A => matches!(ord, Some(core::cmp::Ordering::Less | core::cmp::Ordering::Equal)),
                            0x03 | 0x0B | 0x13 | 0x1B => ord.is_none(),
                            0x04 | 0x0C | 0x14 | 0x1C => ord != Some(core::cmp::Ordering::Equal),
                            0x05 | 0x0D | 0x15 | 0x1D => !matches!(ord, Some(core::cmp::Ordering::Less)),
                            0x06 | 0x0E | 0x16 | 0x1E => !matches!(ord, Some(core::cmp::Ordering::Less | core::cmp::Ordering::Equal)),
                            0x07 | 0x0F | 0x17 | 0x1F => ord.is_some(),
                            _ => false,
                        }
                    };
                    if vex_pp == 2 {
                        let a = f32::from_bits(CPU64.reg_xmm[vvvv].i32[0] as u32) as f64;
                        let b = f32::from_bits(s_lo.i32[0] as u32) as f64;
                        CPU64.reg_xmm[dst] = CPU64.reg_xmm[vvvv];
                        CPU64.reg_xmm[dst].i32[0] = if cmp_f64(a, b) { -1 } else { 0 };
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    else if vex_pp == 3 {
                        let av = (CPU64.reg_xmm[vvvv].i32[0] as u32 as u64) | ((CPU64.reg_xmm[vvvv].i32[1] as u32 as u64) << 32);
                        let bv = (s_lo.i32[0] as u32 as u64) | ((s_lo.i32[1] as u32 as u64) << 32);
                        let m = if cmp_f64(f64::from_bits(av), f64::from_bits(bv)) { -1 } else { 0 };
                        CPU64.reg_xmm[dst] = CPU64.reg_xmm[vvvv];
                        CPU64.reg_xmm[dst].i32[0] = m;
                        CPU64.reg_xmm[dst].i32[1] = m;
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    else {
                        let cmp128 = |a: reg128, b: reg128| -> reg128 {
                            if vex_pp == 1 {
                                let mut out = reg128 { i32: [0; 4] };
                                for lane in 0..2 {
                                    let av = (a.i32[lane * 2] as u32 as u64) | ((a.i32[lane * 2 + 1] as u32 as u64) << 32);
                                    let bv = (b.i32[lane * 2] as u32 as u64) | ((b.i32[lane * 2 + 1] as u32 as u64) << 32);
                                    let m = if cmp_f64(f64::from_bits(av), f64::from_bits(bv)) { -1 } else { 0 };
                                    out.i32[lane * 2] = m;
                                    out.i32[lane * 2 + 1] = m;
                                }
                                out
                            }
                            else {
                                reg128 {
                                    i32: [
                                        if cmp_f64(f32::from_bits(a.i32[0] as u32) as f64, f32::from_bits(b.i32[0] as u32) as f64) { -1 } else { 0 },
                                        if cmp_f64(f32::from_bits(a.i32[1] as u32) as f64, f32::from_bits(b.i32[1] as u32) as f64) { -1 } else { 0 },
                                        if cmp_f64(f32::from_bits(a.i32[2] as u32) as f64, f32::from_bits(b.i32[2] as u32) as f64) { -1 } else { 0 },
                                        if cmp_f64(f32::from_bits(a.i32[3] as u32) as f64, f32::from_bits(b.i32[3] as u32) as f64) { -1 } else { 0 },
                                    ],
                                }
                            }
                        };
                        CPU64.reg_xmm[dst] = cmp128(CPU64.reg_xmm[vvvv], s_lo);
                        CPU64.reg_ymm_hi[dst] = if vex_l { cmp128(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    }
                    Ok(true)
                },
                (1, 0x14 | 0x15 | 0x60 | 0x61 | 0x62 | 0x68 | 0x69 | 0x6A | 0x6C | 0x6D) => {
                    // VUNPCKL/H PS/PD (14/15) & VPUNPCKL/H B/W/D/Q (60..62, 68..6A, 6C/6D)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let lo = read_u128_vaddr(addr, user)?;
                        let hi = if vex_l {
                            read_u128_vaddr(addr.wrapping_add(16), user)?
                        }
                        else {
                            zero_hi
                        };
                        (lo, hi)
                    };
                    let unpck = |a: reg128, b: reg128| -> reg128 {
                        let ab = reg128_to_bytes(a);
                        let bb = reg128_to_bytes(b);
                        let mut ob = [0u8; 16];
                        match op {
                            0x60 | 0x68 => {
                                let base = if op == 0x68 { 8 } else { 0 };
                                for i in 0..8 {
                                    ob[i * 2] = ab[base + i];
                                    ob[i * 2 + 1] = bb[base + i];
                                }
                                bytes_to_reg128(ob)
                            },
                            0x61 | 0x69 => {
                                let base = if op == 0x69 { 8 } else { 0 };
                                for i in 0..4 {
                                    ob[i * 4..i * 4 + 2].copy_from_slice(&ab[base + i * 2..base + i * 2 + 2]);
                                    ob[i * 4 + 2..i * 4 + 4].copy_from_slice(&bb[base + i * 2..base + i * 2 + 2]);
                                }
                                bytes_to_reg128(ob)
                            },
                            0x14 if vex_pp == 0 => reg128 { i32: [a.i32[0], b.i32[0], a.i32[1], b.i32[1]] },
                            0x15 if vex_pp == 0 => reg128 { i32: [a.i32[2], b.i32[2], a.i32[3], b.i32[3]] },
                            0x62 => reg128 { i32: [a.i32[0], b.i32[0], a.i32[1], b.i32[1]] },
                            0x6A => reg128 { i32: [a.i32[2], b.i32[2], a.i32[3], b.i32[3]] },
                            0x14 | 0x6C => reg128 { i32: [a.i32[0], a.i32[1], b.i32[0], b.i32[1]] },
                            _ => reg128 { i32: [a.i32[2], a.i32[3], b.i32[2], b.i32[3]] },
                        }
                    };
                    CPU64.reg_xmm[dst] = unpck(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { unpck(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (1, 0x5A | 0x5B | 0x2A | 0x2C | 0x2D) => {
                    // VCVT* (5A: SS<->SD/PS<->PD, 5B: DQ2PS/PS2DQ/TPS2DQ, 2A: SI2SS/SD, 2C/2D: SS/SD2SI)
                    let modrm = fetch_u8_rip()?;
                    let reg = v_rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let dst = reg as usize;
                    let user = *cpl == 3;
                    if op == 0x2A && (vex_pp == 2 || vex_pp == 3) {
                        let val = if (modrm >> 6) == 3 {
                            let rm = v_rex.extend_rm((modrm & 7) as u32);
                            if vex_w { CPU64.read_reg64(rm) as i64 } else { (CPU64.read_reg32(rm) as i32) as i64 }
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            if vex_w { read_u64_vaddr_with_user(addr, user)? as i64 } else { (read_u32_vaddr_with_user(addr, user)? as i32) as i64 }
                        };
                        CPU64.reg_xmm[dst] = CPU64.reg_xmm[vvvv];
                        if vex_pp == 2 {
                            CPU64.reg_xmm[dst].i32[0] = (val as f32).to_bits() as i32;
                        }
                        else {
                            let b = (val as f64).to_bits();
                            CPU64.reg_xmm[dst].i32[0] = b as i32;
                            CPU64.reg_xmm[dst].i32[1] = (b >> 32) as i32;
                        }
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                        return Ok(true);
                    }
                    if (op == 0x2C || op == 0x2D) && (vex_pp == 2 || vex_pp == 3) {
                        let trunc = op == 0x2C;
                        let mxcsr = *crate::cpu::global_pointers::mxcsr as u32;
                        let fval = if (modrm >> 6) == 3 {
                            let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                            if vex_pp == 2 {
                                f32::from_bits(CPU64.reg_xmm[rm].i32[0] as u32) as f64
                            }
                            else {
                                let b = (CPU64.reg_xmm[rm].i32[0] as u32 as u64) | ((CPU64.reg_xmm[rm].i32[1] as u32 as u64) << 32);
                                f64::from_bits(b)
                            }
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            if vex_pp == 2 {
                                f32::from_bits(read_u32_vaddr_with_user(addr, user)?) as f64
                            }
                            else {
                                f64::from_bits(read_u64_vaddr_with_user(addr, user)?)
                            }
                        };
                        let mode = if trunc { 3 } else { 4 };
                        if vex_w { CPU64.write_reg64(reg, f64_to_i64_x86(fval, mode, mxcsr)); } else { CPU64.write_reg32(reg, f64_to_i32_x86(fval, mode, mxcsr)); }
                        return Ok(true);
                    }
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let lo = read_u128_vaddr(addr, user)?;
                        let hi = if vex_l {
                            read_u128_vaddr(addr.wrapping_add(16), user)?
                        }
                        else {
                            zero_hi
                        };
                        (lo, hi)
                    };
                    let mxcsr = *crate::cpu::global_pointers::mxcsr as u32;
                    if op == 0x5B {
                        let cvt128 = |s: reg128| -> reg128 {
                            reg128 {
                                i32: [
                                    if vex_pp == 0 { (s.i32[0] as f32).to_bits() as i32 } else { f64_to_i32_x86(f32::from_bits(s.i32[0] as u32) as f64, if vex_pp == 2 { 3 } else { 4 }, mxcsr) as i32 },
                                    if vex_pp == 0 { (s.i32[1] as f32).to_bits() as i32 } else { f64_to_i32_x86(f32::from_bits(s.i32[1] as u32) as f64, if vex_pp == 2 { 3 } else { 4 }, mxcsr) as i32 },
                                    if vex_pp == 0 { (s.i32[2] as f32).to_bits() as i32 } else { f64_to_i32_x86(f32::from_bits(s.i32[2] as u32) as f64, if vex_pp == 2 { 3 } else { 4 }, mxcsr) as i32 },
                                    if vex_pp == 0 { (s.i32[3] as f32).to_bits() as i32 } else { f64_to_i32_x86(f32::from_bits(s.i32[3] as u32) as f64, if vex_pp == 2 { 3 } else { 4 }, mxcsr) as i32 },
                                ],
                            }
                        };
                        CPU64.reg_xmm[dst] = cvt128(s_lo);
                        CPU64.reg_ymm_hi[dst] = if vex_l { cvt128(s_hi) } else { zero_hi };
                    }
                    else if vex_pp == 2 {
                        let r = (f32::from_bits(s_lo.i32[0] as u32) as f64).to_bits();
                        CPU64.reg_xmm[dst] = CPU64.reg_xmm[vvvv];
                        CPU64.reg_xmm[dst].i32[0] = r as i32;
                        CPU64.reg_xmm[dst].i32[1] = (r >> 32) as i32;
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    else if vex_pp == 3 {
                        let b = (s_lo.i32[0] as u32 as u64) | ((s_lo.i32[1] as u32 as u64) << 32);
                        CPU64.reg_xmm[dst] = CPU64.reg_xmm[vvvv];
                        CPU64.reg_xmm[dst].i32[0] = (f64::from_bits(b) as f32).to_bits() as i32;
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    else if vex_pp == 0 {
                        if vex_l {
                            let lo = reg128 {
                                i32: [
                                    (f32::from_bits(s_lo.i32[0] as u32) as f64).to_bits() as i32,
                                    ((f32::from_bits(s_lo.i32[0] as u32) as f64).to_bits() >> 32) as i32,
                                    (f32::from_bits(s_lo.i32[1] as u32) as f64).to_bits() as i32,
                                    ((f32::from_bits(s_lo.i32[1] as u32) as f64).to_bits() >> 32) as i32,
                                ],
                            };
                            let hi = reg128 {
                                i32: [
                                    (f32::from_bits(s_lo.i32[2] as u32) as f64).to_bits() as i32,
                                    ((f32::from_bits(s_lo.i32[2] as u32) as f64).to_bits() >> 32) as i32,
                                    (f32::from_bits(s_lo.i32[3] as u32) as f64).to_bits() as i32,
                                    ((f32::from_bits(s_lo.i32[3] as u32) as f64).to_bits() >> 32) as i32,
                                ],
                            };
                            CPU64.reg_xmm[dst] = lo;
                            CPU64.reg_ymm_hi[dst] = hi;
                        }
                        else {
                            CPU64.reg_xmm[dst] = reg128 {
                                i32: [
                                    (f32::from_bits(s_lo.i32[0] as u32) as f64).to_bits() as i32,
                                    ((f32::from_bits(s_lo.i32[0] as u32) as f64).to_bits() >> 32) as i32,
                                    (f32::from_bits(s_lo.i32[1] as u32) as f64).to_bits() as i32,
                                    ((f32::from_bits(s_lo.i32[1] as u32) as f64).to_bits() >> 32) as i32,
                                ],
                            };
                            CPU64.reg_ymm_hi[dst] = zero_hi;
                        }
                    }
                    else {
                        let d0 = f64::from_bits((s_lo.i32[0] as u32 as u64) | ((s_lo.i32[1] as u32 as u64) << 32)) as f32;
                        let d1 = f64::from_bits((s_lo.i32[2] as u32 as u64) | ((s_lo.i32[3] as u32 as u64) << 32)) as f32;
                        let (d2, d3) = if vex_l {
                            (
                                f64::from_bits((s_hi.i32[0] as u32 as u64) | ((s_hi.i32[1] as u32 as u64) << 32)) as f32,
                                f64::from_bits((s_hi.i32[2] as u32 as u64) | ((s_hi.i32[3] as u32 as u64) << 32)) as f32,
                            )
                        }
                        else {
                            (0.0f32, 0.0f32)
                        };
                        CPU64.reg_xmm[dst] = reg128 { i32: [d0.to_bits() as i32, d1.to_bits() as i32, d2.to_bits() as i32, d3.to_bits() as i32] };
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    Ok(true)
                },
                (1, 0xF4 | 0xF5) if vex_pp == 1 => {
                    // VPMULUDQ (F4) & VPMADDWD (F5) (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let lo = read_u128_vaddr(addr, user)?;
                        let hi = if vex_l {
                            read_u128_vaddr(addr.wrapping_add(16), user)?
                        }
                        else {
                            zero_hi
                        };
                        (lo, hi)
                    };
                    let apply = |a: reg128, b: reg128| -> reg128 {
                        let mut out = reg128 { i32: [0; 4] };
                        if op == 0xF4 {
                            for lane in 0..2 {
                                let p = (a.i32[lane * 2] as u32 as u64) * (b.i32[lane * 2] as u32 as u64);
                                out.i32[lane * 2] = p as i32;
                                out.i32[lane * 2 + 1] = (p >> 32) as i32;
                            }
                        }
                        else {
                            for i in 0..4 {
                                let a0 = (a.i32[i] as i16) as i32;
                                let a1 = (a.i32[i] >> 16) as i32;
                                let b0 = (b.i32[i] as i16) as i32;
                                let b1 = (b.i32[i] >> 16) as i32;
                                out.i32[i] = (a0 * b0).wrapping_add(a1 * b1);
                            }
                        }
                        out
                    };
                    CPU64.reg_xmm[dst] = apply(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { apply(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (1, 0x71 | 0x72 | 0x73) if vex_pp == 1 => {
                    // VPSRL/VPSRA/VPSLL/VPSRLDQ/VPSLLDQ by imm8 (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) != 3 {
                        return vex_unimplemented(saved_rip);
                    }
                    let subop = (modrm >> 3) & 7;
                    let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                    let imm = fetch_u8_rip()? as u32;
                    let shift128 = |s: reg128| -> reg128 {
                        let mut d = s;
                        match (op, subop) {
                            (0x71, 2 | 4 | 6) => {
                                for i in 0..4 {
                                    let w0 = d.i32[i] as u16;
                                    let w1 = ((d.i32[i] as u32) >> 16) as u16;
                                    let (r0, r1) = match subop {
                                        2 => (if imm >= 16 { 0 } else { w0 >> imm }, if imm >= 16 { 0 } else { w1 >> imm }),
                                        4 => (if imm >= 16 { ((w0 as i16) >> 15) as u16 } else { ((w0 as i16) >> imm) as u16 }, if imm >= 16 { ((w1 as i16) >> 15) as u16 } else { ((w1 as i16) >> imm) as u16 }),
                                        _ => (if imm >= 16 { 0 } else { w0 << imm }, if imm >= 16 { 0 } else { w1 << imm }),
                                    };
                                    d.i32[i] = ((r0 as u32) | ((r1 as u32) << 16)) as i32;
                                }
                            },
                            (0x72, 2 | 4 | 6) => {
                                for i in 0..4 {
                                    let v = d.i32[i] as u32;
                                    d.i32[i] = match subop {
                                        2 => if imm >= 32 { 0 } else { (v >> imm) as i32 },
                                        4 => if imm >= 32 { (v as i32) >> 31 } else { (v as i32) >> imm },
                                        _ => if imm >= 32 { 0 } else { (v << imm) as i32 },
                                    };
                                }
                            },
                            (0x73, 2 | 6) => {
                                for h in 0..2 {
                                    let q = (d.i32[h * 2] as u32 as u64) | ((d.i32[h * 2 + 1] as u32 as u64) << 32);
                                    let r = if imm >= 64 { 0 } else if subop == 2 { q >> imm } else { q << imm };
                                    d.i32[h * 2] = r as i32;
                                    d.i32[h * 2 + 1] = (r >> 32) as i32;
                                }
                            },
                            (0x73, 3 | 7) => {
                                let bytes = (imm as usize).min(16);
                                let raw = reg128_to_bytes(d);
                                let mut out = [0u8; 16];
                                if subop == 3 {
                                    if bytes < 16 { out[..16 - bytes].copy_from_slice(&raw[bytes..]); }
                                }
                                else if bytes < 16 {
                                    out[bytes..].copy_from_slice(&raw[..16 - bytes]);
                                }
                                d = bytes_to_reg128(out);
                            },
                            _ => {},
                        }
                        d
                    };
                    CPU64.reg_xmm[vvvv] = shift128(CPU64.reg_xmm[rm]);
                    CPU64.reg_ymm_hi[vvvv] = if vex_l { shift128(CPU64.reg_ymm_hi[rm]) } else { zero_hi };
                    Ok(true)
                },
                (1, 0xD1 | 0xD2 | 0xD3 | 0xE1 | 0xE2 | 0xF1 | 0xF2 | 0xF3) if vex_pp == 1 => {
                    // VPSRL/VPSRA/VPSLL W/D/Q by xmm count (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let s = if (modrm >> 6) == 3 {
                        CPU64.reg_xmm[v_rex.extend_rm((modrm & 7) as u32) as usize]
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let p0 = translate_address_vaddr(addr, false, user, false, true, false)?;
                        memory::read128(p0)
                    };
                    let cnt = (s.i32[0] as u32 as u64) | ((s.i32[1] as u32 as u64) << 32);
                    let shift128 = |a: reg128| -> reg128 {
                        let mut d = a;
                        match op {
                            0xD1 | 0xE1 | 0xF1 => {
                                for i in 0..4 {
                                    let w0 = d.i32[i] as u16;
                                    let w1 = ((d.i32[i] as u32) >> 16) as u16;
                                    let (r0, r1) = match op {
                                        0xD1 => (if cnt >= 16 { 0 } else { w0 >> cnt }, if cnt >= 16 { 0 } else { w1 >> cnt }),
                                        0xE1 => (if cnt >= 16 { ((w0 as i16) >> 15) as u16 } else { ((w0 as i16) >> cnt) as u16 }, if cnt >= 16 { ((w1 as i16) >> 15) as u16 } else { ((w1 as i16) >> cnt) as u16 }),
                                        _ => (if cnt >= 16 { 0 } else { w0 << cnt }, if cnt >= 16 { 0 } else { w1 << cnt }),
                                    };
                                    d.i32[i] = ((r0 as u32) | ((r1 as u32) << 16)) as i32;
                                }
                            },
                            0xD2 | 0xE2 | 0xF2 => {
                                for i in 0..4 {
                                    let v = d.i32[i] as u32;
                                    d.i32[i] = match op {
                                        0xD2 => if cnt >= 32 { 0 } else { (v >> cnt) as i32 },
                                        0xE2 => if cnt >= 32 { (v as i32) >> 31 } else { (v as i32) >> cnt },
                                        _ => if cnt >= 32 { 0 } else { (v << cnt) as i32 },
                                    };
                                }
                            },
                            _ => {
                                for h in 0..2 {
                                    let q = (d.i32[h * 2] as u32 as u64) | ((d.i32[h * 2 + 1] as u32 as u64) << 32);
                                    let r = if cnt >= 64 { 0 } else if op == 0xD3 { q >> cnt } else { q << cnt };
                                    d.i32[h * 2] = r as i32;
                                    d.i32[h * 2 + 1] = (r >> 32) as i32;
                                }
                            },
                        }
                        d
                    };
                    CPU64.reg_xmm[dst] = shift128(CPU64.reg_xmm[vvvv]);
                    CPU64.reg_ymm_hi[dst] = if vex_l { shift128(CPU64.reg_ymm_hi[vvvv]) } else { zero_hi };
                    Ok(true)
                },
                (2, 0x17) if vex_pp == 1 => {
                    // VPTEST (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let lo = read_u128_vaddr(addr, user)?;
                        let hi = if vex_l {
                            read_u128_vaddr(addr.wrapping_add(16), user)?
                        }
                        else {
                            zero_hi
                        };
                        (lo, hi)
                    };
                    let mut and_zero = true;
                    let mut andn_zero = true;
                    for i in 0..4 {
                        if (CPU64.reg_xmm[dst].i32[i] & s_lo.i32[i]) != 0 { and_zero = false; }
                        if ((!CPU64.reg_xmm[dst].i32[i]) & s_lo.i32[i]) != 0 { andn_zero = false; }
                        if vex_l {
                            if (CPU64.reg_ymm_hi[dst].i32[i] & s_hi.i32[i]) != 0 { and_zero = false; }
                            if ((!CPU64.reg_ymm_hi[dst].i32[i]) & s_hi.i32[i]) != 0 { andn_zero = false; }
                        }
                    }
                    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    f &= !((1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 11));
                    if andn_zero { f |= 1 << 0; }
                    if and_zero { f |= 1 << 6; }
                    CPU64.rflags = f;
                    CPU64.lazy_flags.set_materialized(f);
                    Ok(true)
                },
                (2, 0x40) if vex_pp == 1 => {
                    // VPMULLD (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let lo = read_u128_vaddr(addr, user)?;
                        let hi = if vex_l {
                            read_u128_vaddr(addr.wrapping_add(16), user)?
                        }
                        else {
                            zero_hi
                        };
                        (lo, hi)
                    };
                    for i in 0..4 {
                        CPU64.reg_xmm[dst].i32[i] = CPU64.reg_xmm[vvvv].i32[i].wrapping_mul(s_lo.i32[i]);
                        CPU64.reg_ymm_hi[dst].i32[i] = if vex_l { CPU64.reg_ymm_hi[vvvv].i32[i].wrapping_mul(s_hi.i32[i]) } else { 0 };
                    }
                    Ok(true)
                },
                (2, 0x45 | 0x46 | 0x47) if vex_pp == 1 => {
                    // AVX2 variable shifts: VPSRLVD/Q (45), VPSRAVD (46), VPSLLVD/Q (47)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let lo = read_u128_vaddr(addr, user)?;
                        let hi = if vex_l {
                            read_u128_vaddr(addr.wrapping_add(16), user)?
                        }
                        else {
                            zero_hi
                        };
                        (lo, hi)
                    };
                    let vshift = |a: reg128, c: reg128| -> reg128 {
                        if vex_w && op != 0x46 {
                            let mut out = reg128 { i32: [0; 4] };
                            for h in 0..2 {
                                let v = (a.i32[h * 2] as u32 as u64) | ((a.i32[h * 2 + 1] as u32 as u64) << 32);
                                let cnt = (c.i32[h * 2] as u32 as u64) | ((c.i32[h * 2 + 1] as u32 as u64) << 32);
                                let r = if cnt >= 64 { 0 } else if op == 0x45 { v >> cnt } else { v << cnt };
                                out.i32[h * 2] = r as i32;
                                out.i32[h * 2 + 1] = (r >> 32) as i32;
                            }
                            out
                        }
                        else {
                            let mut out = reg128 { i32: [0; 4] };
                            for i in 0..4 {
                                let v = a.i32[i] as u32;
                                let cnt = c.i32[i] as u32;
                                out.i32[i] = match op {
                                    0x45 => if cnt >= 32 { 0 } else { (v >> cnt) as i32 },
                                    0x46 => if cnt >= 32 { (v as i32) >> 31 } else { (v as i32) >> cnt },
                                    _ => if cnt >= 32 { 0 } else { (v << cnt) as i32 },
                                };
                            }
                            out
                        }
                    };
                    CPU64.reg_xmm[dst] = vshift(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { vshift(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (1, 0x2E | 0x2F) => {
                    // VUCOMISS/VCOMISS (pp=0) and VUCOMISD/VCOMISD (pp=1)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (zf, pf, cf) = if vex_pp == 1 {
                        let s = if (modrm >> 6) == 3 {
                            let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                            (CPU64.reg_xmm[rm].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        let d = (CPU64.reg_xmm[dst].i32[0] as u32 as u64)
                            | ((CPU64.reg_xmm[dst].i32[1] as u32 as u64) << 32);
                        match f64::from_bits(d).partial_cmp(&f64::from_bits(s)) {
                            None => (true, true, true),
                            Some(core::cmp::Ordering::Equal) => (true, false, false),
                            Some(core::cmp::Ordering::Less) => (false, false, true),
                            Some(core::cmp::Ordering::Greater) => (false, false, false),
                        }
                    }
                    else {
                        let s = if (modrm >> 6) == 3 {
                            CPU64.reg_xmm[v_rex.extend_rm((modrm & 7) as u32) as usize].i32[0]
                                as u32
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            read_u32_vaddr_with_user(addr, user)?
                        };
                        let d = CPU64.reg_xmm[dst].i32[0] as u32;
                        match f32::from_bits(d).partial_cmp(&f32::from_bits(s)) {
                            None => (true, true, true),
                            Some(core::cmp::Ordering::Equal) => (true, false, false),
                            Some(core::cmp::Ordering::Less) => (false, false, true),
                            Some(core::cmp::Ordering::Greater) => (false, false, false),
                        }
                    };
                    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    f &= !((1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 11));
                    if cf { f |= 1 << 0; }
                    if pf { f |= 1 << 2; }
                    if zf { f |= 1 << 6; }
                    CPU64.rflags = f;
                    CPU64.lazy_flags.set_materialized(f);
                    Ok(true)
                },
                (1, 0xD6) if vex_pp == 1 && !vex_l => {
                    // VMOVQ xmm2/m64, xmm1: 64 bits bajos; con registro destino, resto a cero.
                    let modrm = fetch_u8_rip()?;
                    let src = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let lo = CPU64.reg_xmm[src].u64[0];
                    if (modrm >> 6) == 3 {
                        let dst = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        CPU64.reg_xmm[dst] = reg128 { u64: [lo, 0] };
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        write_u64_vaddr_with_user(addr, lo, *cpl == 3)?;
                    }
                    Ok(true)
                },
                (1, 0x6E) if vex_pp == 1 => {
                    // VMOVD / VMOVQ xmm, r/m32/64
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let val = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32);
                        if vex_w { CPU64.read_reg64(rm) } else { CPU64.read_reg32(rm) as u64 }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        if vex_w { read_u64_vaddr_with_user(addr, user)? } else { read_u32_vaddr_with_user(addr, user)? as u64 }
                    };
                    CPU64.reg_xmm[dst] = reg128 {
                        i32: [val as i32, if vex_w { (val >> 32) as i32 } else { 0 }, 0, 0],
                    };
                    CPU64.reg_ymm_hi[dst] = zero_hi;
                    Ok(true)
                },
                (1, 0x7E) if vex_pp == 1 || vex_pp == 2 => {
                    // VMOVD/VMOVQ r/m, xmm (pp=1) or VMOVQ xmm, xmm/m64 (pp=2)
                    let modrm = fetch_u8_rip()?;
                    let reg = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    if vex_pp == 2 {
                        let v = if (modrm >> 6) == 3 {
                            let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                            (CPU64.reg_xmm[rm].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        CPU64.reg_xmm[reg] = reg128 { i32: [v as i32, (v >> 32) as i32, 0, 0] };
                        CPU64.reg_ymm_hi[reg] = zero_hi;
                    }
                    else {
                        let lo = (CPU64.reg_xmm[reg].i32[0] as u32 as u64)
                            | ((CPU64.reg_xmm[reg].i32[1] as u32 as u64) << 32);
                        if (modrm >> 6) == 3 {
                            let rm = v_rex.extend_rm((modrm & 7) as u32);
                            if vex_w { CPU64.write_reg64(rm, lo); } else { CPU64.write_reg32(rm, lo as u32); }
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            if vex_w { write_u64_vaddr_with_user(addr, lo, user)?; } else { write_u32_vaddr_with_user(addr, lo as u32, user)?; }
                        }
                    }
                    Ok(true)
                },
                (1, 0x64 | 0x65 | 0x66) if vex_pp == 1 => {
                    // VPCMPGTB/W/D (128 & 256-bit): comparacion con signo, resultado 0xFF.. / 0
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let cmpgt = |a: reg128, b: reg128| -> reg128 {
                        let mut out = reg128 { u64: [0, 0] };
                        unsafe {
                            match op {
                                0x64 => {
                                    for i in 0..16 {
                                        out.u8[i] = if (a.u8[i] as i8) > (b.u8[i] as i8) { 0xFF } else { 0 };
                                    }
                                },
                                0x65 => {
                                    for i in 0..8 {
                                        out.u16[i] = if (a.u16[i] as i16) > (b.u16[i] as i16) { 0xFFFF } else { 0 };
                                    }
                                },
                                _ => {
                                    for i in 0..4 {
                                        out.i32[i] = if a.i32[i] > b.i32[i] { -1 } else { 0 };
                                    }
                                },
                            }
                        }
                        out
                    };
                    CPU64.reg_xmm[dst] = cmpgt(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { cmpgt(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (3, 0x42) if vex_pp == 1 => {
                    // VMPSADBW xmm/ymm: cada carril de 128 bits usa imm[2:0] (bajo) e imm[5:3] (alto)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let imm = fetch_u8_rip()?;
                    CPU64.reg_xmm[dst] = mpsadbw128(CPU64.reg_xmm[vvvv], s_lo, imm & 7);
                    CPU64.reg_ymm_hi[dst] = if vex_l { mpsadbw128(CPU64.reg_ymm_hi[vvvv], s_hi, (imm >> 3) & 7) } else { zero_hi };
                    Ok(true)
                },
                (1, 0xE7) | (1, 0x2B) if (op == 0xE7 && vex_pp == 1) || (op == 0x2B && vex_pp <= 1) => {
                    // VMOVNTDQ (66 E7) / VMOVNTPS (2B) / VMOVNTPD (66 2B): m128/m256 <- xmm/ymm
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) == 3 {
                        return vex_unimplemented(saved_rip);
                    }
                    let src = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                    if addr & if vex_l { 31 } else { 15 } != 0 {
                        trigger_gp(0);
                        return Err(());
                    }
                    let user = *cpl == 3;
                    write_u128_vaddr(addr, CPU64.reg_xmm[src], user)?;
                    if vex_l {
                        write_u128_vaddr(addr.wrapping_add(16), CPU64.reg_ymm_hi[src], user)?;
                    }
                    Ok(true)
                },
                (2, 0x2A) if vex_pp == 1 => {
                    // VMOVNTDQA xmm/ymm, m128/m256
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) == 3 {
                        return vex_unimplemented(saved_rip);
                    }
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (lo, hi) = read_256(modrm)?;
                    CPU64.reg_xmm[dst] = lo;
                    CPU64.reg_ymm_hi[dst] = if vex_l { hi } else { zero_hi };
                    Ok(true)
                },
                (1, 0xAE) if vex_pp == 0 && !vex_l => {
                    // VLDMXCSR (/2) / VSTMXCSR (/3) m32
                    let modrm = fetch_u8_rip()?;
                    let sub = (modrm >> 3) & 7;
                    if (modrm >> 6) == 3 || (sub != 2 && sub != 3) {
                        return vex_unimplemented(saved_rip);
                    }
                    let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                    let user = *cpl == 3;
                    if sub == 3 {
                        write_u32_vaddr_with_user(addr, *crate::cpu::global_pointers::mxcsr as u32, user)?;
                    }
                    else {
                        let v = read_u32_vaddr_with_user(addr, user)?;
                        if v & !(crate::cpu::cpu::MXCSR_MASK as u32) != 0 {
                            trigger_gp(0);
                            return Err(());
                        }
                        *crate::cpu::global_pointers::mxcsr = v as i32;
                    }
                    Ok(true)
                },
                (1, 0xD8 | 0xD9 | 0xDC | 0xDD | 0xE0 | 0xE3 | 0xF6 | 0xE8 | 0xE9 | 0xEC | 0xED) if vex_pp == 1 => {
                    // VPSUBUSB/W (D8/D9), VPADDUSB/W (DC/DD), VPAVGB/W (E0/E3), VPSADBW (F6)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let f = |a: reg128, b: reg128| -> reg128 {
                        let mut o = reg128 { u64: [0, 0] };
                        unsafe {
                            match op {
                                0xD8 => for i in 0..16 { o.u8[i] = a.u8[i].saturating_sub(b.u8[i]); },
                                0xD9 => for i in 0..8 { o.u16[i] = a.u16[i].saturating_sub(b.u16[i]); },
                                0xDC => for i in 0..16 { o.u8[i] = a.u8[i].saturating_add(b.u8[i]); },
                                0xDD => for i in 0..8 { o.u16[i] = a.u16[i].saturating_add(b.u16[i]); },
                                0xE0 => for i in 0..16 { o.u8[i] = ((a.u8[i] as u16 + b.u8[i] as u16 + 1) >> 1) as u8; },
                                0xE8 => for i in 0..16 { o.u8[i] = (a.u8[i] as i8).saturating_sub(b.u8[i] as i8) as u8; },
                                0xE9 => for i in 0..8 { o.u16[i] = (a.u16[i] as i16).saturating_sub(b.u16[i] as i16) as u16; },
                                0xEC => for i in 0..16 { o.u8[i] = (a.u8[i] as i8).saturating_add(b.u8[i] as i8) as u8; },
                                0xED => for i in 0..8 { o.u16[i] = (a.u16[i] as i16).saturating_add(b.u16[i] as i16) as u16; },
                                0xE3 => for i in 0..8 { o.u16[i] = ((a.u16[i] as u32 + b.u16[i] as u32 + 1) >> 1) as u16; },
                                _ => {
                                    for q in 0..2 {
                                        let mut sum = 0u64;
                                        for k in 0..8 {
                                            sum += (a.u8[q * 8 + k] as i32 - b.u8[q * 8 + k] as i32).unsigned_abs() as u64;
                                        }
                                        o.u64[q] = sum;
                                    }
                                },
                            }
                        }
                        o
                    };
                    CPU64.reg_xmm[dst] = f(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { f(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (1, 0x50) if (vex_pp == 0 || vex_pp == 1) => {
                    // VMOVMSKPS (pp=0) / VMOVMSKPD (pp=1) r32, xmm/ymm
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) != 3 {
                        return vex_unimplemented(saved_rip);
                    }
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                    let lo = CPU64.reg_xmm[rm];
                    let hi = CPU64.reg_ymm_hi[rm];
                    let mut m = 0u32;
                    unsafe {
                        if vex_pp == 0 {
                            for i in 0..4 { m |= (lo.u32[i] >> 31) << i; }
                            if vex_l { for i in 0..4 { m |= (hi.u32[i] >> 31) << (4 + i); } }
                        }
                        else {
                            for i in 0..2 { m |= ((lo.u64[i] >> 63) as u32) << i; }
                            if vex_l { for i in 0..2 { m |= ((hi.u64[i] >> 63) as u32) << (2 + i); } }
                        }
                    }
                    CPU64.write_reg32(dst, m);
                    Ok(true)
                },
                (1, 0x74 | 0x75 | 0x76) if vex_pp == 1 => {
                    // VPCMPEQB/W/D (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let lo = read_u128_vaddr(addr, user)?;
                        let hi = if vex_l {
                            read_u128_vaddr(addr.wrapping_add(16), user)?
                        }
                        else {
                            zero_hi
                        };
                        (lo, hi)
                    };
                    let cmp128 = |a: reg128, b: reg128| -> reg128 {
                        let mut out = [0i32; 4];
                        match op & 3 {
                            0 => {
                                for i in 0..4 {
                                    let ab = (a.i32[i] as u32).to_le_bytes();
                                    let bb = (b.i32[i] as u32).to_le_bytes();
                                    let mut ob = [0u8; 4];
                                    for k in 0..4 {
                                        ob[k] = if ab[k] == bb[k] { 0xFF } else { 0 };
                                    }
                                    out[i] = i32::from_le_bytes(ob);
                                }
                            },
                            1 => {
                                for i in 0..4 {
                                    let r0 = if (a.i32[i] as u16) == (b.i32[i] as u16) { 0xFFFFu32 } else { 0 };
                                    let r1 = if ((a.i32[i] as u32) >> 16) == ((b.i32[i] as u32) >> 16) { 0xFFFFu32 } else { 0 };
                                    out[i] = (r0 | (r1 << 16)) as i32;
                                }
                            },
                            _ => {
                                for i in 0..4 {
                                    out[i] = if a.i32[i] == b.i32[i] { -1 } else { 0 };
                                }
                            },
                        }
                        reg128 { i32: out }
                    };
                    CPU64.reg_xmm[dst] = cmp128(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { cmp128(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (1, 0xD7) if vex_pp == 1 => {
                    // VPMOVMSKB r32/64, xmm/ymm (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) != 3 {
                        crate::cpu::cpu::trigger_ud();
                        return Ok(true);
                    }
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = v_rex.extend_rm((modrm & 7) as u32) as usize;
                    let mask16 = |x: reg128| -> u32 {
                        let mut m = 0u32;
                        for i in 0..4 {
                            let w = x.i32[i] as u32;
                            for b in 0..4 {
                                if ((w >> (b * 8 + 7)) & 1) != 0 {
                                    m |= 1 << (i * 4 + b);
                                }
                            }
                        }
                        m
                    };
                    let m = mask16(CPU64.reg_xmm[src])
                        | if vex_l { mask16(CPU64.reg_ymm_hi[src]) << 16 } else { 0 };
                    CPU64.write_reg64(dst, m as u64);
                    Ok(true)
                },
                (1, 0xD4 | 0xF8 | 0xF9 | 0xFA | 0xFB | 0xFC | 0xFD | 0xFE) if vex_pp == 1 => {
                    // VPADDB/W/D/Q and VPSUBB/W/D/Q (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let lo = read_u128_vaddr(addr, user)?;
                        let hi = if vex_l {
                            read_u128_vaddr(addr.wrapping_add(16), user)?
                        }
                        else {
                            zero_hi
                        };
                        (lo, hi)
                    };
                    let add128 = |a: reg128, b: reg128| -> reg128 {
                        let ab = reg128_to_bytes(a);
                        let bb = reg128_to_bytes(b);
                        let mut ob = [0u8; 16];
                        match op {
                            0xFC | 0xF8 => {
                                for i in 0..16 {
                                    ob[i] = if op == 0xFC { ab[i].wrapping_add(bb[i]) } else { ab[i].wrapping_sub(bb[i]) };
                                }
                                bytes_to_reg128(ob)
                            },
                            0xFD | 0xF9 => {
                                for i in 0..8 {
                                    let x = u16::from_le_bytes([ab[i * 2], ab[i * 2 + 1]]);
                                    let y = u16::from_le_bytes([bb[i * 2], bb[i * 2 + 1]]);
                                    let r = if op == 0xFD { x.wrapping_add(y) } else { x.wrapping_sub(y) };
                                    ob[i * 2..i * 2 + 2].copy_from_slice(&r.to_le_bytes());
                                }
                                bytes_to_reg128(ob)
                            },
                            0xFE | 0xFA => {
                                reg128 {
                                    i32: [
                                        if op == 0xFE { a.i32[0].wrapping_add(b.i32[0]) } else { a.i32[0].wrapping_sub(b.i32[0]) },
                                        if op == 0xFE { a.i32[1].wrapping_add(b.i32[1]) } else { a.i32[1].wrapping_sub(b.i32[1]) },
                                        if op == 0xFE { a.i32[2].wrapping_add(b.i32[2]) } else { a.i32[2].wrapping_sub(b.i32[2]) },
                                        if op == 0xFE { a.i32[3].wrapping_add(b.i32[3]) } else { a.i32[3].wrapping_sub(b.i32[3]) },
                                    ],
                                }
                            },
                            _ => {
                                let mut out = reg128 { i32: [0; 4] };
                                for lane in 0..2 {
                                    let x = (a.i32[lane * 2] as u32 as u64) | ((a.i32[lane * 2 + 1] as u32 as u64) << 32);
                                    let y = (b.i32[lane * 2] as u32 as u64) | ((b.i32[lane * 2 + 1] as u32 as u64) << 32);
                                    let r = if op == 0xD4 { x.wrapping_add(y) } else { x.wrapping_sub(y) };
                                    out.i32[lane * 2] = r as i32;
                                    out.i32[lane * 2 + 1] = (r >> 32) as i32;
                                }
                                out
                            },
                        }
                    };
                    CPU64.reg_xmm[dst] = add128(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { add128(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (1, 0x70) if vex_pp >= 1 => {
                    // VPSHUFD (pp=1), VPSHUFHW (pp=2, F3), VPSHUFLW (pp=3, F2) (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let imm = fetch_u8_rip()?;
                    let shuf = |s: reg128| -> reg128 {
                        if vex_pp == 1 {
                            reg128 {
                                i32: [
                                    s.i32[(imm & 3) as usize],
                                    s.i32[((imm >> 2) & 3) as usize],
                                    s.i32[((imm >> 4) & 3) as usize],
                                    s.i32[((imm >> 6) & 3) as usize],
                                ],
                            }
                        }
                        else {
                            let sb = reg128_to_bytes(s);
                            let mut ob = sb;
                            let base = if vex_pp == 2 { 8 } else { 0 };
                            for i in 0..4 {
                                let sel = ((imm >> (i * 2)) & 3) as usize;
                                ob[base + i * 2] = sb[base + sel * 2];
                                ob[base + i * 2 + 1] = sb[base + sel * 2 + 1];
                            }
                            bytes_to_reg128(ob)
                        }
                    };
                    CPU64.reg_xmm[dst] = shuf(s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { shuf(s_hi) } else { zero_hi };
                    Ok(true)
                },
                (2, 0x0C | 0x0D) | (3, 0x04 | 0x05) if vex_pp == 1 => {
                    // VPERMILPS (2,0C / 3,04) & VPERMILPD (2,0D / 3,05)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    if map_sel == 3 {
                        let imm = fetch_u8_rip()?;
                        let perm_imm = |s: reg128, sh: u8| -> reg128 {
                            if op == 0x04 {
                                reg128 {
                                    i32: [
                                        s.i32[(sh & 3) as usize],
                                        s.i32[((sh >> 2) & 3) as usize],
                                        s.i32[((sh >> 4) & 3) as usize],
                                        s.i32[((sh >> 6) & 3) as usize],
                                    ],
                                }
                            }
                            else {
                                let l0 = ((sh & 1) as usize) * 2;
                                let l1 = (((sh >> 1) & 1) as usize) * 2;
                                reg128 { i32: [s.i32[l0], s.i32[l0 + 1], s.i32[l1], s.i32[l1 + 1]] }
                            }
                        };
                        CPU64.reg_xmm[dst] = perm_imm(s_lo, imm);
                        CPU64.reg_ymm_hi[dst] = if vex_l { perm_imm(s_hi, if op == 0x05 { imm >> 2 } else { imm }) } else { zero_hi };
                    }
                    else {
                        let perm_var = |a: reg128, c: reg128| -> reg128 {
                            if op == 0x0C {
                                reg128 {
                                    i32: [
                                        a.i32[(c.i32[0] & 3) as usize],
                                        a.i32[(c.i32[1] & 3) as usize],
                                        a.i32[(c.i32[2] & 3) as usize],
                                        a.i32[(c.i32[3] & 3) as usize],
                                    ],
                                }
                            }
                            else {
                                let l0 = (((c.i32[0] >> 1) & 1) as usize) * 2;
                                let l1 = (((c.i32[2] >> 1) & 1) as usize) * 2;
                                reg128 { i32: [a.i32[l0], a.i32[l0 + 1], a.i32[l1], a.i32[l1 + 1]] }
                            }
                        };
                        CPU64.reg_xmm[dst] = perm_var(CPU64.reg_xmm[vvvv], s_lo);
                        CPU64.reg_ymm_hi[dst] = if vex_l { perm_var(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    }
                    Ok(true)
                },
                (1, 0xC6) if vex_pp == 0 || vex_pp == 1 => {
                    // VSHUFPS (pp=0) / VSHUFPD (pp=1) (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let lo = read_u128_vaddr(addr, user)?;
                        let hi = if vex_l {
                            read_u128_vaddr(addr.wrapping_add(16), user)?
                        }
                        else {
                            zero_hi
                        };
                        (lo, hi)
                    };
                    let imm = fetch_u8_rip()?;
                    let shuf128 = |a: reg128, b: reg128, sh: u8| -> reg128 {
                        if vex_pp == 0 {
                            reg128 {
                                i32: [
                                    a.i32[(sh & 3) as usize],
                                    a.i32[((sh >> 2) & 3) as usize],
                                    b.i32[((sh >> 4) & 3) as usize],
                                    b.i32[((sh >> 6) & 3) as usize],
                                ],
                            }
                        }
                        else {
                            let l0 = ((sh & 1) as usize) * 2;
                            let l1 = (((sh >> 1) & 1) as usize) * 2;
                            reg128 { i32: [a.i32[l0], a.i32[l0 + 1], b.i32[l1], b.i32[l1 + 1]] }
                        }
                    };
                    CPU64.reg_xmm[dst] = shuf128(CPU64.reg_xmm[vvvv], s_lo, imm);
                    CPU64.reg_ymm_hi[dst] = if vex_l {
                        shuf128(CPU64.reg_ymm_hi[vvvv], s_hi, if vex_pp == 1 { imm >> 2 } else { imm })
                    }
                    else {
                        zero_hi
                    };
                    Ok(true)
                },
                (2, 0x00) if vex_pp == 1 => {
                    // VPSHUFB (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let lo = read_u128_vaddr(addr, user)?;
                        let hi = if vex_l {
                            read_u128_vaddr(addr.wrapping_add(16), user)?
                        }
                        else {
                            zero_hi
                        };
                        (lo, hi)
                    };
                    let shuf_b = |a: reg128, ctrl: reg128| -> reg128 {
                        let ab = reg128_to_bytes(a);
                        let cb = reg128_to_bytes(ctrl);
                        let mut ob = [0u8; 16];
                        for i in 0..16 {
                            ob[i] = if (cb[i] & 0x80) != 0 { 0 } else { ab[(cb[i] & 0x0F) as usize] };
                        }
                        bytes_to_reg128(ob)
                    };
                    CPU64.reg_xmm[dst] = shuf_b(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { shuf_b(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (2, 0x18 | 0x19) if vex_pp == 1 => {
                    // VBROADCASTSS (18) / VBROADCASTSD (19)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let lane = if op == 0x18 {
                        let d = if (modrm >> 6) == 3 {
                            CPU64.reg_xmm[v_rex.extend_rm((modrm & 7) as u32) as usize].i32[0]
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            read_u32_vaddr_with_user(addr, user)? as i32
                        };
                        reg128 { i32: [d, d, d, d] }
                    }
                    else {
                        let q = if (modrm >> 6) == 3 {
                            let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                            (CPU64.reg_xmm[rm].i32[0] as u32 as u64) | ((CPU64.reg_xmm[rm].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        reg128 { i32: [q as i32, (q >> 32) as i32, q as i32, (q >> 32) as i32] }
                    };
                    CPU64.reg_xmm[dst] = lane;
                    CPU64.reg_ymm_hi[dst] = if vex_l { lane } else { zero_hi };
                    Ok(true)
                },
                (2, 0x36 | 0x16) if vex_pp == 1 && vex_l => {
                    // VPERMD (36) / VPERMPS (16) ymm1, ymm2, ymm3/m256: misma permutacion de dwords
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        (read_u128_vaddr(addr, user)?, read_u128_vaddr(addr.wrapping_add(16), user)?)
                    };
                    let idx_lo = CPU64.reg_xmm[vvvv];
                    let idx_hi = CPU64.reg_ymm_hi[vvvv];
                    let src8 = [
                        s_lo.i32[0], s_lo.i32[1], s_lo.i32[2], s_lo.i32[3],
                        s_hi.i32[0], s_hi.i32[1], s_hi.i32[2], s_hi.i32[3],
                    ];
                    CPU64.reg_xmm[dst] = reg128 {
                        i32: [
                            src8[(idx_lo.i32[0] & 7) as usize],
                            src8[(idx_lo.i32[1] & 7) as usize],
                            src8[(idx_lo.i32[2] & 7) as usize],
                            src8[(idx_lo.i32[3] & 7) as usize],
                        ],
                    };
                    CPU64.reg_ymm_hi[dst] = reg128 {
                        i32: [
                            src8[(idx_hi.i32[0] & 7) as usize],
                            src8[(idx_hi.i32[1] & 7) as usize],
                            src8[(idx_hi.i32[2] & 7) as usize],
                            src8[(idx_hi.i32[3] & 7) as usize],
                        ],
                    };
                    Ok(true)
                },
                (3, 0x00) if vex_pp == 1 && vex_l && vex_w => {
                    // VPERMQ ymm1, ymm2/m256, imm8 (AVX2)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let p0 = translate_address_vaddr(addr, false, user, false, true, false)?;
                        let p1 = translate_address_vaddr(addr.wrapping_add(16), false, user, false, true, false)?;
                        (memory::read128(p0), memory::read128(p1))
                    };
                    let imm = fetch_u8_rip()?;
                    let pick_q = |idx: usize| -> (i32, i32) {
                        let r = if idx < 2 { s_lo } else { s_hi };
                        let h = (idx & 1) * 2;
                        (r.i32[h], r.i32[h + 1])
                    };
                    let (a0, a1) = pick_q((imm & 3) as usize);
                    let (b0, b1) = pick_q(((imm >> 2) & 3) as usize);
                    let (c0, c1) = pick_q(((imm >> 4) & 3) as usize);
                    let (d0, d1) = pick_q(((imm >> 6) & 3) as usize);
                    CPU64.reg_xmm[dst] = reg128 { i32: [a0, a1, b0, b1] };
                    CPU64.reg_ymm_hi[dst] = reg128 { i32: [c0, c1, d0, d1] };
                    Ok(true)
                },
                (3, 0x06 | 0x46) if vex_pp == 1 && vex_l => {
                    // VPERM2F128 (06) / VPERM2I128 (46)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let p0 = translate_address_vaddr(addr, false, user, false, true, false)?;
                        let p1 = translate_address_vaddr(addr.wrapping_add(16), false, user, false, true, false)?;
                        (memory::read128(p0), memory::read128(p1))
                    };
                    let imm = fetch_u8_rip()?;
                    let a_lo = CPU64.reg_xmm[vvvv];
                    let a_hi = CPU64.reg_ymm_hi[vvvv];
                    let sel = |n: u8| -> reg128 {
                        if (n & 8) != 0 {
                            zero_hi
                        }
                        else {
                            match n & 3 {
                                0 => a_lo,
                                1 => a_hi,
                                2 => s_lo,
                                _ => s_hi,
                            }
                        }
                    };
                    CPU64.reg_xmm[dst] = sel(imm & 0x0F);
                    CPU64.reg_ymm_hi[dst] = sel((imm >> 4) & 0x0F);
                    Ok(true)
                },
                (3, 0x18 | 0x38) if vex_pp == 1 && vex_l => {
                    // VINSERTF128 (18) / VINSERTI128 (38)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let s = if (modrm >> 6) == 3 {
                        CPU64.reg_xmm[v_rex.extend_rm((modrm & 7) as u32) as usize]
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let p0 = translate_address_vaddr(addr, false, user, false, true, false)?;
                        memory::read128(p0)
                    };
                    let imm = fetch_u8_rip()?;
                    let mut lo = CPU64.reg_xmm[vvvv];
                    let mut hi = CPU64.reg_ymm_hi[vvvv];
                    if (imm & 1) == 0 {
                        lo = s;
                    }
                    else {
                        hi = s;
                    }
                    CPU64.reg_xmm[dst] = lo;
                    CPU64.reg_ymm_hi[dst] = hi;
                    Ok(true)
                },
                (3, 0x19 | 0x39) if vex_pp == 1 && vex_l => {
                    // VEXTRACTF128 (19) / VEXTRACTI128 (39)
                    let modrm = fetch_u8_rip()?;
                    let src = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let mem_addr = if (modrm >> 6) != 3 { resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)? } else { 0 };
                    let imm = fetch_u8_rip()?;
                    let lane = if (imm & 1) == 0 { CPU64.reg_xmm[src] } else { CPU64.reg_ymm_hi[src] };
                    if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        CPU64.reg_xmm[rm] = lane;
                        CPU64.reg_ymm_hi[rm] = zero_hi;
                    }
                    else {
                        let addr = mem_addr;
                        let phys = translate_address_vaddr(addr, true, *cpl == 3, false, true, false)?;
                        mem64_write128(phys, lane);
                    }
                    Ok(true)
                },
                (2, 0x2C | 0x2D | 0x2E | 0x2F | 0x8C | 0x8E) if vex_pp == 1 => {
                    // VMASKMOVPS/PD (2C..2F) and VPMASKMOVD/Q (8C, 8E)
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) == 3 {
                        crate::cpu::cpu::trigger_ud();
                        return Ok(true);
                    }
                    let reg = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                    let user = *cpl == 3;
                    let is_store = matches!(op, 0x2E | 0x2F | 0x8E);
                    let is_64_elem = matches!(op, 0x2D | 0x2F) || (matches!(op, 0x8C | 0x8E) && vex_w);
                    let (m_lo, m_hi) = if is_store {
                        (CPU64.reg_xmm[vvvv], CPU64.reg_ymm_hi[vvvv])
                    }
                    else {
                        (CPU64.reg_xmm[vvvv], CPU64.reg_ymm_hi[vvvv])
                    };
                    let mut out_lo = zero_hi;
                    let mut out_hi = zero_hi;
                    let lanes = if vex_l { 2 } else { 1 };
                    for half in 0..lanes {
                        let m = if half == 0 { m_lo } else { m_hi };
                        let s = if half == 0 { CPU64.reg_xmm[reg] } else { CPU64.reg_ymm_hi[reg] };
                        let base_off = (half as u64) * 16;
                        if is_64_elem {
                            let mut r = zero_hi;
                            for i in 0..2 {
                                if (m.i32[i * 2 + 1] as u32 & 0x8000_0000) != 0 {
                                    let ea = addr.wrapping_add(base_off + (i as u64) * 8);
                                    if is_store {
                                        let q = (s.i32[i * 2] as u32 as u64) | ((s.i32[i * 2 + 1] as u32 as u64) << 32);
                                        write_u64_vaddr_with_user(ea, q, user)?;
                                    }
                                    else {
                                        let q = read_u64_vaddr_with_user(ea, user)?;
                                        r.i32[i * 2] = q as i32;
                                        r.i32[i * 2 + 1] = (q >> 32) as i32;
                                    }
                                }
                            }
                            if half == 0 { out_lo = r; } else { out_hi = r; }
                        }
                        else {
                            let mut r = zero_hi;
                            for i in 0..4 {
                                if (m.i32[i] as u32 & 0x8000_0000) != 0 {
                                    let ea = addr.wrapping_add(base_off + (i as u64) * 4);
                                    if is_store {
                                        write_u32_vaddr_with_user(ea, s.i32[i] as u32, user)?;
                                    }
                                    else {
                                        r.i32[i] = read_u32_vaddr_with_user(ea, user)? as i32;
                                    }
                                }
                            }
                            if half == 0 { out_lo = r; } else { out_hi = r; }
                        }
                    }
                    if !is_store {
                        CPU64.reg_xmm[reg] = out_lo;
                        CPU64.reg_ymm_hi[reg] = if vex_l { out_hi } else { zero_hi };
                    }
                    Ok(true)
                },
                (2, 0x90 | 0x91 | 0x92 | 0x93) if vex_pp == 1 => {
                    // AVX2 Gather: VPGATHERDD/Q (90), VPGATHERQD/Q (91), VGATHERDPS/D (92), VGATHERQPS/D (93)
                    let modrm = fetch_u8_rip()?;
                    let md = modrm >> 6;
                    if md == 3 || (modrm & 7) != 4 {
                        crate::cpu::cpu::trigger_ud();
                        return Ok(true);
                    }
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let sib = fetch_u8_rip()?;
                    let scale = 1u64 << ((sib >> 6) & 3);
                    let v_idx = v_rex.extend_index(((sib >> 3) & 7) as u32) as usize;
                    let base_reg = sib & 7;
                    let base = if md == 0 && base_reg == 5 {
                        (fetch_u32_rip()? as i32) as i64 as u64
                    }
                    else {
                        let b = CPU64.read_reg64(v_rex.extend_rm(base_reg as u32));
                        let b = if addr_size_67 { (b as u32) as u64 } else { b };
                        let disp = match md {
                            1 => (fetch_u8_rip()? as i8) as i64 as u64,
                            2 => (fetch_u32_rip()? as i32) as i64 as u64,
                            _ => 0,
                        };
                        b.wrapping_add(disp)
                    };
                    // (en 32 bits translate_address_vaddr recorta la suma a 32 bits)
                    let base = if COMPAT_EXEC { base.wrapping_add(compat_segment_base(seg_override, matches!(base_reg, 4 | 5) && md != 0)?) } else { base };
                    let user = *cpl == 3;
                    let idx_is_64 = (op & 1) != 0;
                    let elem_is_64 = vex_w;
                    let idx_lo = CPU64.reg_xmm[v_idx];
                    let idx_hi = CPU64.reg_ymm_hi[v_idx];
                    let get_idx = |i: usize| -> i64 {
                        if idx_is_64 {
                            let r = if i < 2 { idx_lo } else { idx_hi };
                            let h = (i & 1) * 2;
                            ((r.i32[h] as u32 as u64) | ((r.i32[h + 1] as u32 as u64) << 32)) as i64
                        }
                        else {
                            let r = if i < 4 { idx_lo } else { idx_hi };
                            r.i32[i & 3] as i64
                        }
                    };
                    let count = if elem_is_64 {
                        if vex_l { 4 } else { 2 }
                    }
                    else if idx_is_64 {
                        if vex_l { 4 } else { 2 }
                    }
                    else if vex_l {
                        8
                    }
                    else {
                        4
                    };
                    for i in 0..count {
                        let active = if elem_is_64 {
                            let m = if i < 2 { CPU64.reg_xmm[vvvv] } else { CPU64.reg_ymm_hi[vvvv] };
                            (m.i32[(i & 1) * 2 + 1] as u32 & 0x8000_0000) != 0
                        }
                        else {
                            let m = if i < 4 { CPU64.reg_xmm[vvvv] } else { CPU64.reg_ymm_hi[vvvv] };
                            (m.i32[i & 3] as u32 & 0x8000_0000) != 0
                        };
                        if active {
                            let ea = base.wrapping_add((get_idx(i) as u64).wrapping_mul(scale));
                            if elem_is_64 {
                                let q = read_u64_vaddr_with_user(ea, user)?;
                                let d_reg = if i < 2 { &mut CPU64.reg_xmm[dst] } else { &mut CPU64.reg_ymm_hi[dst] };
                                d_reg.i32[(i & 1) * 2] = q as i32;
                                d_reg.i32[(i & 1) * 2 + 1] = (q >> 32) as i32;
                                let m_reg = if i < 2 { &mut CPU64.reg_xmm[vvvv] } else { &mut CPU64.reg_ymm_hi[vvvv] };
                                m_reg.i32[(i & 1) * 2] = 0;
                                m_reg.i32[(i & 1) * 2 + 1] = 0;
                            }
                            else {
                                let d = read_u32_vaddr_with_user(ea, user)? as i32;
                                let d_reg = if i < 4 { &mut CPU64.reg_xmm[dst] } else { &mut CPU64.reg_ymm_hi[dst] };
                                d_reg.i32[i & 3] = d;
                                let m_reg = if i < 4 { &mut CPU64.reg_xmm[vvvv] } else { &mut CPU64.reg_ymm_hi[vvvv] };
                                m_reg.i32[i & 3] = 0;
                            }
                        }
                    }
                    if !elem_is_64 && idx_is_64 && !vex_l {
                        CPU64.reg_xmm[dst].i32[2] = 0;
                        CPU64.reg_xmm[dst].i32[3] = 0;
                    }
                    else if !elem_is_64 && idx_is_64 && vex_l {
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                        CPU64.reg_ymm_hi[vvvv] = zero_hi;
                    }
                    if !vex_l {
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                        CPU64.reg_ymm_hi[vvvv] = zero_hi;
                    }
                    Ok(true)
                },
                (2, 0x13) if vex_pp == 1 && !vex_w => {
                    // F16C: VCVTPH2PS xmm/ymm, xmm/m64/m128
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let s = if (modrm >> 6) == 3 {
                        CPU64.reg_xmm[v_rex.extend_rm((modrm & 7) as u32) as usize]
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        if vex_l {
                            let p0 = translate_address_vaddr(addr, false, user, false, true, false)?;
                            memory::read128(p0)
                        }
                        else {
                            let q = read_u64_vaddr_with_user(addr, user)?;
                            reg128 { i32: [q as i32, (q >> 32) as i32, 0, 0] }
                        }
                    };
                    let sb = reg128_to_bytes(s);
                    let mut lo = zero_hi;
                    let mut hi = zero_hi;
                    for i in 0..4 {
                        let h = u16::from_le_bytes([sb[i * 2], sb[i * 2 + 1]]);
                        lo.i32[i] = f16_to_f32(h).to_bits() as i32;
                    }
                    if vex_l {
                        for i in 0..4 {
                            let h = u16::from_le_bytes([sb[8 + i * 2], sb[8 + i * 2 + 1]]);
                            hi.i32[i] = f16_to_f32(h).to_bits() as i32;
                        }
                    }
                    CPU64.reg_xmm[dst] = lo;
                    CPU64.reg_ymm_hi[dst] = hi;
                    Ok(true)
                },
                (3, 0x1D) if vex_pp == 1 && !vex_w => {
                    // F16C: VCVTPS2PH xmm/m64/m128, xmm/ymm, imm8
                    let modrm = fetch_u8_rip()?;
                    let src = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let mem_addr = if (modrm >> 6) != 3 { resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)? } else { 0 };
                    let imm = fetch_u8_rip()?;
                    let mxcsr = *crate::cpu::global_pointers::mxcsr as u32;
                    let mut out = [0u8; 16];
                    for i in 0..4 {
                        let h = f32_to_f16(f32::from_bits(CPU64.reg_xmm[src].i32[i] as u32), imm, mxcsr);
                        out[i * 2..i * 2 + 2].copy_from_slice(&h.to_le_bytes());
                    }
                    if vex_l {
                        for i in 0..4 {
                            let h = f32_to_f16(f32::from_bits(CPU64.reg_ymm_hi[src].i32[i] as u32), imm, mxcsr);
                            out[8 + i * 2..10 + i * 2].copy_from_slice(&h.to_le_bytes());
                        }
                    }
                    if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        CPU64.reg_xmm[rm] = bytes_to_reg128(out);
                        CPU64.reg_ymm_hi[rm] = zero_hi;
                    }
                    else {
                        let addr = mem_addr;
                        let user = *cpl == 3;
                        if vex_l {
                            let p0 = translate_address_vaddr(addr, true, user, false, true, false)?;
                            mem64_write128(p0, bytes_to_reg128(out));
                        }
                        else {
                            let q = u64::from_le_bytes(out[0..8].try_into().unwrap());
                            write_u64_vaddr_with_user(addr, q, user)?;
                        }
                    }
                    Ok(true)
                },
                (1, 0xD0) if vex_pp == 1 || vex_pp == 3 => {
                    // VADDSUBPD (pp=1) / VADDSUBPS (pp=3)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let apply = |d: reg128, s: reg128| -> reg128 {
                        if vex_pp == 1 {
                            let d0 = f64::from_bits((d.i32[0] as u32 as u64) | ((d.i32[1] as u32 as u64) << 32));
                            let d1 = f64::from_bits((d.i32[2] as u32 as u64) | ((d.i32[3] as u32 as u64) << 32));
                            let s0 = f64::from_bits((s.i32[0] as u32 as u64) | ((s.i32[1] as u32 as u64) << 32));
                            let s1 = f64::from_bits((s.i32[2] as u32 as u64) | ((s.i32[3] as u32 as u64) << 32));
                            let r0 = (d0 - s0).to_bits();
                            let r1 = (d1 + s1).to_bits();
                            reg128 { i32: [r0 as i32, (r0 >> 32) as i32, r1 as i32, (r1 >> 32) as i32] }
                        }
                        else {
                            reg128 {
                                i32: [
                                    (f32::from_bits(d.i32[0] as u32) - f32::from_bits(s.i32[0] as u32)).to_bits() as i32,
                                    (f32::from_bits(d.i32[1] as u32) + f32::from_bits(s.i32[1] as u32)).to_bits() as i32,
                                    (f32::from_bits(d.i32[2] as u32) - f32::from_bits(s.i32[2] as u32)).to_bits() as i32,
                                    (f32::from_bits(d.i32[3] as u32) + f32::from_bits(s.i32[3] as u32)).to_bits() as i32,
                                ],
                            }
                        }
                    };
                    CPU64.reg_xmm[dst] = apply(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { apply(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (1, 0x63 | 0x67 | 0x6B) if vex_pp == 1 => {
                    // VPACKSSWB (63), VPACKUSWB (67), VPACKSSDW (6B)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let pack = |a: reg128, b: reg128| -> reg128 {
                        let ab = reg128_to_bytes(a);
                        let bb = reg128_to_bytes(b);
                        let mut ob = [0u8; 16];
                        match op {
                            0x63 => {
                                for i in 0..8 {
                                    let w0 = i16::from_le_bytes([ab[i * 2], ab[i * 2 + 1]]) as i32;
                                    let w1 = i16::from_le_bytes([bb[i * 2], bb[i * 2 + 1]]) as i32;
                                    ob[i] = w0.clamp(-128, 127) as i8 as u8;
                                    ob[8 + i] = w1.clamp(-128, 127) as i8 as u8;
                                }
                            },
                            0x67 => {
                                for i in 0..8 {
                                    let w0 = i16::from_le_bytes([ab[i * 2], ab[i * 2 + 1]]) as i32;
                                    let w1 = i16::from_le_bytes([bb[i * 2], bb[i * 2 + 1]]) as i32;
                                    ob[i] = w0.clamp(0, 255) as u8;
                                    ob[8 + i] = w1.clamp(0, 255) as u8;
                                }
                            },
                            _ => {
                                for i in 0..4 {
                                    let w0 = a.i32[i].clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                                    let w1 = b.i32[i].clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                                    ob[i * 2..i * 2 + 2].copy_from_slice(&w0.to_le_bytes());
                                    ob[8 + i * 2..10 + i * 2].copy_from_slice(&w1.to_le_bytes());
                                }
                            },
                        }
                        bytes_to_reg128(ob)
                    };
                    CPU64.reg_xmm[dst] = pack(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { pack(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (2, 0x1C | 0x1D | 0x1E | 0x29 | 0x2B | 0x37..=0x3F) if vex_pp == 1 => {
                    // VPABSB/W/D (1C..1E), VPCMPEQQ (29), VPACKUSDW (2B), VPCMPGTQ (37),
                    // VPMINSB/SD/UW/UD (38..3B), VPMAXSB/SD/UW/UD (3C..3F)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let apply = |a: reg128, b: reg128| -> reg128 {
                        let ab = reg128_to_bytes(a);
                        let bb = reg128_to_bytes(b);
                        let mut ob = [0u8; 16];
                        match op {
                            0x1C => {
                                for i in 0..16 { ob[i] = (bb[i] as i8).wrapping_abs() as u8; }
                                bytes_to_reg128(ob)
                            },
                            0x1D => {
                                for i in 0..8 {
                                    let w = i16::from_le_bytes([bb[i * 2], bb[i * 2 + 1]]).wrapping_abs();
                                    ob[i * 2..i * 2 + 2].copy_from_slice(&w.to_le_bytes());
                                }
                                bytes_to_reg128(ob)
                            },
                            0x1E => reg128 { i32: [b.i32[0].wrapping_abs(), b.i32[1].wrapping_abs(), b.i32[2].wrapping_abs(), b.i32[3].wrapping_abs()] },
                            0x2B => {
                                for i in 0..4 {
                                    let w0 = a.i32[i].clamp(0, u16::MAX as i32) as u16;
                                    let w1 = b.i32[i].clamp(0, u16::MAX as i32) as u16;
                                    ob[i * 2..i * 2 + 2].copy_from_slice(&w0.to_le_bytes());
                                    ob[8 + i * 2..10 + i * 2].copy_from_slice(&w1.to_le_bytes());
                                }
                                bytes_to_reg128(ob)
                            },
                            0x29 | 0x37 => {
                                let mut out = zero_hi;
                                for lane in 0..2 {
                                    let aq = ((a.i32[lane * 2] as u32 as u64) | ((a.i32[lane * 2 + 1] as u32 as u64) << 32)) as i64;
                                    let bq = ((b.i32[lane * 2] as u32 as u64) | ((b.i32[lane * 2 + 1] as u32 as u64) << 32)) as i64;
                                    let m = if (op == 0x29 && aq == bq) || (op == 0x37 && aq > bq) { -1 } else { 0 };
                                    out.i32[lane * 2] = m;
                                    out.i32[lane * 2 + 1] = m;
                                }
                                out
                            },
                            0x38 | 0x3C => {
                                for i in 0..16 {
                                    let x = ab[i] as i8;
                                    let y = bb[i] as i8;
                                    ob[i] = (if op == 0x38 { x.min(y) } else { x.max(y) }) as u8;
                                }
                                bytes_to_reg128(ob)
                            },
                            0x39 | 0x3D => reg128 {
                                i32: [
                                    if op == 0x39 { a.i32[0].min(b.i32[0]) } else { a.i32[0].max(b.i32[0]) },
                                    if op == 0x39 { a.i32[1].min(b.i32[1]) } else { a.i32[1].max(b.i32[1]) },
                                    if op == 0x39 { a.i32[2].min(b.i32[2]) } else { a.i32[2].max(b.i32[2]) },
                                    if op == 0x39 { a.i32[3].min(b.i32[3]) } else { a.i32[3].max(b.i32[3]) },
                                ],
                            },
                            0x3A | 0x3E => {
                                for i in 0..8 {
                                    let x = u16::from_le_bytes([ab[i * 2], ab[i * 2 + 1]]);
                                    let y = u16::from_le_bytes([bb[i * 2], bb[i * 2 + 1]]);
                                    let r = if op == 0x3A { x.min(y) } else { x.max(y) };
                                    ob[i * 2..i * 2 + 2].copy_from_slice(&r.to_le_bytes());
                                }
                                bytes_to_reg128(ob)
                            },
                            _ => reg128 {
                                i32: [
                                    (if op == 0x3B { (a.i32[0] as u32).min(b.i32[0] as u32) } else { (a.i32[0] as u32).max(b.i32[0] as u32) }) as i32,
                                    (if op == 0x3B { (a.i32[1] as u32).min(b.i32[1] as u32) } else { (a.i32[1] as u32).max(b.i32[1] as u32) }) as i32,
                                    (if op == 0x3B { (a.i32[2] as u32).min(b.i32[2] as u32) } else { (a.i32[2] as u32).max(b.i32[2] as u32) }) as i32,
                                    (if op == 0x3B { (a.i32[3] as u32).min(b.i32[3] as u32) } else { (a.i32[3] as u32).max(b.i32[3] as u32) }) as i32,
                                ],
                            },
                        }
                    };
                    CPU64.reg_xmm[dst] = apply(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { apply(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (2, 0x20..=0x25 | 0x30..=0x35) if vex_pp == 1 => {
                    // VPMOVSX* / VPMOVZX* (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let kind = op & 0x0F;
                    let sign_ext = (op & 0x10) == 0;
                    let mem_bytes = match kind {
                        0 | 3 | 5 => if vex_l { 16 } else { 8 },
                        1 | 4 => if vex_l { 8 } else { 4 },
                        _ => if vex_l { 4 } else { 2 },
                    };
                    let src_bytes = if (modrm >> 6) == 3 {
                        reg128_to_bytes(CPU64.reg_xmm[v_rex.extend_rm((modrm & 7) as u32) as usize])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        let mut b = [0u8; 16];
                        match mem_bytes {
                            16 => {
                                let p0 = translate_address_vaddr(addr, false, user, false, true, false)?;
                                b = reg128_to_bytes(memory::read128(p0));
                            },
                            8 => b[0..8].copy_from_slice(&read_u64_vaddr_with_user(addr, user)?.to_le_bytes()),
                            4 => b[0..4].copy_from_slice(&read_u32_vaddr_with_user(addr, user)?.to_le_bytes()),
                            _ => b[0..2].copy_from_slice(&read_u16_vaddr_with_user(addr, user)?.to_le_bytes()),
                        }
                        b
                    };
                    let ext_lane = |slice: &[u8]| -> reg128 {
                        let mut out = [0u8; 16];
                        match kind {
                            0 => for i in 0..8 {
                                let v = if sign_ext { (slice[i] as i8) as i16 as u16 } else { slice[i] as u16 };
                                out[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
                            },
                            1 => for i in 0..4 {
                                let v = if sign_ext { (slice[i] as i8) as i32 as u32 } else { slice[i] as u32 };
                                out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                            },
                            2 => for i in 0..2 {
                                let v = if sign_ext { (slice[i] as i8) as i64 as u64 } else { slice[i] as u64 };
                                out[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                            },
                            3 => for i in 0..4 {
                                let w = u16::from_le_bytes([slice[i * 2], slice[i * 2 + 1]]);
                                let v = if sign_ext { (w as i16) as i32 as u32 } else { w as u32 };
                                out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                            },
                            4 => for i in 0..2 {
                                let w = u16::from_le_bytes([slice[i * 2], slice[i * 2 + 1]]);
                                let v = if sign_ext { (w as i16) as i64 as u64 } else { w as u64 };
                                out[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                            },
                            _ => for i in 0..2 {
                                let d = u32::from_le_bytes(slice[i * 4..i * 4 + 4].try_into().unwrap());
                                let v = if sign_ext { (d as i32) as i64 as u64 } else { d as u64 };
                                out[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                            },
                        }
                        bytes_to_reg128(out)
                    };
                    let half_in = match kind { 0 | 3 | 5 => 8, 1 | 4 => 4, _ => 2 };
                    CPU64.reg_xmm[dst] = ext_lane(&src_bytes[0..half_in]);
                    CPU64.reg_ymm_hi[dst] = if vex_l { ext_lane(&src_bytes[half_in..half_in * 2]) } else { zero_hi };
                    Ok(true)
                },
                (3, 0x02 | 0x08..=0x0F | 0x4A | 0x4B | 0x4C) if vex_pp == 1 => {
                    // VPBLENDD (02), VROUND* (08..0B), VBLENDPS/PD (0C/0D), VPBLENDW (0E),
                    // VPALIGNR (0F), VBLENDVPS/PD (4A/4B), VPBLENDVB (4C)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let imm = fetch_u8_rip()?;
                    let mxcsr = *crate::cpu::global_pointers::mxcsr as u32;
                    let mask_reg = ((imm >> 4) & if COMPAT_EXEC { 7 } else { 0xF }) as usize;
                    match op {
                        0x02 => {
                            for i in 0..4 {
                                CPU64.reg_xmm[dst].i32[i] = if ((imm >> i) & 1) != 0 { s_lo.i32[i] } else { CPU64.reg_xmm[vvvv].i32[i] };
                                CPU64.reg_ymm_hi[dst].i32[i] = if vex_l {
                                    if ((imm >> (4 + i)) & 1) != 0 { s_hi.i32[i] } else { CPU64.reg_ymm_hi[vvvv].i32[i] }
                                }
                                else {
                                    0
                                };
                            }
                        },
                        0x08 => {
                            let r128 = |s: reg128| -> reg128 {
                                reg128 {
                                    i32: [
                                        (round_f64_imm(f32::from_bits(s.i32[0] as u32) as f64, imm, mxcsr) as f32).to_bits() as i32,
                                        (round_f64_imm(f32::from_bits(s.i32[1] as u32) as f64, imm, mxcsr) as f32).to_bits() as i32,
                                        (round_f64_imm(f32::from_bits(s.i32[2] as u32) as f64, imm, mxcsr) as f32).to_bits() as i32,
                                        (round_f64_imm(f32::from_bits(s.i32[3] as u32) as f64, imm, mxcsr) as f32).to_bits() as i32,
                                    ],
                                }
                            };
                            CPU64.reg_xmm[dst] = r128(s_lo);
                            CPU64.reg_ymm_hi[dst] = if vex_l { r128(s_hi) } else { zero_hi };
                        },
                        0x09 => {
                            let r128 = |s: reg128| -> reg128 {
                                let mut out = zero_hi;
                                for lane in 0..2 {
                                    let b = (s.i32[lane * 2] as u32 as u64) | ((s.i32[lane * 2 + 1] as u32 as u64) << 32);
                                    let r = round_f64_imm(f64::from_bits(b), imm, mxcsr).to_bits();
                                    out.i32[lane * 2] = r as i32;
                                    out.i32[lane * 2 + 1] = (r >> 32) as i32;
                                }
                                out
                            };
                            CPU64.reg_xmm[dst] = r128(s_lo);
                            CPU64.reg_ymm_hi[dst] = if vex_l { r128(s_hi) } else { zero_hi };
                        },
                        0x0A => {
                            CPU64.reg_xmm[dst] = CPU64.reg_xmm[vvvv];
                            CPU64.reg_xmm[dst].i32[0] = (round_f64_imm(f32::from_bits(s_lo.i32[0] as u32) as f64, imm, mxcsr) as f32).to_bits() as i32;
                            CPU64.reg_ymm_hi[dst] = zero_hi;
                        },
                        0x0B => {
                            let b = (s_lo.i32[0] as u32 as u64) | ((s_lo.i32[1] as u32 as u64) << 32);
                            let r = round_f64_imm(f64::from_bits(b), imm, mxcsr).to_bits();
                            CPU64.reg_xmm[dst] = CPU64.reg_xmm[vvvv];
                            CPU64.reg_xmm[dst].i32[0] = r as i32;
                            CPU64.reg_xmm[dst].i32[1] = (r >> 32) as i32;
                            CPU64.reg_ymm_hi[dst] = zero_hi;
                        },
                        0x0C => {
                            for i in 0..4 {
                                CPU64.reg_xmm[dst].i32[i] = if ((imm >> i) & 1) != 0 { s_lo.i32[i] } else { CPU64.reg_xmm[vvvv].i32[i] };
                                CPU64.reg_ymm_hi[dst].i32[i] = if vex_l {
                                    if ((imm >> (4 + i)) & 1) != 0 { s_hi.i32[i] } else { CPU64.reg_ymm_hi[vvvv].i32[i] }
                                }
                                else {
                                    0
                                };
                            }
                        },
                        0x0D => {
                            for l in 0..2 {
                                if ((imm >> l) & 1) != 0 {
                                    CPU64.reg_xmm[dst].i32[l * 2] = s_lo.i32[l * 2];
                                    CPU64.reg_xmm[dst].i32[l * 2 + 1] = s_lo.i32[l * 2 + 1];
                                }
                                else {
                                    CPU64.reg_xmm[dst].i32[l * 2] = CPU64.reg_xmm[vvvv].i32[l * 2];
                                    CPU64.reg_xmm[dst].i32[l * 2 + 1] = CPU64.reg_xmm[vvvv].i32[l * 2 + 1];
                                }
                                if vex_l {
                                    if ((imm >> (2 + l)) & 1) != 0 {
                                        CPU64.reg_ymm_hi[dst].i32[l * 2] = s_hi.i32[l * 2];
                                        CPU64.reg_ymm_hi[dst].i32[l * 2 + 1] = s_hi.i32[l * 2 + 1];
                                    }
                                    else {
                                        CPU64.reg_ymm_hi[dst].i32[l * 2] = CPU64.reg_ymm_hi[vvvv].i32[l * 2];
                                        CPU64.reg_ymm_hi[dst].i32[l * 2 + 1] = CPU64.reg_ymm_hi[vvvv].i32[l * 2 + 1];
                                    }
                                }
                            }
                            if !vex_l { CPU64.reg_ymm_hi[dst] = zero_hi; }
                        },
                        0x0E => {
                            let blend_w = |a: reg128, b: reg128| -> reg128 {
                                let mut ab = reg128_to_bytes(a);
                                let bb = reg128_to_bytes(b);
                                for i in 0..8 {
                                    if ((imm >> i) & 1) != 0 {
                                        ab[i * 2] = bb[i * 2];
                                        ab[i * 2 + 1] = bb[i * 2 + 1];
                                    }
                                }
                                bytes_to_reg128(ab)
                            };
                            CPU64.reg_xmm[dst] = blend_w(CPU64.reg_xmm[vvvv], s_lo);
                            CPU64.reg_ymm_hi[dst] = if vex_l { blend_w(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                        },
                        0x0F => {
                            let align128 = |a: reg128, b: reg128| -> reg128 {
                                let ab = reg128_to_bytes(a);
                                let bb = reg128_to_bytes(b);
                                let mut buf = [0u8; 32];
                                buf[0..16].copy_from_slice(&bb);
                                buf[16..32].copy_from_slice(&ab);
                                let mut out = [0u8; 16];
                                let sh = imm as usize;
                                if sh < 32 {
                                    let take = (32 - sh).min(16);
                                    out[..take].copy_from_slice(&buf[sh..sh + take]);
                                }
                                bytes_to_reg128(out)
                            };
                            CPU64.reg_xmm[dst] = align128(CPU64.reg_xmm[vvvv], s_lo);
                            CPU64.reg_ymm_hi[dst] = if vex_l { align128(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                        },
                        0x4A => {
                            for i in 0..4 {
                                CPU64.reg_xmm[dst].i32[i] = if (CPU64.reg_xmm[mask_reg].i32[i] as u32 & 0x8000_0000) != 0 { s_lo.i32[i] } else { CPU64.reg_xmm[vvvv].i32[i] };
                                CPU64.reg_ymm_hi[dst].i32[i] = if vex_l {
                                    if (CPU64.reg_ymm_hi[mask_reg].i32[i] as u32 & 0x8000_0000) != 0 { s_hi.i32[i] } else { CPU64.reg_ymm_hi[vvvv].i32[i] }
                                }
                                else {
                                    0
                                };
                            }
                        },
                        0x4B => {
                            for l in 0..2 {
                                let m_lo = (CPU64.reg_xmm[mask_reg].i32[l * 2 + 1] as u32 & 0x8000_0000) != 0;
                                CPU64.reg_xmm[dst].i32[l * 2] = if m_lo { s_lo.i32[l * 2] } else { CPU64.reg_xmm[vvvv].i32[l * 2] };
                                CPU64.reg_xmm[dst].i32[l * 2 + 1] = if m_lo { s_lo.i32[l * 2 + 1] } else { CPU64.reg_xmm[vvvv].i32[l * 2 + 1] };
                                if vex_l {
                                    let m_hi = (CPU64.reg_ymm_hi[mask_reg].i32[l * 2 + 1] as u32 & 0x8000_0000) != 0;
                                    CPU64.reg_ymm_hi[dst].i32[l * 2] = if m_hi { s_hi.i32[l * 2] } else { CPU64.reg_ymm_hi[vvvv].i32[l * 2] };
                                    CPU64.reg_ymm_hi[dst].i32[l * 2 + 1] = if m_hi { s_hi.i32[l * 2 + 1] } else { CPU64.reg_ymm_hi[vvvv].i32[l * 2 + 1] };
                                }
                            }
                            if !vex_l { CPU64.reg_ymm_hi[dst] = zero_hi; }
                        },
                        _ => {
                            let blend_b = |a: reg128, b: reg128, m: reg128| -> reg128 {
                                let mut ab = reg128_to_bytes(a);
                                let bb = reg128_to_bytes(b);
                                let mb = reg128_to_bytes(m);
                                for i in 0..16 {
                                    if (mb[i] & 0x80) != 0 { ab[i] = bb[i]; }
                                }
                                bytes_to_reg128(ab)
                            };
                            CPU64.reg_xmm[dst] = blend_b(CPU64.reg_xmm[vvvv], s_lo, CPU64.reg_xmm[mask_reg]);
                            CPU64.reg_ymm_hi[dst] = if vex_l { blend_b(CPU64.reg_ymm_hi[vvvv], s_hi, CPU64.reg_ymm_hi[mask_reg]) } else { zero_hi };
                        },
                    }
                    Ok(true)
                },
                (2, 0xDB | 0xDC | 0xDD | 0xDE | 0xDF) if vex_pp == 1 => {
                    // VAESIMC (DB), VAESENC (DC), VAESENCLAST (DD), VAESDEC (DE), VAESDECLAST (DF)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let apply = |a: reg128, b: reg128| -> reg128 {
                        match op {
                            0xDB => bytes_to_reg128(aes_inv_mix_columns(reg128_to_bytes(b))),
                            0xDC => aes_enc_round(a, b, false),
                            0xDD => aes_enc_round(a, b, true),
                            0xDE => aes_dec_round(a, b, false),
                            _ => aes_dec_round(a, b, true),
                        }
                    };
                    CPU64.reg_xmm[dst] = apply(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { apply(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (3, 0xDF) if vex_pp == 1 => {
                    // VAESKEYGENASSIST
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, _) = read_256(modrm)?;
                    let rcon = fetch_u8_rip()? as u32;
                    let sub_word = |w: u32| -> u32 {
                        let b = w.to_le_bytes();
                        u32::from_le_bytes([
                            AES_SBOX[b[0] as usize],
                            AES_SBOX[b[1] as usize],
                            AES_SBOX[b[2] as usize],
                            AES_SBOX[b[3] as usize],
                        ])
                    };
                    let x1 = sub_word(s_lo.i32[1] as u32);
                    let x3 = sub_word(s_lo.i32[3] as u32);
                    CPU64.reg_xmm[dst] = reg128 {
                        i32: [
                            x1 as i32,
                            (x1.rotate_right(8) ^ rcon) as i32,
                            x3 as i32,
                            (x3.rotate_right(8) ^ rcon) as i32,
                        ],
                    };
                    CPU64.reg_ymm_hi[dst] = zero_hi;
                    Ok(true)
                },
                (3, 0x60..=0x63) if vex_pp == 1 && !vex_l => {
                    // VPCMPESTRM (60), VPCMPESTRI (61), VPCMPISTRM (62), VPCMPISTRI (63): como las
                    // SSE4.2 (sin alineacion; VEX.W elige RAX/RDX para las longitudes y RCX)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, _) = read_256(modrm)?;
                    let imm = fetch_u8_rip()?;
                    let explicit_len = (op & 2) == 0;
                    let is_mask = (op & 1) == 0;
                    let eax_len = if vex_w { CPU64.read_reg64(0) as i64 } else { (CPU64.read_reg32(0) as i32) as i64 };
                    let edx_len = if vex_w { CPU64.read_reg64(2) as i64 } else { (CPU64.read_reg32(2) as i32) as i64 };
                    let (idx, xmm0, cf, zf, sf, of) = pcmp_str_exec(
                        reg128_to_bytes(CPU64.reg_xmm[dst]),
                        reg128_to_bytes(s_lo),
                        imm,
                        explicit_len,
                        is_mask,
                        eax_len,
                        edx_len,
                        vex_w,
                    );
                    if is_mask {
                        CPU64.reg_xmm[0] = xmm0;
                        CPU64.reg_ymm_hi[0] = zero_hi;
                    }
                    else if vex_w {
                        CPU64.write_reg64(1, idx);
                    }
                    else {
                        CPU64.write_reg32(1, idx as u32);
                    }
                    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    f &= !((1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 11));
                    if cf { f |= 1 << 0; }
                    if zf { f |= 1 << 6; }
                    if sf { f |= 1 << 7; }
                    if of { f |= 1 << 11; }
                    CPU64.rflags = f;
                    CPU64.lazy_flags.set_materialized(f);
                    Ok(true)
                },
                (1, 0x7C | 0x7D) if vex_pp & 1 == 1 => {
                    // VHADDPD/PS, VHSUBPD/PS
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let lane = |a: reg128, b: reg128| -> reg128 {
                        if vex_pp == 1 {
                            let q = |r: &reg128| {
                                let x = f64::from_bits(r.i32[0] as u32 as u64 | (r.i32[1] as u32 as u64) << 32);
                                let y = f64::from_bits(r.i32[2] as u32 as u64 | (r.i32[3] as u32 as u64) << 32);
                                (if op == 0x7C { x + y } else { x - y }).to_bits()
                            };
                            let (x, y) = (q(&a), q(&b));
                            reg128 { i32: [x as i32, (x >> 32) as i32, y as i32, (y >> 32) as i32] }
                        }
                        else {
                            let f = |r: &reg128, i: usize| {
                                let (x, y) = (f32::from_bits(r.i32[i] as u32), f32::from_bits(r.i32[i + 1] as u32));
                                (if op == 0x7C { x + y } else { x - y }).to_bits() as i32
                            };
                            reg128 { i32: [f(&a, 0), f(&a, 2), f(&b, 0), f(&b, 2)] }
                        }
                    };
                    CPU64.reg_xmm[dst] = lane(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { lane(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (1, 0x52 | 0x53) if vex_pp == 2 => {
                    // VRSQRTSS / VRCPSS
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let bits = if modrm >> 6 == 3 {
                        CPU64.reg_xmm[v_rex.extend_rm((modrm & 7) as u32) as usize].i32[0] as u32
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        read_u32_vaddr_with_user(addr, *cpl == 3)?
                    };
                    let x = f32::from_bits(bits);
                    let mut out = CPU64.reg_xmm[vvvv];
                    out.i32[0] = (if op == 0x52 { 1.0 / x.sqrt() } else { 1.0 / x }).to_bits() as i32;
                    CPU64.reg_xmm[dst] = out;
                    CPU64.reg_ymm_hi[dst] = zero_hi;
                    Ok(true)
                },
                (2, 0x28) if vex_pp == 1 => {
                    // VPMULDQ
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let lane = |a: reg128, b: reg128| -> reg128 {
                        let x = a.i32[0] as i64 * b.i32[0] as i64;
                        let y = a.i32[2] as i64 * b.i32[2] as i64;
                        reg128 { i32: [x as i32, (x >> 32) as i32, y as i32, (y >> 32) as i32] }
                    };
                    CPU64.reg_xmm[dst] = lane(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { lane(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (3, 0x40) if vex_pp == 1 => {
                    // VDPPS
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let imm = fetch_u8_rip()?;
                    let lane = |a: reg128, b: reg128| -> reg128 {
                        let p = |i: usize| if imm & (0x10 << i) != 0 { f32::from_bits(a.i32[i] as u32) * f32::from_bits(b.i32[i] as u32) } else { 0.0 };
                        let r = ((p(0) + p(1)) + (p(2) + p(3))).to_bits() as i32;
                        let mut out = zero_hi;
                        for i in 0..4 {
                            if imm & (1 << i) != 0 {
                                out.i32[i] = r;
                            }
                        }
                        out
                    };
                    CPU64.reg_xmm[dst] = lane(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { lane(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (3, 0x41) if vex_pp == 1 && !vex_l => {
                    // VDPPD
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (b, _) = read_256(modrm)?;
                    let imm = fetch_u8_rip()?;
                    let a = CPU64.reg_xmm[vvvv];
                    let q = |r: &reg128, i: usize| f64::from_bits(r.i32[i * 2] as u32 as u64 | (r.i32[i * 2 + 1] as u32 as u64) << 32);
                    let part = |i: usize| if imm & (0x10 << i) != 0 { q(&a, i) * q(&b, i) } else { 0.0 };
                    let r = (part(0) + part(1)).to_bits();
                    let mut out = zero_hi;
                    for i in 0..2 {
                        if imm & (1 << i) != 0 {
                            out.i32[i * 2] = r as i32;
                            out.i32[i * 2 + 1] = (r >> 32) as i32;
                        }
                    }
                    CPU64.reg_xmm[dst] = out;
                    CPU64.reg_ymm_hi[dst] = zero_hi;
                    Ok(true)
                },
                (3, 0x44) if vex_pp == 1 => {
                    // VPCLMULQDQ (128 & 256-bit)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let imm = fetch_u8_rip()?;
                    let clmul = |d: reg128, s: reg128| -> reg128 {
                        let a_idx = if (imm & 0x01) != 0 { 2 } else { 0 };
                        let b_idx = if (imm & 0x10) != 0 { 2 } else { 0 };
                        let a = (d.i32[a_idx] as u32 as u64) | ((d.i32[a_idx + 1] as u32 as u64) << 32);
                        let b = (s.i32[b_idx] as u32 as u64) | ((s.i32[b_idx + 1] as u32 as u64) << 32);
                        let mut lo = 0u64;
                        let mut hi = 0u64;
                        for bit in 0..64u32 {
                            if ((b >> bit) & 1) != 0 {
                                lo ^= a << bit;
                                if bit > 0 { hi ^= a >> (64 - bit); }
                            }
                        }
                        reg128 { i32: [lo as i32, (lo >> 32) as i32, hi as i32, (hi >> 32) as i32] }
                    };
                    CPU64.reg_xmm[dst] = clmul(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { clmul(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (1, 0xD5 | 0xE4 | 0xE5 | 0xDA | 0xDE | 0xEA | 0xEE) if vex_pp == 1 => {
                    // VPMULLW (D5), VPMULHUW (E4), VPMULHW (E5), VPMINUB (DA), VPMAXUB (DE), VPMINSW (EA), VPMAXSW (EE)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let apply = |a: reg128, b: reg128| -> reg128 {
                        let ab = reg128_to_bytes(a);
                        let bb = reg128_to_bytes(b);
                        let mut ob = [0u8; 16];
                        if op == 0xDA || op == 0xDE {
                            for i in 0..16 {
                                ob[i] = if op == 0xDA { ab[i].min(bb[i]) } else { ab[i].max(bb[i]) };
                            }
                        }
                        else {
                            for i in 0..8 {
                                let x = u16::from_le_bytes([ab[i * 2], ab[i * 2 + 1]]);
                                let y = u16::from_le_bytes([bb[i * 2], bb[i * 2 + 1]]);
                                let r = match op {
                                    0xD5 => x.wrapping_mul(y),
                                    0xE4 => (((x as u32) * (y as u32)) >> 16) as u16,
                                    0xE5 => ((((x as i16) as i32) * ((y as i16) as i32)) >> 16) as u16,
                                    0xEA => (x as i16).min(y as i16) as u16,
                                    _ => (x as i16).max(y as i16) as u16,
                                };
                                ob[i * 2..i * 2 + 2].copy_from_slice(&r.to_le_bytes());
                            }
                        }
                        bytes_to_reg128(ob)
                    };
                    CPU64.reg_xmm[dst] = apply(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { apply(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (2, 0x01..=0x0B) if vex_pp == 1 => {
                    // VEX SSSE3/AVX2: VPHADDW/D, VPMADDUBSW, VPHSUBW/D, VPSIGNB/W/D, VPMULHRSW
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let (s_lo, s_hi) = read_256(modrm)?;
                    let apply = |a: reg128, b: reg128| -> reg128 {
                        let ab = reg128_to_bytes(a);
                        let bb = reg128_to_bytes(b);
                        let mut ob = [0u8; 16];
                        let w_at = |x: &[u8; 16], i: usize| -> i16 { i16::from_le_bytes([x[i * 2], x[i * 2 + 1]]) };
                        match op {
                            0x01 | 0x05 => {
                                for i in 0..4 {
                                    let r0 = if op == 0x01 { w_at(&ab, i * 2).wrapping_add(w_at(&ab, i * 2 + 1)) } else { w_at(&ab, i * 2).wrapping_sub(w_at(&ab, i * 2 + 1)) };
                                    let r1 = if op == 0x01 { w_at(&bb, i * 2).wrapping_add(w_at(&bb, i * 2 + 1)) } else { w_at(&bb, i * 2).wrapping_sub(w_at(&bb, i * 2 + 1)) };
                                    ob[i * 2..i * 2 + 2].copy_from_slice(&r0.to_le_bytes());
                                    ob[8 + i * 2..10 + i * 2].copy_from_slice(&r1.to_le_bytes());
                                }
                                bytes_to_reg128(ob)
                            },
                            0x02 | 0x06 => {
                                let mut out = zero_hi;
                                for i in 0..2 {
                                    out.i32[i] = if op == 0x02 { a.i32[i * 2].wrapping_add(a.i32[i * 2 + 1]) } else { a.i32[i * 2].wrapping_sub(a.i32[i * 2 + 1]) };
                                    out.i32[i + 2] = if op == 0x02 { b.i32[i * 2].wrapping_add(b.i32[i * 2 + 1]) } else { b.i32[i * 2].wrapping_sub(b.i32[i * 2 + 1]) };
                                }
                                out
                            },
                            0x03 | 0x07 => {
                                // VPHADDSW / VPHSUBSW
                                for i in 0..4 {
                                    let f = |x: &[u8; 16]| if op == 0x03 { w_at(x, i * 2).saturating_add(w_at(x, i * 2 + 1)) } else { w_at(x, i * 2).saturating_sub(w_at(x, i * 2 + 1)) };
                                    ob[i * 2..i * 2 + 2].copy_from_slice(&f(&ab).to_le_bytes());
                                    ob[8 + i * 2..10 + i * 2].copy_from_slice(&f(&bb).to_le_bytes());
                                }
                                bytes_to_reg128(ob)
                            },
                            0x04 => {
                                for i in 0..8 {
                                    let p0 = (ab[i * 2] as i32) * ((bb[i * 2] as i8) as i32);
                                    let p1 = (ab[i * 2 + 1] as i32) * ((bb[i * 2 + 1] as i8) as i32);
                                    let sat = (p0 + p1).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                                    ob[i * 2..i * 2 + 2].copy_from_slice(&sat.to_le_bytes());
                                }
                                bytes_to_reg128(ob)
                            },
                            0x08 => {
                                for i in 0..16 {
                                    let dv = ab[i] as i8;
                                    let sv = bb[i] as i8;
                                    ob[i] = (if sv < 0 { dv.wrapping_neg() } else if sv == 0 { 0 } else { dv }) as u8;
                                }
                                bytes_to_reg128(ob)
                            },
                            0x09 | 0x0B => {
                                for i in 0..8 {
                                    let dw = w_at(&ab, i);
                                    let sw = w_at(&bb, i);
                                    let rw = if op == 0x0B {
                                        ((((dw as i32) * (sw as i32)) + 0x4000) >> 15) as i16
                                    }
                                    else if sw < 0 { dw.wrapping_neg() } else if sw == 0 { 0 } else { dw };
                                    ob[i * 2..i * 2 + 2].copy_from_slice(&rw.to_le_bytes());
                                }
                                bytes_to_reg128(ob)
                            },
                            _ => reg128 {
                                i32: [
                                    if b.i32[0] < 0 { a.i32[0].wrapping_neg() } else if b.i32[0] == 0 { 0 } else { a.i32[0] },
                                    if b.i32[1] < 0 { a.i32[1].wrapping_neg() } else if b.i32[1] == 0 { 0 } else { a.i32[1] },
                                    if b.i32[2] < 0 { a.i32[2].wrapping_neg() } else if b.i32[2] == 0 { 0 } else { a.i32[2] },
                                    if b.i32[3] < 0 { a.i32[3].wrapping_neg() } else if b.i32[3] == 0 { 0 } else { a.i32[3] },
                                ],
                            },
                        }
                    };
                    CPU64.reg_xmm[dst] = apply(CPU64.reg_xmm[vvvv], s_lo);
                    CPU64.reg_ymm_hi[dst] = if vex_l { apply(CPU64.reg_ymm_hi[vvvv], s_hi) } else { zero_hi };
                    Ok(true)
                },
                (2, 0x78 | 0x79 | 0x58 | 0x59) if vex_pp == 1 => {
                    // VPBROADCASTB (78), VPBROADCASTW (79), VPBROADCASTD (58), VPBROADCASTQ (59)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let lane = match op {
                        0x78 => {
                            let b = if (modrm >> 6) == 3 {
                                CPU64.reg_xmm[v_rex.extend_rm((modrm & 7) as u32) as usize].i32[0]
                                    as u8
                            }
                            else {
                                let addr =
                                    resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                                let p =
                                    translate_address_vaddr(addr, false, user, false, true, false)?;
                                memory::read8(p) as u8
                            };
                            let w = i32::from_le_bytes([b, b, b, b]);
                            reg128 { i32: [w, w, w, w] }
                        },
                        0x79 => {
                            let w = if (modrm >> 6) == 3 {
                                CPU64.reg_xmm[v_rex.extend_rm((modrm & 7) as u32) as usize].i32[0]
                                    as u16
                            }
                            else {
                                let addr =
                                    resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                                read_u16_vaddr_with_user(addr, user)?
                            };
                            let d = ((w as u32) | ((w as u32) << 16)) as i32;
                            reg128 { i32: [d, d, d, d] }
                        },
                        0x58 => {
                            let d = if (modrm >> 6) == 3 {
                                CPU64.reg_xmm[v_rex.extend_rm((modrm & 7) as u32) as usize].i32[0]
                            }
                            else {
                                let addr =
                                    resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                                read_u32_vaddr_with_user(addr, user)? as i32
                            };
                            reg128 { i32: [d, d, d, d] }
                        },
                        _ => {
                            let q = if (modrm >> 6) == 3 {
                                let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                                (CPU64.reg_xmm[rm].i32[0] as u32 as u64)
                                    | ((CPU64.reg_xmm[rm].i32[1] as u32 as u64) << 32)
                            }
                            else {
                                let addr =
                                    resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                                read_u64_vaddr_with_user(addr, user)?
                            };
                            reg128 {
                                i32: [q as i32, (q >> 32) as i32, q as i32, (q >> 32) as i32],
                            }
                        },
                    };
                    CPU64.reg_xmm[dst] = lane;
                    CPU64.reg_ymm_hi[dst] = if vex_l { lane } else { zero_hi };
                    Ok(true)
                },
                (2, 0x96..=0x9F | 0xA6..=0xAF | 0xB6..=0xBF) if vex_pp == 1 => {
                    // FMA3: VFMADD/VFMSUB/VFNMADD/VFNMSUB 132/213/231 PS/PD/SS/SD
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let alternate = op & 0x0F < 8; // VFMADDSUB (6) y VFMSUBADD (7)
                    let is_scalar = (op & 1) != 0 && !alternate;
                    let (s_lo, s_hi) = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32) as usize;
                        (CPU64.reg_xmm[rm], CPU64.reg_ymm_hi[rm])
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        if is_scalar {
                            let lo = if vex_w {
                                let q = read_u64_vaddr_with_user(addr, user)?;
                                reg128 { i32: [q as i32, (q >> 32) as i32, 0, 0] }
                            }
                            else {
                                let d = read_u32_vaddr_with_user(addr, user)? as i32;
                                reg128 { i32: [d, 0, 0, 0] }
                            };
                            (lo, zero_hi)
                        }
                        else {
                            let lo = read_u128_vaddr(addr, user)?;
                            let hi = if vex_l {
                                read_u128_vaddr(addr.wrapping_add(16), user)?
                            }
                            else {
                                zero_hi
                            };
                            (lo, hi)
                        }
                    };
                    let order = (op >> 4) & 3; // 1=132, 2=213, 3=231
                    // 0=FMADD, 2=FMSUB, 4=FNMADD, 6=FNMSUB; en las alternadas depende de la posicion
                    let kind_at = |lane: usize| if alternate { if (lane & 1) as u8 == op & 1 { 2 } else { 0 } } else { op & 0x06 };
                    let pick3 = |d: f64, v: f64, m: f64, lane: usize| -> f64 {
                        let (a, b, c) = match order {
                            1 => (d, m, v), // 132
                            2 => (v, d, m), // 213
                            _ => (v, m, d), // 231
                        };
                        // Con un NaN de entrada el hardware propaga el primero, sin negarlo. Hay que
                        // elegirlo aqui: Wasm no define cual sale (V8 y JavaScriptCore difieren).
                        for n in [a, b, c] {
                            if n.is_nan() {
                                return f64::from_bits(n.to_bits() | 1 << 51);
                            }
                        }
                        let r = match kind_at(lane) {
                            0 => a.mul_add(b, c),
                            2 => a.mul_add(b, -c),
                            4 => (-a).mul_add(b, c),
                            _ => (-a).mul_add(b, -c),
                        };
                        if r.is_nan() { f64::from_bits(0xFFF8 << 48) } else { r }
                    };
                    let pick3_f32 = |d: f32, v: f32, m: f32, lane: usize| -> f32 {
                        let (a, b, c) = match order {
                            1 => (d, m, v),
                            2 => (v, d, m),
                            _ => (v, m, d),
                        };
                        for n in [a, b, c] {
                            if n.is_nan() {
                                return f32::from_bits(n.to_bits() | 1 << 22);
                            }
                        }
                        let r = match kind_at(lane) {
                            0 => a.mul_add(b, c),
                            2 => a.mul_add(b, -c),
                            4 => (-a).mul_add(b, c),
                            _ => (-a).mul_add(b, -c),
                        };
                        if r.is_nan() { f32::from_bits(0xFFC0_0000) } else { r }
                    };
                    let apply_lane = |d: reg128, v: reg128, m: reg128| -> reg128 {
                        if vex_w {
                            let mut out = reg128 { i32: [0; 4] };
                            for lane in 0..2 {
                                let df = f64::from_bits((d.i32[lane * 2] as u32 as u64) | ((d.i32[lane * 2 + 1] as u32 as u64) << 32));
                                let vf = f64::from_bits((v.i32[lane * 2] as u32 as u64) | ((v.i32[lane * 2 + 1] as u32 as u64) << 32));
                                let mf = f64::from_bits((m.i32[lane * 2] as u32 as u64) | ((m.i32[lane * 2 + 1] as u32 as u64) << 32));
                                let r = pick3(df, vf, mf, lane).to_bits();
                                out.i32[lane * 2] = r as i32;
                                out.i32[lane * 2 + 1] = (r >> 32) as i32;
                            }
                            out
                        }
                        else {
                            reg128 {
                                i32: [
                                    pick3_f32(f32::from_bits(d.i32[0] as u32), f32::from_bits(v.i32[0] as u32), f32::from_bits(m.i32[0] as u32), 0).to_bits() as i32,
                                    pick3_f32(f32::from_bits(d.i32[1] as u32), f32::from_bits(v.i32[1] as u32), f32::from_bits(m.i32[1] as u32), 1).to_bits() as i32,
                                    pick3_f32(f32::from_bits(d.i32[2] as u32), f32::from_bits(v.i32[2] as u32), f32::from_bits(m.i32[2] as u32), 2).to_bits() as i32,
                                    pick3_f32(f32::from_bits(d.i32[3] as u32), f32::from_bits(v.i32[3] as u32), f32::from_bits(m.i32[3] as u32), 3).to_bits() as i32,
                                ],
                            }
                        }
                    };
                    if is_scalar {
                        let d = CPU64.reg_xmm[dst];
                        let v = CPU64.reg_xmm[vvvv];
                        let mut out = d;
                        if vex_w {
                            let df = f64::from_bits((d.i32[0] as u32 as u64) | ((d.i32[1] as u32 as u64) << 32));
                            let vf = f64::from_bits((v.i32[0] as u32 as u64) | ((v.i32[1] as u32 as u64) << 32));
                            let mf = f64::from_bits((s_lo.i32[0] as u32 as u64) | ((s_lo.i32[1] as u32 as u64) << 32));
                            let r = pick3(df, vf, mf, 0).to_bits();
                            out.i32[0] = r as i32;
                            out.i32[1] = (r >> 32) as i32;
                        }
                        else {
                            out.i32[0] = pick3_f32(f32::from_bits(d.i32[0] as u32), f32::from_bits(v.i32[0] as u32), f32::from_bits(s_lo.i32[0] as u32), 0).to_bits() as i32;
                        }
                        CPU64.reg_xmm[dst] = out;
                        CPU64.reg_ymm_hi[dst] = zero_hi;
                    }
                    else {
                        let d_lo = CPU64.reg_xmm[dst];
                        let d_hi = CPU64.reg_ymm_hi[dst];
                        CPU64.reg_xmm[dst] = apply_lane(d_lo, CPU64.reg_xmm[vvvv], s_lo);
                        CPU64.reg_ymm_hi[dst] = if vex_l {
                            apply_lane(d_hi, CPU64.reg_ymm_hi[vvvv], s_hi)
                        }
                        else {
                            zero_hi
                        };
                    }
                    Ok(true)
                },
                (2, 0xF5 | 0xF6 | 0xF7) if vex_pp != 0 && !vex_l => {
                    // BMI2: PEXT (F5 pp=2), PDEP (F5 pp=3), MULX (F6 pp=3), SHLX/SARX/SHRX (F7 pp=1/2/3)
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    let src = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32);
                        if vex_w { CPU64.read_reg64(rm) } else { CPU64.read_reg32(rm) as u64 }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        if vex_w { read_u64_vaddr_with_user(addr, user)? } else { read_u32_vaddr_with_user(addr, user)? as u64 }
                    };
                    match (op, vex_pp) {
                        (0xF5, 2) => {
                            // PEXT
                            let val = if vex_w { CPU64.read_reg64(vvvv as u32) } else { CPU64.read_reg32(vvvv as u32) as u64 };
                            let mut mask = src;
                            let mut res = 0u64;
                            let mut k = 0u32;
                            while mask != 0 {
                                let bit = mask.trailing_zeros();
                                if ((val >> bit) & 1) != 0 {
                                    res |= 1u64 << k;
                                }
                                k += 1;
                                mask &= mask - 1;
                            }
                            if vex_w { CPU64.write_reg64(dst, res); } else { CPU64.write_reg32(dst, res as u32); }
                            Ok(true)
                        },
                        (0xF5, 3) => {
                            // PDEP
                            let mut val = if vex_w { CPU64.read_reg64(vvvv as u32) } else { CPU64.read_reg32(vvvv as u32) as u64 };
                            let mut mask = src;
                            let mut res = 0u64;
                            while mask != 0 {
                                let bit = mask.trailing_zeros();
                                if (val & 1) != 0 {
                                    res |= 1u64 << bit;
                                }
                                val >>= 1;
                                mask &= mask - 1;
                            }
                            if vex_w { CPU64.write_reg64(dst, res); } else { CPU64.write_reg32(dst, res as u32); }
                            Ok(true)
                        },
                        (0xF6, 3) => {
                            // MULX
                            if vex_w {
                                let prod = (CPU64.read_reg64(2) as u128) * (src as u128);
                                CPU64.write_reg64(vvvv as u32, prod as u64);
                                CPU64.write_reg64(dst, (prod >> 64) as u64);
                            }
                            else {
                                let prod = (CPU64.read_reg32(2) as u64) * (src as u32 as u64);
                                CPU64.write_reg32(vvvv as u32, prod as u32);
                                CPU64.write_reg32(dst, (prod >> 32) as u32);
                            }
                            Ok(true)
                        },
                        (0xF7, 1..=3) => {
                            // SHLX (1), SARX (2), SHRX (3)
                            let cnt = (CPU64.read_reg64(vvvv as u32) as u32) & if vex_w { 63 } else { 31 };
                            if vex_w {
                                let r = match vex_pp {
                                    1 => src.wrapping_shl(cnt),
                                    2 => ((src as i64).wrapping_shr(cnt)) as u64,
                                    _ => src.wrapping_shr(cnt),
                                };
                                CPU64.write_reg64(dst, r);
                            }
                            else {
                                let s32 = src as u32;
                                let r = match vex_pp {
                                    1 => s32.wrapping_shl(cnt),
                                    2 => ((s32 as i32).wrapping_shr(cnt)) as u32,
                                    _ => s32.wrapping_shr(cnt),
                                };
                                CPU64.write_reg32(dst, r);
                            }
                            Ok(true)
                        },
                        _ => {
                            vex_unimplemented(saved_rip)
                        },
                    }
                },
                (2, 0xF5) if vex_pp == 0 && !vex_l => {
                    // BMI2: BZHI r32/64, r/m32/64, r32/64
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    let src = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32);
                        if vex_w { CPU64.read_reg64(rm) } else { CPU64.read_reg32(rm) as u64 }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        if vex_w { read_u64_vaddr_with_user(addr, user)? } else { read_u32_vaddr_with_user(addr, user)? as u64 }
                    };
                    let idx = (CPU64.read_reg64(vvvv as u32) & 0xFF) as u32;
                    let width = if vex_w { 64 } else { 32 };
                    let cf_val = idx >= width;
                    let res = if cf_val {
                        src
                    }
                    else if idx == 0 {
                        0
                    }
                    else {
                        src & ((1u64 << idx) - 1)
                    };
                    if vex_w { CPU64.write_reg64(dst, res); } else { CPU64.write_reg32(dst, res as u32); }
                    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    f &= !((1 << 0) | (1 << 6) | (1 << 7) | (1 << 11));
                    if cf_val { f |= 1 << 0; }
                    if res == 0 { f |= 1 << 6; }
                    let sign_bit = if vex_w { (res >> 63) & 1 } else { (res >> 31) & 1 };
                    if sign_bit != 0 { f |= 1 << 7; }
                    CPU64.rflags = f;
                    CPU64.lazy_flags.set_materialized(f);
                    Ok(true)
                },
                (3, 0xF0) if vex_pp == 3 && !vex_l => {
                    // BMI2: RORX r32/64, r/m32/64, imm8
                    let modrm = fetch_u8_rip()?;
                    let dst = v_rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    let src = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32);
                        if vex_w { CPU64.read_reg64(rm) } else { CPU64.read_reg32(rm) as u64 }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        if vex_w { read_u64_vaddr_with_user(addr, user)? } else { read_u32_vaddr_with_user(addr, user)? as u64 }
                    };
                    let imm = fetch_u8_rip()? as u32;
                    if vex_w {
                        CPU64.write_reg64(dst, src.rotate_right(imm & 63));
                    }
                    else {
                        CPU64.write_reg32(dst, (src as u32).rotate_right(imm & 31));
                    }
                    Ok(true)
                },
                (2, 0xF2 | 0xF3 | 0xF7) if vex_pp == 0 && !vex_l => {
                    // BMI1: ANDN (F2), BLSR/BLSMSK/BLSI (F3 /1 /2 /3), BEXTR (F7)
                    let modrm = fetch_u8_rip()?;
                    let subop = (modrm >> 3) & 7;
                    let user = *cpl == 3;
                    let src = if (modrm >> 6) == 3 {
                        let rm = v_rex.extend_rm((modrm & 7) as u32);
                        if vex_w { CPU64.read_reg64(rm) } else { CPU64.read_reg32(rm) as u64 }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, v_rex, addr_size_67, seg_override)?;
                        if vex_w { read_u64_vaddr_with_user(addr, user)? } else { read_u32_vaddr_with_user(addr, user)? as u64 }
                    };
                    let (dst, res, cf_val) = match op {
                        0xF2 => {
                            let d = v_rex.extend_reg(subop as u32);
                            let a = if vex_w { CPU64.read_reg64(vvvv as u32) } else { CPU64.read_reg32(vvvv as u32) as u64 };
                            let r = (!a) & src;
                            (d, if vex_w { r } else { r as u32 as u64 }, false)
                        },
                        0xF3 => {
                            let d = vvvv as u32;
                            let (r, c) = match subop {
                                1 => (src & src.wrapping_sub(1), src == 0),       // BLSR
                                2 => (src ^ src.wrapping_sub(1), src == 0),       // BLSMSK
                                3 => (src & src.wrapping_neg(), src != 0),        // BLSI
                                _ => {
                                    return vex_unimplemented(saved_rip);
                                },
                            };
                            (d, if vex_w { r } else { r as u32 as u64 }, c)
                        },
                        _ => {
                            // BEXTR (F7)
                            let d = v_rex.extend_reg(subop as u32);
                            let ctrl = if vex_w { CPU64.read_reg64(vvvv as u32) } else { CPU64.read_reg32(vvvv as u32) as u64 };
                            let start = (ctrl & 0xFF) as u32;
                            let len = ((ctrl >> 8) & 0xFF) as u32;
                            let width = if vex_w { 64 } else { 32 };
                            let shifted = if start >= width { 0 } else { src >> start };
                            let mask = if len >= width { u64::MAX } else if len == 0 { 0 } else { (1u64 << len) - 1 };
                            let r = shifted & mask;
                            (d, if vex_w { r } else { r as u32 as u64 }, false)
                        },
                    };
                    if vex_w { CPU64.write_reg64(dst, res); } else { CPU64.write_reg32(dst, res as u32); }
                    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    f &= !((1 << 0) | (1 << 6) | (1 << 7) | (1 << 11));
                    if cf_val { f |= 1 << 0; }
                    if res == 0 { f |= 1 << 6; }
                    let sign_bit = if vex_w { (res >> 63) & 1 } else { (res >> 31) & 1 };
                    if sign_bit != 0 { f |= 1 << 7; }
                    CPU64.rflags = f;
                    CPU64.lazy_flags.set_materialized(f);
                    Ok(true)
                },
                _ => {
                    vex_unimplemented(saved_rip)
                },
            }
        },
        0xC6 => {
            // MOV r/m8, imm8 (or XABORT imm8 when modrm == 0xF8)
            let modrm = fetch_u8_rip()?;
            if modrm == 0xF8 && !rex.present && !op_size_66 {
                let _ = fetch_u8_rip()?;
                return Ok(true);
            }
            if ((modrm >> 3) & 7) != 0 {
                crate::cpu::cpu::trigger_ud();
                return Ok(true);
            }
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let imm = fetch_u8_rip()?;
                CPU64.write_reg8(rm, rex.present, imm);
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let imm = fetch_u8_rip()?;
                let phys = translate_address_vaddr(addr, true, *cpl == 3, false, true, false)?;
                memory::write8(phys, imm as i32);
            }
            Ok(true)
        },
        0x9B => {
            // FWAIT / WAIT (no-op when FPU exceptions/TS not pending)
            Ok(true)
        },
        0xD8..=0xDF => {
            // x87 FPU: handle 64-bit memory operands natively; reg-reg ops fall back cleanly
            let modrm = fetch_u8_rip()?;
            if (modrm >> 6) == 3 {
                CPU64.rip = saved_rip;
                return Ok(false);
            }
            let subop = (modrm >> 3) & 7;
            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
            let user = *cpl == 3;
            match (opcode, subop) {
                (0xD8 | 0xDC | 0xDA | 0xDE, 0..=7) => {
                    // FADD(0) FMUL(1) FCOM(2) FCOMP(3) FSUB(4) FSUBR(5) FDIV(6) FDIVR(7) con
                    // operando m32fp (D8), m64fp (DC), m32int (DA) o m16int (DE). Se usan las
                    // rutinas softfloat de fpu.rs (precision de 80 bits real).
                    use crate::softfloat::F80;
                    let operand: F80 = match opcode {
                        0xD8 => crate::cpu::fpu::f32_to_f80(read_u32_vaddr_with_user(addr, user)? as i32),
                        0xDC => F80::of_f64(read_u64_vaddr_with_user(addr, user)?),
                        0xDA => F80::of_i32(read_u32_vaddr_with_user(addr, user)? as i32),
                        _ => F80::of_i32(read_u16_vaddr_with_user(addr, user)? as i16 as i32),
                    };
                    match subop {
                        0 => crate::cpu::fpu::fpu_fadd(0, operand),
                        1 => crate::cpu::fpu::fpu_fmul(0, operand),
                        2 => crate::cpu::fpu::fpu_fcom(operand),
                        3 => crate::cpu::fpu::fpu_fcomp(operand),
                        4 => crate::cpu::fpu::fpu_fsub(0, operand),
                        5 => crate::cpu::fpu::fpu_fsubr(0, operand),
                        6 => crate::cpu::fpu::fpu_fdiv(0, operand),
                        _ => crate::cpu::fpu::fpu_fdivr(0, operand),
                    }
                    Ok(true)
                },
                (0xDB, 5) => {
                    // FLD m80fp
                    let sig = read_u64_vaddr_with_user(addr, user)?;
                    let exp = read_u16_vaddr_with_user(addr.wrapping_add(8), user)?;
                    crate::cpu::fpu::fpu_push(crate::softfloat::F80 { sign_exponent: exp, mantissa: sig });
                    Ok(true)
                },
                (0xDB, 7) => {
                    // FSTP m80fp
                    let st0 = crate::cpu::fpu::fpu_get_st0();
                    write_u64_vaddr_with_user(addr, st0.mantissa, user)?;
                    write_u16_vaddr_with_user(addr.wrapping_add(8), st0.sign_exponent, user)?;
                    crate::cpu::fpu::fpu_pop();
                    Ok(true)
                },
                (0xD9, 0) => {
                    // FLD m32fp
                    let v = read_u32_vaddr_with_user(addr, user)? as i32;
                    crate::cpu::fpu::fpu_push(crate::cpu::fpu::f32_to_f80(v));
                    Ok(true)
                },
                (0xD9, 2 | 3) => {
                    // FST/FSTP m32fp
                    let v = crate::cpu::fpu::f80_to_f32(crate::cpu::fpu::fpu_get_st0()) as u32;
                    write_u32_vaddr_with_user(addr, v, user)?;
                    if subop == 3 {
                        crate::cpu::fpu::fpu_pop();
                    }
                    Ok(true)
                },
                (0xD9, 5) => {
                    // FLDCW m16
                    let cw = read_u16_vaddr_with_user(addr, user)?;
                    *crate::cpu::global_pointers::fpu_control_word = cw;
                    Ok(true)
                },
                (0xD9, 7) => {
                    // FNSTCW m16
                    let cw = *crate::cpu::global_pointers::fpu_control_word as u16;
                    write_u16_vaddr_with_user(addr, cw, user)?;
                    Ok(true)
                },
                (0xDD, 0) => {
                    // FLD m64fp
                    let v = read_u64_vaddr_with_user(addr, user)?;
                    crate::cpu::fpu::fpu_push(crate::cpu::fpu::f64_to_f80(v));
                    Ok(true)
                },
                (0xDD, 2 | 3) => {
                    // FST/FSTP m64fp
                    let v = crate::cpu::fpu::f80_to_f64(crate::cpu::fpu::fpu_get_st0());
                    write_u64_vaddr_with_user(addr, v, user)?;
                    if subop == 3 {
                        crate::cpu::fpu::fpu_pop();
                    }
                    Ok(true)
                },
                (0xDD, 7) => {
                    // FNSTSW m16
                    let sw = crate::cpu::fpu::fpu_load_status_word();
                    write_u16_vaddr_with_user(addr, sw, user)?;
                    Ok(true)
                },
                (0xDB, 0) => {
                    // FILD m32int
                    let v = read_u32_vaddr_with_user(addr, user)? as i32;
                    crate::cpu::fpu::fpu_push(crate::cpu::fpu::i32_to_f80(v));
                    Ok(true)
                },
                (0xDB, 1..=3) => {
                    // FISTTP/FIST/FISTP m32int
                    let st0 = crate::cpu::fpu::fpu_get_st0();
                    let v = if subop == 1 {
                        crate::cpu::fpu::fpu_truncate_to_i32(st0)
                    }
                    else {
                        crate::cpu::fpu::fpu_convert_to_i32(st0)
                    };
                    write_u32_vaddr_with_user(addr, v as u32, user)?;
                    if subop != 2 {
                        crate::cpu::fpu::fpu_pop();
                    }
                    Ok(true)
                },
                (0xDF, 0) => {
                    // FILD m16int
                    let v = (read_u16_vaddr_with_user(addr, user)? as i16) as i32;
                    crate::cpu::fpu::fpu_push(crate::cpu::fpu::i32_to_f80(v));
                    Ok(true)
                },
                (0xDF, 1..=3) => {
                    // FISTTP/FIST/FISTP m16int
                    let st0 = crate::cpu::fpu::fpu_get_st0();
                    let v = if subop == 1 {
                        crate::cpu::fpu::fpu_truncate_to_i16(st0)
                    }
                    else {
                        crate::cpu::fpu::fpu_convert_to_i16(st0)
                    };
                    write_u16_vaddr_with_user(addr, v as u16, user)?;
                    if subop != 2 {
                        crate::cpu::fpu::fpu_pop();
                    }
                    Ok(true)
                },
                (0xDF, 5) => {
                    // FILD m64int
                    let v = read_u64_vaddr_with_user(addr, user)? as i64;
                    crate::cpu::fpu::fpu_push(crate::cpu::fpu::i64_to_f80(v));
                    Ok(true)
                },
                (0xDF, 7) => {
                    // FISTP m64int
                    let v = crate::cpu::fpu::fpu_convert_to_i64(crate::cpu::fpu::fpu_get_st0());
                    write_u64_vaddr_with_user(addr, v as u64, user)?;
                    crate::cpu::fpu::fpu_pop();
                    Ok(true)
                },
                (0xD9, 4) | (0xDD, 4) => {
                    // FLDENV (D9 /4) / FRSTOR (DD /4): entorno de 28 bytes (formato de 32 bits)
                    // y, con FRSTOR, los 8 registros de 80 bits a continuacion.
                    use crate::cpu::global_pointers::{fpu_dp, fpu_dp_selector, fpu_ip, fpu_ip_selector, fpu_opcode, fpu_st, fpu_stack_ptr};
                    if opcode == 0xDD {
                        read_u64_vaddr_with_user(addr.wrapping_add(100), user)?; // comprobar antes de cambiar nada
                    }
                    crate::cpu::fpu::set_control_word(read_u16_vaddr_with_user(addr, user)?);
                    crate::cpu::fpu::fpu_set_status_word(read_u16_vaddr_with_user(addr.wrapping_add(4), user)?);
                    crate::cpu::fpu::fpu_set_tag_word(read_u16_vaddr_with_user(addr.wrapping_add(8), user)? as i32);
                    *fpu_ip = read_u32_vaddr_with_user(addr.wrapping_add(12), user)? as i32;
                    *fpu_ip_selector = read_u16_vaddr_with_user(addr.wrapping_add(16), user)? as i32;
                    *fpu_opcode = read_u16_vaddr_with_user(addr.wrapping_add(18), user)? as i32;
                    *fpu_dp = read_u32_vaddr_with_user(addr.wrapping_add(20), user)? as i32;
                    *fpu_dp_selector = read_u16_vaddr_with_user(addr.wrapping_add(24), user)? as i32;
                    if opcode == 0xDD {
                        for i in 0..8u64 {
                            let a = addr.wrapping_add(28 + 10 * i);
                            let m = read_u64_vaddr_with_user(a, user)?;
                            let e = read_u16_vaddr_with_user(a.wrapping_add(8), user)?;
                            let idx = (*fpu_stack_ptr as u64 + i) & 7;
                            *fpu_st.offset(idx as isize) = crate::softfloat::F80 { sign_exponent: e, mantissa: m };
                        }
                    }
                    Ok(true)
                },
                (0xD9, 6) | (0xDD, 6) => {
                    // FNSTENV (D9 /6) / FNSAVE (DD /6)
                    use crate::cpu::global_pointers::{fpu_control_word, fpu_dp, fpu_dp_selector, fpu_ip, fpu_ip_selector, fpu_opcode, fpu_st, fpu_stack_ptr};
                    let last = if opcode == 0xDD { 107 } else { 27 };
                    translate_address_vaddr(addr, true, user, false, true, false)?;
                    translate_address_vaddr(addr.wrapping_add(last), true, user, false, true, false)?;
                    let hi = 0xFFFF_0000u32;
                    write_u32_vaddr_with_user(addr, hi | *fpu_control_word as u32, user)?;
                    write_u32_vaddr_with_user(addr.wrapping_add(4), hi | crate::cpu::fpu::fpu_load_status_word() as u32, user)?;
                    write_u32_vaddr_with_user(addr.wrapping_add(8), hi | crate::cpu::fpu::fpu_load_tag_word() as u32 & 0xFFFF, user)?;
                    write_u32_vaddr_with_user(addr.wrapping_add(12), *fpu_ip as u32, user)?;
                    write_u16_vaddr_with_user(addr.wrapping_add(16), *fpu_ip_selector as u16, user)?;
                    write_u16_vaddr_with_user(addr.wrapping_add(18), *fpu_opcode as u16, user)?;
                    write_u32_vaddr_with_user(addr.wrapping_add(20), *fpu_dp as u32, user)?;
                    write_u32_vaddr_with_user(addr.wrapping_add(24), hi | *fpu_dp_selector as u32 & 0xFFFF, user)?;
                    if opcode == 0xDD {
                        for i in 0..8u64 {
                            let idx = (*fpu_stack_ptr as u64 + i) & 7;
                            let f = *fpu_st.offset(idx as isize);
                            let a = addr.wrapping_add(28 + 10 * i);
                            write_u64_vaddr_with_user(a, f.mantissa, user)?;
                            write_u16_vaddr_with_user(a.wrapping_add(8), f.sign_exponent, user)?;
                        }
                        crate::cpu::fpu::fpu_finit();
                    }
                    else {
                        // Tras FNSTENV se enmascaran todas las excepciones x87
                        crate::cpu::fpu::set_control_word(*fpu_control_word | 0x3F);
                    }
                    Ok(true)
                },
                (0xDD, 1) => {
                    // FISTTP m64int (SSE3): conversion con truncamiento
                    let v = crate::cpu::fpu::fpu_truncate_to_i64(crate::cpu::fpu::fpu_get_st0());
                    write_u64_vaddr_with_user(addr, v as u64, user)?;
                    crate::cpu::fpu::fpu_pop();
                    Ok(true)
                },
                _ => {
                    CPU64.rip = saved_rip;
                    Ok(false)
                },
            }
        },
        0xC0 | 0xD0 | 0xD2 => {
            // 8-bit Shift/Rotate r/m8 by imm8 (C0), 1 (D0), or CL (D2)
            let modrm = fetch_u8_rip()?;
            let subop = (modrm >> 3) & 7;
            let (val, phys_opt, rm_opt) = if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                (CPU64.read_reg8(rm, rex.present), None, Some(rm))
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let phys = translate_address_vaddr(addr, true, *cpl == 3, false, true, false)?;
                (memory::read8(phys) as u8, Some(phys), None)
            };
            let cnt = match opcode {
                0xC0 => (fetch_u8_rip()? as u32) & 31,
                0xD0 => 1,
                _ => (CPU64.read_reg8(RCX, false) as u32) & 31,
            };
            let res = if cnt == 0 {
                val
            }
            else {
                let c = cnt & 7;
                let (r8, lop) = match subop {
                    0 => {
                        let r = val.rotate_left(c);
                        let cf = (r & 1) as u64;
                        let of = (((r >> 7) as u64) ^ cf) & 1;
                        let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                        f = (f & !((1 << 0) | (1 << 11))) | cf | (of << 11);
                        CPU64.rflags = f;
                        CPU64.lazy_flags.set_materialized(f);
                        (r, LazyFlagOp::None)
                    },
                    1 => {
                        let r = val.rotate_right(c);
                        let cf = ((r >> 7) & 1) as u64;
                        let of = (((r >> 7) ^ (r >> 6)) & 1) as u64;
                        let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                        f = (f & !((1 << 0) | (1 << 11))) | cf | (of << 11);
                        CPU64.rflags = f;
                        CPU64.lazy_flags.set_materialized(f);
                        (r, LazyFlagOp::None)
                    },
                    4 | 6 => (if cnt >= 8 { 0 } else { val << cnt }, LazyFlagOp::Shl),
                    5 => (if cnt >= 8 { 0 } else { val >> cnt }, LazyFlagOp::Shr),
                    7 => (
                        if cnt >= 8 {
                            ((val as i8) >> 7) as u8
                        }
                        else {
                            ((val as i8) >> cnt) as u8
                        },
                        LazyFlagOp::Sar,
                    ),
                    _ => (val, LazyFlagOp::None),
                };
                if lop != LazyFlagOp::None {
                    CPU64
                        .lazy_flags
                        .record(lop, FlagOpSize::Size8, val as u64, cnt as u64, r8 as u64);
                }
                r8
            };
            if let Some(rm) = rm_opt {
                CPU64.write_reg8(rm, rex.present, res);
            }
            else if let Some(phys) = phys_opt {
                memory::write8(phys, res as i32);
            }
            Ok(true)
        },
        0xF6 => {
            // 8-bit Group 3: TEST(0/1), NOT(2), NEG(3), MUL(4), IMUL(5), DIV(6), IDIV(7)
            let modrm = fetch_u8_rip()?;
            let subop = (modrm >> 3) & 7;
            let write_back = subop == 2 || subop == 3;
            let (val, phys_opt, rm_opt) = if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                (CPU64.read_reg8(rm, rex.present), None, Some(rm))
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let phys =
                    translate_address_vaddr(addr, write_back, *cpl == 3, false, true, false)?;
                (memory::read8(phys) as u8, Some(phys), None)
            };
            match subop {
                0 | 1 => {
                    let imm = fetch_u8_rip()? as u64;
                    let a = val as u64;
                    CPU64
                        .lazy_flags
                        .record(LazyFlagOp::Logic, FlagOpSize::Size8, a, imm, a & imm);
                },
                2 => {
                    let res = !val;
                    if let Some(rm) = rm_opt {
                        CPU64.write_reg8(rm, rex.present, res);
                    }
                    else if let Some(phys) = phys_opt {
                        memory::write8(phys, res as i32);
                    }
                },
                3 => {
                    let a = val as u64;
                    let res = 0u8.wrapping_sub(val);
                    CPU64.lazy_flags.record(
                        LazyFlagOp::Sub,
                        FlagOpSize::Size8,
                        0,
                        a,
                        res as u64,
                    );
                    if let Some(rm) = rm_opt {
                        CPU64.write_reg8(rm, rex.present, res);
                    }
                    else if let Some(phys) = phys_opt {
                        memory::write8(phys, res as i32);
                    }
                },
                4 => {
                    let prod = (CPU64.read_reg8(RAX, false) as u16) * (val as u16);
                    CPU64.write_reg16(RAX, prod);
                    set_mul_flags((prod >> 8) != 0);
                },
                5 => {
                    let prod = (CPU64.read_reg8(RAX, false) as i8 as i16) * (val as i8 as i16);
                    CPU64.write_reg16(RAX, prod as u16);
                    set_mul_flags(prod != (prod as i8) as i16);
                },
                6 => {
                    let ax = CPU64.read_reg16(RAX);
                    let d = val as u16;
                    if d == 0 || (ax / d) > u8::MAX as u16 {
                        crate::cpu::cpu::trigger_de();
                    }
                    else {
                        let q = (ax / d) as u8;
                        let r = (ax % d) as u8;
                        CPU64.write_reg16(RAX, (q as u16) | ((r as u16) << 8));
                    }
                },
                _ => {
                    let ax = CPU64.read_reg16(RAX) as i16;
                    let d = val as i8 as i16;
                    if d == 0 || (ax == i16::MIN && d == -1) {
                        crate::cpu::cpu::trigger_de();
                    }
                    else {
                        let q = ax / d;
                        let r = ax % d;
                        if q < i8::MIN as i16 || q > i8::MAX as i16 {
                            crate::cpu::cpu::trigger_de();
                        }
                        else {
                            CPU64.write_reg16(RAX, ((q as u8) as u16) | (((r as u8) as u16) << 8));
                        }
                    }
                },
            }
            Ok(true)
        },
        0xFE => {
            // 8-bit INC (/0) / DEC (/1) r/m8
            let modrm = fetch_u8_rip()?;
            let subop = (modrm >> 3) & 7;
            if subop > 1 {
                crate::cpu::cpu::trigger_ud();
                return Ok(true);
            }
            let (val, phys_opt, rm_opt) = if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                (CPU64.read_reg8(rm, rex.present), None, Some(rm))
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let phys = translate_address_vaddr(addr, true, *cpl == 3, false, true, false)?;
                (memory::read8(phys) as u8, Some(phys), None)
            };
            let (res, lop) = if subop == 0 {
                (val.wrapping_add(1), LazyFlagOp::Inc)
            }
            else {
                (val.wrapping_sub(1), LazyFlagOp::Dec)
            };
            CPU64
                .lazy_flags
                .record(lop, FlagOpSize::Size8, val as u64, 1, res as u64);
            if let Some(rm) = rm_opt {
                CPU64.write_reg8(rm, rex.present, res);
            }
            else if let Some(phys) = phys_opt {
                memory::write8(phys, res as i32);
            }
            Ok(true)
        },
        0xC7 if !op_size_66 => {
            // MOV r/m64/32, imm32s (or XBEGIN rel32 when modrm == 0xF8)
            let modrm = fetch_u8_rip()?;
            if modrm == 0xF8 && !rex.present {
                let rel = (fetch_u32_rip()? as i32) as i64;
                CPU64.write_reg64(RAX, 0);
                CPU64.rip = CPU64.rip.wrapping_add(rel as u64);
                return Ok(true);
            }
            if ((modrm >> 3) & 7) != 0 {
                crate::cpu::cpu::trigger_ud();
                return Ok(true);
            }
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let imm = (fetch_u32_rip()? as i32) as i64 as u64;
                if rex.w {
                    CPU64.write_reg64(rm, imm);
                }
                else {
                    CPU64.write_reg32(rm, imm as u32);
                }
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let imm = (fetch_u32_rip()? as i32) as i64 as u64;
                let user = *cpl == 3;
                if rex.w {
                    write_u64_vaddr_with_user(addr, imm, user)?;
                }
                else {
                    write_u32_vaddr_with_user(addr, imm as u32, user)?;
                }
            }
            Ok(true)
        },
        0xC1 | 0xD1 | 0xD3 => {
            // Shift/Rotate r/m16/32/64 by imm8 (0xC1), 1 (0xD1), or CL (0xD3)
            let is_16 = op_size_66 && !rex.w;
            let modrm = fetch_u8_rip()?;
            let subop = (modrm >> 3) & 7;
            let shift_mask = if rex.w { 63 } else { 31 };
            let read_cnt = |op: u8| -> OrPageFault<u32> {
                match op {
                    0xC1 => Ok((fetch_u8_rip()? as u32) & shift_mask),
                    0xD1 => Ok(1),
                    _ => Ok((CPU64.read_reg8(RCX, false) as u32) & shift_mask),
                }
            };
            let do_shift = |val: u64, cnt: u32| -> u64 {
                if cnt == 0 {
                    return val;
                }
                let set_cf_of = |cf: u64, of: u64| {
                    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    f = (f & !((1 << 0) | (1 << 11))) | (cf & 1) | ((of & 1) << 11);
                    CPU64.rflags = f;
                    CPU64.lazy_flags.set_materialized(f);
                };
                if is_16 {
                    let v16 = val as u16;
                    let (r16, lop) = match subop {
                        0 => {
                            let c = cnt & 15;
                            let r = v16.rotate_left(c);
                            set_cf_of((r & 1) as u64, (((r >> 15) ^ (r & 1)) & 1) as u64);
                            (r, LazyFlagOp::None)
                        },
                        1 => {
                            let c = cnt & 15;
                            let r = v16.rotate_right(c);
                            set_cf_of(((r >> 15) & 1) as u64, (((r >> 15) ^ (r >> 14)) & 1) as u64);
                            (r, LazyFlagOp::None)
                        },
                        2 => {
                            let mut r = v16;
                            let mut cf = CPU64.lazy_flags.eval_cf() as u16;
                            for _ in 0..(cnt % 17) {
                                let msb = (r >> 15) & 1;
                                r = (r << 1) | cf;
                                cf = msb;
                            }
                            set_cf_of(cf as u64, (((r >> 15) ^ cf) & 1) as u64);
                            (r, LazyFlagOp::None)
                        },
                        3 => {
                            let mut r = v16;
                            let mut cf = CPU64.lazy_flags.eval_cf() as u16;
                            for _ in 0..(cnt % 17) {
                                let lsb = r & 1;
                                r = (r >> 1) | (cf << 15);
                                cf = lsb;
                            }
                            set_cf_of(cf as u64, (((r >> 15) ^ (r >> 14)) & 1) as u64);
                            (r, LazyFlagOp::None)
                        },
                        4 | 6 => (if cnt >= 16 { 0 } else { v16 << cnt }, LazyFlagOp::Shl),
                        5 => (if cnt >= 16 { 0 } else { v16 >> cnt }, LazyFlagOp::Shr),
                        7 => (
                            if cnt >= 16 {
                                ((v16 as i16) >> 15) as u16
                            }
                            else {
                                ((v16 as i16) >> cnt) as u16
                            },
                            LazyFlagOp::Sar,
                        ),
                        _ => (v16, LazyFlagOp::None),
                    };
                    if lop != LazyFlagOp::None {
                        CPU64
                            .lazy_flags
                            .record(lop, FlagOpSize::Size16, v16 as u64, cnt as u64, r16 as u64);
                    }
                    return r16 as u64;
                }
                let size = if rex.w { FlagOpSize::Size64 } else { FlagOpSize::Size32 };
                let (res, lazy_op) = if rex.w {
                    match subop {
                        0 => {
                            let r = val.rotate_left(cnt);
                            let cf = r & 1;
                            set_cf_of(cf, ((r >> 63) ^ cf) & 1);
                            (r, LazyFlagOp::None)
                        },
                        1 => {
                            let r = val.rotate_right(cnt);
                            set_cf_of((r >> 63) & 1, ((r >> 63) ^ (r >> 62)) & 1);
                            (r, LazyFlagOp::None)
                        },
                        2 => {
                            let mut r = val;
                            let mut cf = CPU64.lazy_flags.eval_cf() as u64;
                            for _ in 0..cnt {
                                let msb = (r >> 63) & 1;
                                r = (r << 1) | cf;
                                cf = msb;
                            }
                            set_cf_of(cf, ((r >> 63) ^ cf) & 1);
                            (r, LazyFlagOp::None)
                        },
                        3 => {
                            let mut r = val;
                            let mut cf = CPU64.lazy_flags.eval_cf() as u64;
                            for _ in 0..cnt {
                                let lsb = r & 1;
                                r = (r >> 1) | (cf << 63);
                                cf = lsb;
                            }
                            set_cf_of(cf, ((r >> 63) ^ (r >> 62)) & 1);
                            (r, LazyFlagOp::None)
                        },
                        4 | 6 => (val.wrapping_shl(cnt), LazyFlagOp::Shl),
                        5 => (val.wrapping_shr(cnt), LazyFlagOp::Shr),
                        7 => (((val as i64).wrapping_shr(cnt)) as u64, LazyFlagOp::Sar),
                        _ => (val, LazyFlagOp::None),
                    }
                }
                else {
                    let v32 = val as u32;
                    let (r32, lop) = match subop {
                        0 => {
                            let r = v32.rotate_left(cnt);
                            let cf = (r & 1) as u64;
                            set_cf_of(cf, (((r >> 31) as u64) ^ cf) & 1);
                            (r, LazyFlagOp::None)
                        },
                        1 => {
                            let r = v32.rotate_right(cnt);
                            set_cf_of(((r >> 31) & 1) as u64, (((r >> 31) ^ (r >> 30)) & 1) as u64);
                            (r, LazyFlagOp::None)
                        },
                        2 => {
                            let mut r = v32;
                            let mut cf = CPU64.lazy_flags.eval_cf() as u32;
                            for _ in 0..cnt {
                                let msb = (r >> 31) & 1;
                                r = (r << 1) | cf;
                                cf = msb;
                            }
                            set_cf_of(cf as u64, (((r >> 31) ^ cf) & 1) as u64);
                            (r, LazyFlagOp::None)
                        },
                        3 => {
                            let mut r = v32;
                            let mut cf = CPU64.lazy_flags.eval_cf() as u32;
                            for _ in 0..cnt {
                                let lsb = r & 1;
                                r = (r >> 1) | (cf << 31);
                                cf = lsb;
                            }
                            set_cf_of(cf as u64, (((r >> 31) ^ (r >> 30)) & 1) as u64);
                            (r, LazyFlagOp::None)
                        },
                        4 | 6 => (v32.wrapping_shl(cnt), LazyFlagOp::Shl),
                        5 => (v32.wrapping_shr(cnt), LazyFlagOp::Shr),
                        7 => (((v32 as i32).wrapping_shr(cnt)) as u32, LazyFlagOp::Sar),
                        _ => (v32, LazyFlagOp::None),
                    };
                    (r32 as u64, lop)
                };
                if lazy_op != LazyFlagOp::None {
                    CPU64.lazy_flags.record(lazy_op, size, val, cnt as u64, res);
                }
                res
            };
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let cnt = read_cnt(opcode)?;
                let val = if rex.w {
                    CPU64.read_reg64(rm)
                }
                else if is_16 {
                    CPU64.read_reg16(rm) as u64
                }
                else {
                    CPU64.read_reg32(rm) as u64
                };
                let res = do_shift(val, cnt);
                if rex.w {
                    CPU64.write_reg64(rm, res);
                }
                else if is_16 {
                    CPU64.write_reg16(rm, res as u16);
                }
                else {
                    CPU64.write_reg32(rm, res as u32);
                }
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let cnt = read_cnt(opcode)?;
                let user = *cpl == 3;
                let val = if rex.w {
                    read_u64_vaddr_with_user(addr, user)?
                }
                else if is_16 {
                    read_u16_vaddr_with_user(addr, user)? as u64
                }
                else {
                    read_u32_vaddr_with_user(addr, user)? as u64
                };
                let res = do_shift(val, cnt);
                if rex.w {
                    write_u64_vaddr_with_user(addr, res, user)?;
                }
                else if is_16 {
                    write_u16_vaddr_with_user(addr, res as u16, user)?;
                }
                else {
                    write_u32_vaddr_with_user(addr, res as u32, user)?;
                }
            }
            Ok(true)
        },
        0xF7 if !op_size_66 => {
            // Group 3: TEST(0/1), NOT(2), NEG(3), MUL(4), IMUL(5), DIV(6), IDIV(7)
            let modrm = fetch_u8_rip()?;
            let subop = (modrm >> 3) & 7;
            let user = *cpl == 3;
            let (val, addr_opt, rm_opt) = if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let v = if rex.w {
                    CPU64.read_reg64(rm)
                }
                else {
                    CPU64.read_reg32(rm) as u64
                };
                (v, None, Some(rm))
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let v = if rex.w {
                    read_u64_vaddr_with_user(addr, user)?
                }
                else {
                    read_u32_vaddr_with_user(addr, user)? as u64
                };
                (v, Some(addr), None)
            };
            match subop {
                0 | 1 => {
                    let imm = (fetch_u32_rip()? as i32) as i64 as u64;
                    alu_op_val(4, val, imm, rex.w); // TEST (AND without store)
                },
                2 => {
                    let res = if rex.w { !val } else { (!val as u32) as u64 };
                    if let Some(rm) = rm_opt {
                        if rex.w {
                            CPU64.write_reg64(rm, res);
                        }
                        else {
                            CPU64.write_reg32(rm, res as u32);
                        }
                    }
                    else if let Some(addr) = addr_opt {
                        if rex.w {
                            write_u64_vaddr_with_user(addr, res, user)?;
                        }
                        else {
                            write_u32_vaddr_with_user(addr, res as u32, user)?;
                        }
                    }
                },
                3 => {
                    let (res, _) = alu_op_val(5, 0, val, rex.w); // NEG
                    if let Some(rm) = rm_opt {
                        if rex.w {
                            CPU64.write_reg64(rm, res);
                        }
                        else {
                            CPU64.write_reg32(rm, res as u32);
                        }
                    }
                    else if let Some(addr) = addr_opt {
                        if rex.w {
                            write_u64_vaddr_with_user(addr, res, user)?;
                        }
                        else {
                            write_u32_vaddr_with_user(addr, res as u32, user)?;
                        }
                    }
                },
                4 => {
                    if rex.w {
                        let (lo, hi) = mul64_128(CPU64.read_reg64(RAX), val);
                        CPU64.write_reg64(RAX, lo);
                        CPU64.write_reg64(RDX, hi);
                        set_mul_flags(hi != 0);
                    }
                    else {
                        let prod = (CPU64.read_reg32(RAX) as u64) * (val as u32 as u64);
                        CPU64.write_reg32(RAX, prod as u32);
                        CPU64.write_reg32(RDX, (prod >> 32) as u32);
                        set_mul_flags((prod >> 32) != 0);
                    }
                },
                5 => {
                    if rex.w {
                        let full = (CPU64.read_reg64(RAX) as i64 as i128) * (val as i64 as i128);
                        CPU64.write_reg64(RAX, full as u64);
                        CPU64.write_reg64(RDX, (full >> 64) as u64);
                        set_mul_flags(full != (full as i64) as i128);
                    }
                    else {
                        let prod = (CPU64.read_reg32(RAX) as i32 as i64) * (val as i32 as i64);
                        CPU64.write_reg32(RAX, prod as u32);
                        CPU64.write_reg32(RDX, (prod >> 32) as u32);
                        set_mul_flags(prod != (prod as i32) as i64);
                    }
                },
                6 => {
                    if rex.w {
                        match div64_128(CPU64.read_reg64(RDX), CPU64.read_reg64(RAX), val) {
                            Some((q, r)) => {
                                CPU64.write_reg64(RAX, q);
                                CPU64.write_reg64(RDX, r);
                            },
                            None => crate::cpu::cpu::trigger_de(),
                        }
                    }
                    else {
                        let d = val as u32 as u64;
                        let dividend = ((CPU64.read_reg32(RDX) as u64) << 32)
                            | (CPU64.read_reg32(RAX) as u64);
                        if d == 0 || (dividend / d) > u32::MAX as u64 {
                            crate::cpu::cpu::trigger_de();
                        }
                        else {
                            CPU64.write_reg32(RAX, (dividend / d) as u32);
                            CPU64.write_reg32(RDX, (dividend % d) as u32);
                        }
                    }
                },
                7 => {
                    if rex.w {
                        match idiv64_128(CPU64.read_reg64(RDX), CPU64.read_reg64(RAX), val as i64)
                        {
                            Some((q, r)) => {
                                CPU64.write_reg64(RAX, q as u64);
                                CPU64.write_reg64(RDX, r as u64);
                            },
                            None => crate::cpu::cpu::trigger_de(),
                        }
                    }
                    else {
                        let d = val as i32 as i64;
                        let dividend = (((CPU64.read_reg32(RDX) as u64) << 32)
                            | (CPU64.read_reg32(RAX) as u64)) as i64;
                        if d == 0 || (dividend == i64::MIN && d == -1) {
                            crate::cpu::cpu::trigger_de();
                        }
                        else {
                            let q = dividend / d;
                            let r = dividend % d;
                            if q < i32::MIN as i64 || q > i32::MAX as i64 {
                                crate::cpu::cpu::trigger_de();
                            }
                            else {
                                CPU64.write_reg32(RAX, q as u32);
                                CPU64.write_reg32(RDX, r as u32);
                            }
                        }
                    }
                },
                _ => {
                    CPU64.rip = saved_rip;
                    return Ok(false);
                },
            }
            Ok(true)
        },
        0xFF if !op_size_66 || (op_size_66 && !rex.w) => {
            // Group 5: INC(0), DEC(1), CALL near(2), JMP near(4), PUSH(6)
            let is_16 = op_size_66 && !rex.w;
            let modrm = fetch_u8_rip()?;
            let subop = (modrm >> 3) & 7;
            if is_16 && subop == 6 {
                // PUSH r/m16
                let val = if modrm >> 6 == 3 {
                    CPU64.read_reg16(rex.extend_rm((modrm & 7) as u32))
                }
                else {
                    let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                    read_u16_vaddr_with_user(addr, *cpl == 3)?
                };
                push16_user(val)?;
                return Ok(true);
            }
            if is_16 && subop > 1 {
                CPU64.rip = saved_rip;
                return Ok(false);
            }
            if subop != 0 && subop != 1 && subop != 2 && subop != 4 && subop != 6 {
                CPU64.rip = saved_rip;
                return Ok(false);
            }
            let is_64 = rex.w || subop == 2 || subop == 4 || subop == 6;
            let user = *cpl == 3;
            let (val, addr_opt, rm_opt) = if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let v = if is_64 {
                    CPU64.read_reg64(rm)
                }
                else if is_16 {
                    CPU64.read_reg16(rm) as u64
                }
                else {
                    CPU64.read_reg32(rm) as u64
                };
                (v, None, Some(rm))
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let v = if is_64 {
                    read_u64_vaddr_with_user(addr, user)?
                }
                else if is_16 {
                    read_u16_vaddr_with_user(addr, user)? as u64
                }
                else {
                    read_u32_vaddr_with_user(addr, user)? as u64
                };
                (v, Some(addr), None)
            };
            match subop {
                0 | 1 => {
                    let size = if rex.w {
                        FlagOpSize::Size64
                    }
                    else if is_16 {
                        FlagOpSize::Size16
                    }
                    else {
                        FlagOpSize::Size32
                    };
                    let (res, lop) = if subop == 0 {
                        (val.wrapping_add(1), LazyFlagOp::Inc)
                    }
                    else {
                        (val.wrapping_sub(1), LazyFlagOp::Dec)
                    };
                    let masked = if rex.w {
                        res
                    }
                    else if is_16 {
                        res as u16 as u64
                    }
                    else {
                        res as u32 as u64
                    };
                    CPU64.lazy_flags.record(lop, size, val, 1, masked);
                    if let Some(rm) = rm_opt {
                        if rex.w {
                            CPU64.write_reg64(rm, masked);
                        }
                        else if is_16 {
                            CPU64.write_reg16(rm, masked as u16);
                        }
                        else {
                            CPU64.write_reg32(rm, masked as u32);
                        }
                    }
                    else if let Some(addr) = addr_opt {
                        if rex.w {
                            write_u64_vaddr_with_user(addr, masked, user)?;
                        }
                        else if is_16 {
                            write_u16_vaddr_with_user(addr, masked as u16, user)?;
                        }
                        else {
                            write_u32_vaddr_with_user(addr, masked as u32, user)?;
                        }
                    }
                },
                2 => {
                    let ret_rip = CPU64.rip;
                    push64_user(ret_rip)?;
                    CPU64.rip = val;
                },
                4 => CPU64.rip = val,
                6 => push64_user(val)?,
                _ => {},
            }
            Ok(true)
        },
        0x89 | 0x8B => {
            // MOV r/m, r (0x89) or MOV r, r/m (0x8B) for 16/32/64-bit
            let modrm = fetch_u8_rip()?;
            let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
            let is_load = opcode == 0x8B;
            let is_16 = op_size_66 && !rex.w;
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let (dst, src) = if is_load { (reg, rm) } else { (rm, reg) };
                if rex.w {
                    CPU64.write_reg64(dst, CPU64.read_reg64(src));
                }
                else if is_16 {
                    CPU64.write_reg16(dst, CPU64.read_reg16(src));
                }
                else {
                    CPU64.write_reg32(dst, CPU64.read_reg32(src));
                }
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let user = *cpl == 3;
                if is_load {
                    if rex.w {
                        CPU64.write_reg64(reg, read_u64_vaddr_with_user(addr, user)?);
                    }
                    else if is_16 {
                        CPU64.write_reg16(reg, read_u16_vaddr_with_user(addr, user)?);
                    }
                    else {
                        CPU64.write_reg32(reg, read_u32_vaddr_with_user(addr, user)?);
                    }
                }
                else if rex.w {
                    write_u64_vaddr_with_user(addr, CPU64.read_reg64(reg), user)?;
                }
                else if is_16 {
                    write_u16_vaddr_with_user(addr, CPU64.read_reg16(reg), user)?;
                }
                else {
                    write_u32_vaddr_with_user(addr, CPU64.read_reg32(reg), user)?;
                }
            }
            Ok(true)
        },
        0x8D => {
            // LEA r64/r32/r16, m (REX.W manda sobre 0x66: secuencia TLS "data16 lea rdi, x@tlsgd(%rip)")
            let modrm = fetch_u8_rip()?;
            if (modrm >> 6) == 3 {
                crate::cpu::cpu::trigger_ud();
                return Ok(true);
            }
            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, None)?;
            if rex.w {
                CPU64.write_reg64(dst, addr);
            }
            else if op_size_66 {
                CPU64.write_reg16(dst, addr as u16);
            }
            else {
                CPU64.write_reg32(dst, addr as u32);
            }
            Ok(true)
        },
        0x01 | 0x03 | 0x09 | 0x0B | 0x11 | 0x13 | 0x19 | 0x1B | 0x21 | 0x23 | 0x29 | 0x2B
        | 0x31 | 0x33 | 0x39 | 0x3B =>
        {
            // ALU16/32/64: ADD(0), OR(1), ADC(2), SBB(3), AND(4), SUB(5), XOR(6), CMP(7)
            let is_16 = op_size_66 && !rex.w;
            let alu_kind = (opcode >> 3) & 7;
            let dir_reg_dst = (opcode & 2) != 0;
            let modrm = fetch_u8_rip()?;
            let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let (dst, src) = if dir_reg_dst { (reg, rm) } else { (rm, reg) };
                if is_16 {
                    let a = CPU64.read_reg16(dst) as u64;
                    let b = CPU64.read_reg16(src) as u64;
                    let res = alu_op16(alu_kind, a, b);
                    if alu_kind != 7 {
                        CPU64.write_reg16(dst, res as u16);
                    }
                }
                else {
                    let a = if rex.w {
                        CPU64.read_reg64(dst)
                    }
                    else {
                        CPU64.read_reg32(dst) as u64
                    };
                    let b = if rex.w {
                        CPU64.read_reg64(src)
                    }
                    else {
                        CPU64.read_reg32(src) as u64
                    };
                    let (res, _) = alu_op_val(alu_kind, a, b, rex.w);
                    if alu_kind != 7 {
                        if rex.w {
                            CPU64.write_reg64(dst, res);
                        }
                        else {
                            CPU64.write_reg32(dst, res as u32);
                        }
                    }
                }
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let user = *cpl == 3;
                if is_16 {
                    let mem_val = read_u16_vaddr_with_user(addr, user)? as u64;
                    let reg_val = CPU64.read_reg16(reg) as u64;
                    let (a, b) = if dir_reg_dst {
                        (reg_val, mem_val)
                    }
                    else {
                        (mem_val, reg_val)
                    };
                    let res = alu_op16(alu_kind, a, b);
                    if alu_kind != 7 {
                        if dir_reg_dst {
                            CPU64.write_reg16(reg, res as u16);
                        }
                        else {
                            write_u16_vaddr_with_user(addr, res as u16, user)?;
                        }
                    }
                }
                else {
                    let mem_val = if rex.w {
                        read_u64_vaddr_with_user(addr, user)?
                    }
                    else {
                        read_u32_vaddr_with_user(addr, user)? as u64
                    };
                    let reg_val = if rex.w {
                        CPU64.read_reg64(reg)
                    }
                    else {
                        CPU64.read_reg32(reg) as u64
                    };
                    let (a, b) = if dir_reg_dst {
                        (reg_val, mem_val)
                    }
                    else {
                        (mem_val, reg_val)
                    };
                    let (res, _) = alu_op_val(alu_kind, a, b, rex.w);
                    if alu_kind != 7 {
                        if dir_reg_dst {
                            if rex.w {
                                CPU64.write_reg64(reg, res);
                            }
                            else {
                                CPU64.write_reg32(reg, res as u32);
                            }
                        }
                        else if rex.w {
                            write_u64_vaddr_with_user(addr, res, user)?;
                        }
                        else {
                            write_u32_vaddr_with_user(addr, res as u32, user)?;
                        }
                    }
                }
            }
            Ok(true)
        },
        0x68 => {
            // PUSH imm32s (64-bit push unless 0x66)
            if op_size_66 {
                let imm = fetch_u16_rip()? as i16 as u16;
                let new_rsp = CPU64.read_reg64(RSP).wrapping_sub(2);
                write_u16_vaddr_with_user(new_rsp, imm, *cpl == 3)?;
                CPU64.write_reg64(RSP, new_rsp);
            }
            else {
                let imm = (fetch_u32_rip()? as i32) as i64 as u64;
                push64_user(imm)?;
            }
            Ok(true)
        },
        0x6A => {
            // PUSH imm8s
            let imm = (fetch_u8_rip()? as i8) as i64;
            if op_size_66 {
                let new_rsp = CPU64.read_reg64(RSP).wrapping_sub(2);
                write_u16_vaddr_with_user(new_rsp, imm as u16, *cpl == 3)?;
                CPU64.write_reg64(RSP, new_rsp);
            }
            else {
                push64_user(imm as u64)?;
            }
            Ok(true)
        },
        0x8F if op_size_66 && !rex.w => {
            // POP r/m16
            let modrm = fetch_u8_rip()?;
            if modrm >> 3 & 7 != 0 {
                crate::cpu::cpu::trigger_ud();
                return Ok(true);
            }
            let old_rsp = CPU64.read_reg64(RSP);
            let val = pop16_user()?;
            if modrm >> 6 == 3 {
                CPU64.write_reg16(rex.extend_rm((modrm & 7) as u32), val);
            }
            else {
                // con base en RSP, la direccion cuenta ya con el nuevo valor
                let r = match resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override) {
                    Ok(addr) => write_u16_vaddr_with_user(addr, val, *cpl == 3),
                    Err(()) => Err(()),
                };
                if r.is_err() {
                    CPU64.write_reg64(RSP, old_rsp);
                    return Err(());
                }
            }
            Ok(true)
        },
        0x8F => {
            // POP r/m64 (/0)
            let modrm = fetch_u8_rip()?;
            if ((modrm >> 3) & 7) != 0 {
                crate::cpu::cpu::trigger_ud();
                return Ok(true);
            }
            let val = pop64_user()?;
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                CPU64.write_reg64(rm, val);
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                write_u64_vaddr_with_user(addr, val, *cpl == 3)?;
            }
            Ok(true)
        },
        0xC2 => {
            // RET imm16 (near64)
            let imm = fetch_u16_rip()? as u64;
            let target = pop64_user()?;
            if !is_canonical_addr(target) {
                trigger_gp(0);
            }
            else {
                let rsp = CPU64.read_reg64(RSP).wrapping_add(imm);
                CPU64.write_reg64(RSP, rsp);
                CPU64.rip = target;
            }
            Ok(true)
        },
        0xC3 => {
            // RET near64
            let target = pop64_user()?;
            if !is_canonical_addr(target) {
                trigger_gp(0);
            }
            else {
                CPU64.rip = target;
            }
            Ok(true)
        },
        0xC8 if !op_size_66 => {
            // ENTER imm16, imm8 (64-bit)
            let alloc = fetch_u16_rip()? as u64;
            let level = (fetch_u8_rip()? & 0x1F) as u64;
            push64_user(CPU64.read_reg64(RBP))?;
            let frame_temp = CPU64.read_reg64(RSP);
            if level > 0 {
                let mut rbp = CPU64.read_reg64(RBP);
                for _ in 1..level {
                    rbp = rbp.wrapping_sub(8);
                    let v = read_u64_vaddr_with_user(rbp, *cpl == 3)?;
                    push64_user(v)?;
                }
                push64_user(frame_temp)?;
            }
            CPU64.write_reg64(RBP, frame_temp);
            CPU64.write_reg64(RSP, frame_temp.wrapping_sub(alloc));
            Ok(true)
        },
        0xC9 if !op_size_66 => {
            // LEAVE (64-bit: RSP = RBP; RBP = pop64)
            let rbp = CPU64.read_reg64(RBP);
            let old_rbp = read_u64_vaddr_with_user(rbp, *cpl == 3)?;
            CPU64.write_reg64(RSP, rbp.wrapping_add(8));
            CPU64.write_reg64(RBP, old_rbp);
            Ok(true)
        },
        0xCF if rex.w => {
            // IRETQ
            iretq64()?;
            Ok(true)
        },
        0x87 if !op_size_66 => {
            // XCHG r64/32, r/m64/32
            let modrm = fetch_u8_rip()?;
            let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                if rex.w {
                    let a = CPU64.read_reg64(reg);
                    let b = CPU64.read_reg64(rm);
                    CPU64.write_reg64(reg, b);
                    CPU64.write_reg64(rm, a);
                }
                else {
                    let a = CPU64.read_reg32(reg);
                    let b = CPU64.read_reg32(rm);
                    CPU64.write_reg32(reg, b);
                    CPU64.write_reg32(rm, a);
                }
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let phys = translate_address_vaddr(addr, true, *cpl == 3, false, true, false)?;
                if rex.w {
                    let mem_val = memory::read64s(phys) as u64;
                    let reg_val = CPU64.read_reg64(reg);
                    mem64_write64(phys, reg_val);
                    CPU64.write_reg64(reg, mem_val);
                }
                else {
                    let mem_val = memory::read32s(phys) as u32;
                    let reg_val = CPU64.read_reg32(reg);
                    memory::write32(phys, reg_val as i32);
                    CPU64.write_reg32(reg, mem_val);
                }
            }
            Ok(true)
        },
        0xA0..=0xA3 => {
            // MOV AL/AX/EAX/RAX, [moffs64/32] (A0/A1) and MOV [moffs64/32], AL/AX/EAX/RAX (A2/A3)
            let mut addr = if addr_size_67 {
                fetch_u32_rip()? as u64
            }
            else {
                fetch_u64_rip()?
            };
            match seg_override {
                Some(s) if s == crate::regs::FS => addr = addr.wrapping_add(CPU64.fs_base),
                Some(s) if s == crate::regs::GS => addr = addr.wrapping_add(CPU64.gs_base),
                _ => {},
            }
            let user = *cpl == 3;
            let is_store = (opcode & 2) != 0;
            if (opcode & 1) == 0 {
                if is_store {
                    let phys = translate_address_vaddr(addr, true, user, false, true, false)?;
                    memory::write8(phys, CPU64.read_reg8(RAX, false) as i32);
                }
                else {
                    let phys = translate_address_vaddr(addr, false, user, false, true, false)?;
                    CPU64.write_reg8(RAX, false, memory::read8(phys) as u8);
                }
            }
            else if rex.w {
                if is_store {
                    write_u64_vaddr_with_user(addr, CPU64.read_reg64(RAX), user)?;
                }
                else {
                    CPU64.write_reg64(RAX, read_u64_vaddr_with_user(addr, user)?);
                }
            }
            else if op_size_66 {
                if is_store {
                    write_u16_vaddr_with_user(addr, CPU64.read_reg16(RAX), user)?;
                }
                else {
                    CPU64.write_reg16(RAX, read_u16_vaddr_with_user(addr, user)?);
                }
            }
            else if is_store {
                write_u32_vaddr_with_user(addr, CPU64.read_reg32(RAX), user)?;
            }
            else {
                CPU64.write_reg32(RAX, read_u32_vaddr_with_user(addr, user)?);
            }
            Ok(true)
        },
        0xCC => {
            // INT3
            let _ = call_interrupt_vector64(3, true, None);
            Ok(true)
        },
        0xCD => {
            // INT imm8
            let vec = fetch_u8_rip()? as i32;
            let _ = call_interrupt_vector64(vec, true, None);
            Ok(true)
        },
        0xA4 | 0xA5 | 0xAA | 0xAB => {
            // MOVSB (A4), MOVSW/D/Q (A5), STOSB (AA), STOSW/D/Q (AB)
            let is_byte = (opcode & 1) == 0;
            let is_stos = opcode >= 0xAA;
            let elem_size: u64 = if is_byte {
                1
            }
            else if rex.w {
                8
            }
            else if op_size_66 {
                2
            }
            else {
                4
            };
            let df_neg = (CPU64.rflags & (1 << 10)) != 0;
            let mut rdi = CPU64.read_reg64(crate::regs::RDI);
            let mut rsi = CPU64.read_reg64(crate::regs::RSI);
            let count = if rep_f3 { CPU64.read_reg64(RCX) } else { 1 };
            let rax_val = CPU64.read_reg64(RAX);
            let user = *cpl == 3;
            let mut done = 0u64;

            let commit_rep = |rdi_v: u64, rsi_v: u64, done_v: u64| {
                CPU64.write_reg64(crate::regs::RDI, rdi_v);
                if !is_stos {
                    CPU64.write_reg64(crate::regs::RSI, rsi_v);
                }
                if rep_f3 {
                    CPU64.write_reg64(RCX, count - done_v);
                }
            };

            while done < count {
                let rem = count - done;
                // Fast page-bulk path for forward REP in RAM
                if !df_neg && rem > 1 {
                    let dst_page_rem = (0x1000 - (rdi & 0xFFF)) / elem_size;
                    let src_page_rem = if is_stos {
                        dst_page_rem
                    }
                    else {
                        (0x1000 - (rsi & 0xFFF)) / elem_size
                    };
                    let chunk = rem.min(dst_page_rem).min(src_page_rem);
                    if chunk > 1 {
                        let p_dst = match translate_address_vaddr(rdi, true, user, false, true, false)
                        {
                            Ok(p) => p,
                            Err(()) => {
                                commit_rep(rdi, rsi, done);
                                return Err(());
                            },
                        };
                        if !memory::in_mapped_range(p_dst & !0xFFF) {
                            crate::jit::jit_dirty_page(crate::page::Page::page_of(p_dst));
                            memory::wlog(p_dst, (chunk * elem_size) as u32);
                            if is_stos {
                                let byte_len = (chunk * elem_size) as usize;
                                if elem_size == 1 {
                                    core::ptr::write_bytes(
                                        memory::mem8.add(p_dst as usize),
                                        rax_val as u8,
                                        byte_len,
                                    );
                                }
                                else if (elem_size == 4 && (rax_val as u32) == 0)
                                    || (elem_size == 8 && rax_val == 0)
                                {
                                    core::ptr::write_bytes(
                                        memory::mem8.add(p_dst as usize),
                                        0,
                                        byte_len,
                                    );
                                }
                                else if elem_size == 4 {
                                    let v = rax_val as i32;
                                    for i in 0..chunk {
                                        memory::write32(p_dst + (i as u32) * 4, v);
                                    }
                                }
                                else if elem_size == 2 {
                                    let v = rax_val as u16 as i32;
                                    for i in 0..chunk {
                                        memory::write16(p_dst + (i as u32) * 2, v);
                                    }
                                }
                                else {
                                    for i in 0..chunk {
                                        mem64_write64(
                                            p_dst + (i as u32) * 8,
                                            rax_val,
                                        );
                                    }
                                }
                                rdi = rdi.wrapping_add(chunk * elem_size);
                                done += chunk;
                                continue;
                            }
                            else {
                                let p_src = match translate_address_vaddr(
                                    rsi, false, user, false, true, false,
                                ) {
                                    Ok(p) => p,
                                    Err(()) => {
                                        commit_rep(rdi, rsi, done);
                                        return Err(());
                                    },
                                };
                                if !memory::in_mapped_range(p_src & !0xFFF) {
                                    let byte_len = (chunk * elem_size) as usize;
                                    core::ptr::copy(
                                        memory::mem8.add(p_src as usize),
                                        memory::mem8.add(p_dst as usize),
                                        byte_len,
                                    );
                                    rsi = rsi.wrapping_add(chunk * elem_size);
                                    rdi = rdi.wrapping_add(chunk * elem_size);
                                    done += chunk;
                                    continue;
                                }
                            }
                        }
                    }
                }

                // Single-element path (page-crossing safe & MMIO safe)
                let res_step: OrPageFault<()> = (|| {
                    if is_stos {
                        match elem_size {
                            1 => {
                                let p = translate_address_vaddr(rdi, true, user, false, true, false)?;
                                memory::write8(p, rax_val as u8 as i32);
                            },
                            2 => write_u16_vaddr_with_user(rdi, rax_val as u16, user)?,
                            4 => write_u32_vaddr_with_user(rdi, rax_val as u32, user)?,
                            _ => write_u64_vaddr_with_user(rdi, rax_val, user)?,
                        }
                    }
                    else {
                        match elem_size {
                            1 => {
                                let p_src =
                                    translate_address_vaddr(rsi, false, user, false, true, false)?;
                                let v = memory::read8(p_src);
                                let p_dst =
                                    translate_address_vaddr(rdi, true, user, false, true, false)?;
                                memory::write8(p_dst, v);
                            },
                            2 => {
                                let v = read_u16_vaddr_with_user(rsi, user)?;
                                write_u16_vaddr_with_user(rdi, v, user)?;
                            },
                            4 => {
                                let v = read_u32_vaddr_with_user(rsi, user)?;
                                write_u32_vaddr_with_user(rdi, v, user)?;
                            },
                            _ => {
                                let v = read_u64_vaddr_with_user(rsi, user)?;
                                write_u64_vaddr_with_user(rdi, v, user)?;
                            },
                        }
                        rsi = if df_neg {
                            rsi.wrapping_sub(elem_size)
                        }
                        else {
                            rsi.wrapping_add(elem_size)
                        };
                    }
                    Ok(())
                })();
                if res_step.is_err() {
                    commit_rep(rdi, rsi, done);
                    return Err(());
                }
                rdi = if df_neg {
                    rdi.wrapping_sub(elem_size)
                }
                else {
                    rdi.wrapping_add(elem_size)
                };
                done += 1;
            }
            commit_rep(rdi, rsi, done);
            Ok(true)
        },
        0xA6 | 0xA7 | 0xAE | 0xAF => {
            // CMPSB (A6), CMPSD/Q (A7), SCASB (AE), SCASD/Q (AF)
            let is_byte = (opcode & 1) == 0;
            let is_scas = opcode >= 0xAE;
            let elem_size: u64 = if is_byte {
                1
            }
            else if rex.w {
                8
            }
            else if op_size_66 {
                2
            }
            else {
                4
            };
            let has_rep = rep_f3 || rep_f2;
            let stop_on_zf_false = rep_f3; // REPE (F3): continue while ZF==1
            let df_neg = (CPU64.rflags & (1 << 10)) != 0;
            let mut rdi = CPU64.read_reg64(crate::regs::RDI);
            let mut rsi = CPU64.read_reg64(crate::regs::RSI);
            let count = if has_rep { CPU64.read_reg64(RCX) } else { 1 };
            if count == 0 {
                return Ok(true);
            }
            let rax_val = CPU64.read_reg64(RAX);
            let user = *cpl == 3;
            let mut done = 0u64;

            let commit_cmp = |rdi_v: u64, rsi_v: u64, done_v: u64| {
                CPU64.write_reg64(crate::regs::RDI, rdi_v);
                if !is_scas {
                    CPU64.write_reg64(crate::regs::RSI, rsi_v);
                }
                if has_rep {
                    CPU64.write_reg64(RCX, count - done_v);
                }
            };

            let flag_size = if is_byte {
                FlagOpSize::Size8
            }
            else if rex.w {
                FlagOpSize::Size64
            }
            else if op_size_66 {
                FlagOpSize::Size16
            }
            else {
                FlagOpSize::Size32
            };

            while done < count {
                let rem = count - done;
                // Fast page-bulk byte scan for forward REPE/REPNE CMPSB (memcmp) in RAM
                if !is_scas && is_byte && !df_neg && has_rep && rem > 1 {
                    let dst_page_rem = 0x1000 - (rdi & 0xFFF);
                    let src_page_rem = 0x1000 - (rsi & 0xFFF);
                    let chunk = rem.min(dst_page_rem).min(src_page_rem);
                    if chunk > 1 {
                        let p_src = match translate_address_vaddr(rsi, false, user, false, true, false)
                        {
                            Ok(p) => p,
                            Err(()) => {
                                commit_cmp(rdi, rsi, done);
                                return Err(());
                            },
                        };
                        let p_dst = match translate_address_vaddr(rdi, false, user, false, true, false)
                        {
                            Ok(p) => p,
                            Err(()) => {
                                commit_cmp(rdi, rsi, done);
                                return Err(());
                            },
                        };
                        if !memory::in_mapped_range(p_src & !0xFFF)
                            && !memory::in_mapped_range(p_dst & !0xFFF)
                        {
                            let s_src = core::slice::from_raw_parts(
                                memory::mem8.add(p_src as usize),
                                chunk as usize,
                            );
                            let s_dst = core::slice::from_raw_parts(
                                memory::mem8.add(p_dst as usize),
                                chunk as usize,
                            );
                            let found_idx = if stop_on_zf_false {
                                s_src.iter().zip(s_dst.iter()).position(|(a, b)| a != b)
                            }
                            else {
                                s_src.iter().zip(s_dst.iter()).position(|(a, b)| a == b)
                            };
                            match found_idx {
                                Some(idx) => {
                                    let a = s_src[idx] as u64;
                                    let b = s_dst[idx] as u64;
                                    let diff = a.wrapping_sub(b) & 0xFF;
                                    CPU64.lazy_flags.record(LazyFlagOp::Sub, FlagOpSize::Size8, a, b, diff);
                                    let step = (idx as u64) + 1;
                                    rsi = rsi.wrapping_add(step);
                                    rdi = rdi.wrapping_add(step);
                                    done += step;
                                    break;
                                },
                                None => {
                                    let last_i = (chunk as usize) - 1;
                                    let a = s_src[last_i] as u64;
                                    let b = s_dst[last_i] as u64;
                                    let diff = a.wrapping_sub(b) & 0xFF;
                                    CPU64.lazy_flags.record(LazyFlagOp::Sub, FlagOpSize::Size8, a, b, diff);
                                    rsi = rsi.wrapping_add(chunk);
                                    rdi = rdi.wrapping_add(chunk);
                                    done += chunk;
                                    continue;
                                },
                            }
                        }
                    }
                }

                // Fast page-bulk byte scan for forward REPE/REPNE SCASB (strlen/memchr) in RAM
                if is_scas && is_byte && !df_neg && has_rep && rem > 1 {
                    let dst_page_rem = 0x1000 - (rdi & 0xFFF);
                    let chunk = rem.min(dst_page_rem);
                    if chunk > 1 {
                        let p_dst = match translate_address_vaddr(rdi, false, user, false, true, false)
                        {
                            Ok(p) => p,
                            Err(()) => {
                                commit_cmp(rdi, rsi, done);
                                return Err(());
                            },
                        };
                        if !memory::in_mapped_range(p_dst & !0xFFF) {
                            let target = rax_val as u8;
                            let slice = core::slice::from_raw_parts(
                                memory::mem8.add(p_dst as usize),
                                chunk as usize,
                            );
                            let found_idx = if stop_on_zf_false {
                                slice.iter().position(|&b| b != target)
                            }
                            else {
                                slice.iter().position(|&b| b == target)
                            };
                            match found_idx {
                                Some(idx) => {
                                    let b = slice[idx] as u64;
                                    let a = target as u64;
                                    let diff = a.wrapping_sub(b) & 0xFF;
                                    CPU64.lazy_flags.record(LazyFlagOp::Sub, FlagOpSize::Size8, a, b, diff);
                                    let step = (idx as u64) + 1;
                                    rdi = rdi.wrapping_add(step);
                                    done += step;
                                    break;
                                },
                                None => {
                                    let last = slice[(chunk as usize) - 1] as u64;
                                    let a = target as u64;
                                    let diff = a.wrapping_sub(last) & 0xFF;
                                    CPU64.lazy_flags.record(LazyFlagOp::Sub, FlagOpSize::Size8, a, last, diff);
                                    rdi = rdi.wrapping_add(chunk);
                                    done += chunk;
                                    continue;
                                },
                            }
                        }
                    }
                }

                let step_res: OrPageFault<(u64, u64)> = (|| {
                    let b = match elem_size {
                        1 => {
                            let p = translate_address_vaddr(rdi, false, user, false, true, false)?;
                            memory::read8(p) as u8 as u64
                        },
                        2 => read_u16_vaddr_with_user(rdi, user)? as u64,
                        4 => read_u32_vaddr_with_user(rdi, user)? as u64,
                        _ => read_u64_vaddr_with_user(rdi, user)?,
                    };
                    let a = if is_scas {
                        match elem_size {
                            1 => rax_val & 0xFF,
                            2 => rax_val as u16 as u64,
                            4 => rax_val as u32 as u64,
                            _ => rax_val,
                        }
                    }
                    else {
                        match elem_size {
                            1 => {
                                let p =
                                    translate_address_vaddr(rsi, false, user, false, true, false)?;
                                memory::read8(p) as u8 as u64
                            },
                            2 => read_u16_vaddr_with_user(rsi, user)? as u64,
                            4 => read_u32_vaddr_with_user(rsi, user)? as u64,
                            _ => read_u64_vaddr_with_user(rsi, user)?,
                        }
                    };
                    Ok((a, b))
                })();

                let (a, b) = match step_res {
                    Ok(pair) => pair,
                    Err(()) => {
                        commit_cmp(rdi, rsi, done);
                        return Err(());
                    },
                };

                let diff = match elem_size {
                    1 => a.wrapping_sub(b) & 0xFF,
                    2 => a.wrapping_sub(b) & 0xFFFF,
                    4 => a.wrapping_sub(b) as u32 as u64,
                    _ => a.wrapping_sub(b),
                };
                CPU64.lazy_flags.record(LazyFlagOp::Sub, flag_size, a, b, diff);

                rdi = if df_neg {
                    rdi.wrapping_sub(elem_size)
                }
                else {
                    rdi.wrapping_add(elem_size)
                };
                if !is_scas {
                    rsi = if df_neg {
                        rsi.wrapping_sub(elem_size)
                    }
                    else {
                        rsi.wrapping_add(elem_size)
                    };
                }
                done += 1;

                if has_rep {
                    let zf = diff == 0;
                    if (stop_on_zf_false && !zf) || (!stop_on_zf_false && zf) {
                        break;
                    }
                }
            }
            commit_cmp(rdi, rsi, done);
            Ok(true)
        },
        0x9C if !op_size_66 => {
            // PUSHFQ
            let flags = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
            push64_user(flags & 0x3F_FFFF)?;
            Ok(true)
        },
        0x9D if !op_size_66 => {
            // POPFQ
            let new_flags = pop64_user()?;
            let mask = if *cpl == 0 { 0x3F_7FD5u64 } else { 0x25_4DD5u64 };
            if new_flags & mask & !CPU64.rflags & FLAG_INTERRUPT as u64 != 0 {
                crate::cpu::cpu::IRQ_CHECK_PENDING = true;
            }
            CPU64.rflags = (CPU64.rflags & !mask) | (new_flags & mask) | 0x2;
            CPU64.lazy_flags.set_materialized(CPU64.rflags);
            sync_x64_if_to_legacy();
            Ok(true)
        },
        0xE4..=0xE7 | 0xEC..=0xEF => {
            // IN/OUT imm8 or DX (8, 16, 32-bit)
            let is_out = (opcode & 2) != 0;
            let is_byte = (opcode & 1) == 0;
            let port = if opcode < 0xE8 {
                fetch_u8_rip()? as i32
            }
            else {
                CPU64.read_reg16(RDX) as i32
            };
            if is_out {
                if is_byte {
                    crate::cpu::cpu::io_port_write8(port, CPU64.read_reg8(RAX, false) as i32);
                }
                else if op_size_66 {
                    crate::cpu::cpu::io_port_write16(port, CPU64.read_reg16(RAX) as i32);
                }
                else {
                    crate::cpu::cpu::io_port_write32(port, CPU64.read_reg32(RAX) as i32);
                }
            }
            else if is_byte {
                let v = crate::cpu::cpu::io_port_read8(port) as u8;
                CPU64.write_reg8(RAX, false, v);
            }
            else if op_size_66 {
                let v = crate::cpu::cpu::io_port_read16(port) as u16;
                CPU64.write_reg16(RAX, v);
            }
            else {
                let v = crate::cpu::cpu::io_port_read32(port) as u32;
                CPU64.write_reg32(RAX, v);
            }
            Ok(true)
        },
        0xB0..=0xB7 => {
            // MOV r8, imm8 (respecting REX SPL..DIL / R8B..R15B)
            let reg = rex.extend_rm((opcode - 0xB0) as u32);
            let imm = fetch_u8_rip()?;
            CPU64.write_reg8(reg, rex.present, imm);
            Ok(true)
        },
        0x88 | 0x8A => {
            // MOV r/m8, r8 (0x88) or MOV r8, r/m8 (0x8A)
            let modrm = fetch_u8_rip()?;
            let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
            let is_load = opcode == 0x8A;
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let (dst, src) = if is_load { (reg, rm) } else { (rm, reg) };
                let v = CPU64.read_reg8(src, rex.present);
                CPU64.write_reg8(dst, rex.present, v);
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let phys = translate_address_vaddr(addr, !is_load, *cpl == 3, false, true, false)?;
                if is_load {
                    CPU64.write_reg8(reg, rex.present, memory::read8(phys) as u8);
                }
                else {
                    memory::write8(phys, CPU64.read_reg8(reg, rex.present) as i32);
                }
            }
            Ok(true)
        },
        0x00 | 0x02 | 0x08 | 0x0A | 0x10 | 0x12 | 0x18 | 0x1A | 0x20 | 0x22 | 0x28 | 0x2A
        | 0x30 | 0x32 | 0x38 | 0x3A => {
            // 8-bit ALU (ADD/OR/ADC/SBB/AND/SUB/XOR/CMP) with REX
            let alu_kind = (opcode >> 3) & 7;
            let dir_reg_dst = (opcode & 2) != 0;
            let modrm = fetch_u8_rip()?;
            let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
            let (a, b, phys_opt, rm_opt) = if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                let (dst, src) = if dir_reg_dst { (reg, rm) } else { (rm, reg) };
                (
                    CPU64.read_reg8(dst, rex.present) as u64,
                    CPU64.read_reg8(src, rex.present) as u64,
                    None,
                    Some(dst),
                )
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let write_mem = !dir_reg_dst && alu_kind != 7;
                let phys = translate_address_vaddr(addr, write_mem, *cpl == 3, false, true, false)?;
                let mv = memory::read8(phys) as u8 as u64;
                let rv = CPU64.read_reg8(reg, rex.present) as u64;
                let (aa, bb) = if dir_reg_dst { (rv, mv) } else { (mv, rv) };
                (aa, bb, Some(phys), None)
            };
            let res = alu_op8(alu_kind, a, b);
            if alu_kind != 7 {
                if let Some(dst) = rm_opt {
                    CPU64.write_reg8(dst, rex.present, res as u8);
                }
                else if let Some(phys) = phys_opt {
                    if dir_reg_dst {
                        CPU64.write_reg8(reg, rex.present, res as u8);
                    }
                    else {
                        memory::write8(phys, res as u8 as i32);
                    }
                }
            }
            Ok(true)
        },
        0x80 => {
            // 8-bit ALU r/m8, imm8
            let modrm = fetch_u8_rip()?;
            let alu_kind = (modrm >> 3) & 7;
            let (a, phys_opt, rm_opt) = if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                (CPU64.read_reg8(rm, rex.present) as u64, None, Some(rm))
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let phys =
                    translate_address_vaddr(addr, alu_kind != 7, *cpl == 3, false, true, false)?;
                (memory::read8(phys) as u8 as u64, Some(phys), None)
            };
            let b = fetch_u8_rip()? as u64;
            let res = alu_op8(alu_kind, a, b);
            if alu_kind != 7 {
                if let Some(rm) = rm_opt {
                    CPU64.write_reg8(rm, rex.present, res as u8);
                }
                else if let Some(phys) = phys_opt {
                    memory::write8(phys, res as u8 as i32);
                }
            }
            Ok(true)
        },
        0x84 => {
            // TEST r/m8, r8
            let modrm = fetch_u8_rip()?;
            let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
            let a = if (modrm >> 6) == 3 {
                CPU64.read_reg8(rex.extend_rm((modrm & 7) as u32), rex.present) as u64
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                let phys = translate_address_vaddr(addr, false, *cpl == 3, false, true, false)?;
                memory::read8(phys) as u8 as u64
            };
            let b = CPU64.read_reg8(reg, rex.present) as u64;
            CPU64
                .lazy_flags
                .record(LazyFlagOp::Logic, FlagOpSize::Size8, a, b, a & b);
            Ok(true)
        },
        0x04 | 0x0C | 0x14 | 0x1C | 0x24 | 0x2C | 0x34 | 0x3C => {
            // 8-bit accumulator ALU: ADD/OR/ADC/SBB/AND/SUB/XOR/CMP AL, imm8
            let alu_kind = (opcode >> 3) & 7;
            let a = CPU64.read_reg8(RAX, false) as u64;
            let b = fetch_u8_rip()? as u64;
            let res = alu_op8(alu_kind, a, b);
            if alu_kind != 7 {
                CPU64.write_reg8(RAX, false, res as u8);
            }
            Ok(true)
        },
        0x05 | 0x0D | 0x15 | 0x1D | 0x25 | 0x2D | 0x35 | 0x3D if !op_size_66 => {
            // 32/64-bit accumulator ALU: ADD/OR/ADC/SBB/AND/SUB/XOR/CMP RAX/EAX, imm32s
            let alu_kind = (opcode >> 3) & 7;
            let a = if rex.w {
                CPU64.read_reg64(RAX)
            }
            else {
                CPU64.read_reg32(RAX) as u64
            };
            let b = (fetch_u32_rip()? as i32) as i64 as u64;
            let (res, _) = alu_op_val(alu_kind, a, b, rex.w);
            if alu_kind != 7 {
                if rex.w {
                    CPU64.write_reg64(RAX, res);
                }
                else {
                    CPU64.write_reg32(RAX, res as u32);
                }
            }
            Ok(true)
        },
        0xA8 => {
            // TEST AL, imm8
            let a = CPU64.read_reg8(RAX, false) as u64;
            let b = fetch_u8_rip()? as u64;
            CPU64
                .lazy_flags
                .record(LazyFlagOp::Logic, FlagOpSize::Size8, a, b, a & b);
            Ok(true)
        },
        0xA9 => {
            // TEST AX/EAX/RAX, imm16/32s
            if op_size_66 && !rex.w {
                let a = CPU64.read_reg16(RAX) as u64;
                let b = fetch_u16_rip()? as u64;
                alu_op16(4, a, b);
            }
            else {
                let a = if rex.w {
                    CPU64.read_reg64(RAX)
                }
                else {
                    CPU64.read_reg32(RAX) as u64
                };
                let b = (fetch_u32_rip()? as i32) as i64 as u64;
                alu_op_val(4, a, b, rex.w);
            }
            Ok(true)
        },
        0x85 => {
            // TEST r/m16/32/64, r16/32/64
            let is_16 = op_size_66 && !rex.w;
            let modrm = fetch_u8_rip()?;
            let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
            let user = *cpl == 3;
            let a = if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                if rex.w {
                    CPU64.read_reg64(rm)
                }
                else if is_16 {
                    CPU64.read_reg16(rm) as u64
                }
                else {
                    CPU64.read_reg32(rm) as u64
                }
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                if rex.w {
                    read_u64_vaddr_with_user(addr, user)?
                }
                else if is_16 {
                    read_u16_vaddr_with_user(addr, user)? as u64
                }
                else {
                    read_u32_vaddr_with_user(addr, user)? as u64
                }
            };
            if is_16 {
                let b = CPU64.read_reg16(reg) as u64;
                alu_op16(4, a, b);
            }
            else {
                let b = if rex.w {
                    CPU64.read_reg64(reg)
                }
                else {
                    CPU64.read_reg32(reg) as u64
                };
                alu_op_val(4, a, b, rex.w);
            }
            Ok(true)
        },
        0xE8 => {
            // CALL rel32
            let disp = (fetch_u32_rip()? as i32) as i64 as u64;
            let ret_rip = CPU64.rip;
            push64_user(ret_rip)?;
            CPU64.rip = ret_rip.wrapping_add(disp);
            Ok(true)
        },
        0xE9 => {
            // JMP rel32
            let disp = (fetch_u32_rip()? as i32) as i64 as u64;
            CPU64.rip = CPU64.rip.wrapping_add(disp);
            Ok(true)
        },
        0xEB => {
            // JMP rel8
            let disp = (fetch_u8_rip()? as i8) as i64 as u64;
            CPU64.rip = CPU64.rip.wrapping_add(disp);
            Ok(true)
        },
        0x90..=0x97 if !op_size_66 => {
            // NOP (0x90 with !rex.b) or XCHG rAX, r64/32
            if opcode == 0x90 && !rex.b {
                // PAUSE: esta CPU espera a otra; que siga la otra
                if rep_f3 && crate::cpu::smp::has_online_aps() {
                    crate::cpu::smp::YIELD = true;
                }
                return Ok(true);
            }
            let reg = rex.extend_rm((opcode - 0x90) as u32);
            if rex.w {
                let a = CPU64.read_reg64(RAX);
                let b = CPU64.read_reg64(reg);
                CPU64.write_reg64(RAX, b);
                CPU64.write_reg64(reg, a);
            }
            else {
                let a = CPU64.read_reg32(RAX);
                let b = CPU64.read_reg32(reg);
                CPU64.write_reg32(RAX, b);
                CPU64.write_reg32(reg, a);
            }
            Ok(true)
        },
        0xF4 => {
            // HLT
            if *cpl != 0 {
                trigger_gp(0);
            }
            else {
                *crate::cpu::global_pointers::in_hlt = true;
            }
            Ok(true)
        },
        0xFA => {
            // CLI
            if i32::from(*cpl) <= crate::cpu::cpu::getiopl() {
                CPU64.rflags &= !(FLAG_INTERRUPT as u64);
                sync_x64_if_to_legacy();
            }
            else {
                trigger_gp(0);
            }
            Ok(true)
        },
        0xFB => {
            // STI
            if i32::from(*cpl) <= crate::cpu::cpu::getiopl() {
                if CPU64.rflags & FLAG_INTERRUPT as u64 == 0 {
                    // las interrupciones entran tras la instruccion siguiente (sombra de STI)
                    crate::cpu::cpu::STI_SHADOW = true;
                }
                CPU64.rflags |= FLAG_INTERRUPT as u64;
                sync_x64_if_to_legacy();
            }
            else {
                trigger_gp(0);
            }
            Ok(true)
        },
        0xF5 | 0xF8 | 0xF9 => {
            // CMC (F5), CLC (F8), STC (F9)
            let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
            match opcode {
                0xF5 => f ^= 1,
                0xF8 => f &= !1,
                _ => f |= 1,
            }
            CPU64.rflags = f;
            CPU64.lazy_flags.set_materialized(f);
            Ok(true)
        },
        0xFC => {
            // CLD
            CPU64.rflags &= !(FLAG_DIRECTION as u64);
            *crate::cpu::global_pointers::flags &= !FLAG_DIRECTION;
            Ok(true)
        },
        0xFD => {
            // STD
            CPU64.rflags |= FLAG_DIRECTION as u64;
            *crate::cpu::global_pointers::flags |= FLAG_DIRECTION;
            Ok(true)
        },
        0x8C => {
            // MOV r/m16 (or r64/32), Sreg
            let modrm = fetch_u8_rip()?;
            let seg = ((modrm >> 3) & 7) as usize;
            if seg >= 6 {
                crate::cpu::cpu::trigger_ud();
                return Ok(true);
            }
            let sel = *sreg.add(seg);
            if (modrm >> 6) == 3 {
                let rm = rex.extend_rm((modrm & 7) as u32);
                if rex.w {
                    CPU64.write_reg64(rm, sel as u64);
                }
                else if op_size_66 {
                    CPU64.write_reg16(rm, sel);
                }
                else {
                    CPU64.write_reg32(rm, sel as u32);
                }
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                write_u16_vaddr_with_user(addr, sel, *cpl == 3)?;
            }
            Ok(true)
        },
        0x8E => {
            // MOV Sreg, r/m16
            let modrm = fetch_u8_rip()?;
            let seg = ((modrm >> 3) & 7) as usize;
            if seg == CS as usize || seg >= 6 {
                crate::cpu::cpu::trigger_ud();
                return Ok(true);
            }
            let sel = if (modrm >> 6) == 3 {
                CPU64.read_reg16(rex.extend_rm((modrm & 7) as u32))
            }
            else {
                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                read_u16_vaddr_with_user(addr, *cpl == 3)?
            };
            if seg == crate::regs::FS as usize || seg == crate::regs::GS as usize {
                let base = if sel & !3 == 0 {
                    0u64
                }
                else {
                    use crate::cpu::global_pointers::{gdtr_size, segment_limits};
                    let limit = if sel & 4 != 0 { *segment_limits.add(crate::cpu::cpu::LDTR as usize) } else { *gdtr_size as u32 };
                    if (sel | 7) as u32 > limit {
                        trigger_gp((sel & !3) as i32);
                        return Ok(true);
                    }
                    let low = read_u64_vaddr(descriptor_address64(sel))?;
                    ((low >> 16) & 0xFFFF)
                        | (((low >> 32) & 0xFF) << 16)
                        | (((low >> 56) & 0xFF) << 24)
                };
                if seg == crate::regs::FS as usize {
                    CPU64.fs_base = base;
                }
                else {
                    CPU64.gs_base = base;
                    evt64("MOV GS", sel as u64);
                }
            }
            *sreg.add(seg) = sel;
            Ok(true)
        },
        0x98 => {
            // CBW (66) / CWDE (!66,!W) / CDQE (W)
            if rex.w {
                let eax = CPU64.read_reg32(RAX);
                CPU64.write_reg64(RAX, (eax as i32 as i64) as u64);
            }
            else if op_size_66 {
                let al = CPU64.read_reg8(RAX, false) as i8;
                CPU64.write_reg16(RAX, al as i16 as u16);
            }
            else {
                let ax = CPU64.read_reg16(RAX) as i16;
                CPU64.write_reg32(RAX, ax as i32 as u32);
            }
            Ok(true)
        },
        0x99 => {
            // CWD (66) / CDQ (!66,!W) / CQO (W)
            if rex.w {
                let sign = ((CPU64.read_reg64(RAX) as i64) >> 63) as u64;
                CPU64.write_reg64(RDX, sign);
            }
            else if op_size_66 {
                let sign = ((CPU64.read_reg16(RAX) as i16) >> 15) as u16;
                CPU64.write_reg16(RDX, sign);
            }
            else {
                let sign = ((CPU64.read_reg32(RAX) as i32) >> 31) as u32;
                CPU64.write_reg32(RDX, sign);
            }
            Ok(true)
        },
        0x9E => {
            sahf64();
            Ok(true)
        },
        0x9F => {
            lahf64();
            Ok(true)
        },
        0xCA | 0xCB => {
            // RETF / LRETQ (REX.W) en modo 64 bits
            let imm = if opcode == 0xCA { fetch_u16_rip()? as u64 } else { 0 };
            let size = if rex.w { 8 } else if op_size_66 { 2 } else { 4 };
            far_return64(size, imm)?;
            Ok(true)
        },
        0xB8..=0xBF if !rex.w => {
            // MOV r32, imm32 (pone a cero los 32 bits altos) o MOV r16, imm16 con 0x66;
            // con REX.B selecciona R8..R15.
            let reg = rex.extend_rm((opcode - 0xB8) as u32);
            if op_size_66 {
                let imm = fetch_u16_rip()?;
                CPU64.write_reg16(reg, imm);
            }
            else {
                let imm = fetch_u32_rip()?;
                CPU64.write_reg32(reg, imm);
            }
            Ok(true)
        },
        0xB8..=0xBF if rex.w => {
            // REX.W tiene prioridad sobre 0x66 (Intel SDM vol. 2, 2.2.1.2)
            // MOV r64, imm64
            let reg = rex.extend_rm((opcode - 0xB8) as u32);
            let imm = fetch_u64_rip()?;
            CPU64.write_reg64(reg, imm);
            Ok(true)
        },
        0x0F => {
            let op2 = fetch_u8_rip()?;
            set_cur_opcode(1, op2);
            match op2 {
                0xC4 if op_size_66 => {
                    // PINSRW xmm, r32/m16, imm8 (SSE2)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let v = if (modrm >> 6) == 3 {
                        CPU64.read_reg16(rex.extend_rm((modrm & 7) as u32))
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        read_u16_vaddr_with_user(addr, *cpl == 3)?
                    };
                    let imm = fetch_u8_rip()? as usize & 7;
                    unsafe {
                        CPU64.reg_xmm[dst].u16[imm] = v;
                    }
                    Ok(true)
                },
                0xC5 if op_size_66 => {
                    // PEXTRW r32/64, xmm, imm8 (SSE2, solo registro)
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) != 3 {
                        crate::cpu::cpu::trigger_ud();
                        return Err(());
                    }
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = rex.extend_rm((modrm & 7) as u32) as usize;
                    let imm = fetch_u8_rip()? as usize & 7;
                    let v = unsafe { CPU64.reg_xmm[src].u16[imm] };
                    CPU64.write_reg64(dst, v as u64);
                    Ok(true)
                },
                0x00 => {
                    // Group 6: SLDT(/0), STR(/1), LTR(/3)
                    let modrm = fetch_u8_rip()?;
                    let subop = (modrm >> 3) & 7;
                    if (subop == 0 || subop == 1) && (*crate::cpu::global_pointers::cr.offset(4) & (1 << 11)) != 0 && *cpl == 3 {
                        trigger_gp(0);
                        return Ok(true);
                    }
                    if subop == 3 {
                        if *cpl != 0 {
                            trigger_gp(0);
                            return Ok(true);
                        }
                        let sel = if (modrm >> 6) == 3 {
                            CPU64.read_reg16(rex.extend_rm((modrm & 7) as u32))
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            let phys =
                                translate_address_vaddr(addr, false, false, false, true, false)?;
                            memory::read16(phys) as u16
                        };
                        let idx = (sel & !7) as u64;
                        if idx == 0 {
                            trigger_gp(0);
                            return Ok(true);
                        }
                        let desc_addr = CPU64.gdtr_base.wrapping_add(idx);
                        let low = read_u64_vaddr(desc_addr)?;
                        let high = read_u64_vaddr(desc_addr.wrapping_add(8))?;
                        let base_low = (low >> 16) & 0xFFFF;
                        let base_mid = ((low >> 32) & 0xFF) << 16;
                        let base_mid_hi = ((low >> 56) & 0xFF) << 24;
                        let base_hi = (high & 0xFFFF_FFFF) << 32;
                        CPU64.tr_base = base_low | base_mid | base_mid_hi | base_hi;
                        *sreg.offset(crate::cpu::cpu::TR as isize) = sel;
                        Ok(true)
                    }
                    else if subop == 0 || subop == 1 {
                        // SLDT (/0) / STR (/1): registro (32/64 bits, extendido con ceros) o m16
                        let sel = *sreg.offset(if subop == 0 {
                            crate::cpu::cpu::LDTR as isize
                        }
                        else {
                            crate::cpu::cpu::TR as isize
                        });
                        if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            if op_size_66 && !rex.w {
                                CPU64.write_reg16(rm, sel);
                            }
                            else {
                                CPU64.write_reg64(rm, sel as u64);
                            }
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            write_u16_vaddr_with_user(addr, sel, *cpl == 3)?;
                        }
                        Ok(true)
                    }
                    else if subop == 2 {
                        // LLDT r/m16: descriptor de 16 bytes en Long Mode
                        if *cpl != 0 {
                            trigger_gp(0);
                            return Ok(true);
                        }
                        let sel = if (modrm >> 6) == 3 {
                            CPU64.read_reg16(rex.extend_rm((modrm & 7) as u32))
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u16_vaddr_with_user(addr, false)?
                        };
                        use crate::cpu::global_pointers::{segment_limits, segment_offsets};
                        if sel & !3 == 0 {
                            *sreg.offset(crate::cpu::cpu::LDTR as isize) = 0;
                            *segment_offsets.offset(crate::cpu::cpu::LDTR as isize) = 0;
                            *segment_limits.offset(crate::cpu::cpu::LDTR as isize) = 0;
                            return Ok(true);
                        }
                        let idx = (sel & !7) as u64;
                        let desc_addr = CPU64.gdtr_base.wrapping_add(idx);
                        let low = read_u64_vaddr(desc_addr)?;
                        let high = read_u64_vaddr(desc_addr.wrapping_add(8))?;
                        let base = ((low >> 16) & 0xFFFF)
                            | (((low >> 32) & 0xFF) << 16)
                            | (((low >> 56) & 0xFF) << 24)
                            | ((high & 0xFFFF_FFFF) << 32);
                        let mut limit = ((low & 0xFFFF) | ((low >> 32) & 0xF_0000)) as u32;
                        if (low >> 55) & 1 != 0 {
                            limit = limit << 12 | 0xFFF;
                        }
                        *sreg.offset(crate::cpu::cpu::LDTR as isize) = sel;
                        CPU64.ldtr_base = base;
                        *segment_offsets.offset(crate::cpu::cpu::LDTR as isize) = base as i32;
                        *segment_limits.offset(crate::cpu::cpu::LDTR as isize) = limit;
                        Ok(true)
                    }
                    else if subop == 4 || subop == 5 {
                        // VERR (/4) / VERW (/5): ZF=1 si el segmento es legible/escribible
                        // desde el CPL actual. Linux usa VERW como mitigacion de MDS al volver
                        // al espacio de usuario (con operando relativo a RIP).
                        let sel = if (modrm >> 6) == 3 {
                            CPU64.read_reg16(rex.extend_rm((modrm & 7) as u32))
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u16_vaddr_with_user(addr, *cpl == 3)?
                        };
                        let ok = match crate::cpu::cpu::lookup_segment_selector(
                            crate::cpu::cpu::SegmentSelector::of_u16(sel),
                        )? {
                            Ok((d, _)) => {
                                let rpl = (sel & 3) as u8;
                                let conforming_code = d.is_executable() && d.is_dc();
                                let priv_ok = conforming_code || d.dpl() >= (*cpl).max(rpl);
                                !d.is_system()
                                    && priv_ok
                                    && if subop == 4 { d.is_readable() } else { d.is_writable() }
                            },
                            Err(_) => false,
                        };
                        let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                        if ok {
                            f |= 1 << 6;
                        }
                        else {
                            f &= !(1u64 << 6);
                        }
                        CPU64.rflags = f;
                        CPU64.lazy_flags.set_materialized(f);
                        Ok(true)
                    }
                    else {
                        crate::cpu::cpu::trigger_ud();
                        Err(())
                    }
                },
                0x34 | 0x35 => {
                    // SYSENTER (34) / SYSEXIT (35)
                    let cs_base = (*crate::cpu::global_pointers::sysenter_cs & 0xFFFC) as u16;
                    if cs_base == 0 || (op2 == 0x35 && *cpl != 0) {
                        trigger_gp(0);
                        return Ok(true);
                    }
                    if op2 == 0x34 {
                        sysenter_long_mode();
                    }
                    else {
                        *crate::cpu::global_pointers::cpl = 3;
                        let cs_sel = if rex.w { cs_base.wrapping_add(32) | 3 } else { cs_base.wrapping_add(16) | 3 };
                        let ss_sel = cs_sel.wrapping_add(8);
                        *sreg.offset(crate::cpu::cpu::CS as isize) = cs_sel;
                        *sreg.offset(crate::cpu::cpu::SS as isize) = ss_sel;
                        CPU64.rip = if rex.w { CPU64.read_reg64(RDX) } else { CPU64.read_reg32(RDX) as u64 };
                        CPU64.write_reg64(RSP, if rex.w { CPU64.read_reg64(RCX) } else { CPU64.read_reg32(RCX) as u64 });
                        if !rex.w {
                            enter_compat_mode();
                        }
                    }
                    Ok(true)
                },
                0x05 => {
                    syscall64();
                    Ok(true)
                },
                0x08 | 0x09 => {
                    // INVD (08) / WBINVD (09) / WBNOINVD (F3 0F 09)
                    if *cpl != 0 {
                        trigger_gp(0);
                    }
                    Ok(true)
                },
                0x1C => {
                    // CLDEMOTE m8
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) != 3 {
                        let _ = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                    }
                    Ok(true)
                },
                0x0B => {
                    // UD2
                    crate::cpu::cpu::trigger_ud();
                    Ok(true)
                },
                0x0D => {
                    // PREFETCHW (no-op in emulator)
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) != 3 {
                        let _ = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                    }
                    Ok(true)
                },
                0xC3 if !op_size_66 => {
                    // MOVNTI m32/64, r32/64
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) == 3 {
                        crate::cpu::cpu::trigger_ud();
                        return Ok(true);
                    }
                    let src = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                    let user = *cpl == 3;
                    if rex.w {
                        write_u64_vaddr_with_user(addr, CPU64.read_reg64(src), user)?;
                    }
                    else {
                        write_u32_vaddr_with_user(addr, CPU64.read_reg32(src), user)?;
                    }
                    Ok(true)
                },
                0x18 => {
                    // PREFETCH* (hint, no-op in emulator)
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) != 3 {
                        let _ = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                    }
                    Ok(true)
                },
                0x19 | 0x1A | 0x1B | 0x1D | 0x1E | 0x1F => {
                    // ENDBR64 (F3 0F 1E FA), ENDBR32 (F3 0F 1E FB), RDSSPD/Q (F3 0F 1E /1 reg), and multi-byte NOPs
                    let modrm = fetch_u8_rip()?;
                    if rep_f3 && op2 == 0x1E && (modrm >> 6) == 3 && ((modrm >> 3) & 7) == 1 && modrm < 0xF8 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        if rex.w {
                            CPU64.write_reg64(rm, CPU64.ssp);
                        }
                        else {
                            CPU64.write_reg32(rm, CPU64.ssp as u32);
                        }
                    }
                    else if (modrm >> 6) != 3 {
                        let _ = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                    }
                    Ok(true)
                },
                0x07 => {
                    sysret64(rex.w);
                    Ok(true)
                },
                0x01 => {
                    let modrm = fetch_u8_rip()?;
                    match modrm {
                        0xC1..=0xC4 => {
                            // VMX: VMCALL (C1), VMLAUNCH (C2), VMRESUME (C3), VMXOFF (C4)
                            if *cpl != 0 {
                                trigger_gp(0);
                            }
                            else if modrm == 0xC4 {
                                CPU64.vmxon = false;
                                CPU64.vmcs_ptr = u64::MAX;
                            }
                            else if modrm == 0xC2 || modrm == 0xC3 {
                                // VMLAUNCH/VMRESUME: fail cleanly with ZF=1 (VMfailValid) if no active guest
                                let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                                f = (f & !(1 << 0)) | (1 << 6);
                                CPU64.rflags = f;
                                CPU64.lazy_flags.set_materialized(f);
                            }
                            Ok(true)
                        },
                        0xD8..=0xDF if !op_size_66 => {
                            // SVM: VMRUN/VMMCALL/VMLOAD/VMSAVE/STGI/CLGI/SKINIT/INVLPGA
                            if *cpl != 0 && modrm != 0xD9 {
                                trigger_gp(0);
                            }
                            else if modrm == 0xD8 || modrm == 0xDA || modrm == 0xDB {
                                CPU64.svm_vmcb_ptr = CPU64.read_reg64(RAX);
                            }
                            else if modrm == 0xDC {
                                CPU64.svm_gif = true;
                            }
                            else if modrm == 0xDD {
                                CPU64.svm_gif = false;
                            }
                            Ok(true)
                        },
                        0xCF | 0xD7 | 0xFE | 0xFF => {
                            // SGX (ENCLS/ENCLU) & SEV (PVALIDATE/RMPADJUST)
                            if (modrm == 0xCF || modrm == 0xFE) && *cpl != 0 {
                                trigger_gp(0);
                            }
                            else if modrm == 0xFF && rep_f2 {
                                // PVALIDATE: CF=0, EAX=0
                                CPU64.write_reg32(RAX, 0);
                                let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                                f &= !(1 << 0);
                                CPU64.rflags = f;
                                CPU64.lazy_flags.set_materialized(f);
                            }
                            else {
                                crate::cpu::cpu::trigger_ud();
                            }
                            Ok(true)
                        },
                        0xC8 | 0xC9 => {
                            // MONITOR (C8) / MWAIT (C9)
                            if *cpl != 0 {
                                trigger_gp(0);
                            }
                            else if modrm == 0xC9
                                && CPU64.rflags & FLAG_INTERRUPT as u64 != 0
                                && !crate::cpu::smp::has_online_aps()
                            {
                                // Con una sola CPU nadie mas puede escribir la linea vigilada:
                                // solo despierta una interrupcion, igual que HLT
                                *crate::cpu::global_pointers::in_hlt = true;
                            }
                            Ok(true)
                        },
                        0xD0 => {
                            // XGETBV: ECX == 0 -> EDX:EAX = XCR0
                            if CPU64.read_reg32(RCX) != 0 {
                                trigger_gp(0);
                            }
                            else {
                                CPU64.write_reg32(RAX, CPU64.xcr0 as u32);
                                CPU64.write_reg32(RDX, (CPU64.xcr0 >> 32) as u32);
                            }
                            Ok(true)
                        },
                        0xD1 => {
                            // XSETBV: CPL == 0, ECX == 0, bit 0 (x87) must be 1, x87|SSE|AVX|AVX-512 allowed
                            let val = (CPU64.read_reg32(RDX) as u64) << 32
                                | (CPU64.read_reg32(RAX) as u64);
                            if *cpl != 0
                                || CPU64.read_reg32(RCX) != 0
                                || (val & 1) == 0
                                || (val & !0xE7) != 0
                            {
                                trigger_gp(0);
                            }
                            else {
                                CPU64.xcr0 = val;
                            }
                            Ok(true)
                        },
                        0xD5 => {
                            // XEND (TSX): #GP(0) outside transaction
                            trigger_gp(0);
                            Ok(true)
                        },
                        0xD6 => {
                            // XTEST (TSX): ZF=1 outside transaction, CF=OF=SF=AF=PF=0
                            let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                            f = (f & !((1 << 0) | (1 << 2) | (1 << 4) | (1 << 7) | (1 << 11))) | (1 << 6);
                            CPU64.rflags = f;
                            CPU64.lazy_flags.set_materialized(f);
                            Ok(true)
                        },
                        0xE8 if rep_f3 => {
                            // SETSSBSY (F3 0F 01 E8)
                            if *cpl != 0 {
                                trigger_gp(0);
                            }
                            else {
                                CPU64.ssp = CPU64.pl0_ssp;
                            }
                            Ok(true)
                        },
                        0xE8 if !rep_f3 && !op_size_66 && !rep_f2 => {
                            // SERIALIZE (0F 01 E8)
                            Ok(true)
                        },
                        0xEA if rep_f3 => {
                            // SAVEPREVSSP (F3 0F 01 EA)
                            Ok(true)
                        },
                        _ if rep_f3 && (modrm >> 6) != 3 && ((modrm >> 3) & 7) == 5 => {
                            // RSTORSSP m64 (F3 0F 01 /5)
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            let token = read_u64_vaddr_with_user(addr, *cpl == 3)?;
                            CPU64.ssp = token & !0x3;
                            Ok(true)
                        },
                        0xEE => {
                            // RDPKRU (0F 01 EE)
                            if (*crate::cpu::global_pointers::cr.offset(4) & (1 << 22)) == 0 || op_size_66 || rep_f2 || rep_f3 {
                                crate::cpu::cpu::trigger_ud();
                            }
                            else if CPU64.read_reg32(RCX) != 0 {
                                trigger_gp(0);
                            }
                            else {
                                CPU64.write_reg32(RAX, CPU64.pkru);
                                CPU64.write_reg32(RDX, 0);
                            }
                            Ok(true)
                        },
                        0xEF => {
                            // WRPKRU (0F 01 EF)
                            if (*crate::cpu::global_pointers::cr.offset(4) & (1 << 22)) == 0 || op_size_66 || rep_f2 || rep_f3 {
                                crate::cpu::cpu::trigger_ud();
                            }
                            else if CPU64.read_reg32(RCX) != 0 || CPU64.read_reg32(RDX) != 0 {
                                trigger_gp(0);
                            }
                            else {
                                CPU64.pkru = CPU64.read_reg32(RAX);
                                crate::paging::mmu64::tlb64_clear_all();
                            }
                            Ok(true)
                        },
                        0xF8 => {
                            if *cpl != 0 {
                                trigger_gp(0);
                            }
                            else {
                                CPU64.swapgs();
                                evt64("SWAPGS", 0);
                            }
                            Ok(true)
                        },
                        0xCA => {
                            // CLAC (SMAP: clear RFLAGS.AC bit 18)
                            if *cpl != 0 {
                                trigger_gp(0);
                            }
                            else {
                                CPU64.rflags &= !(1u64 << 18);
                            }
                            Ok(true)
                        },
                        0xCB => {
                            // STAC (SMAP: set RFLAGS.AC bit 18)
                            if *cpl != 0 {
                                trigger_gp(0);
                            }
                            else {
                                CPU64.rflags |= 1u64 << 18;
                            }
                            Ok(true)
                        },
                        0xF9 => {
                            rdtscp64();
                            Ok(true)
                        },
                        _ if ((modrm >> 3) & 7) == 4 => {
                            // SMSW r/m16/32/64 (0F 01 /4)
                            if (*crate::cpu::global_pointers::cr.offset(4) & (1 << 11)) != 0 && *cpl == 3 {
                                trigger_gp(0);
                                return Ok(true);
                            }
                            let msw = (*crate::cpu::global_pointers::cr.offset(0) as u32) as u64;
                            if (modrm >> 6) == 3 {
                                let rm = rex.extend_rm((modrm & 7) as u32);
                                if rex.w {
                                    CPU64.write_reg64(rm, msw);
                                }
                                else if op_size_66 {
                                    CPU64.write_reg16(rm, msw as u16);
                                }
                                else {
                                    CPU64.write_reg32(rm, msw as u32);
                                }
                            }
                            else {
                                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                                write_u16_vaddr_with_user(addr, msw as u16, *cpl == 3)?;
                            }
                            Ok(true)
                        },
                        _ if ((modrm >> 3) & 7) == 6 => {
                            // LMSW r/m16 (0F 01 /6)
                            if *cpl != 0 {
                                trigger_gp(0);
                                return Ok(true);
                            }
                            let val = if (modrm >> 6) == 3 {
                                CPU64.read_reg16(rex.extend_rm((modrm & 7) as u32))
                            }
                            else {
                                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                                read_u16_vaddr_with_user(addr, false)?
                            };
                            let cr0 = *crate::cpu::global_pointers::cr.offset(0);
                            *crate::cpu::global_pointers::cr.offset(0) = (cr0 & !0xE) | ((val as i32) & 0xF);
                            Ok(true)
                        },
                        _ if (modrm >> 6) != 3 && ((modrm >> 3) & 7) <= 3 => {
                            // 64-bit 10-byte SGDT (/0), SIDT (/1), LGDT (/2), LIDT (/3)
                            let subop = (modrm >> 3) & 7;
                            if (subop == 0 || subop == 1) && (*crate::cpu::global_pointers::cr.offset(4) & (1 << 11)) != 0 && *cpl == 3 {
                                trigger_gp(0);
                                return Ok(true);
                            }
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            if subop == 0 || subop == 1 {
                                let (limit, base) = if subop == 0 {
                                    (*crate::cpu::global_pointers::gdtr_size as u16, CPU64.gdtr_base)
                                }
                                else {
                                    (*crate::cpu::global_pointers::idtr_size as u16, CPU64.idtr_base)
                                };
                                let p_lim = translate_address_vaddr(
                                    addr,
                                    true,
                                    *cpl == 3,
                                    false,
                                    true,
                                    false,
                                )?;
                                memory::write16(p_lim, limit as i32);
                                let p_base = translate_address_vaddr(
                                    addr.wrapping_add(2),
                                    true,
                                    *cpl == 3,
                                    false,
                                    true,
                                    false,
                                )?;
                                mem64_write64(p_base, base);
                            }
                            else if *cpl != 0 {
                                trigger_gp(0);
                            }
                            else {
                                let p_lim = translate_address_vaddr(
                                    addr,
                                    false,
                                    false,
                                    false,
                                    true,
                                    false,
                                )?;
                                let limit = memory::read16(p_lim) as u16 as i32;
                                let p_base = translate_address_vaddr(
                                    addr.wrapping_add(2),
                                    false,
                                    false,
                                    false,
                                    true,
                                    false,
                                )?;
                                let base = memory::read64s(p_base) as u64;
                                dbg_log!("{} base={:#x} limite={:#x} (addr={:#x})", if subop == 2 { "lgdt64" } else { "lidt64" }, base, limit, addr);
                                if subop == 2 {
                                    *crate::cpu::global_pointers::gdtr_size = limit;
                                    *crate::cpu::global_pointers::gdtr_offset = base as i32;
                                    CPU64.gdtr_base = base;
                                }
                                else {
                                    *crate::cpu::global_pointers::idtr_size = limit;
                                    *crate::cpu::global_pointers::idtr_offset = base as i32;
                                    CPU64.idtr_base = base;
                                }
                            }
                            Ok(true)
                        },
                        _ if (modrm >> 6) != 3 && ((modrm >> 3) & 7) == 7 => {
                            // INVLPG m (0F 01 /7)
                            if *cpl != 0 {
                                trigger_gp(0);
                            }
                            else {
                                let addr =
                                    resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                                crate::paging::mmu64::tlb64_invlpg(addr);
                            }
                            Ok(true)
                        },
                        0x21 if op_size_66 => {
                            // INSERTPS xmm1, xmm2/m32, imm8 (SSE4.1)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let user = *cpl == 3;
                            let s_val = if (modrm >> 6) == 3 {
                                let rm = rex.extend_rm((modrm & 7) as u32) as usize;
                                let imm = fetch_u8_rip()?;
                                let count_s = ((imm >> 6) & 3) as usize;
                                (imm, CPU64.reg_xmm[rm].i32[count_s])
                            }
                            else {
                                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                                let d = read_u32_vaddr_with_user(addr, user)? as i32;
                                let imm = fetch_u8_rip()?;
                                (imm, d)
                            };
                            let (imm, inserted) = s_val;
                            let count_d = ((imm >> 4) & 3) as usize;
                            CPU64.reg_xmm[dst].i32[count_d] = inserted;
                            for i in 0..4 {
                                if ((imm >> i) & 1) != 0 {
                                    CPU64.reg_xmm[dst].i32[i] = 0;
                                }
                            }
                            Ok(true)
                        },
                        0x44 if op_size_66 => {
                            // PCLMULQDQ xmm1, xmm2/m128, imm8
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let imm = fetch_u8_rip()?;
                            let d = CPU64.reg_xmm[dst];
                            let a_idx = if (imm & 0x01) != 0 { 2 } else { 0 };
                            let b_idx = if (imm & 0x10) != 0 { 2 } else { 0 };
                            let a = (d.i32[a_idx] as u32 as u64)
                                | ((d.i32[a_idx + 1] as u32 as u64) << 32);
                            let b = (s.i32[b_idx] as u32 as u64)
                                | ((s.i32[b_idx + 1] as u32 as u64) << 32);
                            let mut lo = 0u64;
                            let mut hi = 0u64;
                            for bit in 0..64u32 {
                                if ((b >> bit) & 1) != 0 {
                                    lo ^= a << bit;
                                    if bit > 0 {
                                        hi ^= a >> (64 - bit);
                                    }
                                }
                            }
                            CPU64.reg_xmm[dst] = reg128 {
                                i32: [lo as i32, (lo >> 32) as i32, hi as i32, (hi >> 32) as i32],
                            };
                            Ok(true)
                        },
                        0xDF if op_size_66 => {
                            // AESKEYGENASSIST xmm1, xmm2/m128, imm8
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let rcon = fetch_u8_rip()? as u32;
                            let sub_word = |w: u32| -> u32 {
                                let b = w.to_le_bytes();
                                u32::from_le_bytes([
                                    AES_SBOX[b[0] as usize],
                                    AES_SBOX[b[1] as usize],
                                    AES_SBOX[b[2] as usize],
                                    AES_SBOX[b[3] as usize],
                                ])
                            };
                            let x1 = sub_word(s.i32[1] as u32);
                            let x3 = sub_word(s.i32[3] as u32);
                            CPU64.reg_xmm[dst] = reg128 {
                                i32: [
                                    x1 as i32,
                                    (x1.rotate_right(8) ^ rcon) as i32,
                                    x3 as i32,
                                    (x3.rotate_right(8) ^ rcon) as i32,
                                ],
                            };
                            Ok(true)
                        },
                        _ => {
                            CPU64.rip = saved_rip;
                            Ok(false)
                        },
                    }
                },
                0x6F | 0x7F if op_size_66 || rep_f3 => {
                    // MOVDQA (66 0F 6F/7F) / MOVDQU (F3 0F 6F/7F)
                    let modrm = fetch_u8_rip()?;
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let is_store = op2 == 0x7F;
                    if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        let (dst, src) = if is_store { (rm, reg) } else { (reg, rm) };
                        CPU64.reg_xmm[dst as usize] = CPU64.reg_xmm[src as usize];
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        if op_size_66 && (addr & 0xF) != 0 {
                            trigger_gp(0);
                            return Ok(true);
                        }
                        if is_store {
                            write_u128_vaddr(addr, CPU64.reg_xmm[reg as usize], *cpl == 3)?;
                        }
                        else {
                            CPU64.reg_xmm[reg as usize] = read_u128_vaddr(addr, *cpl == 3)?;
                        }
                    }
                    Ok(true)
                },
                0xEF if op_size_66 => {
                    // PXOR xmm1, xmm2/m128
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src_val = if (modrm >> 6) == 3 {
                        CPU64.reg_xmm[rex.extend_rm((modrm & 7) as u32) as usize]
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        if (addr & 0xF) != 0 {
                            trigger_gp(0);
                            return Ok(true);
                        }
                        let phys =
                            translate_address_vaddr(addr, false, *cpl == 3, false, true, false)?;
                        memory::read128(phys)
                    };
                    let d = &mut CPU64.reg_xmm[dst as usize];
                    for i in 0..4 {
                        d.i32[i] ^= src_val.i32[i];
                    }
                    Ok(true)
                },
                0x10 | 0x11 => {
                    // MOVSD (F2), MOVSS (F3), MOVUPD (66), MOVUPS (none)
                    let modrm = fetch_u8_rip()?;
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let is_store = op2 == 0x11;
                    let user = *cpl == 3;
                    if rep_f2 {
                        if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            let (dst, src) = if is_store { (rm, reg) } else { (reg, rm) };
                            CPU64.reg_xmm[dst as usize].i32[0] = CPU64.reg_xmm[src as usize].i32[0];
                            CPU64.reg_xmm[dst as usize].i32[1] = CPU64.reg_xmm[src as usize].i32[1];
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            if is_store {
                                let lo = (CPU64.reg_xmm[reg as usize].i32[0] as u32 as u64)
                                    | ((CPU64.reg_xmm[reg as usize].i32[1] as u32 as u64) << 32);
                                write_u64_vaddr_with_user(addr, lo, user)?;
                            }
                            else {
                                let v = read_u64_vaddr_with_user(addr, user)?;
                                CPU64.reg_xmm[reg as usize] = reg128 {
                                    i32: [v as i32, (v >> 32) as i32, 0, 0],
                                };
                            }
                        }
                    }
                    else if rep_f3 {
                        if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            let (dst, src) = if is_store { (rm, reg) } else { (reg, rm) };
                            CPU64.reg_xmm[dst as usize].i32[0] = CPU64.reg_xmm[src as usize].i32[0];
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            if is_store {
                                write_u32_vaddr_with_user(
                                    addr,
                                    CPU64.reg_xmm[reg as usize].i32[0] as u32,
                                    user,
                                )?;
                            }
                            else {
                                let v = read_u32_vaddr_with_user(addr, user)?;
                                CPU64.reg_xmm[reg as usize] = reg128 {
                                    i32: [v as i32, 0, 0, 0],
                                };
                            }
                        }
                    }
                    else {
                        // MOVUPS / MOVUPD (unaligned 128-bit)
                        if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            let (dst, src) = if is_store { (rm, reg) } else { (reg, rm) };
                            CPU64.reg_xmm[dst as usize] = CPU64.reg_xmm[src as usize];
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            if is_store {
                                write_u128_vaddr(addr, CPU64.reg_xmm[reg as usize], user)?;
                            }
                            else {
                                CPU64.reg_xmm[reg as usize] = read_u128_vaddr(addr, user)?;
                            }
                        }
                    }
                    Ok(true)
                },
                0x28 | 0x29 => {
                    // MOVAPS / MOVAPD (16-byte aligned 128-bit)
                    let modrm = fetch_u8_rip()?;
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let is_store = op2 == 0x29;
                    if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        let (dst, src) = if is_store { (rm, reg) } else { (reg, rm) };
                        CPU64.reg_xmm[dst as usize] = CPU64.reg_xmm[src as usize];
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        if (addr & 0xF) != 0 {
                            trigger_gp(0);
                            return Ok(true);
                        }
                        let phys = translate_address_vaddr(
                            addr,
                            is_store,
                            *cpl == 3,
                            false,
                            true,
                            false,
                        )?;
                        if is_store {
                            mem64_write128(
                                phys,
                                CPU64.reg_xmm[reg as usize],
                            );
                        }
                        else {
                            CPU64.reg_xmm[reg as usize] = memory::read128(phys);
                        }
                    }
                    Ok(true)
                },
                0x54 | 0x55 | 0x56 => {
                    // ANDPS/PD (54), ANDNPS/PD (55), ORPS/PD (56)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = &mut CPU64.reg_xmm[dst];
                    for i in 0..4 {
                        d.i32[i] = match op2 {
                            0x54 => d.i32[i] & s.i32[i],
                            0x55 => (!d.i32[i]) & s.i32[i],
                            _ => d.i32[i] | s.i32[i],
                        };
                    }
                    Ok(true)
                },
                0xDF if op_size_66 => {
                    // PANDN xmm1, xmm2/m128
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = &mut CPU64.reg_xmm[dst];
                    for i in 0..4 {
                        d.i32[i] = (!d.i32[i]) & s.i32[i];
                    }
                    Ok(true)
                },
                0x5D | 0x5F if rep_f2 || rep_f3 => {
                    // MINSD/MAXSD (F2) and MINSS/MAXSS (F3)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    let is_max = op2 == 0x5F;
                    if rep_f2 {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32) as usize;
                            (CPU64.reg_xmm[rm].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        let dst_bits = (CPU64.reg_xmm[dst].i32[0] as u32 as u64)
                            | ((CPU64.reg_xmm[dst].i32[1] as u32 as u64) << 32);
                        let a = f64::from_bits(dst_bits);
                        let b = f64::from_bits(src_bits);
                        let res = if is_max {
                            if a > b { a } else { b }
                        }
                        else if a < b {
                            a
                        }
                        else {
                            b
                        }
                        .to_bits();
                        CPU64.reg_xmm[dst].i32[0] = res as i32;
                        CPU64.reg_xmm[dst].i32[1] = (res >> 32) as i32;
                    }
                    else {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32) as usize;
                            CPU64.reg_xmm[rm].i32[0] as u32
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u32_vaddr_with_user(addr, user)?
                        };
                        let a = f32::from_bits(CPU64.reg_xmm[dst].i32[0] as u32);
                        let b = f32::from_bits(src_bits);
                        let res = if is_max {
                            if a > b { a } else { b }
                        }
                        else if a < b {
                            a
                        }
                        else {
                            b
                        }
                        .to_bits();
                        CPU64.reg_xmm[dst].i32[0] = res as i32;
                    }
                    Ok(true)
                },
                0x12 | 0x13 | 0x16 | 0x17 => {
                    // MOVLPS/MOVLPD/MOVHLPS (12/13), MOVHPS/MOVHPD/MOVLHPS (16/17),
                    // plus SSE3 MOVSLDUP (F3 0F 12), MOVDDUP (F2 0F 12), MOVSHDUP (F3 0F 16)
                    let modrm = fetch_u8_rip()?;
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    if rep_f2 && op2 == 0x12 {
                        // MOVDDUP xmm1, xmm2/m64
                        let v = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32) as usize;
                            (CPU64.reg_xmm[rm].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        let lo = v as i32;
                        let hi = (v >> 32) as i32;
                        CPU64.reg_xmm[reg] = reg128 { i32: [lo, hi, lo, hi] };
                    }
                    else if rep_f3 && (op2 == 0x12 || op2 == 0x16) {
                        // MOVSLDUP (12) / MOVSHDUP (16)
                        let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                        else {
                            return Ok(true);
                        };
                        CPU64.reg_xmm[reg] = if op2 == 0x12 {
                            reg128 { i32: [s.i32[0], s.i32[0], s.i32[2], s.i32[2]] }
                        }
                        else {
                            reg128 { i32: [s.i32[1], s.i32[1], s.i32[3], s.i32[3]] }
                        };
                    }
                    else if op2 == 0x13 || op2 == 0x17 {
                        // MOVLPS/MOVLPD m64, xmm (13) or MOVHPS/MOVHPD m64, xmm (17)
                        if (modrm >> 6) == 3 {
                            crate::cpu::cpu::trigger_ud();
                            return Ok(true);
                        }
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let idx = if op2 == 0x13 { 0 } else { 2 };
                        let val = (CPU64.reg_xmm[reg].i32[idx] as u32 as u64)
                            | ((CPU64.reg_xmm[reg].i32[idx + 1] as u32 as u64) << 32);
                        write_u64_vaddr_with_user(addr, val, user)?;
                    }
                    else if (modrm >> 6) == 3 {
                        // MOVHLPS (12) / MOVLHPS (16)
                        let rm = rex.extend_rm((modrm & 7) as u32) as usize;
                        if op2 == 0x12 {
                            CPU64.reg_xmm[reg].i32[0] = CPU64.reg_xmm[rm].i32[2];
                            CPU64.reg_xmm[reg].i32[1] = CPU64.reg_xmm[rm].i32[3];
                        }
                        else {
                            CPU64.reg_xmm[reg].i32[2] = CPU64.reg_xmm[rm].i32[0];
                            CPU64.reg_xmm[reg].i32[3] = CPU64.reg_xmm[rm].i32[1];
                        }
                    }
                    else {
                        // MOVLPS/MOVLPD xmm, m64 (12) or MOVHPS/MOVHPD xmm, m64 (16)
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let val = read_u64_vaddr_with_user(addr, user)?;
                        let idx = if op2 == 0x12 { 0 } else { 2 };
                        CPU64.reg_xmm[reg].i32[idx] = val as i32;
                        CPU64.reg_xmm[reg].i32[idx + 1] = (val >> 32) as i32;
                    }
                    Ok(true)
                },
                0xE7 if op_size_66 => {
                    // MOVNTDQ m128, xmm
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) == 3 {
                        crate::cpu::cpu::trigger_ud();
                        return Ok(true);
                    }
                    let src = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                    if (addr & 0xF) != 0 {
                        trigger_gp(0);
                        return Ok(true);
                    }
                    let phys = translate_address_vaddr(addr, true, *cpl == 3, false, true, false)?;
                    mem64_write128(phys, CPU64.reg_xmm[src]);
                    Ok(true)
                },
                0x5A if !rep_f2 && !rep_f3 => {
                    // CVTPS2PD (!66) / CVTPD2PS (66)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let user = *cpl == 3;
                    if op_size_66 {
                        let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                        else {
                            return Ok(true);
                        };
                        let d0 = f64::from_bits(
                            (s.i32[0] as u32 as u64) | ((s.i32[1] as u32 as u64) << 32),
                        ) as f32;
                        let d1 = f64::from_bits(
                            (s.i32[2] as u32 as u64) | ((s.i32[3] as u32 as u64) << 32),
                        ) as f32;
                        CPU64.reg_xmm[dst] = reg128 {
                            i32: [d0.to_bits() as i32, d1.to_bits() as i32, 0, 0],
                        };
                    }
                    else {
                        let lo = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32) as usize;
                            (CPU64.reg_xmm[rm].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        let d0 = (f32::from_bits(lo as u32) as f64).to_bits();
                        let d1 = (f32::from_bits((lo >> 32) as u32) as f64).to_bits();
                        CPU64.reg_xmm[dst] = reg128 {
                            i32: [d0 as i32, (d0 >> 32) as i32, d1 as i32, (d1 >> 32) as i32],
                        };
                    }
                    Ok(true)
                },
                0x71 | 0x72 | 0x73 if op_size_66 => {
                    // Packed XMM shifts by imm8: PSRL/PSRA/PSLL W(71)/D(72)/Q(73)
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) != 3 {
                        crate::cpu::cpu::trigger_ud();
                        return Ok(true);
                    }
                    let subop = (modrm >> 3) & 7;
                    let rm = rex.extend_rm((modrm & 7) as u32) as usize;
                    let imm = fetch_u8_rip()? as u32;
                    let d = &mut CPU64.reg_xmm[rm];
                    match (op2, subop) {
                        (0x71, 2 | 4 | 6) => {
                            for i in 0..4 {
                                let w0 = d.i32[i] as u16;
                                let w1 = ((d.i32[i] as u32) >> 16) as u16;
                                let (r0, r1) = match subop {
                                    2 => (if imm >= 16 { 0 } else { w0 >> imm }, if imm >= 16 { 0 } else { w1 >> imm }),
                                    4 => (if imm >= 16 { ((w0 as i16) >> 15) as u16 } else { ((w0 as i16) >> imm) as u16 }, if imm >= 16 { ((w1 as i16) >> 15) as u16 } else { ((w1 as i16) >> imm) as u16 }),
                                    _ => (if imm >= 16 { 0 } else { w0 << imm }, if imm >= 16 { 0 } else { w1 << imm }),
                                };
                                d.i32[i] = ((r0 as u32) | ((r1 as u32) << 16)) as i32;
                            }
                        },
                        (0x72, 2 | 4 | 6) => {
                            for i in 0..4 {
                                let v = d.i32[i] as u32;
                                d.i32[i] = match subop {
                                    2 => if imm >= 32 { 0 } else { (v >> imm) as i32 },
                                    4 => if imm >= 32 { (v as i32) >> 31 } else { (v as i32) >> imm },
                                    _ => if imm >= 32 { 0 } else { (v << imm) as i32 },
                                };
                            }
                        },
                        (0x73, 2 | 6) => {
                            for half in 0..2 {
                                let q = (d.i32[half * 2] as u32 as u64)
                                    | ((d.i32[half * 2 + 1] as u32 as u64) << 32);
                                let r = if imm >= 64 {
                                    0
                                }
                                else if subop == 2 {
                                    q >> imm
                                }
                                else {
                                    q << imm
                                };
                                d.i32[half * 2] = r as i32;
                                d.i32[half * 2 + 1] = (r >> 32) as i32;
                            }
                        },
                        (0x73, 3 | 7) => {
                            // PSRLDQ (3) / PSLLDQ (7) byte shift
                            let bytes = (imm as usize).min(16);
                            let mut raw = [0u8; 16];
                            for i in 0..4 {
                                raw[i * 4..i * 4 + 4].copy_from_slice(&d.i32[i].to_le_bytes());
                            }
                            let mut out = [0u8; 16];
                            if subop == 3 {
                                if bytes < 16 {
                                    out[..16 - bytes].copy_from_slice(&raw[bytes..]);
                                }
                            }
                            else if bytes < 16 {
                                out[bytes..].copy_from_slice(&raw[..16 - bytes]);
                            }
                            for i in 0..4 {
                                d.i32[i] = i32::from_le_bytes(out[i * 4..i * 4 + 4].try_into().unwrap());
                            }
                        },
                        _ => {
                            crate::cpu::cpu::trigger_ud();
                            return Ok(true);
                        },
                    }
                    Ok(true)
                },
                0xD1 | 0xD2 | 0xD3 | 0xE1 | 0xE2 | 0xF1 | 0xF2 | 0xF3 if op_size_66 => {
                    // Packed XMM shifts by xmm2/m128 count (PSRL/PSRA/PSLL W/D/Q)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let cnt = (s.i32[0] as u32 as u64) | ((s.i32[1] as u32 as u64) << 32);
                    let d = &mut CPU64.reg_xmm[dst];
                    match op2 {
                        0xD1 | 0xE1 | 0xF1 => {
                            for i in 0..4 {
                                let w0 = d.i32[i] as u16;
                                let w1 = ((d.i32[i] as u32) >> 16) as u16;
                                let (r0, r1) = match op2 {
                                    0xD1 => (if cnt >= 16 { 0 } else { w0 >> cnt }, if cnt >= 16 { 0 } else { w1 >> cnt }),
                                    0xE1 => (if cnt >= 16 { ((w0 as i16) >> 15) as u16 } else { ((w0 as i16) >> cnt) as u16 }, if cnt >= 16 { ((w1 as i16) >> 15) as u16 } else { ((w1 as i16) >> cnt) as u16 }),
                                    _ => (if cnt >= 16 { 0 } else { w0 << cnt }, if cnt >= 16 { 0 } else { w1 << cnt }),
                                };
                                d.i32[i] = ((r0 as u32) | ((r1 as u32) << 16)) as i32;
                            }
                        },
                        0xD2 | 0xE2 | 0xF2 => {
                            for i in 0..4 {
                                let v = d.i32[i] as u32;
                                d.i32[i] = match op2 {
                                    0xD2 => if cnt >= 32 { 0 } else { (v >> cnt) as i32 },
                                    0xE2 => if cnt >= 32 { (v as i32) >> 31 } else { (v as i32) >> cnt },
                                    _ => if cnt >= 32 { 0 } else { (v << cnt) as i32 },
                                };
                            }
                        },
                        _ => {
                            for half in 0..2 {
                                let q = (d.i32[half * 2] as u32 as u64)
                                    | ((d.i32[half * 2 + 1] as u32 as u64) << 32);
                                let r = if cnt >= 64 {
                                    0
                                }
                                else if op2 == 0xD3 {
                                    q >> cnt
                                }
                                else {
                                    q << cnt
                                };
                                d.i32[half * 2] = r as i32;
                                d.i32[half * 2 + 1] = (r >> 32) as i32;
                            }
                        },
                    }
                    Ok(true)
                },
                0x57 => {
                    // XORPS / XORPD
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src_val = if (modrm >> 6) == 3 {
                        CPU64.reg_xmm[rex.extend_rm((modrm & 7) as u32) as usize]
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        if (addr & 0xF) != 0 {
                            trigger_gp(0);
                            return Ok(true);
                        }
                        let phys =
                            translate_address_vaddr(addr, false, *cpl == 3, false, true, false)?;
                        memory::read128(phys)
                    };
                    let d = &mut CPU64.reg_xmm[dst as usize];
                    for i in 0..4 {
                        d.i32[i] ^= src_val.i32[i];
                    }
                    Ok(true)
                },
                0xDB | 0xEB if op_size_66 => {
                    // PAND (DB) / POR (EB) xmm1, xmm2/m128
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src_val = if (modrm >> 6) == 3 {
                        CPU64.reg_xmm[rex.extend_rm((modrm & 7) as u32) as usize]
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        if (addr & 0xF) != 0 {
                            trigger_gp(0);
                            return Ok(true);
                        }
                        let phys =
                            translate_address_vaddr(addr, false, *cpl == 3, false, true, false)?;
                        memory::read128(phys)
                    };
                    let d = &mut CPU64.reg_xmm[dst as usize];
                    for i in 0..4 {
                        if op2 == 0xDB {
                            d.i32[i] &= src_val.i32[i];
                        }
                        else {
                            d.i32[i] |= src_val.i32[i];
                        }
                    }
                    Ok(true)
                },
                0x6E if op_size_66 => {
                    // MOVD/MOVQ xmm, r/m32/64
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    let val = if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        if rex.w {
                            CPU64.read_reg64(rm)
                        }
                        else {
                            CPU64.read_reg32(rm) as u64
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        if rex.w {
                            read_u64_vaddr_with_user(addr, user)?
                        }
                        else {
                            read_u32_vaddr_with_user(addr, user)? as u64
                        }
                    };
                    CPU64.reg_xmm[dst as usize] = reg128 {
                        i32: [val as i32, if rex.w { (val >> 32) as i32 } else { 0 }, 0, 0],
                    };
                    Ok(true)
                },
                0x7E if op_size_66 || rep_f3 => {
                    // MOVD/MOVQ r/m32/64, xmm (66 0F 7E) or MOVQ xmm1, xmm2/m64 (F3 0F 7E)
                    let modrm = fetch_u8_rip()?;
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    if rep_f3 {
                        let val = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            (CPU64.reg_xmm[rm as usize].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm as usize].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        CPU64.reg_xmm[reg as usize] = reg128 {
                            i32: [val as i32, (val >> 32) as i32, 0, 0],
                        };
                    }
                    else {
                        let lo = (CPU64.reg_xmm[reg as usize].i32[0] as u32 as u64)
                            | ((CPU64.reg_xmm[reg as usize].i32[1] as u32 as u64) << 32);
                        if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            if rex.w {
                                CPU64.write_reg64(rm, lo);
                            }
                            else {
                                CPU64.write_reg32(rm, lo as u32);
                            }
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            if rex.w {
                                write_u64_vaddr_with_user(addr, lo, user)?;
                            }
                            else {
                                write_u32_vaddr_with_user(addr, lo as u32, user)?;
                            }
                        }
                    }
                    Ok(true)
                },
                0x60 | 0x61 | 0x62 | 0x68 | 0x69 | 0x6A | 0x6C | 0x6D if op_size_66 => {
                    // PUNPCKLBW/WD/DQ/QDQ (60/61/62/6C) and PUNPCKHBW/WD/DQ/QDQ (68/69/6A/6D)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = CPU64.reg_xmm[dst];
                    // Variantes altas: 68/69/6A (BW/WD/DQ) y 6D (QDQ). 6C (PUNPCKLQDQ) tiene el
                    // bit 3 a 1 pero es la variante baja.
                    let is_hi = matches!(op2, 0x68 | 0x69 | 0x6A | 0x6D);
                    CPU64.reg_xmm[dst] = match op2 & 0x07 {
                        0 => {
                            let mut db = [0u8; 16];
                            let mut sb = [0u8; 16];
                            for i in 0..4 {
                                db[i * 4..i * 4 + 4].copy_from_slice(&d.i32[i].to_le_bytes());
                                sb[i * 4..i * 4 + 4].copy_from_slice(&s.i32[i].to_le_bytes());
                            }
                            let base = if is_hi { 8 } else { 0 };
                            let mut out = [0u8; 16];
                            for k in 0..8 {
                                out[k * 2] = db[base + k];
                                out[k * 2 + 1] = sb[base + k];
                            }
                            reg128 {
                                i32: [
                                    i32::from_le_bytes(out[0..4].try_into().unwrap()),
                                    i32::from_le_bytes(out[4..8].try_into().unwrap()),
                                    i32::from_le_bytes(out[8..12].try_into().unwrap()),
                                    i32::from_le_bytes(out[12..16].try_into().unwrap()),
                                ],
                            }
                        },
                        1 => {
                            let mut dw = [0u16; 8];
                            let mut sw = [0u16; 8];
                            for i in 0..4 {
                                dw[i * 2] = d.i32[i] as u16;
                                dw[i * 2 + 1] = ((d.i32[i] as u32) >> 16) as u16;
                                sw[i * 2] = s.i32[i] as u16;
                                sw[i * 2 + 1] = ((s.i32[i] as u32) >> 16) as u16;
                            }
                            let base = if is_hi { 4 } else { 0 };
                            reg128 {
                                i32: [
                                    ((dw[base] as u32) | ((sw[base] as u32) << 16)) as i32,
                                    ((dw[base + 1] as u32) | ((sw[base + 1] as u32) << 16)) as i32,
                                    ((dw[base + 2] as u32) | ((sw[base + 2] as u32) << 16)) as i32,
                                    ((dw[base + 3] as u32) | ((sw[base + 3] as u32) << 16)) as i32,
                                ],
                            }
                        },
                        2 => {
                            if is_hi {
                                reg128 { i32: [d.i32[2], s.i32[2], d.i32[3], s.i32[3]] }
                            }
                            else {
                                reg128 { i32: [d.i32[0], s.i32[0], d.i32[1], s.i32[1]] }
                            }
                        },
                        _ => {
                            if is_hi {
                                reg128 { i32: [d.i32[2], d.i32[3], s.i32[2], s.i32[3]] }
                            }
                            else {
                                reg128 { i32: [d.i32[0], d.i32[1], s.i32[0], s.i32[1]] }
                            }
                        },
                    };
                    Ok(true)
                },
                0x63 | 0x67 | 0x6B if op_size_66 => {
                    // PACKSSWB (63), PACKUSWB (67), PACKSSDW (6B)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = CPU64.reg_xmm[dst];
                    if op2 == 0x6B {
                        let sat = |v: i32| v.clamp(i16::MIN as i32, i16::MAX as i32) as i16 as u16;
                        CPU64.reg_xmm[dst] = reg128 {
                            i32: [
                                ((sat(d.i32[0]) as u32) | ((sat(d.i32[1]) as u32) << 16)) as i32,
                                ((sat(d.i32[2]) as u32) | ((sat(d.i32[3]) as u32) << 16)) as i32,
                                ((sat(s.i32[0]) as u32) | ((sat(s.i32[1]) as u32) << 16)) as i32,
                                ((sat(s.i32[2]) as u32) | ((sat(s.i32[3]) as u32) << 16)) as i32,
                            ],
                        };
                    }
                    else {
                        let unsigned = op2 == 0x67;
                        let mut out = [0u8; 16];
                        let mut put_w = |idx: usize, w: i16| {
                            out[idx] = if unsigned {
                                w.clamp(0, 255) as u8
                            }
                            else {
                                w.clamp(-128, 127) as i8 as u8
                            };
                        };
                        for i in 0..4 {
                            put_w(i * 2, d.i32[i] as i16);
                            put_w(i * 2 + 1, ((d.i32[i] as u32) >> 16) as i16);
                            put_w(8 + i * 2, s.i32[i] as i16);
                            put_w(8 + i * 2 + 1, ((s.i32[i] as u32) >> 16) as i16);
                        }
                        for i in 0..4 {
                            CPU64.reg_xmm[dst].i32[i] =
                                i32::from_le_bytes(out[i * 4..i * 4 + 4].try_into().unwrap());
                        }
                    }
                    Ok(true)
                },
                0xD5 | 0xE4 | 0xE5 | 0xF4 if op_size_66 => {
                    // PMULLW (D5), PMULHUW (E4), PMULHW (E5), PMULUDQ (F4)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = CPU64.reg_xmm[dst];
                    if op2 == 0xF4 {
                        let p0 = (d.i32[0] as u32 as u64) * (s.i32[0] as u32 as u64);
                        let p1 = (d.i32[2] as u32 as u64) * (s.i32[2] as u32 as u64);
                        CPU64.reg_xmm[dst] = reg128 {
                            i32: [p0 as i32, (p0 >> 32) as i32, p1 as i32, (p1 >> 32) as i32],
                        };
                    }
                    else {
                        for i in 0..4 {
                            let a0 = d.i32[i] as u16;
                            let a1 = ((d.i32[i] as u32) >> 16) as u16;
                            let b0 = s.i32[i] as u16;
                            let b1 = ((s.i32[i] as u32) >> 16) as u16;
                            let mul16 = |x: u16, y: u16| -> u16 {
                                match op2 {
                                    0xD5 => x.wrapping_mul(y),
                                    0xE4 => (((x as u32) * (y as u32)) >> 16) as u16,
                                    _ => (((x as i16 as i32) * (y as i16 as i32)) >> 16) as u16,
                                }
                            };
                            let r0 = mul16(a0, b0) as u32;
                            let r1 = mul16(a1, b1) as u32;
                            CPU64.reg_xmm[dst].i32[i] = (r0 | (r1 << 16)) as i32;
                        }
                    }
                    Ok(true)
                },
                0xDA | 0xDE | 0xEA | 0xEE if op_size_66 => {
                    // PMINUB (DA), PMAXUB (DE), PMINSW (EA), PMAXSW (EE)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = &mut CPU64.reg_xmm[dst];
                    if op2 == 0xDA || op2 == 0xDE {
                        let is_max = op2 == 0xDE;
                        for i in 0..4 {
                            let a = (d.i32[i] as u32).to_le_bytes();
                            let b = (s.i32[i] as u32).to_le_bytes();
                            let mut out = [0u8; 4];
                            for k in 0..4 {
                                out[k] = if is_max { a[k].max(b[k]) } else { a[k].min(b[k]) };
                            }
                            d.i32[i] = u32::from_le_bytes(out) as i32;
                        }
                    }
                    else {
                        let is_max = op2 == 0xEE;
                        for i in 0..4 {
                            let a0 = d.i32[i] as i16;
                            let a1 = ((d.i32[i] as u32) >> 16) as i16;
                            let b0 = s.i32[i] as i16;
                            let b1 = ((s.i32[i] as u32) >> 16) as i16;
                            let r0 = (if is_max { a0.max(b0) } else { a0.min(b0) }) as u16 as u32;
                            let r1 = (if is_max { a1.max(b1) } else { a1.min(b1) }) as u16 as u32;
                            d.i32[i] = (r0 | (r1 << 16)) as i32;
                        }
                    }
                    Ok(true)
                },
                0xF6 if op_size_66 => {
                    // PSADBW xmm1, xmm2/m128
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = CPU64.reg_xmm[dst];
                    let mut sum_lo = 0u32;
                    let mut sum_hi = 0u32;
                    for i in 0..4 {
                        let a = (d.i32[i] as u32).to_le_bytes();
                        let b = (s.i32[i] as u32).to_le_bytes();
                        let diff: u32 = (0..4).map(|k| a[k].abs_diff(b[k]) as u32).sum();
                        if i < 2 {
                            sum_lo += diff;
                        }
                        else {
                            sum_hi += diff;
                        }
                    }
                    CPU64.reg_xmm[dst] = reg128 {
                        i32: [sum_lo as i32, 0, sum_hi as i32, 0],
                    };
                    Ok(true)
                },
                0x5B => {
                    // CVTDQ2PS (!66,!F3), CVTPS2DQ (66), CVTTPS2DQ (F3)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    for i in 0..4 {
                        CPU64.reg_xmm[dst].i32[i] = if op_size_66 {
                            let f = f32::from_bits(s.i32[i] as u32).round_ties_even();
                            if f.is_nan() || f >= 2147483648.0 || f < -2147483648.0 {
                                i32::MIN
                            }
                            else {
                                f as i32
                            }
                        }
                        else if rep_f3 {
                            let f = f32::from_bits(s.i32[i] as u32);
                            if f.is_nan() || f >= 2147483648.0 || f < -2147483648.0 {
                                i32::MIN
                            }
                            else {
                                f as i32
                            }
                        }
                        else {
                            (s.i32[i] as f32).to_bits() as i32
                        };
                    }
                    Ok(true)
                },
                0xE6 if op_size_66 || rep_f2 || rep_f3 => {
                    // CVTTPD2DQ (66), CVTPD2DQ (F2), CVTDQ2PD (F3)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    if rep_f3 {
                        let lo = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32) as usize;
                            (CPU64.reg_xmm[rm].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, *cpl == 3)?
                        };
                        let d0 = (lo as i32 as f64).to_bits();
                        let d1 = (((lo >> 32) as i32) as f64).to_bits();
                        CPU64.reg_xmm[dst] = reg128 {
                            i32: [d0 as i32, (d0 >> 32) as i32, d1 as i32, (d1 >> 32) as i32],
                        };
                    }
                    else {
                        let Some(s) =
                            read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                        else {
                            return Ok(true);
                        };
                        let f0 = f64::from_bits(
                            (s.i32[0] as u32 as u64) | ((s.i32[1] as u32 as u64) << 32),
                        );
                        let f1 = f64::from_bits(
                            (s.i32[2] as u32 as u64) | ((s.i32[3] as u32 as u64) << 32),
                        );
                        let cvt = |v: f64| -> i32 {
                            let x = if op_size_66 { v } else { v.round_ties_even() };
                            if x.is_nan() || x >= 2147483648.0 || x < -2147483648.0 {
                                i32::MIN
                            }
                            else {
                                x as i32
                            }
                        };
                        CPU64.reg_xmm[dst] = reg128 {
                            i32: [cvt(f0), cvt(f1), 0, 0],
                        };
                    }
                    Ok(true)
                },
                0x78 | 0x79 if !op_size_66 && !rep_f2 && !rep_f3 => {
                    // VMX: VMREAD r/m64, r64 (78) / VMWRITE r64, r/m64 (79)
                    let modrm = fetch_u8_rip()?;
                    if *cpl != 0 {
                        trigger_gp(0);
                        return Ok(true);
                    }
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let slot_idx = |enc: u64| -> usize { ((enc ^ (enc >> 8)) & 0x7F) as usize };
                    if op2 == 0x78 {
                        let enc = CPU64.read_reg64(reg);
                        let val = CPU64.vmcs_fields[slot_idx(enc)];
                        if (modrm >> 6) == 3 {
                            CPU64.write_reg64(rex.extend_rm((modrm & 7) as u32), val);
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            write_u64_vaddr_with_user(addr, val, false)?;
                        }
                    }
                    else {
                        let enc = CPU64.read_reg64(reg);
                        let val = if (modrm >> 6) == 3 {
                            CPU64.read_reg64(rex.extend_rm((modrm & 7) as u32))
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, false)?
                        };
                        CPU64.vmcs_fields[slot_idx(enc)] = val;
                    }
                    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    f &= !((1 << 0) | (1 << 6));
                    CPU64.rflags = f;
                    CPU64.lazy_flags.set_materialized(f);
                    Ok(true)
                },
                0x64 | 0x65 | 0x66 | 0x74 | 0x75 | 0x76 if op_size_66 => {
                    // PCMPGTB/W/D (64/65/66) and PCMPEQB/W/D (74/75/76)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = &mut CPU64.reg_xmm[dst];
                    let is_eq = op2 >= 0x74;
                    match op2 & 3 {
                        0 => {
                            for i in 0..4 {
                                let a = (d.i32[i] as u32).to_le_bytes();
                                let b = (s.i32[i] as u32).to_le_bytes();
                                let mut out = [0u8; 4];
                                for k in 0..4 {
                                    let hit = if is_eq {
                                        a[k] == b[k]
                                    }
                                    else {
                                        (a[k] as i8) > (b[k] as i8)
                                    };
                                    out[k] = if hit { 0xFF } else { 0 };
                                }
                                d.i32[i] = u32::from_le_bytes(out) as i32;
                            }
                        },
                        1 => {
                            for i in 0..4 {
                                let a0 = d.i32[i] as i16;
                                let a1 = ((d.i32[i] as u32) >> 16) as i16;
                                let b0 = s.i32[i] as i16;
                                let b1 = ((s.i32[i] as u32) >> 16) as i16;
                                let r0 = if if is_eq { a0 == b0 } else { a0 > b0 } { 0xFFFFu32 } else { 0 };
                                let r1 = if if is_eq { a1 == b1 } else { a1 > b1 } { 0xFFFFu32 } else { 0 };
                                d.i32[i] = (r0 | (r1 << 16)) as i32;
                            }
                        },
                        _ => {
                            for i in 0..4 {
                                let hit = if is_eq {
                                    d.i32[i] == s.i32[i]
                                }
                                else {
                                    d.i32[i] > s.i32[i]
                                };
                                d.i32[i] = if hit { -1 } else { 0 };
                            }
                        },
                    }
                    Ok(true)
                },
                0xD6 if op_size_66 => {
                    // MOVQ xmm2/m64, xmm1
                    let modrm = fetch_u8_rip()?;
                    let src = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let lo = (CPU64.reg_xmm[src as usize].i32[0] as u32 as u64)
                        | ((CPU64.reg_xmm[src as usize].i32[1] as u32 as u64) << 32);
                    if (modrm >> 6) == 3 {
                        let dst = rex.extend_rm((modrm & 7) as u32);
                        CPU64.reg_xmm[dst as usize] = reg128 {
                            i32: [lo as i32, (lo >> 32) as i32, 0, 0],
                        };
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        write_u64_vaddr_with_user(addr, lo, *cpl == 3)?;
                    }
                    Ok(true)
                },
                0x14 | 0x15 if !rep_f2 && !rep_f3 => {
                    // UNPCKLPS/UNPCKLPD (0x14) and UNPCKHPS/UNPCKHPD (0x15)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = CPU64.reg_xmm[dst];
                    CPU64.reg_xmm[dst] = match (op_size_66, op2) {
                        (false, 0x14) => reg128 { i32: [d.i32[0], s.i32[0], d.i32[1], s.i32[1]] },
                        (false, _) => reg128 { i32: [d.i32[2], s.i32[2], d.i32[3], s.i32[3]] },
                        (true, 0x14) => reg128 { i32: [d.i32[0], d.i32[1], s.i32[0], s.i32[1]] },
                        (true, _) => reg128 { i32: [d.i32[2], d.i32[3], s.i32[2], s.i32[3]] },
                    };
                    Ok(true)
                },
                0x70 if op_size_66 || rep_f2 || rep_f3 => {
                    // PSHUFD (66), PSHUFLW (F2), PSHUFHW (F3)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let imm = fetch_u8_rip()? as usize;
                    if op_size_66 {
                        CPU64.reg_xmm[dst] = reg128 {
                            i32: [
                                s.i32[imm & 3],
                                s.i32[(imm >> 2) & 3],
                                s.i32[(imm >> 4) & 3],
                                s.i32[(imm >> 6) & 3],
                            ],
                        };
                    }
                    else if rep_f2 {
                        let w = [
                            s.i32[0] as u16,
                            ((s.i32[0] as u32) >> 16) as u16,
                            s.i32[1] as u16,
                            ((s.i32[1] as u32) >> 16) as u16,
                        ];
                        let p0 = (w[imm & 3] as u32) | ((w[(imm >> 2) & 3] as u32) << 16);
                        let p1 = (w[(imm >> 4) & 3] as u32) | ((w[(imm >> 6) & 3] as u32) << 16);
                        CPU64.reg_xmm[dst] = reg128 {
                            i32: [p0 as i32, p1 as i32, s.i32[2], s.i32[3]],
                        };
                    }
                    else {
                        let w = [
                            s.i32[2] as u16,
                            ((s.i32[2] as u32) >> 16) as u16,
                            s.i32[3] as u16,
                            ((s.i32[3] as u32) >> 16) as u16,
                        ];
                        let p2 = (w[imm & 3] as u32) | ((w[(imm >> 2) & 3] as u32) << 16);
                        let p3 = (w[(imm >> 4) & 3] as u32) | ((w[(imm >> 6) & 3] as u32) << 16);
                        CPU64.reg_xmm[dst] = reg128 {
                            i32: [s.i32[0], s.i32[1], p2 as i32, p3 as i32],
                        };
                    }
                    Ok(true)
                },
                0xB8 if rep_f3 => {
                    // POPCNT r16/32/64, r/m16/32/64
                    let is_16 = op_size_66 && !rex.w;
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    let val = if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        if rex.w {
                            CPU64.read_reg64(rm)
                        }
                        else if is_16 {
                            CPU64.read_reg16(rm) as u64
                        }
                        else {
                            CPU64.read_reg32(rm) as u64
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        if rex.w {
                            read_u64_vaddr_with_user(addr, user)?
                        }
                        else if is_16 {
                            read_u16_vaddr_with_user(addr, user)? as u64
                        }
                        else {
                            read_u32_vaddr_with_user(addr, user)? as u64
                        }
                    };
                    let cnt = if rex.w {
                        val.count_ones() as u64
                    }
                    else if is_16 {
                        (val as u16).count_ones() as u64
                    }
                    else {
                        (val as u32).count_ones() as u64
                    };
                    if rex.w {
                        CPU64.write_reg64(dst, cnt);
                    }
                    else if is_16 {
                        CPU64.write_reg16(dst, cnt as u16);
                    }
                    else {
                        CPU64.write_reg32(dst, cnt as u32);
                    }
                    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    f &= !((1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 11));
                    if cnt == 0 {
                        f |= 1 << 6;
                    }
                    CPU64.rflags = f;
                    CPU64.lazy_flags.set_materialized(f);
                    Ok(true)
                },
                0xD0 if op_size_66 || rep_f2 => {
                    // ADDSUBPD (66) / ADDSUBPS (F2) (SSE3)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = CPU64.reg_xmm[dst];
                    CPU64.reg_xmm[dst] = if op_size_66 {
                        let d0 = f64::from_bits((d.i32[0] as u32 as u64) | ((d.i32[1] as u32 as u64) << 32));
                        let d1 = f64::from_bits((d.i32[2] as u32 as u64) | ((d.i32[3] as u32 as u64) << 32));
                        let s0 = f64::from_bits((s.i32[0] as u32 as u64) | ((s.i32[1] as u32 as u64) << 32));
                        let s1 = f64::from_bits((s.i32[2] as u32 as u64) | ((s.i32[3] as u32 as u64) << 32));
                        let r0 = (d0 - s0).to_bits();
                        let r1 = (d1 + s1).to_bits();
                        reg128 { i32: [r0 as i32, (r0 >> 32) as i32, r1 as i32, (r1 >> 32) as i32] }
                    }
                    else {
                        reg128 {
                            i32: [
                                (f32::from_bits(d.i32[0] as u32) - f32::from_bits(s.i32[0] as u32)).to_bits() as i32,
                                (f32::from_bits(d.i32[1] as u32) + f32::from_bits(s.i32[1] as u32)).to_bits() as i32,
                                (f32::from_bits(d.i32[2] as u32) - f32::from_bits(s.i32[2] as u32)).to_bits() as i32,
                                (f32::from_bits(d.i32[3] as u32) + f32::from_bits(s.i32[3] as u32)).to_bits() as i32,
                            ],
                        }
                    };
                    Ok(true)
                },
                0xF0 if rep_f2 => {
                    // LDDQU xmm, m128 (SSE3 unaligned 128-bit load)
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) == 3 {
                        crate::cpu::cpu::trigger_ud();
                        return Ok(true);
                    }
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                    // puede cruzar pagina (antes se traducia solo el principio)
                    CPU64.reg_xmm[dst] = read_u128_vaddr(addr, *cpl == 3)?;
                    Ok(true)
                },
                0x7C | 0x7D if op_size_66 || rep_f2 => {
                    // HADDPD/HSUBPD (66) and HADDPS/HSUBPS (F2)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = CPU64.reg_xmm[dst];
                    let is_sub = op2 == 0x7D;
                    CPU64.reg_xmm[dst] = if op_size_66 {
                        let d0 = f64::from_bits((d.i32[0] as u32 as u64) | ((d.i32[1] as u32 as u64) << 32));
                        let d1 = f64::from_bits((d.i32[2] as u32 as u64) | ((d.i32[3] as u32 as u64) << 32));
                        let s0 = f64::from_bits((s.i32[0] as u32 as u64) | ((s.i32[1] as u32 as u64) << 32));
                        let s1 = f64::from_bits((s.i32[2] as u32 as u64) | ((s.i32[3] as u32 as u64) << 32));
                        let r0 = (if is_sub { d0 - d1 } else { d0 + d1 }).to_bits();
                        let r1 = (if is_sub { s0 - s1 } else { s0 + s1 }).to_bits();
                        reg128 {
                            i32: [r0 as i32, (r0 >> 32) as i32, r1 as i32, (r1 >> 32) as i32],
                        }
                    }
                    else {
                        let df = [
                            f32::from_bits(d.i32[0] as u32),
                            f32::from_bits(d.i32[1] as u32),
                            f32::from_bits(d.i32[2] as u32),
                            f32::from_bits(d.i32[3] as u32),
                        ];
                        let sf = [
                            f32::from_bits(s.i32[0] as u32),
                            f32::from_bits(s.i32[1] as u32),
                            f32::from_bits(s.i32[2] as u32),
                            f32::from_bits(s.i32[3] as u32),
                        ];
                        reg128 {
                            i32: [
                                (if is_sub { df[0] - df[1] } else { df[0] + df[1] }).to_bits() as i32,
                                (if is_sub { df[2] - df[3] } else { df[2] + df[3] }).to_bits() as i32,
                                (if is_sub { sf[0] - sf[1] } else { sf[0] + sf[1] }).to_bits() as i32,
                                (if is_sub { sf[2] - sf[3] } else { sf[2] + sf[3] }).to_bits() as i32,
                            ],
                        }
                    };
                    Ok(true)
                },
                0x38 => {
                    // 3-byte opcodes: 0F 38 xx
                    let op3 = fetch_u8_rip()?;
                    set_cur_opcode(2, op3);
                    match op3 {
                        0x41 if op_size_66 => {
                            // PHMINPOSUW: minimo u16 (indice mas bajo en empate) -> [15:0], indice -> [18:16]
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(sv) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)? else {
                                return Ok(true);
                            };
                            let (mut mn, mut idx) = (u16::MAX, 0usize);
                            unsafe {
                                for i in 0..8 {
                                    if sv.u16[i] < mn || i == 0 {
                                        if i == 0 || sv.u16[i] < mn {
                                            mn = sv.u16[i];
                                            idx = i;
                                        }
                                    }
                                }
                            }
                            CPU64.reg_xmm[dst] = reg128 { u64: [mn as u64 | ((idx as u64) << 16), 0] };
                            Ok(true)
                        },
                        0x80 | 0x81 if op_size_66 => {
                            // VMX: INVEPT (80) / INVVPID (81)
                            let modrm = fetch_u8_rip()?;
                            if *cpl != 0 {
                                trigger_gp(0);
                            }
                            else {
                                let _ = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                                crate::paging::mmu64::tlb64_clear_all();
                                let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                                f &= !((1 << 0) | (1 << 6));
                                CPU64.rflags = f;
                                CPU64.lazy_flags.set_materialized(f);
                            }
                            Ok(true)
                        },
                        0x00 | 0x04 | 0x0B if !op_size_66 && !rep_f2 && !rep_f3 => {
                            // PSHUFB (00), PMADDUBSW (04), PMULHRSW (0B) mm, mm/m64
                            let modrm = fetch_u8_rip()?;
                            let (dst, d, sv) = mmx_ssse3_operands(modrm, rex, addr_size_67, seg_override)?;
                            let db = d.to_le_bytes();
                            let sb = sv.to_le_bytes();
                            let mut out = [0u8; 8];
                            match op3 {
                                0x00 => {
                                    for i in 0..8 {
                                        out[i] = if sb[i] & 0x80 != 0 { 0 } else { db[(sb[i] & 7) as usize] };
                                    }
                                },
                                0x04 => {
                                    for i in 0..4 {
                                        let v = db[2 * i] as i32 * (sb[2 * i] as i8) as i32
                                            + db[2 * i + 1] as i32 * (sb[2 * i + 1] as i8) as i32;
                                        let v = v.clamp(-32768, 32767) as i16;
                                        out[2 * i..2 * i + 2].copy_from_slice(&v.to_le_bytes());
                                    }
                                },
                                _ => {
                                    for i in 0..4 {
                                        let a = i16::from_le_bytes([db[2 * i], db[2 * i + 1]]) as i32;
                                        let b = i16::from_le_bytes([sb[2 * i], sb[2 * i + 1]]) as i32;
                                        let v = (((a * b) >> 14) + 1) >> 1;
                                        out[2 * i..2 * i + 2].copy_from_slice(&(v as i16).to_le_bytes());
                                    }
                                },
                            }
                            crate::cpu::cpu::write_mmx_reg64(dst, u64::from_le_bytes(out));
                            Ok(true)
                        },
                        0x00 if op_size_66 => {
                            // PSHUFB xmm1, xmm2/m128 (SSSE3)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let d = CPU64.reg_xmm[dst];
                            let mut src_bytes = [0u8; 16];
                            let mut dst_bytes = [0u8; 16];
                            for i in 0..4 {
                                dst_bytes[i * 4..i * 4 + 4].copy_from_slice(&d.i32[i].to_le_bytes());
                                src_bytes[i * 4..i * 4 + 4].copy_from_slice(&s.i32[i].to_le_bytes());
                            }
                            let mut out = [0u8; 16];
                            for i in 0..16 {
                                let ctrl = src_bytes[i];
                                out[i] = if (ctrl & 0x80) != 0 {
                                    0
                                }
                                else {
                                    dst_bytes[(ctrl & 0x0F) as usize]
                                };
                            }
                            for i in 0..4 {
                                CPU64.reg_xmm[dst].i32[i] =
                                    i32::from_le_bytes(out[i * 4..i * 4 + 4].try_into().unwrap());
                            }
                            Ok(true)
                        },
                        0x01 | 0x02 | 0x04 | 0x05 | 0x06 | 0x08 | 0x09 | 0x0A | 0x0B | 0x1C | 0x1D | 0x1E if op_size_66 => {
                            // SSSE3: PHADDW/D (01/02), PMADDUBSW (04), PHSUBW/D (05/06),
                            // PSIGNB/W/D (08/09/0A), PMULHRSW (0B), PABSB/W/D (1C/1D/1E)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let d = CPU64.reg_xmm[dst];
                            let db = reg128_to_bytes(d);
                            let sb = reg128_to_bytes(s);
                            let w_at = |b: &[u8; 16], i: usize| -> i16 {
                                i16::from_le_bytes([b[i * 2], b[i * 2 + 1]])
                            };
                            let mut out = reg128 { i32: [0; 4] };
                            match op3 {
                                0x01 | 0x05 => {
                                    let mut ob = [0u8; 16];
                                    for i in 0..4 {
                                        let a = w_at(&db, i * 2);
                                        let b = w_at(&db, i * 2 + 1);
                                        let c = w_at(&sb, i * 2);
                                        let e = w_at(&sb, i * 2 + 1);
                                        let r0 = if op3 == 0x01 { a.wrapping_add(b) } else { a.wrapping_sub(b) };
                                        let r1 = if op3 == 0x01 { c.wrapping_add(e) } else { c.wrapping_sub(e) };
                                        ob[i * 2..i * 2 + 2].copy_from_slice(&r0.to_le_bytes());
                                        ob[8 + i * 2..10 + i * 2].copy_from_slice(&r1.to_le_bytes());
                                    }
                                    out = bytes_to_reg128(ob);
                                },
                                0x02 | 0x06 => {
                                    for i in 0..2 {
                                        let r0 = if op3 == 0x02 {
                                            d.i32[i * 2].wrapping_add(d.i32[i * 2 + 1])
                                        }
                                        else {
                                            d.i32[i * 2].wrapping_sub(d.i32[i * 2 + 1])
                                        };
                                        let r1 = if op3 == 0x02 {
                                            s.i32[i * 2].wrapping_add(s.i32[i * 2 + 1])
                                        }
                                        else {
                                            s.i32[i * 2].wrapping_sub(s.i32[i * 2 + 1])
                                        };
                                        out.i32[i] = r0;
                                        out.i32[i + 2] = r1;
                                    }
                                },
                                0x04 => {
                                    let mut ob = [0u8; 16];
                                    for i in 0..8 {
                                        let p0 = (db[i * 2] as i32) * ((sb[i * 2] as i8) as i32);
                                        let p1 = (db[i * 2 + 1] as i32) * ((sb[i * 2 + 1] as i8) as i32);
                                        let sat = (p0 + p1).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                                        ob[i * 2..i * 2 + 2].copy_from_slice(&sat.to_le_bytes());
                                    }
                                    out = bytes_to_reg128(ob);
                                },
                                0x08 | 0x1C => {
                                    let mut ob = [0u8; 16];
                                    for i in 0..16 {
                                        let dv = db[i] as i8;
                                        ob[i] = if op3 == 0x1C {
                                            // PABSB: valor absoluto del ORIGEN
                                            (sb[i] as i8).wrapping_abs() as u8
                                        }
                                        else {
                                            let sv = sb[i] as i8;
                                            (if sv < 0 { dv.wrapping_neg() } else if sv == 0 { 0 } else { dv }) as u8
                                        };
                                    }
                                    out = bytes_to_reg128(ob);
                                },
                                0x09 | 0x0B | 0x1D => {
                                    let mut ob = [0u8; 16];
                                    for i in 0..8 {
                                        let dw = w_at(&db, i);
                                        let sw = w_at(&sb, i);
                                        let rw = match op3 {
                                            0x1D => sw.wrapping_abs(), // PABSW: del origen
                                            0x0B => ((((dw as i32) * (sw as i32)) + 0x4000) >> 15) as i16,
                                            _ => if sw < 0 { dw.wrapping_neg() } else if sw == 0 { 0 } else { dw },
                                        };
                                        ob[i * 2..i * 2 + 2].copy_from_slice(&rw.to_le_bytes());
                                    }
                                    out = bytes_to_reg128(ob);
                                },
                                _ => {
                                    // 0x0A (PSIGND) | 0x1E (PABSD)
                                    for i in 0..4 {
                                        out.i32[i] = if op3 == 0x1E {
                                            s.i32[i].wrapping_abs() // PABSD: del origen
                                        }
                                        else if s.i32[i] < 0 {
                                            d.i32[i].wrapping_neg()
                                        }
                                        else if s.i32[i] == 0 {
                                            0
                                        }
                                        else {
                                            d.i32[i]
                                        };
                                    }
                                },
                            }
                            CPU64.reg_xmm[dst] = out;
                            Ok(true)
                        },
                        0x10 | 0x14 | 0x15 if op_size_66 => {
                            // PBLENDVB (10), BLENDVPS (14), BLENDVPD (15) using XMM0 mask
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let d = CPU64.reg_xmm[dst];
                            let m = CPU64.reg_xmm[0];
                            match op3 {
                                0x10 => {
                                    let mut db = reg128_to_bytes(d);
                                    let sb = reg128_to_bytes(s);
                                    let mb = reg128_to_bytes(m);
                                    for i in 0..16 {
                                        if (mb[i] & 0x80) != 0 {
                                            db[i] = sb[i];
                                        }
                                    }
                                    CPU64.reg_xmm[dst] = bytes_to_reg128(db);
                                },
                                0x14 => {
                                    for i in 0..4 {
                                        if (m.i32[i] as u32 & 0x8000_0000) != 0 {
                                            CPU64.reg_xmm[dst].i32[i] = s.i32[i];
                                        }
                                    }
                                },
                                _ => {
                                    for lane in 0..2 {
                                        if (m.i32[lane * 2 + 1] as u32 & 0x8000_0000) != 0 {
                                            CPU64.reg_xmm[dst].i32[lane * 2] = s.i32[lane * 2];
                                            CPU64.reg_xmm[dst].i32[lane * 2 + 1] = s.i32[lane * 2 + 1];
                                        }
                                    }
                                },
                            }
                            Ok(true)
                        },
                        0x17 if op_size_66 => {
                            // PTEST xmm1, xmm2/m128 (SSE4.1)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let d = CPU64.reg_xmm[dst];
                            let mut and_zero = true;
                            let mut andn_zero = true;
                            for i in 0..4 {
                                if (d.i32[i] & s.i32[i]) != 0 {
                                    and_zero = false;
                                }
                                if ((!d.i32[i]) & s.i32[i]) != 0 {
                                    andn_zero = false;
                                }
                            }
                            let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                            f &= !((1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 11));
                            if andn_zero {
                                f |= 1 << 0;
                            }
                            if and_zero {
                                f |= 1 << 6;
                            }
                            CPU64.rflags = f;
                            CPU64.lazy_flags.set_materialized(f);
                            Ok(true)
                        },
                        0x20..=0x25 | 0x30..=0x35 if op_size_66 => {
                            // SSE4.1 PMOVSX* (20..25) and PMOVZX* (30..35)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let user = *cpl == 3;
                            let kind = op3 & 0x0F;
                            let sign_ext = (op3 & 0x10) == 0;
                            let src_bytes = if (modrm >> 6) == 3 {
                                reg128_to_bytes(CPU64.reg_xmm[rex.extend_rm((modrm & 7) as u32) as usize])
                            }
                            else {
                                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                                let mut b = [0u8; 16];
                                match kind {
                                    0 | 3 | 5 => {
                                        let q = read_u64_vaddr_with_user(addr, user)?;
                                        b[0..8].copy_from_slice(&q.to_le_bytes());
                                    },
                                    1 | 4 => {
                                        let d = read_u32_vaddr_with_user(addr, user)?;
                                        b[0..4].copy_from_slice(&d.to_le_bytes());
                                    },
                                    _ => {
                                        let w = read_u16_vaddr_with_user(addr, user)?;
                                        b[0..2].copy_from_slice(&w.to_le_bytes());
                                    },
                                }
                                b
                            };
                            let mut out = [0u8; 16];
                            match kind {
                                0 => {
                                    for i in 0..8 {
                                        let v = if sign_ext { (src_bytes[i] as i8) as i16 as u16 } else { src_bytes[i] as u16 };
                                        out[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
                                    }
                                },
                                1 => {
                                    for i in 0..4 {
                                        let v = if sign_ext { (src_bytes[i] as i8) as i32 as u32 } else { src_bytes[i] as u32 };
                                        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                                    }
                                },
                                2 => {
                                    for i in 0..2 {
                                        let v = if sign_ext { (src_bytes[i] as i8) as i64 as u64 } else { src_bytes[i] as u64 };
                                        out[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                                    }
                                },
                                3 => {
                                    for i in 0..4 {
                                        let w = u16::from_le_bytes([src_bytes[i * 2], src_bytes[i * 2 + 1]]);
                                        let v = if sign_ext { (w as i16) as i32 as u32 } else { w as u32 };
                                        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                                    }
                                },
                                4 => {
                                    for i in 0..2 {
                                        let w = u16::from_le_bytes([src_bytes[i * 2], src_bytes[i * 2 + 1]]);
                                        let v = if sign_ext { (w as i16) as i64 as u64 } else { w as u64 };
                                        out[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                                    }
                                },
                                _ => {
                                    for i in 0..2 {
                                        let d = u32::from_le_bytes(src_bytes[i * 4..i * 4 + 4].try_into().unwrap());
                                        let v = if sign_ext { (d as i32) as i64 as u64 } else { d as u64 };
                                        out[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                                    }
                                },
                            }
                            CPU64.reg_xmm[dst] = bytes_to_reg128(out);
                            Ok(true)
                        },
                        0x28 | 0x29 | 0x2A | 0x2B | 0x37..=0x3F if op_size_66 => {
                            // SSE4.1/4.2: PMULDQ (28), PCMPEQQ (29), MOVNTDQA (2A), PACKUSDW (2B),
                            // PCMPGTQ (37), PMINSB/SD/UW/UD (38..3B), PMAXSB/SD/UW/UD (3C..3F)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let d = CPU64.reg_xmm[dst];
                            let mut out = reg128 { i32: [0; 4] };
                            match op3 {
                                0x28 => {
                                    for lane in 0..2 {
                                        let p = (d.i32[lane * 2] as i64) * (s.i32[lane * 2] as i64);
                                        out.i32[lane * 2] = p as i32;
                                        out.i32[lane * 2 + 1] = (p >> 32) as i32;
                                    }
                                },
                                0x29 | 0x37 => {
                                    for lane in 0..2 {
                                        let dq = ((d.i32[lane * 2] as u32 as u64) | ((d.i32[lane * 2 + 1] as u32 as u64) << 32)) as i64;
                                        let sq = ((s.i32[lane * 2] as u32 as u64) | ((s.i32[lane * 2 + 1] as u32 as u64) << 32)) as i64;
                                        let m = if (op3 == 0x29 && dq == sq) || (op3 == 0x37 && dq > sq) { -1i32 } else { 0 };
                                        out.i32[lane * 2] = m;
                                        out.i32[lane * 2 + 1] = m;
                                    }
                                },
                                0x2A => {
                                    out = s;
                                },
                                0x2B => {
                                    let mut ob = [0u8; 16];
                                    for i in 0..4 {
                                        let w0 = d.i32[i].clamp(0, u16::MAX as i32) as u16;
                                        let w1 = s.i32[i].clamp(0, u16::MAX as i32) as u16;
                                        ob[i * 2..i * 2 + 2].copy_from_slice(&w0.to_le_bytes());
                                        ob[8 + i * 2..10 + i * 2].copy_from_slice(&w1.to_le_bytes());
                                    }
                                    out = bytes_to_reg128(ob);
                                },
                                0x38 | 0x3C => {
                                    let db = reg128_to_bytes(d);
                                    let sb = reg128_to_bytes(s);
                                    let mut ob = [0u8; 16];
                                    for i in 0..16 {
                                        let a = db[i] as i8;
                                        let b = sb[i] as i8;
                                        ob[i] = (if op3 == 0x38 { a.min(b) } else { a.max(b) }) as u8;
                                    }
                                    out = bytes_to_reg128(ob);
                                },
                                0x39 | 0x3D => {
                                    for i in 0..4 {
                                        out.i32[i] = if op3 == 0x39 { d.i32[i].min(s.i32[i]) } else { d.i32[i].max(s.i32[i]) };
                                    }
                                },
                                0x3A | 0x3E => {
                                    let db = reg128_to_bytes(d);
                                    let sb = reg128_to_bytes(s);
                                    let mut ob = [0u8; 16];
                                    for i in 0..8 {
                                        let a = u16::from_le_bytes([db[i * 2], db[i * 2 + 1]]);
                                        let b = u16::from_le_bytes([sb[i * 2], sb[i * 2 + 1]]);
                                        let r = if op3 == 0x3A { a.min(b) } else { a.max(b) };
                                        ob[i * 2..i * 2 + 2].copy_from_slice(&r.to_le_bytes());
                                    }
                                    out = bytes_to_reg128(ob);
                                },
                                _ => {
                                    // 0x3B (PMINUD) | 0x3F (PMAXUD)
                                    for i in 0..4 {
                                        let a = d.i32[i] as u32;
                                        let b = s.i32[i] as u32;
                                        out.i32[i] = (if op3 == 0x3B { a.min(b) } else { a.max(b) }) as i32;
                                    }
                                },
                            }
                            CPU64.reg_xmm[dst] = out;
                            Ok(true)
                        },
                        0x40 if op_size_66 => {
                            // PMULLD xmm1, xmm2/m128 (SSE4.1)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            for i in 0..4 {
                                CPU64.reg_xmm[dst].i32[i] =
                                    CPU64.reg_xmm[dst].i32[i].wrapping_mul(s.i32[i]);
                            }
                            Ok(true)
                        },
                        0xC8..=0xCD if !op_size_66 && !rep_f2 && !rep_f3 => {
                            // SHA-1 / SHA-256: SHA1NEXTE (C8), SHA1MSG1 (C9), SHA1MSG2 (CA),
                            // SHA256RNDS2 (CB), SHA256MSG1 (CC), SHA256MSG2 (CD)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let d = CPU64.reg_xmm[dst];
                            let mut out = reg128 { i32: [0; 4] };
                            match op3 {
                                0xC8 => {
                                    // SHA1NEXTE
                                    out.i32[0] = s.i32[0];
                                    out.i32[1] = s.i32[1];
                                    out.i32[2] = s.i32[2];
                                    out.i32[3] = (s.i32[3] as u32).wrapping_add((d.i32[3] as u32).rotate_left(30)) as i32;
                                },
                                0xC9 => {
                                    // SHA1MSG1 (Intel SDM): W0..W3 = SRC1[127:0] (W0 = bits 127:96),
                                    // W4,W5 = SRC2[127:64]. DEST = {W2^W0, W3^W1, W4^W2, W5^W3}.
                                    out.i32[3] = d.i32[1] ^ d.i32[3];
                                    out.i32[2] = d.i32[0] ^ d.i32[2];
                                    out.i32[1] = s.i32[3] ^ d.i32[1];
                                    out.i32[0] = s.i32[2] ^ d.i32[0];
                                },
                                0xCA => {
                                    // SHA1MSG2 (Intel SDM): W13..W15 = SRC2[95:0];
                                    // W16 = (SRC1[127:96]^W13) rol 1, W17 = (SRC1[95:64]^W14) rol 1,
                                    // W18 = (SRC1[63:32]^W15) rol 1, W19 = (SRC1[31:0]^W16) rol 1.
                                    let w16 = ((d.i32[3] ^ s.i32[2]) as u32).rotate_left(1);
                                    let w17 = ((d.i32[2] ^ s.i32[1]) as u32).rotate_left(1);
                                    let w18 = ((d.i32[1] ^ s.i32[0]) as u32).rotate_left(1);
                                    let w19 = ((d.i32[0] as u32) ^ w16).rotate_left(1);
                                    out.i32[3] = w16 as i32;
                                    out.i32[2] = w17 as i32;
                                    out.i32[1] = w18 as i32;
                                    out.i32[0] = w19 as i32;
                                },
                                0xCB => {
                                    // SHA256RNDS2 (uses XMM0[0..1] as WK0, WK1)
                                    let ch = |x: u32, y: u32, z: u32| -> u32 { (x & y) ^ ((!x) & z) };
                                    let maj = |x: u32, y: u32, z: u32| -> u32 { (x & y) ^ (x & z) ^ (y & z) };
                                    let s0 = |x: u32| -> u32 { x.rotate_right(2) ^ x.rotate_right(13) ^ x.rotate_right(22) };
                                    let s1 = |x: u32| -> u32 { x.rotate_right(6) ^ x.rotate_right(11) ^ x.rotate_right(25) };
                                    let mut a = s.i32[3] as u32;
                                    let mut b = s.i32[2] as u32;
                                    let mut c = d.i32[3] as u32;
                                    let mut d_w = d.i32[2] as u32;
                                    let mut e = s.i32[1] as u32;
                                    let mut f = s.i32[0] as u32;
                                    let mut g = d.i32[1] as u32;
                                    let mut h = d.i32[0] as u32;
                                    for r in 0..2 {
                                        let wk = CPU64.reg_xmm[0].i32[r] as u32;
                                        let t1 = h.wrapping_add(s1(e)).wrapping_add(ch(e, f, g)).wrapping_add(wk);
                                        let t2 = s0(a).wrapping_add(maj(a, b, c));
                                        let new_e = d_w.wrapping_add(t1);
                                        let new_a = t1.wrapping_add(t2);
                                        h = g; g = f; f = e; e = new_e;
                                        d_w = c; c = b; b = a; a = new_a;
                                    }
                                    out.i32[0] = f as i32;
                                    out.i32[1] = e as i32;
                                    out.i32[2] = b as i32;
                                    out.i32[3] = a as i32;
                                },
                                0xCC => {
                                    // SHA256MSG1
                                    let sig0 = |x: u32| -> u32 { x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3) };
                                    let w = [d.i32[0] as u32, d.i32[1] as u32, d.i32[2] as u32, d.i32[3] as u32, s.i32[0] as u32];
                                    for i in 0..4 {
                                        out.i32[i] = w[i].wrapping_add(sig0(w[i + 1])) as i32;
                                    }
                                },
                                _ => {
                                    // SHA256MSG2
                                    let sig1 = |x: u32| -> u32 { x.rotate_right(17) ^ x.rotate_right(19) ^ (x >> 10) };
                                    let w0 = (d.i32[0] as u32).wrapping_add(sig1(s.i32[2] as u32));
                                    let w1 = (d.i32[1] as u32).wrapping_add(sig1(s.i32[3] as u32));
                                    let w2 = (d.i32[2] as u32).wrapping_add(sig1(w0));
                                    let w3 = (d.i32[3] as u32).wrapping_add(sig1(w1));
                                    out.i32 = [w0 as i32, w1 as i32, w2 as i32, w3 as i32];
                                },
                            }
                            CPU64.reg_xmm[dst] = out;
                            Ok(true)
                        },
                        0xCF if op_size_66 => {
                            // GFNI: GF2P8MULB xmm1, xmm2/m128
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let db = reg128_to_bytes(CPU64.reg_xmm[dst]);
                            let sb = reg128_to_bytes(s);
                            let mut out = [0u8; 16];
                            for i in 0..16 {
                                out[i] = gf_mul(db[i], sb[i]);
                            }
                            CPU64.reg_xmm[dst] = bytes_to_reg128(out);
                            Ok(true)
                        },
                        0xDB | 0xDC | 0xDD | 0xDE | 0xDF if op_size_66 => {
                            // AES-NI: AESIMC (DB), AESENC (DC), AESENCLAST (DD), AESDEC (DE), AESDECLAST (DF)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            CPU64.reg_xmm[dst] = match op3 {
                                0xDB => bytes_to_reg128(aes_inv_mix_columns(reg128_to_bytes(s))),
                                0xDC => aes_enc_round(CPU64.reg_xmm[dst], s, false),
                                0xDD => aes_enc_round(CPU64.reg_xmm[dst], s, true),
                                0xDE => aes_dec_round(CPU64.reg_xmm[dst], s, false),
                                _ => aes_dec_round(CPU64.reg_xmm[dst], s, true),
                            };
                            Ok(true)
                        },
                        0x82 if op_size_66 => {
                            // INVPCID r64, m128
                            let modrm = fetch_u8_rip()?;
                            if *cpl != 0 || (modrm >> 6) == 3 {
                                trigger_gp(0);
                                return Ok(true);
                            }
                            let inv_type = CPU64.read_reg64(rex.extend_reg(((modrm >> 3) & 7) as u32));
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            let pcid = (read_u64_vaddr_with_user(addr, false)? & 0xFFF) as u16;
                            let target = read_u64_vaddr_with_user(addr.wrapping_add(8), false)?;
                            match inv_type {
                                0 => crate::paging::mmu64::tlb64_invlpg(target),
                                1 => crate::paging::mmu64::tlb64_clear_pcid(pcid),
                                2 => crate::paging::mmu64::tlb64_clear_all(),
                                3 => crate::paging::mmu64::tlb64_clear_non_global(),
                                _ => trigger_gp(0),
                            }
                            Ok(true)
                        },
                        0xF0 | 0xF1 if !rep_f2 => {
                            // MOVBE r16/32/64, m16/32/64 (F0) or m16/32/64, r16/32/64 (F1)
                            let modrm = fetch_u8_rip()?;
                            if (modrm >> 6) == 3 {
                                crate::cpu::cpu::trigger_ud();
                                return Ok(true);
                            }
                            let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            let user = *cpl == 3;
                            if op3 == 0xF0 {
                                if rex.w {
                                    CPU64.write_reg64(reg, read_u64_vaddr_with_user(addr, user)?.swap_bytes());
                                }
                                else if op_size_66 {
                                    CPU64.write_reg16(reg, read_u16_vaddr_with_user(addr, user)?.swap_bytes());
                                }
                                else {
                                    CPU64.write_reg32(reg, read_u32_vaddr_with_user(addr, user)?.swap_bytes());
                                }
                            }
                            else if rex.w {
                                write_u64_vaddr_with_user(addr, CPU64.read_reg64(reg).swap_bytes(), user)?;
                            }
                            else if op_size_66 {
                                write_u16_vaddr_with_user(addr, CPU64.read_reg16(reg).swap_bytes(), user)?;
                            }
                            else {
                                write_u32_vaddr_with_user(addr, CPU64.read_reg32(reg).swap_bytes(), user)?;
                            }
                            Ok(true)
                        },
                        0xF5 if !rep_f2 && !rep_f3 => {
                            // CET: WRSS (0F 38 F5) / WRUSS (66 0F 38 F5)
                            let modrm = fetch_u8_rip()?;
                            if (modrm >> 6) == 3 || (!op_size_66 && *cpl == 3) || (op_size_66 && *cpl != 0) {
                                if (modrm >> 6) == 3 {
                                    crate::cpu::cpu::trigger_ud();
                                }
                                else {
                                    trigger_gp(0);
                                }
                                return Ok(true);
                            }
                            let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            let user = op_size_66;
                            if rex.w {
                                write_u64_vaddr_with_user(addr, CPU64.read_reg64(reg), user)?;
                            }
                            else {
                                write_u32_vaddr_with_user(addr, CPU64.read_reg32(reg), user)?;
                            }
                            Ok(true)
                        },
                        0xF6 if op_size_66 || rep_f3 => {
                            // ADX: ADCX (66 0F 38 F6) and ADOX (F3 0F 38 F6)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                            let user = *cpl == 3;
                            let src = if (modrm >> 6) == 3 {
                                let rm = rex.extend_rm((modrm & 7) as u32);
                                if rex.w { CPU64.read_reg64(rm) } else { CPU64.read_reg32(rm) as u64 }
                            }
                            else {
                                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                                if rex.w { read_u64_vaddr_with_user(addr, user)? } else { read_u32_vaddr_with_user(addr, user)? as u64 }
                            };
                            let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                            let is_adox = rep_f3;
                            let c_in = if is_adox { (f >> 11) & 1 } else { f & 1 };
                            if rex.w {
                                let a = CPU64.read_reg64(dst) as u128;
                                let sum = a + (src as u128) + (c_in as u128);
                                CPU64.write_reg64(dst, sum as u64);
                                let c_out = (sum >> 64) as u64;
                                if is_adox {
                                    f = (f & !(1 << 11)) | ((c_out & 1) << 11);
                                }
                                else {
                                    f = (f & !1) | (c_out & 1);
                                }
                            }
                            else {
                                let a = CPU64.read_reg32(dst) as u64;
                                let sum = a + (src as u32 as u64) + c_in;
                                CPU64.write_reg32(dst, sum as u32);
                                let c_out = (sum >> 32) & 1;
                                if is_adox {
                                    f = (f & !(1 << 11)) | (c_out << 11);
                                }
                                else {
                                    f = (f & !1) | c_out;
                                }
                            }
                            CPU64.rflags = f;
                            CPU64.lazy_flags.set_materialized(f);
                            Ok(true)
                        },
                        0xF0 | 0xF1 if rep_f2 => {
                            // CRC32 r32/64, r/m8 (F0) or r/m16/32/64 (F1) (SSE4.2)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                            let user = *cpl == 3;
                            let mut crc = CPU64.read_reg32(dst);
                            let is_byte = op3 == 0xF0;
                            let is_16 = !is_byte && op_size_66 && !rex.w;
                            let mut feed_byte = |b: u8| {
                                crc ^= b as u32;
                                for _ in 0..8 {
                                    crc = if (crc & 1) != 0 {
                                        (crc >> 1) ^ 0x82F6_3B78
                                    }
                                    else {
                                        crc >> 1
                                    };
                                }
                            };
                            if is_byte {
                                let v = if (modrm >> 6) == 3 {
                                    CPU64.read_reg8(rex.extend_rm((modrm & 7) as u32), rex.present)
                                }
                                else {
                                    let addr = resolve_modrm64_with_op(
                                        modrm,
                                        rex,
                                        addr_size_67,
                                        seg_override,
                                    )?;
                                    let p = translate_address_vaddr(
                                        addr, false, user, false, true, false,
                                    )?;
                                    memory::read8(p) as u8
                                };
                                feed_byte(v);
                            }
                            else if rex.w {
                                let v = if (modrm >> 6) == 3 {
                                    CPU64.read_reg64(rex.extend_rm((modrm & 7) as u32))
                                }
                                else {
                                    let addr = resolve_modrm64_with_op(
                                        modrm,
                                        rex,
                                        addr_size_67,
                                        seg_override,
                                    )?;
                                    read_u64_vaddr_with_user(addr, user)?
                                };
                                for b in v.to_le_bytes() {
                                    feed_byte(b);
                                }
                            }
                            else if is_16 {
                                let v = if (modrm >> 6) == 3 {
                                    CPU64.read_reg16(rex.extend_rm((modrm & 7) as u32))
                                }
                                else {
                                    let addr = resolve_modrm64_with_op(
                                        modrm,
                                        rex,
                                        addr_size_67,
                                        seg_override,
                                    )?;
                                    read_u16_vaddr_with_user(addr, user)?
                                };
                                for b in v.to_le_bytes() {
                                    feed_byte(b);
                                }
                            }
                            else {
                                let v = if (modrm >> 6) == 3 {
                                    CPU64.read_reg32(rex.extend_rm((modrm & 7) as u32))
                                }
                                else {
                                    let addr = resolve_modrm64_with_op(
                                        modrm,
                                        rex,
                                        addr_size_67,
                                        seg_override,
                                    )?;
                                    read_u32_vaddr_with_user(addr, user)?
                                };
                                for b in v.to_le_bytes() {
                                    feed_byte(b);
                                }
                            }
                            CPU64.write_reg64(dst, crc as u64);
                            Ok(true)
                        },
                        0x21 if op_size_66 => {
                            // INSERTPS xmm1, xmm2/m32, imm8 (SSE4.1)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let user = *cpl == 3;
                            let s_val = if (modrm >> 6) == 3 {
                                let rm = rex.extend_rm((modrm & 7) as u32) as usize;
                                let imm = fetch_u8_rip()?;
                                let count_s = ((imm >> 6) & 3) as usize;
                                (imm, CPU64.reg_xmm[rm].i32[count_s])
                            }
                            else {
                                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                                let d = read_u32_vaddr_with_user(addr, user)? as i32;
                                let imm = fetch_u8_rip()?;
                                (imm, d)
                            };
                            let (imm, inserted) = s_val;
                            let count_d = ((imm >> 4) & 3) as usize;
                            CPU64.reg_xmm[dst].i32[count_d] = inserted;
                            for i in 0..4 {
                                if ((imm >> i) & 1) != 0 {
                                    CPU64.reg_xmm[dst].i32[i] = 0;
                                }
                            }
                            Ok(true)
                        },
                        0x44 if op_size_66 => {
                            // PCLMULQDQ xmm1, xmm2/m128, imm8
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let imm = fetch_u8_rip()?;
                            let d = CPU64.reg_xmm[dst];
                            let a_idx = if (imm & 0x01) != 0 { 2 } else { 0 };
                            let b_idx = if (imm & 0x10) != 0 { 2 } else { 0 };
                            let a = (d.i32[a_idx] as u32 as u64)
                                | ((d.i32[a_idx + 1] as u32 as u64) << 32);
                            let b = (s.i32[b_idx] as u32 as u64)
                                | ((s.i32[b_idx + 1] as u32 as u64) << 32);
                            let mut lo = 0u64;
                            let mut hi = 0u64;
                            for bit in 0..64u32 {
                                if ((b >> bit) & 1) != 0 {
                                    lo ^= a << bit;
                                    if bit > 0 {
                                        hi ^= a >> (64 - bit);
                                    }
                                }
                            }
                            CPU64.reg_xmm[dst] = reg128 {
                                i32: [lo as i32, (lo >> 32) as i32, hi as i32, (hi >> 32) as i32],
                            };
                            Ok(true)
                        },
                        0xDF if op_size_66 => {
                            // AESKEYGENASSIST xmm1, xmm2/m128, imm8
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let rcon = fetch_u8_rip()? as u32;
                            let sub_word = |w: u32| -> u32 {
                                let b = w.to_le_bytes();
                                u32::from_le_bytes([
                                    AES_SBOX[b[0] as usize],
                                    AES_SBOX[b[1] as usize],
                                    AES_SBOX[b[2] as usize],
                                    AES_SBOX[b[3] as usize],
                                ])
                            };
                            let x1 = sub_word(s.i32[1] as u32);
                            let x3 = sub_word(s.i32[3] as u32);
                            CPU64.reg_xmm[dst] = reg128 {
                                i32: [
                                    x1 as i32,
                                    (x1.rotate_right(8) ^ rcon) as i32,
                                    x3 as i32,
                                    (x3.rotate_right(8) ^ rcon) as i32,
                                ],
                            };
                            Ok(true)
                        },
                        0x00..=0x0B | 0x1C..=0x1E if !op_size_66 && !rep_f2 && !rep_f3 => ssse3_mmx(op3, false, rex, addr_size_67, seg_override),
                        _ => try_legacy_sse_as_vex(2, op3, op_size_66, rep_f2, rep_f3, rex, saved_rip),
                    }
                },
                0x3A => {
                    // 3-byte opcodes: 0F 3A xx
                    let op3 = fetch_u8_rip()?;
                    set_cur_opcode(3, op3);
                    match op3 {
                        0x40 | 0x42 if op_size_66 => {
                            // DPPS (40) / MPSADBW (42) xmm1, xmm2/m128, imm8
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(sv) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)? else {
                                return Ok(true);
                            };
                            let imm = fetch_u8_rip()?;
                            let dv = CPU64.reg_xmm[dst];
                            CPU64.reg_xmm[dst] = if op3 == 0x40 { dpps128(dv, sv, imm) } else { mpsadbw128(dv, sv, imm) };
                            Ok(true)
                        },
                        0xCE | 0xCF if op_size_66 => {
                            // GFNI: GF2P8AFFINEQB (CE) / GF2P8AFFINEINVQB (CF)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let imm = fetch_u8_rip()?;
                            let inv = op3 == 0xCF;
                            let db = reg128_to_bytes(CPU64.reg_xmm[dst]);
                            let sb = reg128_to_bytes(s);
                            let mut out = [0u8; 16];
                            let gf_inv = |x: u8| -> u8 {
                                if x == 0 {
                                    return 0;
                                }
                                let mut pow = 1u8;
                                for cand in 1..=255u8 {
                                    if gf_mul(x, cand) == 1 {
                                        pow = cand;
                                        break;
                                    }
                                }
                                pow
                            };
                            for q in 0..2 {
                                let mat = u64::from_le_bytes(sb[q * 8..q * 8 + 8].try_into().unwrap());
                                for b in 0..8 {
                                    let x = if inv { gf_inv(db[q * 8 + b]) } else { db[q * 8 + b] };
                                    let mut res = imm;
                                    for bit in 0..8 {
                                        let row = ((mat >> (bit * 8)) & 0xFF) as u8;
                                        if ((x & row).count_ones() & 1) != 0 {
                                            res ^= 1 << (7 - bit);
                                        }
                                    }
                                    out[q * 8 + b] = res;
                                }
                            }
                            CPU64.reg_xmm[dst] = bytes_to_reg128(out);
                            Ok(true)
                        },
                        0xCC if !op_size_66 && !rep_f2 && !rep_f3 => {
                            // SHA1RNDS4 xmm1, xmm2/m128, imm8
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let imm = fetch_u8_rip()? & 3;
                            let d = CPU64.reg_xmm[dst];
                            let mut a = d.i32[3] as u32;
                            let mut b = d.i32[2] as u32;
                            let mut c = d.i32[1] as u32;
                            let mut d_w = d.i32[0] as u32;
                            let mut e = 0u32;
                            let k = match imm {
                                0 => 0x5A827999u32,
                                1 => 0x6ED9EBA1u32,
                                2 => 0x8F1BBCDCu32,
                                _ => 0xCA62C1D6u32,
                            };
                            for r in 0..4 {
                                let w = s.i32[3 - r] as u32;
                                let f = match imm {
                                    0 => (b & c) ^ ((!b) & d_w),
                                    2 => (b & c) ^ (b & d_w) ^ (c & d_w),
                                    _ => b ^ c ^ d_w,
                                };
                                let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(w).wrapping_add(k);
                                e = d_w;
                                d_w = c;
                                c = b.rotate_left(30);
                                b = a;
                                a = t;
                            }
                            CPU64.reg_xmm[dst] = reg128 { i32: [d_w as i32, c as i32, b as i32, a as i32] };
                            Ok(true)
                        },
                        0x60..=0x63 if op_size_66 => {
                            // SSE4.2 PCMPESTRM (60), PCMPESTRI (61), PCMPISTRM (62), PCMPISTRI (63)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            // SSE4.2 string ops do not require alignment
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, false)?
                            else {
                                return Ok(true);
                            };
                            let imm = fetch_u8_rip()?;
                            let explicit_len = (op3 & 2) == 0;
                            let is_mask = (op3 & 1) == 0;
                            let eax_len = if rex.w {
                                CPU64.read_reg64(0) as i64
                            }
                            else {
                                (CPU64.read_reg32(0) as i32) as i64
                            };
                            let edx_len = if rex.w {
                                CPU64.read_reg64(2) as i64
                            }
                            else {
                                (CPU64.read_reg32(2) as i32) as i64
                            };
                            let (idx, xmm0, cf, zf, sf, of) = pcmp_str_exec(
                                reg128_to_bytes(CPU64.reg_xmm[dst]),
                                reg128_to_bytes(s),
                                imm,
                                explicit_len,
                                is_mask,
                                eax_len,
                                edx_len,
                                rex.w,
                            );
                            if is_mask {
                                CPU64.reg_xmm[0] = xmm0;
                            }
                            else if rex.w {
                                CPU64.write_reg64(1, idx);
                            }
                            else {
                                CPU64.write_reg32(1, idx as u32);
                            }
                            let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                            f &= !((1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 11));
                            if cf { f |= 1 << 0; }
                            if zf { f |= 1 << 6; }
                            if sf { f |= 1 << 7; }
                            if of { f |= 1 << 11; }
                            CPU64.rflags = f;
                            CPU64.lazy_flags.set_materialized(f);
                            Ok(true)
                        },
                        0x08..=0x0B if op_size_66 => {
                            // SSE4.1 ROUNDPS (08), ROUNDPD (09), ROUNDSS (0A), ROUNDSD (0B)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, op3 <= 0x09)?
                            else {
                                return Ok(true);
                            };
                            let imm = fetch_u8_rip()?;
                            let mxcsr = *crate::cpu::global_pointers::mxcsr as u32;
                            match op3 {
                                0x08 => {
                                    for i in 0..4 {
                                        let v = f32::from_bits(s.i32[i] as u32);
                                        CPU64.reg_xmm[dst].i32[i] = (round_f64_imm(v as f64, imm, mxcsr) as f32).to_bits() as i32;
                                    }
                                },
                                0x09 => {
                                    for lane in 0..2 {
                                        let bits = (s.i32[lane * 2] as u32 as u64) | ((s.i32[lane * 2 + 1] as u32 as u64) << 32);
                                        let r = round_f64_imm(f64::from_bits(bits), imm, mxcsr).to_bits();
                                        CPU64.reg_xmm[dst].i32[lane * 2] = r as i32;
                                        CPU64.reg_xmm[dst].i32[lane * 2 + 1] = (r >> 32) as i32;
                                    }
                                },
                                0x0A => {
                                    let v = f32::from_bits(s.i32[0] as u32);
                                    CPU64.reg_xmm[dst].i32[0] = (round_f64_imm(v as f64, imm, mxcsr) as f32).to_bits() as i32;
                                },
                                _ => {
                                    let bits = (s.i32[0] as u32 as u64) | ((s.i32[1] as u32 as u64) << 32);
                                    let r = round_f64_imm(f64::from_bits(bits), imm, mxcsr).to_bits();
                                    CPU64.reg_xmm[dst].i32[0] = r as i32;
                                    CPU64.reg_xmm[dst].i32[1] = (r >> 32) as i32;
                                },
                            }
                            Ok(true)
                        },
                        0x0C | 0x0D | 0x0E if op_size_66 => {
                            // SSE4.1 BLENDPS (0C), BLENDPD (0D), PBLENDW (0E)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let imm = fetch_u8_rip()?;
                            match op3 {
                                0x0C => {
                                    for i in 0..4 {
                                        if ((imm >> i) & 1) != 0 {
                                            CPU64.reg_xmm[dst].i32[i] = s.i32[i];
                                        }
                                    }
                                },
                                0x0D => {
                                    for lane in 0..2 {
                                        if ((imm >> lane) & 1) != 0 {
                                            CPU64.reg_xmm[dst].i32[lane * 2] = s.i32[lane * 2];
                                            CPU64.reg_xmm[dst].i32[lane * 2 + 1] = s.i32[lane * 2 + 1];
                                        }
                                    }
                                },
                                _ => {
                                    let mut db = reg128_to_bytes(CPU64.reg_xmm[dst]);
                                    let sb = reg128_to_bytes(s);
                                    for i in 0..8 {
                                        if ((imm >> i) & 1) != 0 {
                                            db[i * 2] = sb[i * 2];
                                            db[i * 2 + 1] = sb[i * 2 + 1];
                                        }
                                    }
                                    CPU64.reg_xmm[dst] = bytes_to_reg128(db);
                                },
                            }
                            Ok(true)
                        },
                        0x0F if !op_size_66 && !rep_f2 && !rep_f3 => {
                            // PALIGNR mm1, mm2/m64, imm8
                            let modrm = fetch_u8_rip()?;
                            let (dst, d, sv) = mmx_ssse3_operands(modrm, rex, addr_size_67, seg_override)?;
                            let imm = fetch_u8_rip()? as u32;
                            let v = ((d as u128) << 64) | sv as u128;
                            let r = if imm >= 16 { 0 } else { (v >> (imm * 8)) as u64 };
                            crate::cpu::cpu::write_mmx_reg64(dst, r);
                            Ok(true)
                        },
                        0x0F if op_size_66 => {
                            // PALIGNR xmm1, xmm2/m128, imm8 (SSSE3)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let imm = fetch_u8_rip()? as usize;
                            let d = CPU64.reg_xmm[dst];
                            let mut buf = [0u8; 32];
                            for i in 0..4 {
                                buf[i * 4..i * 4 + 4].copy_from_slice(&s.i32[i].to_le_bytes());
                                buf[16 + i * 4..20 + i * 4]
                                    .copy_from_slice(&d.i32[i].to_le_bytes());
                            }
                            let mut out = [0u8; 16];
                            if imm < 32 {
                                let take = (32 - imm).min(16);
                                out[..take].copy_from_slice(&buf[imm..imm + take]);
                            }
                            for i in 0..4 {
                                CPU64.reg_xmm[dst].i32[i] =
                                    i32::from_le_bytes(out[i * 4..i * 4 + 4].try_into().unwrap());
                            }
                            Ok(true)
                        },
                        0x20 if op_size_66 => {
                            // PINSRB xmm, r32/m8, imm8 (SSE4.1)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let b = if (modrm >> 6) == 3 {
                                CPU64.read_reg8(rex.extend_rm((modrm & 7) as u32), rex.present)
                            }
                            else {
                                let addr = resolve_modrm64_with_op(
                                    modrm,
                                    rex,
                                    addr_size_67,
                                    seg_override,
                                )?;
                                let phys = translate_address_vaddr(
                                    addr,
                                    false,
                                    *cpl == 3,
                                    false,
                                    true,
                                    false,
                                )?;
                                memory::read8(phys) as u8
                            };
                            let idx = (fetch_u8_rip()? & 0xF) as usize;
                            let sh = (idx & 3) * 8;
                            let w = CPU64.reg_xmm[dst].i32[idx >> 2] as u32;
                            CPU64.reg_xmm[dst].i32[idx >> 2] =
                                ((w & !(0xFF << sh)) | ((b as u32) << sh)) as i32;
                            Ok(true)
                        },
                        0x22 if op_size_66 => {
                            // PINSRD (32) / PINSRQ (REX.W) xmm, r/m32/64, imm8 (SSE4.1)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let user = *cpl == 3;
                            if rex.w {
                                let q = if (modrm >> 6) == 3 {
                                    CPU64.read_reg64(rex.extend_rm((modrm & 7) as u32))
                                }
                                else {
                                    let addr = resolve_modrm64_with_op(
                                        modrm,
                                        rex,
                                        addr_size_67,
                                        seg_override,
                                    )?;
                                    read_u64_vaddr_with_user(addr, user)?
                                };
                                let h = (fetch_u8_rip()? as usize & 1) * 2;
                                CPU64.reg_xmm[dst].i32[h] = q as i32;
                                CPU64.reg_xmm[dst].i32[h + 1] = (q >> 32) as i32;
                            }
                            else {
                                let d = if (modrm >> 6) == 3 {
                                    CPU64.read_reg32(rex.extend_rm((modrm & 7) as u32))
                                }
                                else {
                                    let addr = resolve_modrm64_with_op(
                                        modrm,
                                        rex,
                                        addr_size_67,
                                        seg_override,
                                    )?;
                                    read_u32_vaddr_with_user(addr, user)?
                                };
                                let idx = fetch_u8_rip()? as usize & 3;
                                CPU64.reg_xmm[dst].i32[idx] = d as i32;
                            }
                            Ok(true)
                        },
                        0x21 if op_size_66 => {
                            // INSERTPS xmm1, xmm2/m32, imm8 (SSE4.1)
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let user = *cpl == 3;
                            let s_val = if (modrm >> 6) == 3 {
                                let rm = rex.extend_rm((modrm & 7) as u32) as usize;
                                let imm = fetch_u8_rip()?;
                                let count_s = ((imm >> 6) & 3) as usize;
                                (imm, CPU64.reg_xmm[rm].i32[count_s])
                            }
                            else {
                                let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                                let d = read_u32_vaddr_with_user(addr, user)? as i32;
                                let imm = fetch_u8_rip()?;
                                (imm, d)
                            };
                            let (imm, inserted) = s_val;
                            let count_d = ((imm >> 4) & 3) as usize;
                            CPU64.reg_xmm[dst].i32[count_d] = inserted;
                            for i in 0..4 {
                                if ((imm >> i) & 1) != 0 {
                                    CPU64.reg_xmm[dst].i32[i] = 0;
                                }
                            }
                            Ok(true)
                        },
                        0x44 if op_size_66 => {
                            // PCLMULQDQ xmm1, xmm2/m128, imm8
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let imm = fetch_u8_rip()?;
                            let d = CPU64.reg_xmm[dst];
                            let a_idx = if (imm & 0x01) != 0 { 2 } else { 0 };
                            let b_idx = if (imm & 0x10) != 0 { 2 } else { 0 };
                            let a = (d.i32[a_idx] as u32 as u64)
                                | ((d.i32[a_idx + 1] as u32 as u64) << 32);
                            let b = (s.i32[b_idx] as u32 as u64)
                                | ((s.i32[b_idx + 1] as u32 as u64) << 32);
                            let mut lo = 0u64;
                            let mut hi = 0u64;
                            for bit in 0..64u32 {
                                if ((b >> bit) & 1) != 0 {
                                    lo ^= a << bit;
                                    if bit > 0 {
                                        hi ^= a >> (64 - bit);
                                    }
                                }
                            }
                            CPU64.reg_xmm[dst] = reg128 {
                                i32: [lo as i32, (lo >> 32) as i32, hi as i32, (hi >> 32) as i32],
                            };
                            Ok(true)
                        },
                        0xDF if op_size_66 => {
                            // AESKEYGENASSIST xmm1, xmm2/m128, imm8
                            let modrm = fetch_u8_rip()?;
                            let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                            let Some(s) =
                                read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                            else {
                                return Ok(true);
                            };
                            let rcon = fetch_u8_rip()? as u32;
                            let sub_word = |w: u32| -> u32 {
                                let b = w.to_le_bytes();
                                u32::from_le_bytes([
                                    AES_SBOX[b[0] as usize],
                                    AES_SBOX[b[1] as usize],
                                    AES_SBOX[b[2] as usize],
                                    AES_SBOX[b[3] as usize],
                                ])
                            };
                            let x1 = sub_word(s.i32[1] as u32);
                            let x3 = sub_word(s.i32[3] as u32);
                            CPU64.reg_xmm[dst] = reg128 {
                                i32: [
                                    x1 as i32,
                                    (x1.rotate_right(8) ^ rcon) as i32,
                                    x3 as i32,
                                    (x3.rotate_right(8) ^ rcon) as i32,
                                ],
                            };
                            Ok(true)
                        },
                        0x0F if !op_size_66 && !rep_f2 && !rep_f3 => ssse3_mmx(op3, true, rex, addr_size_67, seg_override),
                        _ => try_legacy_sse_as_vex(3, op3, op_size_66, rep_f2, rep_f3, rex, saved_rip),
                    }
                },
                0xC6 if !rep_f2 && !rep_f3 => {
                    // SHUFPS (!66) / SHUFPD (66) xmm1, xmm2/m128, imm8
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let imm = fetch_u8_rip()? as usize;
                    let d = CPU64.reg_xmm[dst];
                    CPU64.reg_xmm[dst] = if op_size_66 {
                        let lo = if (imm & 1) == 0 {
                            [d.i32[0], d.i32[1]]
                        }
                        else {
                            [d.i32[2], d.i32[3]]
                        };
                        let hi = if (imm & 2) == 0 {
                            [s.i32[0], s.i32[1]]
                        }
                        else {
                            [s.i32[2], s.i32[3]]
                        };
                        reg128 { i32: [lo[0], lo[1], hi[0], hi[1]] }
                    }
                    else {
                        reg128 {
                            i32: [
                                d.i32[imm & 3],
                                d.i32[(imm >> 2) & 3],
                                s.i32[(imm >> 4) & 3],
                                s.i32[(imm >> 6) & 3],
                            ],
                        }
                    };
                    Ok(true)
                },
                0x50 if !rep_f2 && !rep_f3 => {
                    // MOVMSKPS (!66) / MOVMSKPD (66) r32/64, xmm
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) != 3 {
                        crate::cpu::cpu::trigger_ud();
                        return Ok(true);
                    }
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = rex.extend_rm((modrm & 7) as u32) as usize;
                    let x = CPU64.reg_xmm[src];
                    let mask = if op_size_66 {
                        (((x.i32[1] as u32) >> 31) & 1) | ((((x.i32[3] as u32) >> 31) & 1) << 1)
                    }
                    else {
                        let mut m = 0u32;
                        for i in 0..4 {
                            m |= (((x.i32[i] as u32) >> 31) & 1) << i;
                        }
                        m
                    };
                    CPU64.write_reg64(dst, mask as u64);
                    Ok(true)
                },
                0xD7 if op_size_66 => {
                    // PMOVMSKB r32/64, xmm
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) != 3 {
                        crate::cpu::cpu::trigger_ud();
                        return Ok(true);
                    }
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = rex.extend_rm((modrm & 7) as u32) as usize;
                    let x = CPU64.reg_xmm[src];
                    let mut mask = 0u32;
                    for i in 0..4 {
                        let w = x.i32[i] as u32;
                        for b in 0..4 {
                            if ((w >> (b * 8 + 7)) & 1) != 0 {
                                mask |= 1 << (i * 4 + b);
                            }
                        }
                    }
                    CPU64.write_reg64(dst, mask as u64);
                    Ok(true)
                },
                0xF8 | 0xF9 | 0xFA | 0xFC | 0xFD | 0xFE if op_size_66 => {
                    // PSUBB/W/D (F8/F9/FA) and PADDB/W/D (FC/FD/FE)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32) as usize;
                    let Some(s) = read_xmm_operand(modrm, rex, addr_size_67, seg_override, true)?
                    else {
                        return Ok(true);
                    };
                    let d = &mut CPU64.reg_xmm[dst];
                    match op2 {
                        0xFC | 0xF8 => {
                            let is_add = op2 == 0xFC;
                            for i in 0..4 {
                                let a = (d.i32[i] as u32).to_le_bytes();
                                let b = (s.i32[i] as u32).to_le_bytes();
                                let mut out = [0u8; 4];
                                for k in 0..4 {
                                    out[k] = if is_add {
                                        a[k].wrapping_add(b[k])
                                    }
                                    else {
                                        a[k].wrapping_sub(b[k])
                                    };
                                }
                                d.i32[i] = u32::from_le_bytes(out) as i32;
                            }
                        },
                        0xFD | 0xF9 => {
                            let is_add = op2 == 0xFD;
                            for i in 0..4 {
                                let a0 = d.i32[i] as u16;
                                let a1 = ((d.i32[i] as u32) >> 16) as u16;
                                let b0 = s.i32[i] as u16;
                                let b1 = ((s.i32[i] as u32) >> 16) as u16;
                                let r0 = if is_add { a0.wrapping_add(b0) } else { a0.wrapping_sub(b0) };
                                let r1 = if is_add { a1.wrapping_add(b1) } else { a1.wrapping_sub(b1) };
                                d.i32[i] = ((r0 as u32) | ((r1 as u32) << 16)) as i32;
                            }
                        },
                        _ => {
                            let is_add = op2 == 0xFE;
                            for i in 0..4 {
                                d.i32[i] = if is_add {
                                    d.i32[i].wrapping_add(s.i32[i])
                                }
                                else {
                                    d.i32[i].wrapping_sub(s.i32[i])
                                };
                            }
                        },
                    }
                    Ok(true)
                },
                0x51 if rep_f2 || rep_f3 => {
                    // SQRTSD (F2) / SQRTSS (F3)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    if rep_f2 {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            (CPU64.reg_xmm[rm as usize].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm as usize].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        let res = f64::from_bits(src_bits).sqrt().to_bits();
                        CPU64.reg_xmm[dst as usize].i32[0] = res as i32;
                        CPU64.reg_xmm[dst as usize].i32[1] = (res >> 32) as i32;
                    }
                    else {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            CPU64.reg_xmm[rm as usize].i32[0] as u32
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u32_vaddr_with_user(addr, user)?
                        };
                        let res = f32::from_bits(src_bits).sqrt().to_bits();
                        CPU64.reg_xmm[dst as usize].i32[0] = res as i32;
                    }
                    Ok(true)
                },
                0x5A if rep_f2 || rep_f3 => {
                    // CVTSD2SS (F2) / CVTSS2SD (F3)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    if rep_f2 {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            (CPU64.reg_xmm[rm as usize].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm as usize].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        let res = (f64::from_bits(src_bits) as f32).to_bits();
                        CPU64.reg_xmm[dst as usize].i32[0] = res as i32;
                    }
                    else {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            CPU64.reg_xmm[rm as usize].i32[0] as u32
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u32_vaddr_with_user(addr, user)?
                        };
                        let res = (f32::from_bits(src_bits) as f64).to_bits();
                        CPU64.reg_xmm[dst as usize].i32[0] = res as i32;
                        CPU64.reg_xmm[dst as usize].i32[1] = (res >> 32) as i32;
                    }
                    Ok(true)
                },
                0x58 | 0x59 | 0x5C | 0x5E if rep_f2 || rep_f3 => {
                    // ADD/MUL/SUB/DIV for SD (F2) and SS (F3)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    if rep_f2 {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            (CPU64.reg_xmm[rm as usize].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm as usize].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        let dst_bits = (CPU64.reg_xmm[dst as usize].i32[0] as u32 as u64)
                            | ((CPU64.reg_xmm[dst as usize].i32[1] as u32 as u64) << 32);
                        let a = f64::from_bits(dst_bits);
                        let b = f64::from_bits(src_bits);
                        let res = match op2 {
                            0x58 => a + b,
                            0x59 => a * b,
                            0x5C => a - b,
                            _ => a / b,
                        }
                        .to_bits();
                        CPU64.reg_xmm[dst as usize].i32[0] = res as i32;
                        CPU64.reg_xmm[dst as usize].i32[1] = (res >> 32) as i32;
                    }
                    else {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            CPU64.reg_xmm[rm as usize].i32[0] as u32
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u32_vaddr_with_user(addr, user)?
                        };
                        let dst_bits = CPU64.reg_xmm[dst as usize].i32[0] as u32;
                        let a = f32::from_bits(dst_bits);
                        let b = f32::from_bits(src_bits);
                        let res = match op2 {
                            0x58 => a + b,
                            0x59 => a * b,
                            0x5C => a - b,
                            _ => a / b,
                        }
                        .to_bits();
                        CPU64.reg_xmm[dst as usize].i32[0] = res as i32;
                    }
                    Ok(true)
                },
                0x2E | 0x2F if !rep_f2 && !rep_f3 => {
                    // UCOMISS / COMISS (!66) and UCOMISD / COMISD (66)
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    let (zf, pf, cf) = if op_size_66 {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            (CPU64.reg_xmm[rm as usize].i32[0] as u32 as u64)
                                | ((CPU64.reg_xmm[rm as usize].i32[1] as u32 as u64) << 32)
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        let dst_bits = (CPU64.reg_xmm[dst as usize].i32[0] as u32 as u64)
                            | ((CPU64.reg_xmm[dst as usize].i32[1] as u32 as u64) << 32);
                        match f64::from_bits(dst_bits).partial_cmp(&f64::from_bits(src_bits)) {
                            None => (true, true, true),
                            Some(core::cmp::Ordering::Equal) => (true, false, false),
                            Some(core::cmp::Ordering::Less) => (false, false, true),
                            Some(core::cmp::Ordering::Greater) => (false, false, false),
                        }
                    }
                    else {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            CPU64.reg_xmm[rm as usize].i32[0] as u32
                        }
                        else {
                            let addr =
                                resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u32_vaddr_with_user(addr, user)?
                        };
                        let dst_bits = CPU64.reg_xmm[dst as usize].i32[0] as u32;
                        match f32::from_bits(dst_bits).partial_cmp(&f32::from_bits(src_bits)) {
                            None => (true, true, true),
                            Some(core::cmp::Ordering::Equal) => (true, false, false),
                            Some(core::cmp::Ordering::Less) => (false, false, true),
                            Some(core::cmp::Ordering::Greater) => (false, false, false),
                        }
                    };
                    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    f &= !((1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 11));
                    if cf {
                        f |= 1 << 0;
                    }
                    if pf {
                        f |= 1 << 2;
                    }
                    if zf {
                        f |= 1 << 6;
                    }
                    CPU64.rflags = f;
                    CPU64.lazy_flags.set_materialized(f);
                    Ok(true)
                },
                0x2A if rep_f2 || rep_f3 => {
                    // CVTSI2SD (F2) / CVTSI2SS (F3) xmm, r/m32/64
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    let src_i64 = if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        if rex.w {
                            CPU64.read_reg64(rm) as i64
                        }
                        else {
                            CPU64.read_reg32(rm) as i32 as i64
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        if rex.w {
                            read_u64_vaddr_with_user(addr, user)? as i64
                        }
                        else {
                            read_u32_vaddr_with_user(addr, user)? as i32 as i64
                        }
                    };
                    if rep_f2 {
                        let bits = (src_i64 as f64).to_bits();
                        CPU64.reg_xmm[dst as usize].i32[0] = bits as i32;
                        CPU64.reg_xmm[dst as usize].i32[1] = (bits >> 32) as i32;
                    }
                    else {
                        let bits = (src_i64 as f32).to_bits();
                        CPU64.reg_xmm[dst as usize].i32[0] = bits as i32;
                    }
                    Ok(true)
                },
                0x2C | 0x2D if rep_f2 || rep_f3 => {
                    // CVT(T)SD2SI (F2) / CVT(T)SS2SI (F3) r64/32, xmm/m
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    let v = if rep_f2 {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            xmm_q(&CPU64.reg_xmm[rm as usize], 0)
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        f64::from_bits(src_bits)
                    }
                    else {
                        let src_bits = if (modrm >> 6) == 3 {
                            let rm = rex.extend_rm((modrm & 7) as u32);
                            CPU64.reg_xmm[rm as usize].i32[0] as u32
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u32_vaddr_with_user(addr, user)?
                        };
                        f32::from_bits(src_bits) as f64
                    };
                    let mxcsr = *crate::cpu::global_pointers::mxcsr as u32;
                    let mode = if op2 == 0x2C { 3 } else { 4 };
                    if rex.w { CPU64.write_reg64(dst, f64_to_i64_x86(v, mode, mxcsr)); }
                    else { CPU64.write_reg32(dst, f64_to_i32_x86(v, mode, mxcsr)); }
                    Ok(true)
                },
                0x40..=0x4F | 0xB1 | 0xA3 | 0xAB | 0xB3 | 0xBB | 0xA4 | 0xA5 | 0xAC | 0xAD if op_size_66 && !rex.w => {
                    gpr16_0f(op2, rex, addr_size_67, seg_override)
                },
                0xBC | 0xBD if op_size_66 && !rex.w && !rep_f3 => gpr16_0f(op2, rex, addr_size_67, seg_override),
                0x40..=0x4F if !op_size_66 || rex.w => {
                    // CMOVcc r64/32, r/m64/32
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src_val = if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        if rex.w {
                            CPU64.read_reg64(rm)
                        }
                        else {
                            CPU64.read_reg32(rm) as u64
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let user = *cpl == 3;
                        if rex.w {
                            read_u64_vaddr_with_user(addr, user)?
                        }
                        else {
                            read_u32_vaddr_with_user(addr, user)? as u64
                        }
                    };
                    if CPU64.lazy_flags.eval_cc(op2 & 0xF) {
                        if rex.w {
                            CPU64.write_reg64(dst, src_val);
                        }
                        else {
                            CPU64.write_reg32(dst, src_val as u32);
                        }
                    }
                    else if !rex.w {
                        // Even when condition is false, 32-bit CMOVcc zero-extends dst in 64-bit mode
                        let cur = CPU64.read_reg32(dst);
                        CPU64.write_reg32(dst, cur);
                    }
                    Ok(true)
                },
                0x90..=0x9F => {
                    // SETcc r/m8
                    let modrm = fetch_u8_rip()?;
                    let val = if CPU64.lazy_flags.eval_cc(op2 & 0xF) {
                        1u8
                    }
                    else {
                        0u8
                    };
                    if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        CPU64.write_reg8(rm, rex.present, val);
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let phys =
                            translate_address_vaddr(addr, true, *cpl == 3, false, true, false)?;
                        memory::write8(phys, val as i32);
                    }
                    Ok(true)
                },
                0xAE => {
                    // FXSAVE (/0), FXRSTOR (/1), LDMXCSR (/2), STMXCSR (/3),
                    // XSAVE (/4), XRSTOR (/5), CLFLUSH (/7 mem), LFENCE/MFENCE/SFENCE (/5,/6,/7 reg),
                    // RDFSBASE/RDGSBASE/WRFSBASE/WRGSBASE (F3 0F AE /0..3 reg)
                    let modrm = fetch_u8_rip()?;
                    let subop = (modrm >> 3) & 7;
                    if rep_f3 && (modrm >> 6) == 3 && subop == 5 {
                        // INCSSPD/INCSSPQ r32/64 (F3 0F AE /5 reg)
                        let reg = rex.extend_rm((modrm & 7) as u32);
                        let cnt = (CPU64.read_reg32(reg) & 0xFF) as u64;
                        let step = if rex.w { 8 } else { 4 };
                        CPU64.ssp = CPU64.ssp.wrapping_add(cnt * step);
                        return Ok(true);
                    }
                    if rep_f3 && (modrm >> 6) != 3 && subop == 6 {
                        // CLRSSBSY m64 (F3 0F AE /6)
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let _ = read_u64_vaddr_with_user(addr, false)?;
                        return Ok(true);
                    }
                    if rep_f3 && (modrm >> 6) == 3 && subop <= 3 {
                        let reg = rex.extend_rm((modrm & 7) as u32);
                        match subop {
                            0 => {
                                let v = CPU64.fs_base;
                                if rex.w {
                                    CPU64.write_reg64(reg, v);
                                }
                                else {
                                    CPU64.write_reg32(reg, v as u32);
                                }
                            },
                            1 => {
                                let v = CPU64.gs_base;
                                if rex.w {
                                    CPU64.write_reg64(reg, v);
                                }
                                else {
                                    CPU64.write_reg32(reg, v as u32);
                                }
                            },
                            2 | 3 => {
                                let v = if rex.w {
                                    CPU64.read_reg64(reg)
                                }
                                else {
                                    CPU64.read_reg32(reg) as u64
                                };
                                if !is_canonical_addr(v) {
                                    trigger_gp(0);
                                    return Ok(true);
                                }
                                if subop == 2 {
                                    CPU64.fs_base = v;
                                }
                                else {
                                    CPU64.gs_base = v;
                                    evt64("WRGSBASE", v);
                                }
                            },
                            _ => unreachable!(),
                        }
                        Ok(true)
                    }
                    else if (modrm >> 6) == 3 && subop >= 5 {
                        // LFENCE (5), MFENCE (6), SFENCE (7) — no-op on single-core emulator
                        Ok(true)
                    }
                    else if (modrm >> 6) != 3 && (subop == 7 || (op_size_66 && subop == 6)) {
                        // CLFLUSH m8 (0F AE /7) / CLWB m8 (66 0F AE /6)
                        let _ = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        Ok(true)
                    }
                    else if (modrm >> 6) != 3 && (subop == 4 || subop == 5 || subop == 6) {
                        // XSAVE (/4), XRSTOR (/5), XSAVEOPT (/6) with YMM (XCR0[2]) and AVX-512 (XCR0[5..7])
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        if (addr & 0x3F) != 0 {
                            trigger_gp(0);
                            return Ok(true);
                        }
                        let user = *cpl == 3;
                        let mask = CPU64.xcr0 & 0xE7;
                        let write_128 = |off: u64, r: reg128| -> OrPageFault<()> {
                            let lo = (r.i32[0] as u32 as u64) | ((r.i32[1] as u32 as u64) << 32);
                            let hi = (r.i32[2] as u32 as u64) | ((r.i32[3] as u32 as u64) << 32);
                            write_u64_vaddr_with_user(addr.wrapping_add(off), lo, user)?;
                            write_u64_vaddr_with_user(addr.wrapping_add(off + 8), hi, user)
                        };
                        let read_128 = |off: u64| -> OrPageFault<reg128> {
                            let lo = read_u64_vaddr_with_user(addr.wrapping_add(off), user)?;
                            let hi = read_u64_vaddr_with_user(addr.wrapping_add(off + 8), user)?;
                            Ok(reg128 { i32: [lo as i32, (lo >> 32) as i32, hi as i32, (hi >> 32) as i32] })
                        };
                        if subop == 4 || subop == 6 {
                            fxsave64(addr, user)?;
                            write_u64_vaddr_with_user(addr.wrapping_add(0x200), mask, user)?;
                            if (mask & 0x4) != 0 {
                                for i in 0..16u64 {
                                    write_128(0x240 + i * 16, CPU64.reg_ymm_hi[i as usize])?;
                                }
                            }
                            if (mask & 0x20) != 0 {
                                for i in 0..8u64 {
                                    write_u64_vaddr_with_user(addr.wrapping_add(0x440 + i * 8), CPU64.opmask[i as usize], user)?;
                                }
                            }
                            if (mask & 0x40) != 0 {
                                for i in 0..16u64 {
                                    write_128(0x480 + i * 32, CPU64.reg_zmm_hi[i as usize][0])?;
                                    write_128(0x480 + i * 32 + 16, CPU64.reg_zmm_hi[i as usize][1])?;
                                }
                            }
                            if (mask & 0x80) != 0 {
                                for i in 0..16u64 {
                                    let off = 0x680 + i * 64;
                                    write_128(off, CPU64.reg_xmm16_31[i as usize])?;
                                    write_128(off + 16, CPU64.reg_ymm16_31_hi[i as usize])?;
                                    write_128(off + 32, CPU64.reg_zmm_hi[16 + i as usize][0])?;
                                    write_128(off + 48, CPU64.reg_zmm_hi[16 + i as usize][1])?;
                                }
                            }
                        }
                        else {
                            let xstate_bv = read_u64_vaddr_with_user(addr.wrapping_add(0x200), user)?;
                            if (xstate_bv & 0x3) != 0 {
                                fxrstor64(addr, user)?;
                            }
                            if (mask & 0x4) != 0 && (xstate_bv & 0x4) != 0 {
                                for i in 0..16u64 {
                                    CPU64.reg_ymm_hi[i as usize] = read_128(0x240 + i * 16)?;
                                }
                            }
                            if (mask & 0x20) != 0 && (xstate_bv & 0x20) != 0 {
                                for i in 0..8u64 {
                                    CPU64.opmask[i as usize] = read_u64_vaddr_with_user(addr.wrapping_add(0x440 + i * 8), user)?;
                                }
                            }
                            if (mask & 0x40) != 0 && (xstate_bv & 0x40) != 0 {
                                for i in 0..16u64 {
                                    CPU64.reg_zmm_hi[i as usize][0] = read_128(0x480 + i * 32)?;
                                    CPU64.reg_zmm_hi[i as usize][1] = read_128(0x480 + i * 32 + 16)?;
                                }
                            }
                            if (mask & 0x80) != 0 && (xstate_bv & 0x80) != 0 {
                                for i in 0..16u64 {
                                    let off = 0x680 + i * 64;
                                    CPU64.reg_xmm16_31[i as usize] = read_128(off)?;
                                    CPU64.reg_ymm16_31_hi[i as usize] = read_128(off + 16)?;
                                    CPU64.reg_zmm_hi[16 + i as usize][0] = read_128(off + 32)?;
                                    CPU64.reg_zmm_hi[16 + i as usize][1] = read_128(off + 48)?;
                                }
                            }
                        }
                        Ok(true)
                    }
                    else if (modrm >> 6) != 3 && subop <= 3 {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let user = *cpl == 3;
                        match subop {
                            0 => fxsave64(addr, user)?,
                            1 => fxrstor64(addr, user)?,
                            2 => {
                                let v = read_u32_vaddr_with_user(addr, user)?
                                    & (crate::cpu::cpu::MXCSR_MASK as u32);
                                *crate::cpu::global_pointers::mxcsr = v as i32;
                            },
                            3 => {
                                write_u32_vaddr_with_user(
                                    addr,
                                    *crate::cpu::global_pointers::mxcsr as u32,
                                    user,
                                )?;
                            },
                            _ => unreachable!(),
                        }
                        Ok(true)
                    }
                    else {
                        CPU64.rip = saved_rip;
                        Ok(false)
                    }
                },
                0xB0 => {
                    // CMPXCHG r/m8, r8
                    let modrm = fetch_u8_rip()?;
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = CPU64.read_reg8(reg, rex.present);
                    let al = CPU64.read_reg8(RAX, false);
                    let (dst, phys_opt, rm_opt) = if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        (CPU64.read_reg8(rm, rex.present), None, Some(rm))
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let phys =
                            translate_address_vaddr(addr, true, *cpl == 3, false, true, false)?;
                        (memory::read8(phys) as u8, Some(phys), None)
                    };
                    let _ = alu_op8(7, al as u64, dst as u64);
                    if al == dst {
                        if let Some(rm) = rm_opt {
                            CPU64.write_reg8(rm, rex.present, src);
                        }
                        else if let Some(phys) = phys_opt {
                            memory::write8(phys, src as i32);
                        }
                    }
                    else {
                        CPU64.write_reg8(RAX, false, dst);
                    }
                    Ok(true)
                },
                0xB1 if !op_size_66 || rex.w => {
                    // CMPXCHG r/m64/32, r64/32
                    let modrm = fetch_u8_rip()?;
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        let (acc, cur, new_v) = if rex.w {
                            (
                                CPU64.read_reg64(RAX),
                                CPU64.read_reg64(rm),
                                CPU64.read_reg64(reg),
                            )
                        }
                        else {
                            (
                                CPU64.read_reg32(RAX) as u64,
                                CPU64.read_reg32(rm) as u64,
                                CPU64.read_reg32(reg) as u64,
                            )
                        };
                        alu_op_val(7, acc, cur, rex.w);
                        if acc == cur {
                            if rex.w {
                                CPU64.write_reg64(rm, new_v);
                            }
                            else {
                                CPU64.write_reg32(rm, new_v as u32);
                            }
                        }
                        else if rex.w {
                            CPU64.write_reg64(RAX, cur);
                        }
                        else {
                            CPU64.write_reg32(RAX, cur as u32);
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let phys =
                            translate_address_vaddr(addr, true, *cpl == 3, false, true, false)?;
                        let (acc, cur, new_v) = if rex.w {
                            (
                                CPU64.read_reg64(RAX),
                                memory::read64s(phys) as u64,
                                CPU64.read_reg64(reg),
                            )
                        }
                        else {
                            (
                                CPU64.read_reg32(RAX) as u64,
                                memory::read32s(phys) as u32 as u64,
                                CPU64.read_reg32(reg) as u64,
                            )
                        };
                        alu_op_val(7, acc, cur, rex.w);
                        if acc == cur {
                            if rex.w {
                                mem64_write64(phys, new_v);
                            }
                            else {
                                memory::write32(phys, new_v as i32);
                            }
                        }
                        else if rex.w {
                            CPU64.write_reg64(RAX, cur);
                        }
                        else {
                            CPU64.write_reg32(RAX, cur as u32);
                        }
                    }
                    Ok(true)
                },
                0xC0 => {
                    // XADD r/m8, r8
                    let modrm = fetch_u8_rip()?;
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = CPU64.read_reg8(reg, rex.present) as u64;
                    if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        let dst = CPU64.read_reg8(rm, rex.present) as u64;
                        let sum = alu_op8(0, dst, src);
                        CPU64.write_reg8(rm, rex.present, sum as u8);
                        CPU64.write_reg8(reg, rex.present, dst as u8);
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let phys =
                            translate_address_vaddr(addr, true, *cpl == 3, false, true, false)?;
                        let dst = memory::read8(phys) as u8 as u64;
                        let sum = alu_op8(0, dst, src);
                        memory::write8(phys, sum as u8 as i32);
                        CPU64.write_reg8(reg, rex.present, dst as u8);
                    }
                    Ok(true)
                },
                0xC1 if op_size_66 && !rex.w => {
                    // XADD r/m16, r16 (Linux: `gs: xadd word [rip+x]` en switch_mm; el camino
                    // heredado de 32 bits ignoraba la base de GS)
                    let modrm = fetch_u8_rip()?;
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = CPU64.read_reg16(reg) as u64;
                    if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        let dst = CPU64.read_reg16(rm) as u64;
                        CPU64.lazy_flags.record(LazyFlagOp::Add, FlagOpSize::Size16, dst, src, (dst + src) & 0xFFFF);
                        CPU64.write_reg16(rm, (dst + src) as u16);
                        CPU64.write_reg16(reg, dst as u16);
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let user = *cpl == 3;
                        let dst = read_u16_vaddr_with_user(addr, user)? as u64;
                        write_u16_vaddr_with_user(addr, (dst + src) as u16, user)?;
                        CPU64.lazy_flags.record(LazyFlagOp::Add, FlagOpSize::Size16, dst, src, (dst + src) & 0xFFFF);
                        CPU64.write_reg16(reg, dst as u16);
                    }
                    Ok(true)
                },
                0xC1 if !op_size_66 || rex.w => {
                    // XADD r/m64/32, r64/32
                    let modrm = fetch_u8_rip()?;
                    let reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src = if rex.w {
                        CPU64.read_reg64(reg)
                    }
                    else {
                        CPU64.read_reg32(reg) as u64
                    };
                    if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        let dst = if rex.w {
                            CPU64.read_reg64(rm)
                        }
                        else {
                            CPU64.read_reg32(rm) as u64
                        };
                        let (sum, _) = alu_op_val(0, dst, src, rex.w);
                        if rex.w {
                            CPU64.write_reg64(rm, sum);
                            CPU64.write_reg64(reg, dst);
                        }
                        else {
                            CPU64.write_reg32(rm, sum as u32);
                            CPU64.write_reg32(reg, dst as u32);
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let user = *cpl == 3;
                        let dst = if rex.w {
                            read_u64_vaddr_with_user(addr, user)?
                        }
                        else {
                            read_u32_vaddr_with_user(addr, user)? as u64
                        };
                        let (sum, _) = alu_op_val(0, dst, src, rex.w);
                        if rex.w {
                            write_u64_vaddr_with_user(addr, sum, user)?;
                            CPU64.write_reg64(reg, dst);
                        }
                        else {
                            write_u32_vaddr_with_user(addr, sum as u32, user)?;
                            CPU64.write_reg32(reg, dst as u32);
                        }
                    }
                    Ok(true)
                },
                0xC8..=0xCF => {
                    // BSWAP r64/32
                    let reg = rex.extend_rm((op2 - 0xC8) as u32);
                    if rex.w {
                        CPU64.write_reg64(reg, CPU64.read_reg64(reg).swap_bytes());
                    }
                    else {
                        CPU64.write_reg32(reg, CPU64.read_reg32(reg).swap_bytes());
                    }
                    Ok(true)
                },
                0xC7 => {
                    // CMPXCHG16B m128 (/1 with REX.W), RDRAND (/6 reg), RDSEED (/7 reg)
                    let modrm = fetch_u8_rip()?;
                    let subop = (modrm >> 3) & 7;
                    if (modrm >> 6) != 3 && subop == 1 && rex.w {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let swapped = cmpxchg16b64(addr, *cpl == 3)?;
                        let zf_op = if swapped { 0u64 } else { 1u64 };
                        CPU64.lazy_flags.record(
                            LazyFlagOp::Logic,
                            FlagOpSize::Size64,
                            zf_op,
                            zf_op,
                            zf_op,
                        );
                        Ok(true)
                    }
                    else if rep_f3 && (modrm >> 6) == 3 && subop == 7 {
                        // RDPID r64 (F3 0F C7 /7)
                        let reg = rex.extend_rm((modrm & 7) as u32);
                        CPU64.write_reg64(reg, CPU64.tsc_aux as u64);
                        Ok(true)
                    }
                    else if (modrm >> 6) != 3 && (subop == 6 || subop == 7) {
                        // VMX: VMPTRLD (0F C7 /6), VMCLEAR (66 0F C7 /6), VMXON (F3 0F C7 /6), VMPTRST (0F C7 /7)
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        if *cpl != 0 {
                            trigger_gp(0);
                        }
                        else if subop == 7 {
                            write_u64_vaddr_with_user(addr, CPU64.vmcs_ptr, false)?;
                        }
                        else if rep_f3 {
                            let p = read_u64_vaddr_with_user(addr, false)?;
                            CPU64.vmxon = true;
                            CPU64.vmxon_ptr = p;
                        }
                        else if op_size_66 {
                            let p = read_u64_vaddr_with_user(addr, false)?;
                            if CPU64.vmcs_ptr == p {
                                CPU64.vmcs_ptr = u64::MAX;
                            }
                        }
                        else {
                            CPU64.vmcs_ptr = read_u64_vaddr_with_user(addr, false)?;
                        }
                        let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                        f &= !((1 << 0) | (1 << 6)); // VMsucceed: CF=0, ZF=0
                        CPU64.rflags = f;
                        CPU64.lazy_flags.set_materialized(f);
                        Ok(true)
                    }
                    else if (modrm >> 6) == 3 && (subop == 6 || subop == 7) {
                        let reg = rex.extend_rm((modrm & 7) as u32);
                        let mut x = read_tsc() ^ CPU64.rip.rotate_left(17) ^ 0x9E37_79B9_7F4A_7C15;
                        x ^= x >> 12;
                        x ^= x << 25;
                        x ^= x >> 27;
                        let rnd = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
                        if rex.w {
                            CPU64.write_reg64(reg, rnd);
                        }
                        else if op_size_66 {
                            CPU64.write_reg16(reg, rnd as u16);
                        }
                        else {
                            CPU64.write_reg32(reg, rnd as u32);
                        }
                        let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                        f = (f & !((1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 11)))
                            | 1;
                        CPU64.rflags = f;
                        CPU64.lazy_flags.set_materialized(f);
                        Ok(true)
                    }
                    else {
                        CPU64.rip = saved_rip;
                        Ok(false)
                    }
                },
                0xBC | 0xBD if op_size_66 && rep_f3 && !rex.w => {
                    // TZCNT/LZCNT r16, r/m16
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let v = if (modrm >> 6) == 3 {
                        CPU64.read_reg16(rex.extend_rm((modrm & 7) as u32))
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        read_u16_vaddr_with_user(addr, *cpl == 3)?
                    };
                    let res = if op2 == 0xBC { v.trailing_zeros() } else { v.leading_zeros() } as u16;
                    CPU64.write_reg16(dst, res);
                    let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    f &= !((1 << 0) | (1 << 6));
                    if v == 0 {
                        f |= 1 << 0;
                    }
                    if res == 0 {
                        f |= 1 << 6;
                    }
                    CPU64.rflags = f;
                    CPU64.lazy_flags.set_materialized(f);
                    Ok(true)
                },
                0xBC | 0xBD if !op_size_66 || rex.w => {
                    // BSF/TZCNT (BC) and BSR/LZCNT (BD) r64/32, r/m64/32
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src_val = if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        if rex.w {
                            CPU64.read_reg64(rm)
                        }
                        else {
                            CPU64.read_reg32(rm) as u64
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let user = *cpl == 3;
                        if rex.w {
                            read_u64_vaddr_with_user(addr, user)?
                        }
                        else {
                            read_u32_vaddr_with_user(addr, user)? as u64
                        }
                    };
                    if rep_f3 {
                        // TZCNT (BC) / LZCNT (BD)
                        let res = if op2 == 0xBC {
                            if rex.w {
                                src_val.trailing_zeros() as u64
                            }
                            else {
                                (src_val as u32).trailing_zeros() as u64
                            }
                        }
                        else if rex.w {
                            src_val.leading_zeros() as u64
                        }
                        else {
                            (src_val as u32).leading_zeros() as u64
                        };
                        let is_zero_src = if rex.w {
                            src_val == 0
                        }
                        else {
                            (src_val as u32) == 0
                        };
                        if rex.w {
                            CPU64.write_reg64(dst, res);
                        }
                        else {
                            CPU64.write_reg32(dst, res as u32);
                        }
                        let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                        f &= !((1 << 0) | (1 << 6));
                        if is_zero_src {
                            f |= 1 << 0;
                        }
                        if res == 0 {
                            f |= 1 << 6;
                        }
                        CPU64.rflags = f;
                        CPU64.lazy_flags.set_materialized(f);
                        return Ok(true);
                    }
                    if src_val == 0 {
                        CPU64.lazy_flags.record(
                            LazyFlagOp::Logic,
                            FlagOpSize::Size64,
                            0,
                            0,
                            0,
                        );
                    }
                    else {
                        let bit_idx = if op2 == 0xBC {
                            src_val.trailing_zeros() as u64
                        }
                        else if rex.w {
                            63 - (src_val.leading_zeros() as u64)
                        }
                        else {
                            31 - ((src_val as u32).leading_zeros() as u64)
                        };
                        CPU64.lazy_flags.record(
                            LazyFlagOp::Logic,
                            FlagOpSize::Size64,
                            1,
                            1,
                            1,
                        );
                        if rex.w {
                            CPU64.write_reg64(dst, bit_idx);
                        }
                        else {
                            CPU64.write_reg32(dst, bit_idx as u32);
                        }
                    }
                    Ok(true)
                },
                0xA4 | 0xA5 | 0xAC | 0xAD if !op_size_66 || rex.w => {
                    // SHLD (A4/A5) and SHRD (AC/AD) r/m64/32, r64/32, imm8/CL
                    let modrm = fetch_u8_rip()?;
                    let src_reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    let is_imm = (op2 & 1) == 0;
                    let is_shrd = op2 >= 0xAC;
                    let (dst_val, addr_opt, rm_opt) = if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        let v = if rex.w {
                            CPU64.read_reg64(rm)
                        }
                        else {
                            CPU64.read_reg32(rm) as u64
                        };
                        (v, None, Some(rm))
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let v = if rex.w {
                            read_u64_vaddr_with_user(addr, user)?
                        }
                        else {
                            read_u32_vaddr_with_user(addr, user)? as u64
                        };
                        (v, Some(addr), None)
                    };
                    let cnt_raw = if is_imm {
                        fetch_u8_rip()? as u32
                    }
                    else {
                        CPU64.read_reg8(RCX, false) as u32
                    };
                    let cnt = cnt_raw & if rex.w { 63 } else { 31 };
                    if cnt != 0 {
                        let src_val = if rex.w {
                            CPU64.read_reg64(src_reg)
                        }
                        else {
                            CPU64.read_reg32(src_reg) as u64
                        };
                        let res = if rex.w {
                            if is_shrd {
                                (dst_val >> cnt) | (src_val << (64 - cnt))
                            }
                            else {
                                (dst_val << cnt) | (src_val >> (64 - cnt))
                            }
                        }
                        else {
                            let d32 = dst_val as u32;
                            let s32 = src_val as u32;
                            if is_shrd {
                                ((d32 >> cnt) | (s32 << (32 - cnt))) as u64
                            }
                            else {
                                ((d32 << cnt) | (s32 >> (32 - cnt))) as u64
                            }
                        };
                        let size = if rex.w {
                            FlagOpSize::Size64
                        }
                        else {
                            FlagOpSize::Size32
                        };
                        let lop = if is_shrd { LazyFlagOp::Shr } else { LazyFlagOp::Shl };
                        CPU64.lazy_flags.record(lop, size, dst_val, cnt as u64, res);
                        if let Some(rm) = rm_opt {
                            if rex.w {
                                CPU64.write_reg64(rm, res);
                            }
                            else {
                                CPU64.write_reg32(rm, res as u32);
                            }
                        }
                        else if let Some(addr) = addr_opt {
                            if rex.w {
                                write_u64_vaddr_with_user(addr, res, user)?;
                            }
                            else {
                                write_u32_vaddr_with_user(addr, res as u32, user)?;
                            }
                        }
                    }
                    Ok(true)
                },
                0xA3 | 0xAB | 0xB3 | 0xBB if !op_size_66 || rex.w => {
                    // BT (A3), BTS (AB), BTR (B3), BTC (BB) r/m64/32, r64/32
                    let modrm = fetch_u8_rip()?;
                    let bit_reg = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let user = *cpl == 3;
                    let (bit, val, addr_opt, rm_opt) = if (modrm >> 6) == 3 {
                        let mask_bits = if rex.w { 63 } else { 31 };
                        let b = (CPU64.read_reg32(bit_reg) as u32) & mask_bits;
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        let v = if rex.w {
                            CPU64.read_reg64(rm)
                        }
                        else {
                            CPU64.read_reg32(rm) as u64
                        };
                        (b, v, None, Some(rm))
                    }
                    else {
                        let base_addr =
                            resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let bit_offset = if rex.w {
                            CPU64.read_reg64(bit_reg) as i64
                        }
                        else {
                            CPU64.read_reg32(bit_reg) as i32 as i64
                        };
                        let width = if rex.w { 64i64 } else { 32i64 };
                        let word_off = bit_offset.div_euclid(width);
                        let b = bit_offset.rem_euclid(width) as u32;
                        let eff_addr =
                            base_addr.wrapping_add((word_off * if rex.w { 8 } else { 4 }) as u64);
                        let v = if rex.w {
                            read_u64_vaddr_with_user(eff_addr, user)?
                        }
                        else {
                            read_u32_vaddr_with_user(eff_addr, user)? as u64
                        };
                        (b, v, Some(eff_addr), None)
                    };
                    let bit_mask = 1u64 << bit;
                    let old_bit = (val & bit_mask) != 0;
                    let mut cur_flags = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    if old_bit {
                        cur_flags |= 1;
                    }
                    else {
                        cur_flags &= !1;
                    }
                    CPU64.rflags = cur_flags;
                    CPU64.lazy_flags.set_materialized(cur_flags);
                    if op2 != 0xA3 {
                        let new_val = match op2 {
                            0xAB => val | bit_mask,
                            0xB3 => val & !bit_mask,
                            _ => val ^ bit_mask,
                        };
                        if let Some(rm) = rm_opt {
                            if rex.w {
                                CPU64.write_reg64(rm, new_val);
                            }
                            else {
                                CPU64.write_reg32(rm, new_val as u32);
                            }
                        }
                        else if let Some(eff_addr) = addr_opt {
                            if rex.w {
                                write_u64_vaddr_with_user(eff_addr, new_val, user)?;
                            }
                            else {
                                write_u32_vaddr_with_user(eff_addr, new_val as u32, user)?;
                            }
                        }
                    }
                    Ok(true)
                },
                0xBA => {
                    // Group 8: BT (/4), BTS (/5), BTR (/6), BTC (/7) r/m16/32/64, imm8
                    let is_16 = op_size_66 && !rex.w;
                    let modrm = fetch_u8_rip()?;
                    let subop = (modrm >> 3) & 7;
                    if subop < 4 {
                        crate::cpu::cpu::trigger_ud();
                        return Ok(true);
                    }
                    let mask_bits = if rex.w { 63 } else if is_16 { 15 } else { 31 };
                    let user = *cpl == 3;
                    let (val, addr_opt, rm_opt) = if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        let v = if rex.w {
                            CPU64.read_reg64(rm)
                        }
                        else if is_16 {
                            CPU64.read_reg16(rm) as u64
                        }
                        else {
                            CPU64.read_reg32(rm) as u64
                        };
                        (v, None, Some(rm))
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let v = if rex.w {
                            read_u64_vaddr_with_user(addr, user)?
                        }
                        else if is_16 {
                            read_u16_vaddr_with_user(addr, user)? as u64
                        }
                        else {
                            read_u32_vaddr_with_user(addr, user)? as u64
                        };
                        (v, Some(addr), None)
                    };
                    let bit = (fetch_u8_rip()? as u32) & mask_bits;
                    let bit_mask = 1u64 << bit;
                    let old_bit = (val & bit_mask) != 0;
                    let mut cur_flags = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
                    if old_bit {
                        cur_flags |= 1;
                    }
                    else {
                        cur_flags &= !1;
                    }
                    CPU64.rflags = cur_flags;
                    CPU64.lazy_flags.set_materialized(cur_flags);

                    let new_val = match subop {
                        4 => val,
                        5 => val | bit_mask,
                        6 => val & !bit_mask,
                        _ => val ^ bit_mask,
                    };
                    if subop != 4 {
                        if let Some(rm) = rm_opt {
                            if rex.w {
                                CPU64.write_reg64(rm, new_val);
                            }
                            else if is_16 {
                                CPU64.write_reg16(rm, new_val as u16);
                            }
                            else {
                                CPU64.write_reg32(rm, new_val as u32);
                            }
                        }
                        else if let Some(addr) = addr_opt {
                            if rex.w {
                                write_u64_vaddr_with_user(addr, new_val, user)?;
                            }
                            else if is_16 {
                                write_u16_vaddr_with_user(addr, new_val as u16, user)?;
                            }
                            else {
                                write_u32_vaddr_with_user(addr, new_val as u32, user)?;
                            }
                        }
                    }
                    Ok(true)
                },
                0x80..=0x8F => {
                    // Jcc rel32
                    let disp = (fetch_u32_rip()? as i32) as i64 as u64;
                    if CPU64.lazy_flags.eval_cc(op2 & 0xF) {
                        CPU64.rip = CPU64.rip.wrapping_add(disp);
                    }
                    Ok(true)
                },
                0xAF => {
                    // IMUL r16/32/64, r/m16/32/64
                    let is_16 = op_size_66 && !rex.w;
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let src_val = if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        if rex.w {
                            CPU64.read_reg64(rm)
                        }
                        else if is_16 {
                            CPU64.read_reg16(rm) as u64
                        }
                        else {
                            CPU64.read_reg32(rm) as u64
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let user = *cpl == 3;
                        if rex.w {
                            read_u64_vaddr_with_user(addr, user)?
                        }
                        else if is_16 {
                            read_u16_vaddr_with_user(addr, user)? as u64
                        }
                        else {
                            read_u32_vaddr_with_user(addr, user)? as u64
                        }
                    };
                    let overflow = if rex.w {
                        let full = (CPU64.read_reg64(dst) as i64 as i128) * (src_val as i64 as i128);
                        CPU64.write_reg64(dst, full as u64);
                        full != (full as i64) as i128
                    }
                    else if is_16 {
                        let full = (CPU64.read_reg16(dst) as i16 as i32) * (src_val as i16 as i32);
                        CPU64.write_reg16(dst, full as u16);
                        full != (full as i16) as i32
                    }
                    else {
                        let full = (CPU64.read_reg32(dst) as i32 as i64) * (src_val as i32 as i64);
                        CPU64.write_reg32(dst, full as u32);
                        full != (full as i32) as i64
                    };
                    set_mul_flags(overflow);
                    Ok(true)
                },
                0xB6 | 0xB7 | 0xBE | 0xBF if op_size_66 && !rex.w => {
                    // MOVZX/MOVSX r16, r/m8 (B6/BE) o r16, r/m16 (B7/BF): escritura de 16 bits
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let byte_src = op2 == 0xB6 || op2 == 0xBE;
                    let v: u16 = if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        if byte_src {
                            let b = CPU64.read_reg8(rm, rex.present);
                            if op2 == 0xBE { b as i8 as i16 as u16 } else { b as u16 }
                        }
                        else {
                            CPU64.read_reg16(rm)
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        if byte_src {
                            let p = translate_address_vaddr(addr, false, *cpl == 3, false, true, false)?;
                            let b = memory::read8(p) as u8;
                            if op2 == 0xBE { b as i8 as i16 as u16 } else { b as u16 }
                        }
                        else {
                            read_u16_vaddr_with_user(addr, *cpl == 3)?
                        }
                    };
                    CPU64.write_reg16(dst, v);
                    Ok(true)
                },
                0xB6 | 0xB7 | 0xBE | 0xBF if !op_size_66 || rex.w => {
                    // MOVZX (B6/B7) / MOVSX (BE/BF) r64/32, r/m8 or r/m16
                    let modrm = fetch_u8_rip()?;
                    let dst = rex.extend_reg(((modrm >> 3) & 7) as u32);
                    let is_16 = (op2 & 1) != 0;
                    let is_signed = op2 >= 0xBE;
                    let raw = if (modrm >> 6) == 3 {
                        let rm = rex.extend_rm((modrm & 7) as u32);
                        if is_16 {
                            CPU64.read_reg16(rm) as u64
                        }
                        else {
                            CPU64.read_reg8(rm, rex.present) as u64
                        }
                    }
                    else {
                        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                        let user = *cpl == 3;
                        if is_16 {
                            read_u16_vaddr_with_user(addr, user)? as u64
                        }
                        else {
                            let phys = data_phys_fast(addr, false, user)?;
                            memory::read8(phys) as u8 as u64
                        }
                    };
                    let extended = match (is_16, is_signed) {
                        (false, false) => raw & 0xFF,
                        (true, false) => raw & 0xFFFF,
                        (false, true) => (raw as u8 as i8 as i64) as u64,
                        (true, true) => (raw as u16 as i16 as i64) as u64,
                    };
                    if rex.w {
                        CPU64.write_reg64(dst, extended);
                    }
                    else {
                        CPU64.write_reg32(dst, extended as u32);
                    }
                    Ok(true)
                },
                0x30 => {
                    // WRMSR (uses ECX, EDX:EAX)
                    sync_x64_regs_to_legacy();
                    crate::cpu::instructions_0f::instr_0F30();
                    Ok(true)
                },
                0x31 => {
                    // RDTSC -> EDX:EAX (zero-extended to RAX/RDX)
                    let tsc = read_tsc();
                    CPU64.write_reg64(RAX, tsc & 0xFFFF_FFFF);
                    CPU64.write_reg64(RDX, tsc >> 32);
                    Ok(true)
                },
                0x32 => {
                    // RDMSR (uses ECX -> writes EDX:EAX, zero-extended to RAX/RDX)
                    sync_x64_regs_to_legacy();
                    crate::cpu::instructions_0f::instr_0F32();
                    sync_legacy_rax_rdx_to_x64();
                    Ok(true)
                },
                0xA2 => {
                    // CPUID (uses EAX/ECX -> writes EAX/EBX/ECX/EDX, zero-extended)
                    sync_x64_regs_to_legacy();
                    crate::cpu::instructions_0f::instr_0FA2();
                    for i in 0..4usize {
                        CPU64.reg64[i] = (*crate::cpu::global_pointers::reg32.add(i) as u32) as u64;
                    }
                    Ok(true)
                },
                0x20 if !rex.r => {
                    // MOV r64, CR0/CR2/CR3/CR4
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) == 3 {
                        if *cpl != 0 {
                            trigger_gp(0);
                        }
                        else {
                            let cr_idx = ((modrm >> 3) & 7) as usize;
                            let dst = rex.extend_rm((modrm & 7) as u32);
                            let val = match cr_idx {
                                2 => crate::paging::mmu64::TLB64_CR2,
                                3 => crate::paging::mmu64::TLB64_CR3,
                                0 | 4 => (*crate::cpu::global_pointers::cr.add(cr_idx) as u32) as u64,
                                _ => {
                                    trigger_gp(0);
                                    return Ok(true);
                                },
                            };
                            CPU64.write_reg64(dst, val);
                        }
                        Ok(true)
                    }
                    else {
                        CPU64.rip = saved_rip;
                        Ok(false)
                    }
                },
                0x22 if !rex.r => {
                    // MOV CR0/CR2/CR3/CR4, r64
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) == 3 {
                        if *cpl != 0 {
                            trigger_gp(0);
                        }
                        else {
                            let cr_idx = ((modrm >> 3) & 7) as usize;
                            let src = rex.extend_rm((modrm & 7) as u32);
                            let val = CPU64.read_reg64(src);
                            match cr_idx {
                                0 => crate::cpu::cpu::set_cr0(val as i32),
                                2 => crate::paging::mmu64::TLB64_CR2 = val,
                                3 => {
                                    crate::paging::mmu64::tlb64_set_cr3(
                                        val,
                                        (*crate::cpu::global_pointers::cr.add(4)
                                            & crate::cpu::cpu::CR4_PCIDE)
                                            != 0,
                                    );
                                },
                                4 => {
                                    *crate::cpu::global_pointers::cr.add(4) = val as i32;
                                    crate::paging::mmu64::tlb64_clear_all();
                                },
                                _ => trigger_gp(0),
                            }
                        }
                        Ok(true)
                    }
                    else {
                        CPU64.rip = saved_rip;
                        Ok(false)
                    }
                },
                0x21 | 0x23 => {
                    // MOV r64, DRn (21) / MOV DRn, r64 (23)
                    let modrm = fetch_u8_rip()?;
                    if *cpl != 0 {
                        trigger_gp(0);
                        return Ok(true);
                    }
                    let dr_idx = ((modrm >> 3) & 7) as usize;
                    let gpr = rex.extend_rm((modrm & 7) as u32);
                    if op2 == 0x21 {
                        CPU64.write_reg64(gpr, CPU64.dr[dr_idx]);
                    }
                    else {
                        CPU64.dr[dr_idx] = CPU64.read_reg64(gpr);
                    }
                    Ok(true)
                },
                0x20 if rex.r => {
                    // MOV r64, CR8
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) == 3 && ((modrm >> 3) & 7) == 0 {
                        if *cpl != 0 {
                            trigger_gp(0);
                        }
                        else {
                            let dst = rex.extend_rm((modrm & 7) as u32);
                            CPU64.write_reg64(dst, CPU64.cr8);
                        }
                        Ok(true)
                    }
                    else {
                        CPU64.rip = saved_rip;
                        Ok(false)
                    }
                },
                0x22 if rex.r => {
                    // MOV CR8, r64
                    let modrm = fetch_u8_rip()?;
                    if (modrm >> 6) == 3 && ((modrm >> 3) & 7) == 0 {
                        let src = rex.extend_rm((modrm & 7) as u32);
                        let val = CPU64.read_reg64(src);
                        write_cr8(val);
                        Ok(true)
                    }
                    else {
                        CPU64.rip = saved_rip;
                        Ok(false)
                    }
                },
                0x6E | 0x7E if !op_size_66 && !rep_f2 && !rep_f3 && rex.w => {
                    // MOVQ mm, r/m64 (6E) / MOVQ r/m64, mm (7E)
                    let modrm = fetch_u8_rip()?;
                    let mm = ((modrm >> 3) & 7) as i32;
                    let user = *cpl == 3;
                    crate::cpu::cpu::transition_fpu_to_mmx();
                    if op2 == 0x6E {
                        let v = if (modrm >> 6) == 3 {
                            CPU64.read_reg64(rex.extend_rm((modrm & 7) as u32))
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            read_u64_vaddr_with_user(addr, user)?
                        };
                        crate::cpu::cpu::write_mmx_reg64(mm, v);
                    }
                    else {
                        let v = crate::cpu::cpu::read_mmx64s(mm);
                        if (modrm >> 6) == 3 {
                            CPU64.write_reg64(rex.extend_rm((modrm & 7) as u32), v);
                        }
                        else {
                            let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
                            write_u64_vaddr_with_user(addr, v, user)?;
                        }
                    }
                    Ok(true)
                },
                // las formas SSE de estos opcodes, y EMMS, van por otro lado
                0x2A | 0x2C | 0x2D if !rep_f2 && !rep_f3 => cvt_mmx64(op2, op_size_66, rex, addr_size_67, seg_override),
                0xD6 if rep_f2 || rep_f3 => cvt_mmx64(op2, rep_f2, rex, addr_size_67, seg_override),
                0x60..=0x6B | 0x6E..=0x76 | 0x7E | 0x7F | 0xC4 | 0xC5 | 0xD1..=0xD5 | 0xD7..=0xE5 | 0xE7..=0xEF
                | 0xF1..=0xFE
                    if !op_size_66 && !rep_f2 && !rep_f3 =>
                {
                    mmx64(op2, rex, addr_size_67, seg_override)
                },
                _ => try_legacy_sse_as_vex(1, op2, op_size_66, rep_f2, rep_f3, rex, saved_rip),
            }
        },
        _ => {
            CPU64.rip = saved_rip;
            Ok(false)
        },
    }
}

#[inline(always)]
unsafe fn data_phys_fast(vaddr: u64, for_writing: bool, user: bool) -> OrPageFault<u32> {
    let page = vaddr & !0xFFF;
    let user_u8 = user as u8;
    if for_writing {
        if CPU64.data_write_cache_valid
            && CPU64.data_write_cache_page == page
            && CPU64.data_write_cache_cpl == user_u8
        {
            return Ok(CPU64.data_write_cache_phys_base | (vaddr as u32 & 0xFFF));
        }
        let phys = translate_address_vaddr(vaddr, true, user, false, true, false)?;
        let phys_base = phys & !0xFFF;
        if !memory::in_mapped_range(phys_base) {
            CPU64.data_write_cache_page = page;
            CPU64.data_write_cache_phys_base = phys_base;
            CPU64.data_write_cache_cpl = user_u8;
            CPU64.data_write_cache_valid = true;
        }
        Ok(phys)
    }
    else {
        if CPU64.data_read_cache_valid
            && CPU64.data_read_cache_page == page
            && CPU64.data_read_cache_cpl == user_u8
        {
            return Ok(CPU64.data_read_cache_phys_base | (vaddr as u32 & 0xFFF));
        }
        let phys = translate_address_vaddr(vaddr, false, user, false, true, false)?;
        let phys_base = phys & !0xFFF;
        if !memory::in_mapped_range(phys_base) {
            CPU64.data_read_cache_page = page;
            CPU64.data_read_cache_phys_base = phys_base;
            CPU64.data_read_cache_cpl = user_u8;
            CPU64.data_read_cache_valid = true;
        }
        Ok(phys)
    }
}

#[inline(always)]
unsafe fn read_u16_vaddr_with_user(vaddr: u64, user: bool) -> OrPageFault<u16> {
    if (vaddr & 0xFFF) <= 0xFFE {
        let phys = data_phys_fast(vaddr, false, user)?;
        Ok(memory::read16(phys) as u16)
    }
    else {
        let b0 = {
            let p = translate_address_vaddr(vaddr, false, user, false, true, false)?;
            memory::read8(p) as u8 as u16
        };
        let b1 = {
            let p = translate_address_vaddr(vaddr.wrapping_add(1), false, user, false, true, false)?;
            memory::read8(p) as u8 as u16
        };
        Ok(b0 | (b1 << 8))
    }
}

#[inline(always)]
unsafe fn write_u16_vaddr_with_user(vaddr: u64, val: u16, user: bool) -> OrPageFault<()> {
    if (vaddr & 0xFFF) <= 0xFFE {
        let phys = data_phys_fast(vaddr, true, user)?;
        memory::write16(phys, val as i32);
    }
    else {
        let p0 = translate_address_vaddr(vaddr, true, user, false, true, false)?;
        memory::write8(p0, (val & 0xFF) as i32);
        let p1 = translate_address_vaddr(vaddr.wrapping_add(1), true, user, false, true, false)?;
        memory::write8(p1, ((val >> 8) & 0xFF) as i32);
    }
    Ok(())
}

#[inline(always)]
unsafe fn read_u32_vaddr_with_user(vaddr: u64, user: bool) -> OrPageFault<u32> {
    if (vaddr & 0xFFF) <= 0xFFC {
        let phys = data_phys_fast(vaddr, false, user)?;
        Ok(memory::read32s(phys) as u32)
    }
    else {
        let mut val = 0u32;
        for i in 0..4u64 {
            let phys = translate_address_vaddr(vaddr.wrapping_add(i), false, user, false, true, false)?;
            val |= (memory::read8(phys) as u8 as u32) << (i * 8);
        }
        Ok(val)
    }
}

#[inline(always)]
unsafe fn write_u32_vaddr_with_user(vaddr: u64, val: u32, user: bool) -> OrPageFault<()> {
    if (vaddr & 0xFFF) <= 0xFFC {
        let phys = data_phys_fast(vaddr, true, user)?;
        memory::write32(phys, val as i32);
    }
    else {
        for i in 0..4u64 {
            let phys = translate_address_vaddr(vaddr.wrapping_add(i), true, user, false, true, false)?;
            memory::write8(phys, ((val >> (i * 8)) & 0xFF) as i32);
        }
    }
    Ok(())
}

/// CMOVcc, CMPXCHG, BT/BTS/BTR/BTC, SHLD/SHRD y BSF/BSR con operandos de 16 bits (0F xx con prefijo 66)
#[inline(never)]
unsafe fn gpr16_0f(op: u8, rex: RexPrefix, addr32: bool, seg: Option<u32>) -> OrPageFault<bool> {
    let modrm = fetch_u8_rip()?;
    let user = *cpl == 3;
    let reg = rex.extend_reg((modrm >> 3 & 7) as u32);
    let rm = rex.extend_rm((modrm & 7) as u32);
    let is_reg = modrm >> 6 == 3;
    let mut addr = if is_reg { 0 } else { resolve_modrm64_with_op(modrm, rex, addr32, seg)? };
    let is_bt = matches!(op, 0xA3 | 0xAB | 0xB3 | 0xBB);
    if is_bt && !is_reg {
        // el indice, con signo, puede apuntar fuera de la palabra
        addr = addr.wrapping_add((CPU64.read_reg16(reg) as i16 >> 4) as i64 as u64 * 2);
    }
    let imm = if matches!(op, 0xA4 | 0xAC) { fetch_u8_rip()? } else { 0 };
    let val = if is_reg { CPU64.read_reg16(rm) } else { read_u16_vaddr_with_user(addr, user)? };
    let src = CPU64.read_reg16(reg);
    let store = |v: u16| -> OrPageFault<()> {
        if is_reg {
            CPU64.write_reg16(rm, v);
            Ok(())
        }
        else {
            write_u16_vaddr_with_user(addr, v, user)
        }
    };
    match op {
        0x40..=0x4F => {
            if CPU64.lazy_flags.eval_cc(op & 0xF) {
                CPU64.write_reg16(reg, val);
            }
        },
        0xB1 => {
            let acc = CPU64.read_reg16(RAX);
            // el procesador escribe siempre: un destino de solo lectura falla aunque no coincida
            store(if acc == val { src } else { val })?;
            alu_op16(7, acc as u64, val as u64);
            if acc != val {
                CPU64.write_reg16(RAX, val);
            }
        },
        0xBC | 0xBD => {
            let mut f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags) & !(1 << 6);
            if val == 0 {
                f |= 1 << 6;
            }
            else {
                let bit = if op == 0xBC { val.trailing_zeros() } else { 15 - val.leading_zeros() };
                CPU64.write_reg16(reg, bit as u16);
            }
            CPU64.rflags = f;
            CPU64.lazy_flags.set_materialized(f);
        },
        0xA4 | 0xA5 | 0xAC | 0xAD => {
            let count = (if op & 1 == 0 { imm } else { CPU64.read_reg8(RCX, false) } & 31) as u32;
            if count != 0 {
                let wide = (val as u64) << 32 | (src as u64) << 16 | val as u64;
                let right = op >= 0xAC;
                let res = if right { wide >> count } else { wide << count >> 32 } as u16;
                store(res)?;
                let kind = if right { LazyFlagOp::Shr } else { LazyFlagOp::Shl };
                CPU64.lazy_flags.record(kind, FlagOpSize::Size16, val as u64, count as u64, res as u64);
            }
        },
        _ => {
            let mask = 1u16 << (src & 15);
            match op {
                0xAB => store(val | mask)?,
                0xB3 => store(val & !mask)?,
                0xBB => store(val ^ mask)?,
                _ => {},
            }
            let f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags) & !1 | (val & mask != 0) as u64;
            CPU64.rflags = f;
            CPU64.lazy_flags.set_materialized(f);
        },
    }
    Ok(true)
}

/// Instrucciones MMX (0F xx sin prefijos) en modo de 64 bits. El interprete clasico no sirve: ignora REX,
/// y con el los registros R8 a R15 y las direcciones de 64 bits. Linux no las usa; ReactOS x64, si.
#[inline(never)]
unsafe fn mmx64(op: u8, rex: RexPrefix, addr32: bool, seg: Option<u32>) -> OrPageFault<bool> {
    use crate::cpu::cpu::{read_mmx64s, transition_fpu_to_mmx, write_mmx_reg64};
    use crate::cpu::instructions_0f as i;
    let modrm = fetch_u8_rip()?;
    let user = *cpl == 3;
    let is_reg = modrm >> 6 == 3;
    let reg = (modrm >> 3 & 7) as i32;
    let rm = (modrm & 7) as i32;
    let gpr = rex.extend_rm(rm as u32);
    // formas que solo existen con registro o solo con memoria
    if matches!(op, 0x71..=0x73 | 0xC5 | 0xD7 | 0xF7) && !is_reg || op == 0xE7 && is_reg {
        crate::cpu::cpu::trigger_ud();
        return Ok(true);
    }
    let addr = if is_reg { 0 } else { resolve_modrm64_with_op(modrm, rex, addr32, seg)? };
    match op {
        0x6E => {
            let v = if is_reg { CPU64.read_reg64(gpr) as u32 } else { read_u32_vaddr_with_user(addr, user)? };
            write_mmx_reg64(reg, v as u64);
        },
        0x7E => {
            let v = read_mmx64s(reg) as u32;
            if is_reg {
                CPU64.write_reg64(gpr, v as u64);
            }
            else {
                write_u32_vaddr_with_user(addr, v, user)?;
            }
        },
        0x7F | 0xE7 => {
            let v = read_mmx64s(reg);
            if is_reg {
                write_mmx_reg64(rm, v);
            }
            else {
                write_u64_vaddr_with_user(addr, v, user)?;
            }
        },
        0x71..=0x73 => {
            let imm = fetch_u8_rip()? as i32;
            match (op, reg) {
                (0x71, 2) => i::instr_0F71_2_reg(rm, imm),
                (0x71, 4) => i::instr_0F71_4_reg(rm, imm),
                (0x71, 6) => i::instr_0F71_6_reg(rm, imm),
                (0x72, 2) => i::instr_0F72_2_reg(rm, imm),
                (0x72, 4) => i::instr_0F72_4_reg(rm, imm),
                (0x72, 6) => i::instr_0F72_6_reg(rm, imm),
                (0x73, 2) => i::instr_0F73_2_reg(rm, imm),
                (0x73, 6) => i::instr_0F73_6_reg(rm, imm),
                _ => {
                    crate::cpu::cpu::trigger_ud();
                    return Ok(true);
                },
            }
        },
        0xC4 => {
            let v = if is_reg { CPU64.read_reg64(gpr) as i32 } else { read_u16_vaddr_with_user(addr, user)? as i32 };
            let imm = fetch_u8_rip()? as i32;
            i::instr_0FC4(v, reg, imm);
        },
        0xC5 => {
            let imm = fetch_u8_rip()? as u32;
            CPU64.write_reg64(rex.extend_reg(reg as u32), read_mmx64s(rm) >> (imm & 3) * 16 & 0xFFFF);
        },
        0xD7 => CPU64.write_reg64(rex.extend_reg(reg as u32), i::instr_0FD7(rm) as u32 as u64),
        0xF7 => {
            // MASKMOVQ [rdi]
            let mut to = CPU64.read_reg64(7);
            if addr32 {
                to &= 0xFFFF_FFFF;
            }
            match seg {
                Some(s) if s == crate::regs::FS => to = to.wrapping_add(CPU64.fs_base),
                Some(s) if s == crate::regs::GS => to = to.wrapping_add(CPU64.gs_base),
                _ => {},
            }
            let (data, mask) = (read_mmx64s(reg).to_le_bytes(), read_mmx64s(rm).to_le_bytes());
            let mut bytes = read_u64_vaddr_with_user(to, user)?.to_le_bytes();
            for k in 0..8 {
                if mask[k] & 0x80 != 0 {
                    bytes[k] = data[k];
                }
            }
            write_u64_vaddr_with_user(to, u64::from_le_bytes(bytes), user)?;
        },
        _ => {
            let b = if is_reg {
                read_mmx64s(rm)
            }
            else if op <= 0x62 {
                read_u32_vaddr_with_user(addr, user)? as u64
            }
            else {
                read_u64_vaddr_with_user(addr, user)?
            };
            match op {
                0x60 => i::instr_0F60(b as i32, reg),
                0x61 => i::instr_0F61(b as i32, reg),
                0x62 => i::instr_0F62(b as i32, reg),
                0x70 => {
                    let imm = fetch_u8_rip()? as i32;
                    i::instr_0F70(b, reg, imm)
                },
                0x63 => i::instr_0F63(b, reg),
                0x64 => i::instr_0F64(b, reg),
                0x65 => i::instr_0F65(b, reg),
                0x66 => i::instr_0F66(b, reg),
                0x67 => i::instr_0F67(b, reg),
                0x68 => i::instr_0F68(b, reg),
                0x69 => i::instr_0F69(b, reg),
                0x6A => i::instr_0F6A(b, reg),
                0x6B => i::instr_0F6B(b, reg),
                0x6F => i::instr_0F6F(b, reg),
                0x74 => i::instr_0F74(b, reg),
                0x75 => i::instr_0F75(b, reg),
                0x76 => i::instr_0F76(b, reg),
                0xD1 => i::instr_0FD1(b, reg),
                0xD2 => i::instr_0FD2(b, reg),
                0xD3 => i::instr_0FD3(b, reg),
                0xD4 => i::instr_0FD4(b, reg),
                0xD5 => i::instr_0FD5(b, reg),
                0xD8 => i::instr_0FD8(b, reg),
                0xD9 => i::instr_0FD9(b, reg),
                0xDA => i::instr_0FDA(b, reg),
                0xDB => i::instr_0FDB(b, reg),
                0xDC => i::instr_0FDC(b, reg),
                0xDD => i::instr_0FDD(b, reg),
                0xDE => i::instr_0FDE(b, reg),
                0xDF => i::instr_0FDF(b, reg),
                0xE0 => i::instr_0FE0(b, reg),
                0xE1 => i::instr_0FE1(b, reg),
                0xE2 => i::instr_0FE2(b, reg),
                0xE3 => i::instr_0FE3(b, reg),
                0xE4 => i::instr_0FE4(b, reg),
                0xE5 => i::instr_0FE5(b, reg),
                0xE8 => i::instr_0FE8(b, reg),
                0xE9 => i::instr_0FE9(b, reg),
                0xEA => i::instr_0FEA(b, reg),
                0xEB => i::instr_0FEB(b, reg),
                0xEC => i::instr_0FEC(b, reg),
                0xED => i::instr_0FED(b, reg),
                0xEE => i::instr_0FEE(b, reg),
                0xEF => i::instr_0FEF(b, reg),
                0xF1 => i::instr_0FF1(b, reg),
                0xF2 => i::instr_0FF2(b, reg),
                0xF3 => i::instr_0FF3(b, reg),
                0xF4 => i::instr_0FF4(b, reg),
                0xF5 => i::instr_0FF5(b, reg),
                0xF6 => i::instr_0FF6(b, reg),
                0xF8 => i::instr_0FF8(b, reg),
                0xF9 => i::instr_0FF9(b, reg),
                0xFA => i::instr_0FFA(b, reg),
                0xFB => i::instr_0FFB(b, reg),
                0xFC => i::instr_0FFC(b, reg),
                0xFD => i::instr_0FFD(b, reg),
                0xFE => i::instr_0FFE(b, reg),
                _ => dbg_assert!(false),
            }
        },
    }
    transition_fpu_to_mmx();
    Ok(true)
}

/// Conversiones entre XMM y MMX: CVTPI2PS/PD, CVT(T)PS/PD2PI (`alt` = prefijo 66), MOVDQ2Q (`alt`) y MOVQ2DQ.
/// Los calculos son los del interprete clasico, que trabaja con sus propios XMM0 a XMM7.
#[inline(never)]
unsafe fn cvt_mmx64(op: u8, alt: bool, rex: RexPrefix, addr32: bool, seg: Option<u32>) -> OrPageFault<bool> {
    use crate::cpu::cpu::{read_mmx64s, transition_fpu_to_mmx, write_mmx_reg64};
    use crate::cpu::global_pointers::reg_xmm;
    use crate::cpu::instructions_0f as i;
    let modrm = fetch_u8_rip()?;
    let is_reg = modrm >> 6 == 3;
    let (reg, rm) = ((modrm >> 3 & 7) as u32, (modrm & 7) as u32);
    let (xreg, xrm) = (rex.extend_reg(reg) as usize, rex.extend_rm(rm) as usize);
    if op == 0xD6 {
        if !is_reg {
            crate::cpu::cpu::trigger_ud();
            return Ok(true);
        }
        if alt {
            write_mmx_reg64(reg as i32, CPU64.reg_xmm[xrm].u64[0]);
        }
        else {
            CPU64.reg_xmm[xreg] = reg128 { u64: [read_mmx64s(rm as i32), 0] };
        }
        transition_fpu_to_mmx();
        return Ok(true);
    }
    if op == 0x2A {
        let v = if is_reg {
            read_mmx64s(rm as i32)
        }
        else {
            let addr = resolve_modrm64_with_op(modrm, rex, addr32, seg)?;
            read_u64_vaddr_with_user(addr, *cpl == 3)?
        };
        *reg_xmm = CPU64.reg_xmm[xreg];
        if alt { i::instr_660F2A(v, 0) } else { i::instr_0F2A(v, 0) }
        CPU64.reg_xmm[xreg] = *reg_xmm;
        if is_reg || !alt {
            transition_fpu_to_mmx();
        }
        return Ok(true);
    }
    let v = if is_reg {
        CPU64.reg_xmm[xrm]
    }
    else {
        let addr = resolve_modrm64_with_op(modrm, rex, addr32, seg)?;
        if alt {
            if addr & 15 != 0 {
                trigger_gp(0);
                return Ok(true);
            }
            memory::read128(translate_address_vaddr(addr, false, *cpl == 3, false, true, false)?)
        }
        else {
            reg128 { u64: [read_u64_vaddr_with_user(addr, *cpl == 3)?, 0] }
        }
    };
    match (op, alt) {
        (0x2C, false) => i::instr_0F2C(v.u64[0], reg as i32),
        (0x2C, true) => i::instr_660F2C(v, reg as i32),
        (0x2D, false) => i::instr_0F2D(v.u64[0], reg as i32),
        _ => i::instr_660F2D(v, reg as i32),
    }
    transition_fpu_to_mmx();
    Ok(true)
}

#[inline(always)]
/// Operandos MMX de las SSSE3 en forma MMX (0F 38 xx / 0F 3A 0F sin prefijo 66)
unsafe fn mmx_ssse3_operands(modrm: u8, rex: RexPrefix, addr_size_67: bool, seg_override: Option<u32>) -> OrPageFault<(i32, u64, u64)> {
    let dst = ((modrm >> 3) & 7) as i32;
    let src = if (modrm >> 6) == 3 {
        crate::cpu::cpu::read_mmx64s((modrm & 7) as i32)
    }
    else {
        let addr = resolve_modrm64_with_op(modrm, rex, addr_size_67, seg_override)?;
        read_u64_vaddr_with_user(addr, *cpl == 3)?
    };
    crate::cpu::cpu::transition_fpu_to_mmx();
    Ok((dst, crate::cpu::cpu::read_mmx64s(dst), src))
}

unsafe fn read_u64_vaddr_with_user(vaddr: u64, user: bool) -> OrPageFault<u64> {
    if (vaddr & 0xFFF) <= 0xFF8 {
        let phys = data_phys_fast(vaddr, false, user)?;
        Ok(memory::read64s(phys) as u64)
    }
    else {
        let mut val = 0u64;
        for i in 0..8u64 {
            let phys = translate_address_vaddr(vaddr.wrapping_add(i), false, user, false, true, false)?;
            val |= (memory::read8(phys) as u8 as u64) << (i * 8);
        }
        Ok(val)
    }
}

#[inline(always)]
unsafe fn write_u64_vaddr_with_user(vaddr: u64, val: u64, user: bool) -> OrPageFault<()> {
    if (vaddr & 0xFFF) <= 0xFF8 {
        let phys = data_phys_fast(vaddr, true, user)?;
        mem64_write64(phys, val);
    }
    else {
        for i in 0..8u64 {
            let phys = translate_address_vaddr(vaddr.wrapping_add(i), true, user, false, true, false)?;
            memory::write8(phys, ((val >> (i * 8)) & 0xFF) as i32);
        }
    }
    Ok(())
}

#[inline(always)]
unsafe fn read_u64_vaddr(vaddr: u64) -> OrPageFault<u64> {
    read_u64_vaddr_with_user(vaddr, false)
}

#[inline(always)]
unsafe fn write_u64_vaddr(vaddr: u64, val: u64) -> OrPageFault<()> {
    write_u64_vaddr_with_user(vaddr, val, false)
}

/// Delivers an interrupt or exception in 64-bit Long Mode using 16-byte IDT gates,
/// 64-bit TSS IST1..IST7 / RSP0..RSP2 stack switching, 16-byte RSP alignment,
/// and the unconditional 5-element 64-bit interrupt stack frame (SS, RSP, RFLAGS, CS, RIP).
/// Ultimas excepciones/interrupciones entregadas en Long Mode (tambien en release, coste
/// minimo): (vector, error, rip, fault_rip, cs, cpl, rsp, cr2, software). Se vuelca en un
/// triple fault para poder diagnosticarlo sin la version de depuracion.
pub static mut EXC64: [(i32, i64, u64, u64, u16, u8, u64, u64, bool); 16] =
    [(0, -1, 0, 0, 0, 0, 0, 0, false); 16];
pub static mut EXC64_POS: usize = 0;

/// Eventos de transicion (release, coste minimo): (tipo, rip, cs, cpl, gs_base, kernel_gs_base, extra).
pub static mut EVT64: [(&'static str, u64, u16, u8, u64, u64, u64); 64] =
    [("", 0, 0, 0, 0, 0, 0); 64];
pub static mut EVT64_POS: usize = 0;

#[inline(always)]
pub unsafe fn evt64(kind: &'static str, extra: u64) {
    let i = EVT64_POS % 64;
    EVT64[i] = (kind, CPU64.rip, *sreg.offset(CS as isize), *cpl, CPU64.gs_base, CPU64.kernel_gs_base, extra);
    EVT64_POS = EVT64_POS.wrapping_add(1);
}

pub unsafe fn exc64_dump() {
    if EVT64_POS != 0 {
        console_log!("---- ultimos eventos de transicion (antiguo -> reciente) ----");
        let n = EVT64_POS.min(64);
        for k in 0..n {
            let (kind, rip, cs, c, gs, kgs, extra) = EVT64[(EVT64_POS - n + k) % 64];
            console_log!(
                "  {:8} rip={:#x} cs={:#x} cpl={} gs_base={:#x} kernel_gs_base={:#x} extra={:#x}",
                kind, rip, cs, c, gs, kgs, extra
            );
        }
        EVT64_POS = 0;
    }
    if EXC64_POS == 0 {
        return;
    }
    console_log!("---- ultimas excepciones en Long Mode (antigua -> reciente) ----");
    let n = EXC64_POS.min(16);
    for k in 0..n {
        let (v, e, rip, frip, cs, cpl_v, rsp, cr2, sw) = EXC64[(EXC64_POS - n + k) % 16];
        console_log!(
            "  vec={:#x}{} err={:#x} rip={:#x} fault_rip={:#x} cs={:#x} cpl={} rsp={:#x} cr2={:#x}",
            v, if sw { " (int sw)" } else { "" }, e, rip, frip, cs, cpl_v, rsp, cr2
        );
    }
    console_log!(
        "  estado: rip={:#x} cs={:#x} cpl={} cs_l={} rflags={:#x} tr_base={:#x} idtr_base={:#x}",
        CPU64.rip, *sreg.offset(CS as isize), *cpl, CPU64.cs_l, CPU64.rflags, CPU64.tr_base, CPU64.idtr_base
    );
    EXC64_POS = 0;
}

pub unsafe fn call_interrupt_vector64(
    interrupt_nr: i32,
    is_software_int: bool,
    error_code: Option<u64>,
) -> OrPageFault<()> {
    {
        let last = EVT64[(EVT64_POS.wrapping_sub(1)) % 64];
        if !(last.0 == "INT" && last.6 == interrupt_nr as u64 && last.1 == CPU64.rip) {
            evt64("INT", interrupt_nr as u64);
        }
        let i = EXC64_POS % 16;
        EXC64[i] = (
            interrupt_nr,
            error_code.map(|e| e as i64).unwrap_or(-1),
            CPU64.rip,
            CPU64.fault_rip,
            *sreg.offset(CS as isize),
            *cpl,
            CPU64.reg64[4],
            crate::paging::mmu64::TLB64_CR2,
            is_software_int,
        );
        EXC64_POS = EXC64_POS.wrapping_add(1);
    }
    if crate::config::DEBUG_INT64_TRACE && !is_software_int {
        dbg_log!(
            "int64 vec={:#x} err={:?} rip={:#x} fault_rip={:#x} cr2={:#x} rsp={:#x}",
            interrupt_nr, error_code, CPU64.rip, CPU64.fault_rip,
            crate::paging::mmu64::TLB64_CR2, CPU64.reg64[4]
        );
        let r = &CPU64.reg64;
        dbg_log!(
            "  rax={:x} rbx={:x} rcx={:x} rdx={:x} rsi={:x} rdi={:x} rbp={:x} r8={:x} r9={:x} r10={:x} r11={:x} r12={:x} r13={:x} r14={:x} r15={:x}",
            r[0], r[3], r[1], r[2], r[6], r[7], r[5], r[8], r[9], r[10], r[11], r[12], r[13], r[14], r[15]
        );
        let mut bytes = [0u8; 24];
        for (i, b) in bytes.iter_mut().enumerate() {
            let va = CPU64.fault_rip.wrapping_sub(8).wrapping_add(i as u64);
            *b = match crate::paging::mmu64::translate_address64(va, false, false, false, false, false) {
                Ok(pa) => memory::read8(pa) as u8,
                Err(()) => 0xEE,
            };
        }
        dbg_log!("  bytes[fault_rip-8..+16]={:02x?}", bytes);
    }
    // Cada puerta de la IDT en Long Mode ocupa 16 bytes: la puerta entera debe caber
    // dentro del limite (Intel SDM vol. 3, 6.14.1). Si no, #GP(vector*8+2); un fallo al
    // entregar #GP/#PF escala a #DF, y un fallo al entregar #DF es un triple fault.
    let idt_limit = (*crate::cpu::global_pointers::idtr_size as u32) & 0xFFFF;
    if ((interrupt_nr as u32) << 4 | 15) > idt_limit {
        dbg_log!("int64 fuera del limite de la IDT: vec={:#x} limite={:#x}", interrupt_nr, idt_limit);
        if interrupt_nr == 8 {
            dbg_log!("Triple fault en #DF (limite IDT={:#x}), reiniciando CPU", idt_limit);
            console_log!("TRIPLE FAULT: #DF fuera del limite de la IDT ({:#x})", idt_limit);
            exc64_dump();
            crate::cpu::cpu::reset_cpu();
        }
        else if !is_software_int && (interrupt_nr == 13 || interrupt_nr == 14) {
            crate::cpu::cpu::call_interrupt_vector(8, false, Some(0));
        }
        else {
            trigger_gp(interrupt_nr << 3 | 2);
        }
        return Ok(());
    }

    let idt_entry_addr = CPU64.idtr_base.wrapping_add((interrupt_nr as u64) << 4);
    let low = read_u64_vaddr(idt_entry_addr)?;
    let high = read_u64_vaddr(idt_entry_addr.wrapping_add(8))?;
    let desc = InterruptDescriptor64::from_u64s(low, high);

    if is_software_int && desc.dpl() < *cpl {
        trigger_gp(interrupt_nr << 3 | 2);
        return Ok(());
    }

    let gate_type = desc.gate_type();
    if gate_type != InterruptDescriptor64::INTERRUPT_GATE
        && gate_type != InterruptDescriptor64::TRAP_GATE
    {
        trigger_gp(interrupt_nr << 3 | 2);
        return Ok(());
    }

    if !desc.reserved_valid() {
        trigger_gp(interrupt_nr << 3 | 2);
        return Ok(());
    }

    if !desc.is_present() {
        trigger_np(interrupt_nr << 3 | 2);
        return Ok(());
    }

    // Desde un programa de 32 bits: el estado bueno es el clasico
    let from_compat = !CPU64.cs_l;
    if from_compat {
        leave_compat_mode();
    }
    let old_rsp = CPU64.read_reg64(RSP);
    let old_ss = *sreg.offset(SS as isize) as u64;
    let old_cs = *sreg.offset(CS as isize) as u64;
    let old_rflags = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
    CPU64.rflags = old_rflags;
    let is_fault = !is_software_int
        && matches!(interrupt_nr, 0 | 5 | 6 | 7 | 10 | 11 | 12 | 13 | 14 | 16 | 17 | 19);
    // En compatibilidad, instruction_pointer ya apunta a la instruccion que fallo (lo dejan asi
    // tanto trigger_* como el codigo compilado) y leave_compat_mode ha puesto in_instruction a false
    let old_rip = if CPU64.in_instruction && is_fault {
        CPU64.fault_rip
    }
    else {
        CPU64.rip
    };

    let ist = desc.ist();
    let new_cpl = 0u8; // 64-bit interrupt/trap gates target ring 0 kernel handlers
    let mut new_rsp = if ist != 0 {
        let ist_addr = CPU64
            .tr_base
            .wrapping_add(tss64_offset::IST1 + ((ist - 1) as u64) * tss64_offset::IST_STRIDE);
        read_u64_vaddr(ist_addr)?
    }
    else if new_cpl < *cpl {
        let rsp0_addr = CPU64
            .tr_base
            .wrapping_add(tss64_offset::RSP0 + (new_cpl as u64) * 8);
        read_u64_vaddr(rsp0_addr)?
    }
    else {
        old_rsp
    };

    // Architectural 64-bit requirement: align RSP to 16 bytes before pushing the frame
    new_rsp &= !0xFu64;

    let mut push64 = |val: u64| -> OrPageFault<()> {
        new_rsp = new_rsp.wrapping_sub(8);
        write_u64_vaddr(new_rsp, val)
    };

    push64(old_ss)?;
    push64(old_rsp)?;
    push64(old_rflags)?;
    push64(old_cs)?;
    push64(old_rip)?;
    if let Some(err) = error_code {
        push64(err)?;
    }

    CPU64.write_reg64(RSP, new_rsp);
    *sreg.offset(CS as isize) = desc.selector();
    *sreg.offset(SS as isize) = 0; // Null SS selector allowed on CPL0 transition in 64-bit mode
    *cpl = new_cpl;
    set_cs_l(true);
    CPU64.rip = desc.offset();

    if gate_type == InterruptDescriptor64::INTERRUPT_GATE {
        CPU64.rflags &= !(FLAG_INTERRUPT as u64);
    }
    CPU64.rflags &= !(FLAG_TRAP as u64);
    sync_x64_if_to_legacy();

    Ok(())
}

#[no_mangle]
pub unsafe extern "C" fn x64_state_ptr() -> *mut Cpu64State { core::ptr::addr_of_mut!(CPU64) }

/// Estado de 64 bits que vive fuera de CPU64 (para guardar/restaurar el estado de la maquina):
/// [CR3, CR2, TSC_DEADLINE del APIC, x2APIC activo, mitades altas de SYSENTER_EIP y ESP]
pub static mut X64_EXTRA: [u64; 5] = [0; 5];

#[no_mangle]
pub unsafe extern "C" fn x64_extra_capture() -> u32 {
    X64_EXTRA = [
        crate::paging::mmu64::TLB64_CR3,
        crate::paging::mmu64::TLB64_CR2,
        crate::cpu::apic::TSC_DEADLINE,
        crate::cpu::apic::X2APIC_ENABLED as u64,
        SYSENTER_HI[0] as u64 | (SYSENTER_HI[1] as u64) << 32,
    ];
    core::ptr::addr_of_mut!(X64_EXTRA) as u32
}

/// Tras restaurar CPU64 y X64_EXTRA: aplicar CR3/CR2, vaciar TLB y caches derivadas.
#[no_mangle]
pub unsafe extern "C" fn x64_after_restore(have_extra: i32) {
    CPU64.in_instruction = false;
    invalidate_rip_cache();
    crate::paging::mmu64::tlb64_clear_all();
    let pcide = (*crate::cpu::global_pointers::cr.add(4) & crate::cpu::cpu::CR4_PCIDE) != 0;
    if have_extra != 0 {
        crate::paging::mmu64::TLB64_CR2 = X64_EXTRA[1];
        crate::cpu::apic::TSC_DEADLINE = X64_EXTRA[2];
        crate::cpu::apic::X2APIC_ENABLED = X64_EXTRA[3] != 0;
        SYSENTER_HI = [X64_EXTRA[4] as u32, (X64_EXTRA[4] >> 32) as u32];
        crate::paging::mmu64::tlb64_set_cr3(X64_EXTRA[0], pcide);
    }
    else {
        let cr3 = *crate::cpu::global_pointers::cr.add(3) as u32 as u64;
        crate::paging::mmu64::tlb64_set_cr3(cr3, pcide);
    }
    crate::paging::mmu64::tlb64_clear_all();
}

#[no_mangle]
pub extern "C" fn x64_state_size() -> u32 { core::mem::size_of::<Cpu64State>() as u32 }

#[no_mangle]
pub unsafe extern "C" fn x64_post_restore() {
    crate::paging::mmu64::tlb64_clear_all();
    crate::cpu::apic::write32(0x80, (CPU64.cr8 as u32) << 4);
}

/// Synchronizes legacy 32-bit state into `CPU64` when entering Long Mode / 64-bit Mode.
pub unsafe fn sync_legacy_to_x64() {
    use crate::cpu::global_pointers::{
        cr, flags, gdtr_offset, idtr_offset, instruction_pointer, reg32, reg_xmm,
    };
    for i in 0..8 {
        CPU64.reg64[i] = (*reg32.offset(i as isize) as u32) as u64;
        CPU64.reg_xmm[i] = *reg_xmm.offset(i as isize);
    }
    CPU64.rip = (*instruction_pointer as u32) as u64;
    CPU64.rflags = (*flags as u32) as u64 | 0x2;
    // gdtr_base/idtr_base no se copian: LGDT/LIDT (clasico o de 64 bits) mantienen
    // CPU64.gdtr_base/idtr_base al dia, y copiar gdtr_offset (32 bits) truncaria una
    // base de 64 bits (Linux tiene la GDT/IDT en 0xffffffff8...).
    let _ = (gdtr_offset, idtr_offset);
    crate::paging::mmu64::TLB64_CR3 = (*cr.offset(3) as u32) as u64;
}

/// Direccion de 64 bits del descriptor de `selector` en la GDT o la LDT
pub unsafe fn descriptor_address64(selector: u16) -> u64 {
    let table = if selector & 4 != 0 { CPU64.ldtr_base } else { CPU64.gdtr_base };
    table.wrapping_add((selector & !7) as u64)
}

// --- Instrucciones modernas fuera del modo de 64 bits -------------------------------------------
//
// El interprete clasico no conoce SSSE3, SSE4, AES, SHA, VEX (AVX, AVX2, FMA, BMI) ni XSAVE. En
// modo de 32 bits esas instrucciones las ejecuta el de 64 bits con COMPAT_EXEC: decodifica
// direcciones de 16/32 bits con segmentos y traduce por la via clasica.

/// Con JIT64 y perfil: cuantas veces se ejecuta cada una (para decidir que compilar)
pub static mut COMPAT_STATS: bool = false;
static mut COMPAT_HIST: [u32; 0x800] = [0; 0x800];
#[no_mangle]
pub unsafe extern "C" fn compat_stats(on: bool) -> u32 {
    COMPAT_STATS = on;
    &raw const COMPAT_HIST as u32
}

/// false: CPUID no anuncia SSSE3, SSE4, AVX... fuera de 64 bits (opcion modern32)
pub static mut MODERN32: bool = true;
#[no_mangle]
pub unsafe extern "C" fn modern32_set(on: bool) { MODERN32 = on; }

/// true mientras el interprete de 64 bits ejecuta una instruccion de 16 o 32 bits
pub static mut COMPAT_EXEC: bool = false;

/// Base del segmento: el del prefijo o, si no hay, SS/DS
#[cold]
unsafe fn compat_segment_base(seg_override: Option<u32>, stack: bool) -> OrPageFault<u64> {
    let seg = seg_override.unwrap_or(if stack { SS } else { crate::regs::DS });
    Ok(crate::cpu::cpu::get_seg(seg as i32)? as u32 as u64)
}

#[cold]
#[inline(never)]
unsafe fn resolve_modrm32(modrm: u8, addr_size_67: bool, seg_override: Option<u32>) -> OrPageFault<u64> {
    let md = modrm >> 6;
    let rm = (modrm & 7) as u32;
    let r = |i: u32| CPU64.read_reg32(i);
    let mut stack = false;
    let addr = if *crate::cpu::global_pointers::is_32 != addr_size_67 {
        let base = if rm == 4 {
            let sib = fetch_u8_rip()? as u32;
            let index = (sib >> 3) & 7;
            let idx = if index == 4 { 0 } else { r(index) << (sib >> 6) };
            let base = if sib & 7 == 5 && md == 0 {
                fetch_u32_rip()?
            }
            else {
                stack = matches!(sib & 7, 4 | 5);
                r(sib & 7)
            };
            base.wrapping_add(idx)
        }
        else if rm == 5 && md == 0 {
            fetch_u32_rip()?
        }
        else {
            stack = rm == 5;
            r(rm)
        };
        base.wrapping_add(match md {
            1 => fetch_u8_rip()? as i8 as u32,
            2 => fetch_u32_rip()?,
            _ => 0,
        })
    }
    else {
        const BX: u32 = 3;
        const BP: u32 = 5;
        const SI: u32 = 6;
        const DI: u32 = 7;
        let base = match rm {
            0 => r(BX).wrapping_add(r(SI)),
            1 => r(BX).wrapping_add(r(DI)),
            2 => r(BP).wrapping_add(r(SI)),
            3 => r(BP).wrapping_add(r(DI)),
            4 => r(SI),
            5 => r(DI),
            6 if md == 0 => fetch_u16_rip()? as u32,
            6 => r(BP),
            _ => r(BX),
        };
        stack = matches!(rm, 2 | 3) || rm == 6 && md != 0;
        base.wrapping_add(match md {
            1 => fetch_u8_rip()? as i8 as u32,
            2 => fetch_u16_rip()? as u32,
            _ => 0,
        }) & 0xFFFF
    };
    Ok(compat_segment_base(seg_override, stack)?.wrapping_add(addr as u64) & 0xFFFF_FFFF)
}

/// BMI, MOVBE, CRC32, ADX, TZCNT y LZCNT: no usan XMM/YMM, asi que no dependen de CR0.TS ni de
/// CR4.OSXSAVE
#[cold]
unsafe fn is_gpr_instruction(ip: i32) -> bool {
    let rd = |i: i32| match crate::cpu::cpu::translate_address_read_no_side_effects(ip.wrapping_add(i)) {
        Ok(p) => memory::read8(p) as u8,
        Err(()) => 0,
    };
    let mut i = 0;
    while i < 14 && matches!(rd(i), 0x66 | 0x67 | 0xF0 | 0xF2 | 0xF3 | 0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65) {
        i += 1;
    }
    match (rd(i), rd(i + 1)) {
        (0x0F, 0x38) => rd(i + 2) >= 0xF0,
        (0x0F, op) => matches!(op, 0x01 | 0xBC | 0xBD),
        (0xC4, b) => b & 0x1F != 1 && rd(i + 3) >= 0xF0,
        _ => false,
    }
}

/// Ejecuta con el interprete de 64 bits la instruccion que empieza en `previous_ip`. Devuelve
/// false si ha terminado en una excepcion (ya entregada). Si no, los registros y los flags quedan
/// en el estado clasico y CPU64.rip apunta tras la instruccion.
#[inline(never)]
unsafe fn compat_step(vex: bool) -> bool {
    use crate::cpu::cpu::{trigger_nm, trigger_ud, EXCEPTIONS_DELIVERED};
    use crate::cpu::global_pointers::{cr, flags, flags_changed, previous_ip, reg32, reg_xmm};
    if vex && (!*crate::cpu::global_pointers::protected_mode || crate::cpu::cpu::vm86_mode()) {
        trigger_ud();
        return false;
    }
    let (no_avx, ts) = (vex && *cr.add(4) & 1 << 18 == 0, *cr & crate::cpu::cpu::CR0_TS != 0);
    if (no_avx || ts) && !is_gpr_instruction(*previous_ip) {
        if no_avx {
            trigger_ud();
        }
        else {
            trigger_nm();
        }
        return false;
    }
    for i in 0..8 {
        CPU64.reg64[i] = *reg32.add(i) as u32 as u64;
        CPU64.reg_xmm[i] = *reg_xmm.add(i);
    }
    CPU64.rip = *previous_ip as u32 as u64;
    CPU64.rflags = crate::cpu::cpu::get_eflags() as u32 as u64 | 2;
    CPU64.lazy_flags.set_materialized(CPU64.rflags);
    invalidate_rip_cache();
    if COMPAT_STATS {
        // opcode: (mapa << 8 | op), con los prefijos ya saltados
        let rd = |i: i32| crate::cpu::cpu::translate_address_read_no_side_effects((*previous_ip).wrapping_add(i)).map_or(0, |p| memory::read8(p) as usize);
        let mut i = 0;
        while matches!(rd(i), 0x66 | 0x67 | 0xF2 | 0xF3 | 0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65) { i += 1; }
        let k = match (rd(i), rd(i + 1)) {
            (0x0F, 0x38) => 0x200 | rd(i + 2),
            (0x0F, 0x3A) => 0x300 | rd(i + 2),
            (0x0F, op) => 0x100 | op,
            (0xC5, _) => 0x500 | rd(i + 2),
            (_, b) => 0x400 | (b & 3) << 8 | rd(i + 3),
        };
        COMPAT_HIST[k & 0x7FF] += 1;
    }
    let before = EXCEPTIONS_DELIVERED;
    COMPAT_EXEC = true;
    let r = step64_exclusive_opcode();
    COMPAT_EXEC = false;
    if EXCEPTIONS_DELIVERED != before || r.is_err() {
        return false;
    }
    if r == Ok(false) {
        dbg_log!("instruccion de 32 bits sin implementar en {:x}", *previous_ip);
        trigger_ud();
        return false;
    }
    for i in 0..8 {
        *reg32.add(i) = CPU64.reg64[i] as i32;
        *reg_xmm.add(i) = CPU64.reg_xmm[i];
    }
    const ARITH: i32 = 0x8D5;
    *flags = *flags & !ARITH | CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags) as i32 & ARITH;
    *flags_changed = 0;
    true
}

/// Desde el interprete clasico (deja instruction_pointer tras la instruccion)
#[cold]
#[inline(never)]
pub unsafe fn compat_interpret(vex: bool) {
    if crate::cpu::cpu::is_64bit_mode() {
        // El interprete de 64 bits ya la ha rechazado y ha pedido ayuda al clasico
        crate::cpu::cpu::trigger_ud();
        return;
    }
    if compat_step(vex) {
        *crate::cpu::global_pointers::instruction_pointer = CPU64.rip as i32;
    }
}

/// Desde el JIT de 32 bits: devuelve 1 si hay que salir del bloque (excepcion)
#[no_mangle]
pub unsafe extern "C" fn jit32_compat_step(eip_low: i32, vex: i32) -> i32 {
    use crate::cpu::global_pointers::{instruction_pointer, previous_ip};
    *previous_ip = *instruction_pointer & !0xFFF | eip_low;
    !compat_step(vex != 0) as i32
}

// --- Modo compatibilidad (LMA=1, CS.L=0): programas de 32 bits en un sistema de 64 ------------
//
// En modo compatibilidad manda el estado clasico (reg32, instruction_pointer, flags, segmentos) y
// en modo de 64 bits, CPU64. Todo paso de uno a otro tiene que pasar por estas dos funciones.

/// JIT64_DISPATCH_EPOCH la ultima vez que la TLB clasica estaba al dia con la de 64 bits
static mut LEGACY_TLB_EPOCH: u32 = 0;

/// De 64 bits a compatibilidad. CS, SS, DS, ES, FS y GS ya tienen su selector; `CPU64` tiene los
/// registros y RIP (desplazamiento dentro de CS).
pub unsafe fn enter_compat_mode() {
    sync_x64_to_legacy();
    load_compat_segments();
    *crate::cpu::global_pointers::instruction_pointer =
        (CPU64.rip as i32).wrapping_add(*crate::cpu::global_pointers::segment_offsets.add(CS as usize));
}

/// Descriptores de los segmentos y TLB clasica (los registros ya estan en el estado clasico). En
/// modo de 64 bits los MOV a segmentos solo guardan el selector.
pub unsafe fn load_compat_segments() {
    use crate::cpu::cpu::{lookup_segment_selector, SegmentSelector};
    use crate::cpu::global_pointers::{
        segment_access_bytes, segment_is_null, segment_limits, segment_offsets, stack_size_32,
    };
    use crate::regs::{DS, ES, FS, GS};
    CPU64.cs_l = false;
    if LEGACY_TLB_EPOCH != crate::jit::JIT64_DISPATCH_EPOCH {
        crate::cpu::cpu::clear_legacy_tlb();
    }
    for seg in [CS, SS, DS, ES, FS, GS] {
        let i = seg as usize;
        let selector = *sreg.add(i);
        let null = selector & !3 == 0;
        *segment_is_null.add(i) = null;
        if null {
            *segment_offsets.add(i) = 0;
            continue;
        }
        let is_code = seg == CS;
        let (mut base, limit, access, is_32) =
            match lookup_segment_selector(SegmentSelector::of_u16(selector)) {
                Ok(Ok((d, _))) => (d.base(), d.effective_limit(), d.access_byte(), d.is_32()),
                // SYSRET y SYSEXIT fijan segmentos planos sin leer la GDT
                _ => (0, u32::MAX, if is_code { 0xFB } else { 0xF3 }, true),
            };
        // la base puede venir de un MSR o de WRFSBASE
        if seg == FS {
            base = CPU64.fs_base as i32;
        }
        else if seg == GS {
            base = CPU64.gs_base as i32;
        }
        *segment_offsets.add(i) = base;
        *segment_limits.add(i) = limit;
        *segment_access_bytes.add(i) = access;
        if is_code {
            crate::cpu::cpu::update_cs_size(is_32);
        }
        else if seg == SS {
            *stack_size_32 = is_32;
        }
    }
    crate::cpu::cpu::cpl_changed();
    crate::cpu::cpu::update_state_flags();
}

/// De compatibilidad a 64 bits: copia registros, RIP y flags a `CPU64`. No cambia CS.L (lo hace
/// quien llama), asi que se puede repetir si la entrega de una excepcion falla a mitad.
pub unsafe fn leave_compat_mode() {
    use crate::cpu::global_pointers::{
        instruction_pointer, reg32, reg_xmm, segment_is_null, segment_offsets,
    };
    use crate::regs::{FS, GS};
    for i in 0..8 {
        CPU64.reg64[i] = *reg32.add(i) as u32 as u64;
        CPU64.reg_xmm[i] = *reg_xmm.add(i);
    }
    CPU64.rip = (*instruction_pointer)
        .wrapping_sub(*segment_offsets.add(CS as usize)) as u32 as u64;
    CPU64.rflags = crate::cpu::cpu::get_eflags() as u32 as u64 | 2;
    CPU64.lazy_flags.set_materialized(CPU64.rflags);
    let base = |s: u32| {
        if *segment_is_null.add(s as usize) { 0 } else { *segment_offsets.add(s as usize) as u32 as u64 }
    };
    CPU64.fs_base = base(FS);
    CPU64.gs_base = base(GS);
    CPU64.in_instruction = false;
    invalidate_rip_cache_keep_dc();
    LEGACY_TLB_EPOCH = crate::jit::JIT64_DISPATCH_EPOCH;
}

/// Mitad alta de IA32_SYSENTER_EIP y ESP (la baja, en sysenter_eip y sysenter_esp)
pub static mut SYSENTER_HI: [u32; 2] = [0; 2];

/// SYSENTER con LMA=1, desde 64 bits o desde compatibilidad: siempre a 64 bits
pub unsafe fn sysenter_long_mode() {
    use crate::cpu::global_pointers::{sysenter_cs, sysenter_eip, sysenter_esp};
    let cs = (*sysenter_cs & 0xFFFC) as u16;
    if cs == 0 {
        trigger_gp(0);
        return;
    }
    if !CPU64.cs_l {
        leave_compat_mode();
    }
    evt64("SYSENTER", CPU64.read_reg64(RAX));
    CPU64.rflags = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags) & !(FLAG_INTERRUPT as u64);
    CPU64.lazy_flags.set_materialized(CPU64.rflags);
    *sreg.offset(CS as isize) = cs;
    *sreg.offset(SS as isize) = cs + 8;
    *cpl = 0;
    crate::cpu::cpu::cpl_changed();
    CPU64.rip = (SYSENTER_HI[0] as u64) << 32 | *sysenter_eip as u32 as u64;
    CPU64.write_reg64(RSP, (SYSENTER_HI[1] as u64) << 32 | *sysenter_esp as u32 as u64);
    set_cs_l(true);
    sync_x64_if_to_legacy();
}

/// Fija el bit L de CS. En un CS de 64 bits el descriptor tiene D=0, pero el tamano de
/// operando por defecto es 32 bits (Intel SDM vol. 1, 3.6.1), asi que `is_32` debe valer
/// true; los CS de compatibilidad que cargan SYSCALL/SYSRET/IRETQ tambien son de 32 bits.
#[inline(always)]
pub unsafe fn set_cs_l(is_64: bool) {
    CPU64.cs_l = is_64;
    crate::cpu::cpu::update_cs_size(true);
}

unsafe fn read_stack_sized(addr: u64, size: u64) -> OrPageFault<u64> {
    let user = *cpl == 3;
    Ok(match size {
        8 => read_u64_vaddr_with_user(addr, user)?,
        4 => read_u32_vaddr_with_user(addr, user)? as u64,
        _ => (read_u32_vaddr_with_user(addr, user)? & 0xFFFF) as u64,
    })
}

/// `RETF`/`LRETQ` en modo 64 bits (Intel SDM vol. 2, RET). `size` es el tamano de
/// operando (8 con REX.W, 4 por defecto, 2 con 0x66); `imm` los bytes extra a liberar.
/// Admite retorno al mismo nivel o a uno menos privilegiado, y a CS de 64 bits o de
/// compatibilidad.
pub unsafe fn far_return64(size: u64, imm: u64) -> OrPageFault<()> {
    use crate::cpu::cpu::{cpl_changed, lookup_segment_selector, SegmentSelector};
    use crate::cpu::global_pointers::{
        segment_access_bytes, segment_is_null, segment_limits, segment_offsets,
    };

    let rsp = CPU64.read_reg64(RSP);
    let new_rip = read_stack_sized(rsp, size)?;
    let new_cs = (read_stack_sized(rsp.wrapping_add(size), size)? & 0xFFFF) as u16;
    let rpl = (new_cs & 3) as u8;

    let desc = match lookup_segment_selector(SegmentSelector::of_u16(new_cs))? {
        Ok((desc, _)) => desc,
        Err(_) => {
            dbg_log!("retf64: CS nulo o fuera de la GDT: {:#x}", new_cs);
            trigger_gp((new_cs & !3) as i32);
            return Err(());
        },
    };
    if rpl < *cpl || desc.is_system() || !desc.is_executable() {
        dbg_log!("retf64: #gp cs={:#x} rpl={} cpl={}", new_cs, rpl, *cpl);
        trigger_gp((new_cs & !3) as i32);
        return Err(());
    }
    if !desc.is_present() {
        crate::cpu::cpu::trigger_np((new_cs & !3) as i32);
        return Err(());
    }

    let mut after = rsp.wrapping_add(2 * size).wrapping_add(imm);
    if rpl > *cpl {
        // Retorno a un nivel menos privilegiado: tambien se sacan RSP y SS.
        let new_rsp = read_stack_sized(after, size)?;
        let new_ss = (read_stack_sized(after.wrapping_add(size), size)? & 0xFFFF) as u16;
        *sreg.offset(SS as isize) = new_ss;
        *cpl = rpl;
        cpl_changed();
        after = new_rsp.wrapping_add(imm);
    }

    let target_64 = desc.is_64();
    *sreg.offset(CS as isize) = new_cs;
    *segment_is_null.offset(CS as isize) = false;
    *segment_limits.offset(CS as isize) = desc.effective_limit();
    *segment_access_bytes.offset(CS as isize) = desc.access_byte();
    *segment_offsets.offset(CS as isize) = if target_64 { 0 } else { desc.base() };
    CPU64.write_reg64(RSP, after);
    set_cs_l(target_64);
    if target_64 {
        CPU64.rip = new_rip;
    }
    else {
        CPU64.rip = new_rip & 0xFFFF_FFFF;
        enter_compat_mode();
    }
    crate::cpu::cpu::update_state_flags();
    Ok(())
}

/// Executes `IRETQ` (`REX.W + 0xCF`) in 64-bit mode.
pub unsafe fn iretq64() -> OrPageFault<()> {
    evt64("IRETQ", 0);
    let new_rip = pop64_user()?;
    let new_cs = (pop64_user()? & 0xFFFF) as u16;
    let new_rflags = pop64_user()?;
    let new_rsp = pop64_user()?;
    let new_ss = (pop64_user()? & 0xFFFF) as u16;

    if !is_canonical_addr(new_rip) {
        trigger_gp(0);
        return Ok(());
    }

    // El bit L del descriptor del nuevo CS decide si se vuelve a 64 bits o a modo
    // compatibilidad (p. ej. procesos de 32 bits en un kernel de 64).
    let target_64 = match crate::cpu::cpu::lookup_segment_selector(
        crate::cpu::cpu::SegmentSelector::of_u16(new_cs),
    )? {
        Ok((desc, _)) => desc.is_64(),
        Err(_) => {
            trigger_gp((new_cs & !3) as i32);
            return Ok(());
        },
    };

    let new_cpl = (new_cs & 3) as u8;
    CPU64.rip = if target_64 { new_rip } else { new_rip & 0xFFFF_FFFF };
    *sreg.offset(CS as isize) = new_cs;
    *sreg.offset(SS as isize) = new_ss;
    if *cpl != new_cpl {
        *cpl = new_cpl;
        crate::cpu::cpu::cpl_changed();
    }
    CPU64.rflags = (new_rflags & 0x3F_7FD5) | 0x2;
    CPU64.lazy_flags.set_materialized(CPU64.rflags);
    CPU64.write_reg64(RSP, new_rsp);
    set_cs_l(target_64);
    if new_rflags & FLAG_INTERRUPT as u64 != 0 {
        crate::cpu::cpu::IRQ_CHECK_PENDING = true;
    }
    if target_64 {
        sync_x64_if_to_legacy();
    }
    else {
        enter_compat_mode();
    }
    Ok(())
}

pub unsafe fn sync_x64_if_to_legacy_pub() { sync_x64_if_to_legacy() }

#[inline(always)]
unsafe fn sync_x64_if_to_legacy() {
    use crate::cpu::global_pointers::flags;
    let if_bit = (CPU64.rflags as i32) & FLAG_INTERRUPT;
    *flags = (*flags & !FLAG_INTERRUPT) | if_bit;
}

/// Synchronizes 64-bit state (`CPU64`) back into legacy 32-bit globals (used when
/// falling back to the legacy interpreter or returning to compatibility mode).
pub unsafe fn sync_x64_to_legacy() {
    use crate::cpu::global_pointers::{
        flags, flags_changed, instruction_pointer, reg32, reg_xmm,
    };
    for i in 0..8usize {
        *reg32.add(i) = CPU64.reg64[i] as i32;
        *reg_xmm.add(i) = CPU64.reg_xmm[i];
    }
    *instruction_pointer = CPU64.rip as i32;
    let mat = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
    CPU64.rflags = mat;
    *flags = mat as i32;
    *flags_changed = 0;
}

/// Synchronizes legacy 32-bit GPRs/XMM0..7/RIP/RFLAGS back into `CPU64` after a single
/// legacy fallback instruction in 64-bit mode, preserving upper 32 bits of
/// registers not modified by the legacy instruction.
/// true si la ultima instruccion ejecutada por la via clasica llevaba prefijo 0x66.
pub static mut FALLBACK_OSIZE16: bool = false;

/// Direccion efectiva de 64 bits del operando de memoria de la instruccion que va a ejecutar la
/// via clasica (solo mapas 0F/0F38/0F3A sin VEX). El interprete clasico calcula direcciones de
/// 32 bits; translate_address la usa para reconstruir la direccion completa.
pub static mut FALLBACK_MEM_ADDR: Option<u64> = None;
/// Direccion (32 bits) que calculara la via clasica para ese mismo operando: base de segmento
/// clasica + 32 bits bajos de la direccion efectiva. translate_address mide el desplazamiento
/// respecto a ella (accesos de varios bytes, lectura/escritura) y lo aplica a FALLBACK_MEM_ADDR.
pub static mut FALLBACK_LEGACY_ADDR: u32 = 0;

/// Decodifica (sin efectos salvo posibles fallos de pagina de la captura) la instruccion en RIP.
/// Devuelve Err si la captura provoco un fallo (ya entregado): no hay que ejecutar la instruccion.
pub unsafe fn fallback_compute_mem_addr() -> OrPageFault<Option<u64>> {
    let start = CPU64.rip;
    let mut rex = RexPrefix::NONE;
    let mut op66 = false;
    let mut a67 = false;
    let mut seg: Option<u32> = None;
    let mut n = 0;
    let b = loop {
        let b = fetch_u8_rip()?;
        n += 1;
        match b {
            0x26 | 0x2E | 0x36 | 0x3E | 0xF0 | 0xF2 | 0xF3 => rex = RexPrefix::NONE,
            0x64 => { seg = Some(crate::regs::FS); rex = RexPrefix::NONE; },
            0x65 => { seg = Some(crate::regs::GS); rex = RexPrefix::NONE; },
            0x66 => { op66 = true; rex = RexPrefix::NONE; },
            0x67 => { a67 = true; rex = RexPrefix::NONE; },
            0x40..=0x4F => rex = RexPrefix::decode(b).unwrap_or(RexPrefix::NONE),
            _ => break b,
        }
        if n >= 15 {
            CPU64.rip = start;
            return Ok(None);
        }
    };
    let mut result = None;
    let (map, op, has_modrm) = if b == 0x0F {
        let op2 = fetch_u8_rip()?;
        let (map, op) = match op2 {
            0x38 => (2u8, fetch_u8_rip()?),
            0x3A => (3u8, fetch_u8_rip()?),
            _ => (1u8, op2),
        };
        // opcodes 0F sin ModRM
        let no_modrm = map == 1 && matches!(op, 0x05..=0x09 | 0x0B | 0x0E | 0x30..=0x37 | 0x77 | 0x80..=0x8F | 0xA0..=0xA2 | 0xA8..=0xAA | 0xC8..=0xCF);
        (map, op, !no_modrm)
    }
    else {
        // opcodes de un byte con ModRM (los que puede acabar ejecutando la via clasica, p. ej.
        // con prefijo 66 y segmento FS/GS o direccion relativa a RIP)
        let m = matches!(b, 0x00..=0x03 | 0x08..=0x0B | 0x10..=0x13 | 0x18..=0x1B | 0x20..=0x23 | 0x28..=0x2B
            | 0x30..=0x33 | 0x38..=0x3B | 0x63 | 0x69 | 0x6B | 0x80..=0x8E | 0xC0 | 0xC1 | 0xC6 | 0xC7
            | 0xD0..=0xD3 | 0xD8..=0xDF | 0xF6 | 0xF7 | 0xFE);
        (0u8, b, m)
    };
    if has_modrm {
        let modrm = fetch_u8_rip()?;
        if (modrm >> 6) != 3 && !(map == 0 && b == 0x8D) {
            CUR_OPSIZE16 = op66;
            set_cur_opcode(map, op);
            let ea = resolve_modrm64_with_op(modrm, rex, a67, None)?;
            let (full, legacy_base) = match seg {
                Some(s) if s == crate::regs::FS => (ea.wrapping_add(CPU64.fs_base), *crate::cpu::global_pointers::segment_offsets.offset(s as isize) as u32),
                Some(s) if s == crate::regs::GS => (ea.wrapping_add(CPU64.gs_base), *crate::cpu::global_pointers::segment_offsets.offset(s as isize) as u32),
                _ => (ea, 0),
            };
            FALLBACK_LEGACY_ADDR = (ea as u32).wrapping_add(legacy_base);
            result = Some(full);
        }
    }
    CPU64.rip = start;
    Ok(result)
}

pub unsafe fn sync_legacy_step_to_x64(prev_eip: i32, prev_reg32: &[i32; 8]) {
    use crate::cpu::global_pointers::{flags, instruction_pointer, reg32, reg_xmm};
    for i in 0..8usize {
        let cur = *reg32.add(i);
        if cur != prev_reg32[i] {
            if FALLBACK_OSIZE16 && (cur ^ prev_reg32[i]) as u32 & 0xFFFF_0000 == 0 {
                // Escritura de 16 bits: conservar los bits 16..63.
                CPU64.reg64[i] = (CPU64.reg64[i] & !0xFFFF) | (cur as u32 & 0xFFFF) as u64;
            }
            else {
                CPU64.reg64[i] = (cur as u32) as u64;
            }
        }
        CPU64.reg_xmm[i] = *reg_xmm.add(i);
    }
    let delta = (*instruction_pointer).wrapping_sub(prev_eip) as i64 as u64;
    CPU64.rip = CPU64.rip.wrapping_add(delta);
    // RFLAGS completo tras la instruccion clasica (incluidos los flags aritmeticos, que
    // el interprete clasico calcula de forma perezosa). Antes solo se copiaban IF y DF y
    // se perdia, p. ej., el CF de un STC o de un ADC ejecutado por esta via.
    let _ = flags;
    let f = (crate::cpu::cpu::get_eflags() as u32 as u64) | 0x2;
    CPU64.rflags = f;
    CPU64.lazy_flags.set_materialized(f);
}

#[inline(always)]
unsafe fn sync_x64_regs_to_legacy() {
    use crate::cpu::global_pointers::reg32;
    for i in 0..8usize {
        *reg32.add(i) = CPU64.reg64[i] as i32;
    }
}

#[inline(always)]
unsafe fn sync_legacy_rax_rdx_to_x64() {
    use crate::cpu::global_pointers::reg32;
    CPU64.reg64[0] = (*reg32.add(0) as u32) as u64;
    CPU64.reg64[2] = (*reg32.add(2) as u32) as u64;
}

/// 1 si un acceso a memoria de un bloque JIT64 habria provocado un fallo de pagina: el
/// bloque sale sin completar la instruccion y el interprete la reejecuta (y entrega el fallo).
pub static mut JIT64_FAULT: i32 = 0;

#[inline(always)]
unsafe fn jit64_translate(vaddr: u64, write: bool, user: bool) -> Option<u32> {
    // primero sin efectos (no entrega #PF); si es valida, otra vez con efectos (bits A/D)
    if translate_address_vaddr(vaddr, write, user, true, false, false).is_err() {
        JIT64_FAULT = 1;
        return None;
    }
    match translate_address_vaddr(vaddr, write, user, true, true, false) {
        Ok(p) => Some(p),
        Err(()) => {
            JIT64_FAULT = 1;
            None
        },
    }
}

/// Diagnostico: por que un acceso del JIT fue por la via lenta.
/// 0 entrada de otra pagina, 1 permisos, 2 generacion, 3 PCID, 4 cruza pagina, 5 deberia acertar
pub static mut JIT64_SLOWWHY: [u64; 8] = [0; 8];
unsafe fn jit64_slow_classify(vaddr: u64, req: u64, size: u64) {
    use crate::paging::mmu64::*;
    let e = &TLB64[tlb64_index(vaddr)];
    let why = if (vaddr & 0xFFF) + size > 0x1000 {
        4
    } else if (e.tag_and_perms & !0xFFF) != (vaddr & !0xFFF) {
        0
    } else if e.tag_and_perms & req != req {
        1
    } else {
        let g = e.tag_and_perms & TLB64_GLOBAL != 0;
        if !g && ((e.tag_and_perms & TLB64_GEN_MASK) >> TLB64_GEN_SHIFT) != TLB64_NONGLOBAL_GEN {
            2
        } else if !g && (e.phys_page_addr & 0xFFF) != TLB64_PCID as u32 {
            3
        } else {
            5
        }
    };
    JIT64_SLOWWHY[why] += 1;
}

/// Slow-path trampoline for JIT 64-bit memory reads via `TLB64` / PML4.
#[no_mangle]
pub unsafe extern "C" fn safe_read64_tlb_slow_jit(vaddr: u64, cpl3: i32) -> u64 {
    let user = cpl3 != 0;
    if (vaddr & 0xFFF) <= 0x1000 - 8 {
        if let Some(p) = crate::paging::mmu64::jtlb_fill(vaddr, false, user) {
            return *(p as *const u64);
        }
    }
    crate::jit::JIT64_STATS[4] += 1;
    {
        use crate::paging::mmu64::*;
        jit64_slow_classify(vaddr, TLB64_VALID | TLB64_NOT_MMIO | if user { TLB64_USER_OK } else { 0 }, 8);
    }
    let Some(phys0) = jit64_translate(vaddr, false, user) else { return 0 };
    if (vaddr & 0xFFF) <= 0x1000 - 8 {
        crate::paging::mmu64::jtlb_fill(vaddr, false, user);
        return memory::read64s(phys0) as u64;
    }
    // Page-crossing 64-bit read
    let mut val = 0u64;
    for i in 0..8u64 {
        let Some(phys) = jit64_translate(vaddr.wrapping_add(i), false, user) else { return 0 };
        val |= ((memory::read8(phys) as u8) as u64) << (i * 8);
    }
    val
}

/// Slow-path trampoline for JIT 64-bit memory writes via `TLB64` / PML4.
#[no_mangle]
pub unsafe extern "C" fn safe_write64_tlb_slow_jit(
    cpl3: i32,
    vaddr: u64,
    value: u64,
    _reserved: i32,
) -> i32 {
    let user = cpl3 != 0;
    if (vaddr & 0xFFF) <= 0x1000 - 8 && !crate::jit::JIT64_VERIFY {
        if let Some(p) = crate::paging::mmu64::jtlb_fill(vaddr, true, user) {
            *(p as *mut u64) = value;
            return 0;
        }
    }
    crate::jit::JIT64_STATS[5] += 1;
    // comprobar ambas paginas antes de escribir nada
    if jit64_translate(vaddr, true, user).is_none() {
        return 1;
    }
    if (vaddr & 0xFFF) > 0x1000 - 8 && jit64_translate(vaddr.wrapping_add(7), true, user).is_none() {
        return 1;
    }
    let phys0 = jit64_translate(vaddr, true, user).unwrap();
    if (vaddr & 0xFFF) <= 0x1000 - 8 && !memory::in_mapped_range(phys0) {
        crate::jit::jit_dirty_page(crate::page::Page::page_of(phys0));
        mem64_write64(phys0, value);
        if !crate::jit::JIT64_VERIFY {
            crate::paging::mmu64::jtlb_fill(vaddr, true, user);
        }
        return 0;
    }
    for i in 0..8u64 {
        let Some(phys) = jit64_translate(vaddr.wrapping_add(i), true, user) else { return 1 };
        memory::write8(phys, ((value >> (i * 8)) & 0xFF) as i32);
    }
    0
}

/// Ejecuta con el interprete la instruccion en RIP desde dentro de un bloque JIT64.
/// Devuelve 1 si la ejecucion sigue de forma secuencial en `next_lo` (32 bits bajos de RIP).
#[no_mangle]
pub unsafe extern "C" fn jit64_step_one(next_lo: i32) -> i32 {
    let inval = crate::jit::JIT64_INVALIDATIONS;
    if crate::cpu::cpu::OPHIST_ON {
        crate::cpu::cpu::ophist_record_pub(CPU64.rip, *cpl == 3);
    }
    match step64_exclusive_opcode() {
        Ok(true) => {},
        Ok(false) => crate::cpu::cpu::cycle_64bit_fallback_pub(),
        Err(()) => {
            *crate::cpu::global_pointers::instruction_counter += 1;
            return 0;
        },
    }
    *crate::cpu::global_pointers::instruction_counter += 1;
    if crate::jit::JIT64_INVALIDATIONS != inval
        || crate::cpu::cpu::IRQ_CHECK_PENDING
        || *crate::cpu::global_pointers::in_hlt
        || !crate::cpu::cpu::is_64bit_mode()
    {
        return 0;
    }
    (CPU64.rip as u32 == next_lo as u32) as i32
}

/// Via lenta de `gen_vec_ptr`: puntero a la memoria invitada para un acceso vectorial de
/// `flags & 0xFF` bytes (bit 8: escritura, bit 9: CPL3). 0 si no es posible sin fallo ni cruce.
#[no_mangle]
pub unsafe extern "C" fn jit64_vec_ptr_slow(vaddr: u64, flags: i32) -> i32 {
    let size = (flags & 0xFF) as u64;
    let write = flags & 0x100 != 0;
    let user = flags & 0x200 != 0;
    if (vaddr & 0xFFF) + size > 0x1000 {
        return 0;
    }
    if !crate::jit::JIT64_VERIFY {
        if let Some(p) = crate::paging::mmu64::jtlb_fill(vaddr, write, user) {
            return p as i32;
        }
    }
    if translate_address_vaddr(vaddr, write, user, true, false, false).is_err() {
        return 0;
    }
    let Ok(phys) = translate_address_vaddr(vaddr, write, user, true, true, false) else { return 0 };
    if memory::in_mapped_range(phys) {
        return 0;
    }
    if write {
        crate::jit::jit_dirty_page(crate::page::Page::page_of(phys));
        memory::wlog(phys, size as u32);
    }
    if !crate::jit::JIT64_VERIFY {
        crate::paging::mmu64::jtlb_fill(vaddr, write, user);
    }
    (memory::mem8 as u32).wrapping_add(phys) as i32
}

/// Materializa los flags y fija CF (BT/BTS/BTR/BTC compilados por el JIT64).
#[no_mangle]
pub unsafe extern "C" fn jit64_set_cf(cf: i32) {
    let f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
    let f = (f & !1) | (cf as u64 & 1);
    CPU64.rflags = f;
    CPU64.lazy_flags.set_materialized(f);
}

/// Guarda el CF actual en `saved_cf` (antes de un INC/DEC compilado por el JIT64).
#[no_mangle]
pub unsafe extern "C" fn jit64_save_cf() {
    CPU64.lazy_flags.saved_cf = CPU64.lazy_flags.eval_cf() as u32;
}

/// Evaluates an x86-64 condition code `cc` (`0..=15`) against `CPU64.lazy_flags` / `CPU64.rflags`.
#[no_mangle]
pub unsafe extern "C" fn jit64_eval_cc(cc: u32) -> i32 {
    crate::jit::JIT64_STATS[6] += 1;
    let f = CPU64.lazy_flags.materialize_into_rflags(CPU64.rflags);
    CPU64.rflags = f;
    CPU64.lazy_flags.set_materialized(f);
    let cf = (f & (1 << 0)) != 0;
    let pf = (f & (1 << 2)) != 0;
    let zf = (f & (1 << 6)) != 0;
    let sf = (f & (1 << 7)) != 0;
    let of = (f & (1 << 11)) != 0;
    let cond = match cc & 0xF {
        0x0 => of,
        0x1 => !of,
        0x2 => cf,
        0x3 => !cf,
        0x4 => zf,
        0x5 => !zf,
        0x6 => cf || zf,
        0x7 => !cf && !zf,
        0x8 => sf,
        0x9 => !sf,
        0xA => pf,
        0xB => !pf,
        0xC => sf != of,
        0xD => sf == of,
        0xE => zf || (sf != of),
        _ => !zf && (sf == of),
    };
    if cond { 1 } else { 0 }
}


/// Escritura fisica de 64 bits desde la ruta de 64 bits: respeta MMIO (framebuffer, APIC...)
/// y marca paginas con codigo JIT como sucias.
#[inline(always)]
pub unsafe fn mem64_write64(addr: u32, value: u64) {
    if memory::in_mapped_range(addr) {
        memory::mmap_write64(addr, value);
    }
    else {
        crate::jit::jit_dirty_page(crate::page::Page::page_of(addr));
        memory::write64_no_mmap_or_dirty_check(addr, value);
    }
}

#[inline(always)]
pub unsafe fn mem64_write128(addr: u32, value: reg128) {
    if memory::in_mapped_range(addr) {
        memory::mmap_write128(addr, value.u64[0], value.u64[1]);
    }
    else {
        crate::jit::jit_dirty_page(crate::page::Page::page_of(addr));
        memory::write128_no_mmap_or_dirty_check(addr, value);
    }
}
