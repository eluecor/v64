mod ext {
    #[link(wasm_import_module = "env")]
    extern "C" {
        pub fn mmap_read8(addr: u32) -> i32;
        pub fn mmap_read32(addr: u32) -> i32;

        pub fn mmap_write8(addr: u32, value: i32);
        pub fn mmap_write16(addr: u32, value: i32);
        pub fn mmap_write32(addr: u32, value: i32);
        pub fn mmap_write64(addr: u32, v0: i32, v1: i32);
        pub fn mmap_write128(addr: u32, v0: i32, v1: i32, v2: i32, v3: i32);
    }
}

use crate::cpu::apic;
use crate::cpu::cpu::{
    handle_irqs_not_in_jit, reg128, APIC_MEM_ADDRESS, APIC_MEM_SIZE, IOAPIC_MEM_ADDRESS,
    IOAPIC_MEM_SIZE,
};
use crate::cpu::global_pointers::memory_size;
use crate::cpu::ioapic;
use crate::cpu::vga;
use crate::jit;
use crate::page::Page;
use crate::paging::PhysAddr;

use std::alloc;
use std::ptr;

#[allow(non_upper_case_globals)]
pub static mut mem8: *mut u8 = ptr::null_mut();

#[no_mangle]
pub fn allocate_memory(size: u32) -> u32 {
    unsafe {
        dbg_assert!(mem8.is_null());
    };
    dbg_log!("Allocate memory size={}m", size >> 20);
    let layout = alloc::Layout::from_size_align(size as usize, 0x1000).unwrap();
    #[cfg(not(feature = "native"))]
    unsafe {
        mem8 = alloc::alloc(layout);
        mem8 as u32
    }
    // En nativo, por debajo de 4 GB: las TLB guardan direcciones del anfitrion en 32 bits
    #[cfg(feature = "native")]
    unsafe {
        extern "C" {
            fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
        }
        const LOW: *mut u8 = 0x1000_0000 as *mut u8;
        // PROT_READ | PROT_WRITE; MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE. La direccion es una sugerencia
        mem8 = mmap(LOW, layout.size(), 3, 0x2 | 0x20 | 0x4000, -1, 0);
        assert!(
            mem8 as usize != usize::MAX && mem8 as usize + layout.size() <= 1 << 32,
            "No hay memoria libre por debajo de 4 GB"
        );
        mem8 as u32
    }
}

#[no_mangle]
pub unsafe fn zero_memory(addr: u32, size: u32) {
    ptr::write_bytes(mem8.offset(addr as isize), 0, size as usize);
}

#[allow(non_upper_case_globals)]
pub static mut vga_mem8: *mut u8 = ptr::null_mut();
#[allow(non_upper_case_globals)]
pub static mut vga_memory_size: u32 = 0;

#[no_mangle]
pub fn svga_allocate_memory(size: u32) -> u32 {
    unsafe {
        dbg_assert!(vga_mem8.is_null());
    };
    let layout = alloc::Layout::from_size_align(size as usize, 0x1000).unwrap();
    let ptr = unsafe { alloc::alloc(layout) };
    dbg_assert!(
        size & (1 << 12 << 6) == 0,
        "size not aligned to dirty_bitmap"
    );
    unsafe {
        vga_mem8 = ptr;
        vga_memory_size = size;
        vga::set_dirty_bitmap_size(size >> 12 >> 6);
    };
    ptr as u32
}

#[no_mangle]
pub fn in_mapped_range(addr: PhysAddr) -> bool {
    return addr >= 0xA0000 && addr < 0xC0000 || addr >= unsafe { *memory_size };
}

/// Direccion de la memoria de video. Fija con SeaBIOS; UEFI la recoloca (ver vga.js)
#[allow(non_upper_case_globals)]
pub static mut VGA_LFB_ADDRESS: PhysAddr = 0xE0000000;
#[no_mangle]
pub unsafe fn svga_set_address(addr: u32) {
    VGA_LFB_ADDRESS = addr;
    crate::cpu::cpu::full_clear_tlb();
}

/// Memoria flash con el firmware UEFI, justo debajo de los 4 GB. Las lecturas se atienden aqui (el
/// firmware ejecuta desde ella); las escrituras son ordenes a la flash y van a uefi.js.
static mut FLASH_BASE: PhysAddr = 0;
static mut FLASH_MEM: *mut u8 = ptr::null_mut();
/// false mientras la flash devuelve su registro de estado en vez de los datos
static mut FLASH_READABLE: bool = false;

