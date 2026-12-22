#![allow(non_upper_case_globals)]

use crate::cpu::cpu::reg128;
use crate::softfloat::F80;
use crate::state_flags::CachedStateFlags;

/// En WebAssembly el estado clasico vive en direcciones fijas que tambien usan cpu.js y el JIT.
#[cfg(not(feature = "native"))]
const fn at(offset: usize) -> *mut u8 { offset as *mut u8 }

/// En el binario nativo la pagina 0 no existe: los mismos desplazamientos, en una zona propia.
#[cfg(feature = "native")]
#[repr(align(64))]
struct State(#[allow(dead_code)] [u8; 4096]);
#[cfg(feature = "native")]
static mut STATE: State = State([0; 4096]);
#[cfg(feature = "native")]
const fn at(offset: usize) -> *mut u8 { (&raw mut STATE as *mut u8).wrapping_add(offset) }

pub const reg8: *mut u8 = at(64) as *mut u8;
pub const reg16: *mut u16 = at(64) as *mut u16;
pub const reg32: *mut i32 = at(64) as *mut i32;

pub const last_op_size: *mut i32 = at(96) as *mut i32;
pub const flags_changed: *mut i32 = at(100) as *mut i32;
pub const last_op1: *mut i32 = at(104) as *mut i32;
pub const state_flags: *mut CachedStateFlags = at(108) as *mut CachedStateFlags;
pub const last_result: *mut i32 = at(112) as *mut i32;
pub const flags: *mut i32 = at(120) as *mut i32;

pub const segment_access_bytes: *mut u8 = at(512) as *mut u8; // TODO: reorder below segment_limits

pub const apic_enabled: *mut bool = at(548) as *mut bool;
pub const acpi_enabled: *mut bool = at(552) as *mut bool;

pub const instruction_pointer: *mut i32 = at(556) as *mut i32;
pub const previous_ip: *mut i32 = at(560) as *mut i32;
pub const idtr_size: *mut i32 = at(564) as *mut i32;
pub const idtr_offset: *mut i32 = at(568) as *mut i32;
pub const gdtr_size: *mut i32 = at(572) as *mut i32;
pub const gdtr_offset: *mut i32 = at(576) as *mut i32;
pub const cr: *mut i32 = at(580) as *mut i32;
pub const cpl: *mut u8 = at(612) as *mut u8;
pub const in_hlt: *mut bool = at(616) as *mut bool;
pub const last_virt_eip: *mut i32 = at(620) as *mut i32;
pub const eip_phys: *mut i32 = at(624) as *mut i32;

pub const sysenter_cs: *mut i32 = at(636) as *mut i32;
pub const sysenter_esp: *mut i32 = at(640) as *mut i32;
pub const sysenter_eip: *mut i32 = at(644) as *mut i32;
pub const prefixes: *mut u8 = at(648) as *mut u8;
pub const instruction_counter: *mut u32 = at(664) as *mut u32;
pub const sreg: *mut u16 = at(668) as *mut u16;
pub const dreg: *mut i32 = at(684) as *mut i32;

// filled in by svga_fill_pixel_buffer, read by javacsript for optimised putImageData calls
pub const svga_dirty_bitmap_min_offset: *mut u32 = at(716) as *mut u32;
pub const svga_dirty_bitmap_max_offset: *mut u32 = at(720) as *mut u32;

pub const segment_is_null: *mut bool = at(724) as *mut bool;
pub const segment_offsets: *mut i32 = at(736) as *mut i32;
pub const segment_limits: *mut u32 = at(768) as *mut u32;

pub const protected_mode: *mut bool = at(800) as *mut bool;
pub const is_32: *mut bool = at(804) as *mut bool;
pub const stack_size_32: *mut bool = at(808) as *mut bool;
pub const memory_size: *mut u32 = at(812) as *mut u32;
pub const fpu_stack_empty: *mut u8 = at(816) as *mut u8;
pub const mxcsr: *mut i32 = at(824) as *mut i32;

pub const reg_xmm: *mut reg128 = at(832) as *mut reg128;
pub const current_tsc: *mut u64 = at(960) as *mut u64;

pub const reg_pdpte: *mut u64 = at(968) as *mut u64; // 4 64-bit entries

pub const fpu_stack_ptr: *mut u8 = at(1032) as *mut u8;
pub const fpu_control_word: *mut u16 = at(1036) as *mut u16;
pub const fpu_status_word: *mut u16 = at(1040) as *mut u16;
pub const fpu_opcode: *mut i32 = at(1044) as *mut i32;
pub const fpu_ip: *mut i32 = at(1048) as *mut i32;
pub const fpu_ip_selector: *mut i32 = at(1052) as *mut i32;
pub const fpu_dp: *mut i32 = at(1056) as *mut i32;
pub const fpu_dp_selector: *mut i32 = at(1060) as *mut i32;
pub const tss_size_32: *mut bool = at(1128) as *mut bool;

pub const sse_scratch_register: *mut reg128 = at(1136) as *mut reg128;

pub const fpu_st: *mut F80 = at(1152) as *mut F80;
pub const efer: *mut u64 = at(1280) as *mut u64;
pub const pat: *mut u64 = at(1288) as *mut u64;

pub fn get_reg32_offset(r: u32) -> u32 {
    dbg_assert!(r < 8);
    (unsafe { reg32.offset(r as isize) }) as u32
}

pub fn get_reg_mmx_offset(r: u32) -> u32 {
    dbg_assert!(r < 8);
    (unsafe { fpu_st.offset(r as isize) }) as u32
}

pub fn get_reg_xmm_offset(r: u32) -> u32 {
    dbg_assert!(r < 8);
    (unsafe { reg_xmm.offset(r as isize) }) as u32
}

pub fn get_sreg_offset(s: u32) -> u32 {
    dbg_assert!(s < 6);
    (unsafe { sreg.offset(s as isize) }) as u32
}

pub fn get_seg_offset(s: u32) -> u32 {
    dbg_assert!(s < 8);
    (unsafe { segment_offsets.offset(s as isize) }) as u32
}

pub fn get_segment_is_null_offset(s: u32) -> u32 {
    dbg_assert!(s < 8);
    (unsafe { segment_is_null.offset(s as isize) }) as u32
}

pub fn get_creg_offset(i: u32) -> u32 {
    dbg_assert!(i < 8);
    (unsafe { cr.offset(i as isize) }) as u32
}