/// Reserva la memoria con la flash justo delante. Asi `mem8 + direccion` (modulo 2^32) cae en la flash para
/// las direcciones de debajo de los 4 GB, y la lectura de instrucciones no necesita ninguna comprobacion.
#[no_mangle]
pub unsafe fn allocate_memory_with_flash(size: u32, flash_size: u32) -> u32 {
    dbg_assert!(mem8.is_null() && flash_size & 0xFFF == 0);
    let layout = alloc::Layout::from_size_align((flash_size + size) as usize, 0x1000).unwrap();
    FLASH_MEM = alloc::alloc(layout);
    FLASH_BASE = 0u32.wrapping_sub(flash_size);
    FLASH_READABLE = true;
    mem8 = FLASH_MEM.add(flash_size as usize);
    mem8 as u32
}
#[no_mangle]
pub unsafe fn flash_set_readable(readable: bool) { FLASH_READABLE = readable; }

#[inline(always)]
unsafe fn flash_ptr(addr: PhysAddr) -> Option<*mut u8> {
    if FLASH_READABLE && addr >= FLASH_BASE {
        Some(FLASH_MEM.offset((addr - FLASH_BASE) as isize))
    }
    else {
        None
    }
}
pub fn in_svga_lfb(addr: PhysAddr) -> bool {
    unsafe { addr.wrapping_sub(VGA_LFB_ADDRESS) < vga_memory_size }
}

fn in_apic_mmio_range(addr: PhysAddr) -> bool {
    addr >= APIC_MEM_ADDRESS && addr < APIC_MEM_ADDRESS + APIC_MEM_SIZE
}

fn in_ioapic_mmio_range(addr: PhysAddr) -> bool {
    addr >= IOAPIC_MEM_ADDRESS && addr < IOAPIC_MEM_ADDRESS + IOAPIC_MEM_SIZE
}

#[cfg(feature = "x86_64")]
fn in_hpet_mmio_range(addr: PhysAddr) -> bool {
    addr >= crate::cpu::hpet::HPET_MEM_ADDRESS
        && addr < crate::cpu::hpet::HPET_MEM_ADDRESS + crate::cpu::hpet::HPET_MEM_SIZE
}

pub fn in_apic_or_ioapic_mmio_range(addr: PhysAddr) -> bool {
    in_apic_mmio_range(addr) || in_ioapic_mmio_range(addr)
}

#[no_mangle]
pub fn read8(addr: PhysAddr) -> i32 {
    if in_mapped_range(addr) {
        if let Some(p) = unsafe { flash_ptr(addr) } {
            return unsafe { ptr::read_unaligned(p as *const u8) as i32 };
        }
        if in_svga_lfb(addr) {
            unsafe { *vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as i32 }
        }
        else if in_apic_mmio_range(addr) {
            apic::read32((addr - APIC_MEM_ADDRESS) & !3) as i32 >> 8 * (addr & 3) & 0xFF
        }
        else if in_ioapic_mmio_range(addr) {
            ioapic::read32((addr - IOAPIC_MEM_ADDRESS) & !3) as i32 >> 8 * (addr & 3) & 0xFF
        }
        else {
            #[cfg(feature = "x86_64")]
            if in_hpet_mmio_range(addr) {
                return unsafe {
                    crate::cpu::hpet::read32((addr - crate::cpu::hpet::HPET_MEM_ADDRESS) & !3)
                        as i32
                        >> 8 * (addr & 3)
                        & 0xFF
                };
            }
            unsafe { device_access(|| ext::mmap_read8(addr)) }
        }
    }
    else {
        read8_no_mmap_check(addr)
    }
}
pub fn read8_no_mmap_check(addr: PhysAddr) -> i32 { unsafe { *mem8.offset(addr as isize) as i32 } }

#[no_mangle]
pub fn read16(addr: PhysAddr) -> i32 {
    if in_mapped_range(addr) {
        if let Some(p) = unsafe { flash_ptr(addr) } {
            return unsafe { ptr::read_unaligned(p as *const u16) as i32 };
        }
        if in_svga_lfb(addr) {
            unsafe {
                ptr::read_unaligned(vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *const u16)
                    as i32
            }
        }
        else {
            read8(addr) | read8(addr + 1) << 8
        }
    }
    else {
        read16_no_mmap_check(addr)
    }
}
pub fn read16_no_mmap_check(addr: PhysAddr) -> i32 {
    unsafe { ptr::read_unaligned(mem8.offset(addr as isize) as *const u16) as i32 }
}

#[no_mangle]
pub fn read32s(addr: PhysAddr) -> i32 {
    if in_mapped_range(addr) {
        if let Some(p) = unsafe { flash_ptr(addr) } {
            return unsafe { ptr::read_unaligned(p as *const i32) };
        }
        if in_svga_lfb(addr) {
            unsafe {
                ptr::read_unaligned(vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *const i32)
            } // XXX
        }
        else if in_apic_mmio_range(addr) {
            apic::read32(addr - APIC_MEM_ADDRESS) as i32
        }
        else if in_ioapic_mmio_range(addr) {
            ioapic::read32(addr - IOAPIC_MEM_ADDRESS) as i32
        }
        else {
            #[cfg(feature = "x86_64")]
            if in_hpet_mmio_range(addr) {
                return unsafe {
                    crate::cpu::hpet::read32(addr - crate::cpu::hpet::HPET_MEM_ADDRESS) as i32
                };
            }
            unsafe { device_access(|| ext::mmap_read32(addr)) }
        }
    }
    else {
        read32_no_mmap_check(addr)
    }
}
pub fn read32_no_mmap_check(addr: PhysAddr) -> i32 {
    unsafe { ptr::read_unaligned(mem8.offset(addr as isize) as *const i32) }
}

pub unsafe fn read64s(addr: PhysAddr) -> i64 {
    if in_mapped_range(addr) {
        if let Some(p) = unsafe { flash_ptr(addr) } {
            return unsafe { ptr::read_unaligned(p as *const i64) };
        }
        if in_svga_lfb(addr) {
            ptr::read_unaligned(vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *const i64)
        }
        else {
            read32s(addr) as u32 as i64 | (read32s(addr + 4) as i64) << 32
        }
    }
    else {
        ptr::read_unaligned(mem8.offset(addr as isize) as *const i64)
    }
}

pub unsafe fn read128(addr: PhysAddr) -> reg128 {
    if in_mapped_range(addr) {
        if let Some(p) = unsafe { flash_ptr(addr) } {
            return unsafe { ptr::read_unaligned(p as *const reg128) };
        }
        if in_svga_lfb(addr) {
            ptr::read_unaligned(vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *const reg128)
        }
        else {
            reg128 {
                i32: [
                    read32s(addr + 0),
                    read32s(addr + 4),
                    read32s(addr + 8),
                    read32s(addr + 12),
                ],
            }
        }
    }
    else {
        ptr::read_unaligned(mem8.offset(addr as isize) as *const reg128)
    }
}

#[no_mangle]
/// Registro de escrituras (modo verificacion del JIT64): (direccion fisica, byte anterior).
pub static mut WLOG_ON: bool = false;
pub static mut WLOG_SIDE: bool = false;
pub static mut WLOG: Vec<(u32, u8)> = Vec::new();

#[inline(always)]
pub unsafe fn wlog(addr: PhysAddr, len: u32) {
    if WLOG_ON {
        wlog_slow(addr, len)
    }
}
#[inline(never)]
#[allow(static_mut_refs)]
pub unsafe fn wlog_slow(addr: PhysAddr, len: u32) {
    if WLOG.len() > (1 << 20) {
        WLOG_SIDE = true;
        return;
    }
    for i in 0..len {
        WLOG.push((addr + i, *mem8.offset((addr + i) as isize)));
    }
}
#[inline(always)]
pub unsafe fn wlog_side() {
    if WLOG_ON {
        WLOG_SIDE = true;
    }
}

pub unsafe fn write8(addr: PhysAddr, value: i32) {
    if in_mapped_range(addr) {
        mmap_write8(addr, value & 0xFF);
    }
    else {
        jit::jit_dirty_page(Page::page_of(addr));
        write8_no_mmap_or_dirty_check(addr, value);
    };
}

pub unsafe fn write8_no_mmap_or_dirty_check(addr: PhysAddr, value: i32) {
    wlog(addr, 1);
    *mem8.offset(addr as isize) = value as u8
}

#[no_mangle]
pub unsafe fn write16(addr: PhysAddr, value: i32) {
    if in_mapped_range(addr) {
        mmap_write16(addr, value & 0xFFFF);
    }
    else {
        jit::jit_dirty_cache_small(addr, addr + 2);
        write16_no_mmap_or_dirty_check(addr, value);
    };
}
pub unsafe fn write16_no_mmap_or_dirty_check(addr: PhysAddr, value: i32) {
    wlog(addr, 2);
    ptr::write_unaligned(mem8.offset(addr as isize) as *mut u16, value as u16)
}

#[no_mangle]
pub unsafe fn write32(addr: PhysAddr, value: i32) {
    if in_mapped_range(addr) {
        mmap_write32(addr, value);
    }
    else {
        jit::jit_dirty_cache_small(addr, addr + 4);
        write32_no_mmap_or_dirty_check(addr, value);
    }
}

pub unsafe fn write32_no_mmap_or_dirty_check(addr: PhysAddr, value: i32) {
    wlog(addr, 4);
    ptr::write_unaligned(mem8.offset(addr as isize) as *mut i32, value)
}

pub unsafe fn write64_no_mmap_or_dirty_check(addr: PhysAddr, value: u64) {
    wlog(addr, 8);
    ptr::write_unaligned(mem8.offset(addr as isize) as *mut u64, value)
}

pub unsafe fn write128_no_mmap_or_dirty_check(addr: PhysAddr, value: reg128) {
    wlog(addr, 16);
    ptr::write_unaligned(mem8.offset(addr as isize) as *mut reg128, value)
}

pub unsafe fn memset_no_mmap_or_dirty_check(addr: PhysAddr, value: u8, count: u32) {
    wlog(addr, count);
    ptr::write_bytes(mem8.offset(addr as isize), value, count as usize);
}

pub unsafe fn memcpy_no_mmap_or_dirty_check(src_addr: PhysAddr, dst_addr: PhysAddr, count: u32) {
    wlog(dst_addr, count);
    dbg_assert!(src_addr < *memory_size);
    dbg_assert!(dst_addr < *memory_size);
    ptr::copy(
        mem8.offset(src_addr as isize),
        mem8.offset(dst_addr as isize),
        count as usize,
    )
}

pub unsafe fn memcpy_into_svga_lfb(src_addr: PhysAddr, dst_addr: PhysAddr, count: u32) {
    dbg_assert!(src_addr < *memory_size);
    dbg_assert!(in_svga_lfb(dst_addr));
    dbg_assert!(Page::page_of(dst_addr) == Page::page_of(dst_addr + count - 1));
    vga::mark_dirty(dst_addr);
    ptr::copy_nonoverlapping(
        mem8.offset(src_addr as isize),
        vga_mem8.offset((dst_addr - VGA_LFB_ADDRESS) as isize),
        count as usize,
    )
}

pub unsafe fn mmap_write8(addr: PhysAddr, value: i32) {
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        *vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) = value as u8
    }
    else {
        device_access(|| ext::mmap_write8(addr, value))
    }
}
pub unsafe fn mmap_write16(addr: PhysAddr, value: i32) {
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        ptr::write_unaligned(
            vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *mut u16,
            value as u16,
        )
    }
    else {
        device_access(|| ext::mmap_write16(addr, value))
    }
}
pub unsafe fn mmap_write32(addr: PhysAddr, value: i32) {
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        ptr::write_unaligned(
            vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *mut i32,
            value,
        )
    }
    else if in_apic_mmio_range(addr) {
        apic::write32(addr - APIC_MEM_ADDRESS, value as u32);
        handle_irqs_not_in_jit()
    }
    else if in_ioapic_mmio_range(addr) {
        ioapic::write32(addr - IOAPIC_MEM_ADDRESS, value as u32);
        handle_irqs_not_in_jit()
    }
    else {
        #[cfg(feature = "x86_64")]
        if in_hpet_mmio_range(addr) {
            crate::cpu::hpet::write32(addr - crate::cpu::hpet::HPET_MEM_ADDRESS, value as u32);
            return;
        }
        device_access(|| ext::mmap_write32(addr, value))
    }
}
pub unsafe fn mmap_write64(addr: PhysAddr, value: u64) {
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        ptr::write_unaligned(
            vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *mut u64,
            value,
        )
    }
    else {
        device_access(|| ext::mmap_write64(addr, value as i32, (value >> 32) as i32))
    }
}
pub unsafe fn mmap_write128(addr: PhysAddr, v0: u64, v1: u64) {
    if in_svga_lfb(addr) {
        vga::mark_dirty(addr);
        ptr::write_unaligned(
            vga_mem8.offset((addr - VGA_LFB_ADDRESS) as isize) as *mut u64,
            v0,
        );
        ptr::write_unaligned(
            vga_mem8.offset((addr - VGA_LFB_ADDRESS + 8) as isize) as *mut u64,
            v1,
        )
    }
    else {
        device_access(|| {
            ext::mmap_write128(
                addr,
                v0 as i32,
                (v0 >> 32) as i32,
                v1 as i32,
                (v1 >> 32) as i32,
            )
        })
    }
}

/// Acceso del invitado a un dispositivo de JavaScript en curso
pub static mut IN_DEVICE_ACCESS: bool = false;

/// Lo que el dispositivo cambie en las interrupciones se atiende al terminar la instruccion: el codigo
/// compilado tiene registros en variables locales y desharia el salto al gestor (ver device_irq_changed)
#[inline(always)]
unsafe fn device_access<T>(f: impl FnOnce() -> T) -> T {
    wlog_side();
    IN_DEVICE_ACCESS = true;
    let result = f();
    IN_DEVICE_ACCESS = false;
    result
}

#[no_mangle]
pub unsafe fn is_memory_zeroed(addr: PhysAddr, length: u32) -> bool {
    dbg_assert!(addr % 8 == 0);
    dbg_assert!(length % 8 == 0);
    for i in (addr..addr + length).step_by(8) {
        if *(mem8.offset(i as isize) as *const i64) != 0 {
            return false;
        }
    }
    return true;
}
