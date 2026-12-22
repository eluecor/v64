//! Varias CPU virtuales por turnos en un solo hilo: solo una esta activa (su estado, en las
//! variables globales de siempre) y las demas esperan en `SMP.vcpus`.
use crate::cpu::cpu::{is_64bit_mode, CR0_ET, FLAG_INTERRUPT};
use crate::cpu::global_pointers::{
    cr, dreg, efer, flags, fpu_control_word, fpu_stack_empty, gdtr_size, idtr_size, in_hlt,
    instruction_pointer, last_virt_eip, mxcsr, pat, segment_access_bytes, segment_limits,
    segment_offsets, sreg,
};
use crate::cpu::x86_64::{invalidate_rip_cache, Cpu64State, CPU64};
use crate::paging::mmu64;

pub const MAX_VCPUS: usize = 8;

/// Estado de la CPU que vive en direcciones fijas (global_pointers.rs) y es propio de cada vCPU:
/// registros de 32 bits, flags perezosos, IDTR/GDTR, CR, DR, segmentos, FPU, SSE, EFER, PAT...
/// Fuera quedan los campos de toda la maquina: acpi_enabled (548..556), instruction_counter
/// (664), svga_dirty_bitmap (716..724), memory_size (812) y current_tsc (960).
const LOW_RANGES: [(usize, usize); 7] = [
    (64, 128),
    (512, 548),
    (556, 664),
    (668, 716),
    (724, 812),
    (816, 960),
    (968, 1296),
];
const LOW_SIZE: usize = 1296;

#[repr(C, align(16))]
pub struct LowState([u8; LOW_SIZE]);

pub struct VcpuSlot {
    pub state64: Cpu64State,
    pub low: LowState,
    /// CR3 y CR2 de 64 bits (paging.rs) y modo x2APIC
    pub cr3: u64,
    pub cr2: u64,
    pub x2apic: bool,
    pub sysenter_hi: [u32; 2],
    pub apic_id: u32,
    pub online: bool,
    pub halted: bool,
    pub init_received: bool,
}

impl VcpuSlot {
    pub const fn new(apic_id: u32) -> Self {
        Self {
            state64: Cpu64State::new(),
            low: LowState([0; LOW_SIZE]),
            cr3: 0,
            cr2: 0,
            x2apic: false,
            sysenter_hi: [0; 2],
            apic_id,
            online: apic_id == 0,
            halted: false,
            init_received: false,
        }
    }

    /// Lee o escribe en la copia el campo que en la CPU activa esta en la direccion `p`
    unsafe fn at<T>(&mut self, p: *mut T) -> *mut T {
        self.low.0.as_mut_ptr().add(p as usize) as *mut T
    }

    unsafe fn interrupts_on(&mut self) -> bool {
        let long = *self.at(efer) & (1 << 10) != 0 && self.state64.cs_l;
        let f = if long { self.state64.rflags as i32 } else { *self.at(flags) };
        f & FLAG_INTERRUPT != 0
    }
}

pub struct SmpState {
    pub num_cpus: usize,
    pub active_vcpu: usize,
    pub online_ap_count: usize,
    pub vcpus: [VcpuSlot; MAX_VCPUS],
}

impl SmpState {
    pub const fn new() -> Self {
        Self {
            num_cpus: 1,
            active_vcpu: 0,
            online_ap_count: 0,
            vcpus: [
                VcpuSlot::new(0),
                VcpuSlot::new(1),
                VcpuSlot::new(2),
                VcpuSlot::new(3),
                VcpuSlot::new(4),
                VcpuSlot::new(5),
                VcpuSlot::new(6),
                VcpuSlot::new(7),
            ],
        }
    }
}

pub static mut SMP: SmpState = SmpState::new();

#[no_mangle]
pub unsafe extern "C" fn set_smp_cpus(n: u32) {
    let clamped = (n as usize).clamp(1, MAX_VCPUS);
    SMP.num_cpus = clamped;
}

/// Memoria que hay que guardar en el estado de la maquina con varias vCPU. `part`: 0 vCPU,
/// 1 sus APIC, 2 sus IA32_TSC_DEADLINE. Devuelve la direccion y deja el tamano en
/// `smp_state_size`.
#[no_mangle]
pub unsafe extern "C" fn smp_state_ptr(part: u32) -> u32 {
    let (p, n) = match part {
        0 => (&raw const SMP as u32, core::mem::size_of::<SmpState>()),
        _ => crate::cpu::apic::bank_region(part),
    };
    SMP_STATE_SIZE = n as u32;
    p
}
static mut SMP_STATE_SIZE: u32 = 0;
#[no_mangle]
pub unsafe extern "C" fn smp_state_size() -> u32 { SMP_STATE_SIZE }

#[no_mangle]
pub unsafe extern "C" fn get_smp_cpus() -> u32 {
    SMP.num_cpus as u32
}

/// Writes ACPI MADT Processor Local APIC entries (type=0, len=8) into guest/host buffer `buf`.
/// Returns total bytes written.
#[no_mangle]
pub unsafe extern "C" fn smp_write_madt_entries(buf: u32, max_len: u32) -> u32 {
    let dst = buf as *mut u8;
    let mut off = 0u32;
    for i in 0..SMP.num_cpus {
        if off + 8 > max_len {
            break;
        }
        let apic_id = SMP.vcpus[i].apic_id as u8;
        let entry = [0u8, 8, i as u8, apic_id, 1, 0, 0, 0];
        core::ptr::copy_nonoverlapping(entry.as_ptr(), dst.add(off as usize), 8);
        off += 8;
    }
    off
}

fn acpi_checksum(bytes: &[u8]) -> u8 {
    let sum: u8 = bytes.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    0u8.wrapping_sub(sum)
}

/// Builds minimal ACPI RSDP, XSDT, FADT, MADT (with `num_cpus` LAPICs + IOAPIC), and MCFG (PCIe ECAM)
/// into guest physical RAM starting at `base_phys` (typically `0x000E_0000` for RSDP + `0x000E_1000` for tables).
#[no_mangle]
pub unsafe extern "C" fn smp_install_acpi_tables(rsdp_phys: u32, tables_phys: u32, ecam_base: u64) -> u32 {
    let mem = crate::cpu::memory::mem8;
    if mem.is_null() {
        return 0;
    }

    let mut cur = tables_phys as usize;
    let write_hdr = |ptr: *mut u8, sig: &[u8; 4], len: u32, rev: u8| {
        core::ptr::copy_nonoverlapping(sig.as_ptr(), ptr, 4);
        core::ptr::write_unaligned(ptr.add(4) as *mut u32, len);
        *ptr.add(8) = rev;
        core::ptr::copy_nonoverlapping(b"V64EMU".as_ptr(), ptr.add(10), 6);
        core::ptr::copy_nonoverlapping(b"V64TBL  ".as_ptr(), ptr.add(16), 8);
        core::ptr::write_unaligned(ptr.add(24) as *mut u32, 1);
    };

    // 1. MADT ("APIC")
    let madt_addr = cur as u64;
    let madt_ptr = mem.add(cur);
    let ncpu = SMP.num_cpus;
    let madt_len = 44 + (ncpu as u32) * 8 + 12 + 10 + 6;
    core::ptr::write_bytes(madt_ptr, 0, madt_len as usize);
    write_hdr(madt_ptr, b"APIC", madt_len, 3);
    core::ptr::write_unaligned(madt_ptr.add(36) as *mut u32, 0xFEE0_0000); // LAPIC base
    core::ptr::write_unaligned(madt_ptr.add(40) as *mut u32, 1); // PCAT_COMPAT
    let mut off = 44usize;
    for i in 0..ncpu {
        let e = [0u8, 8, i as u8, SMP.vcpus[i].apic_id as u8, 1, 0, 0, 0];
        core::ptr::copy_nonoverlapping(e.as_ptr(), madt_ptr.add(off), 8);
        off += 8;
    }
    // IOAPIC (type=1, len=12, id=0, addr=0xFEC00000)
    *madt_ptr.add(off) = 1;
    *madt_ptr.add(off + 1) = 12;
    core::ptr::write_unaligned(madt_ptr.add(off + 4) as *mut u32, 0xFEC0_0000);
    off += 12;
    // ISO IRQ0 -> GSI2 (type=2, len=10)
    *madt_ptr.add(off) = 2;
    *madt_ptr.add(off + 1) = 10;
    core::ptr::write_unaligned(madt_ptr.add(off + 4) as *mut u32, 2);
    off += 10;
    // LAPIC NMI (type=4, len=6, all CPUs=0xFF, LINT1=1)
    let nmi = [4u8, 6, 0xFF, 0x05, 0x00, 0x01];
    core::ptr::copy_nonoverlapping(nmi.as_ptr(), madt_ptr.add(off), 6);
    *madt_ptr.add(9) = acpi_checksum(core::slice::from_raw_parts(madt_ptr, madt_len as usize));
    cur += ((madt_len as usize) + 15) & !15;

    // 2. FADT ("FACP")
    let fadt_addr = cur as u64;
    let fadt_ptr = mem.add(cur);
    let fadt_len = 244u32;
    core::ptr::write_bytes(fadt_ptr, 0, fadt_len as usize);
    write_hdr(fadt_ptr, b"FACP", fadt_len, 4);
    core::ptr::write_unaligned(fadt_ptr.add(46) as *mut u16, 9); // SCI_INT = 9
    core::ptr::write_unaligned(fadt_ptr.add(56) as *mut u32, 0xB000); // PM1a_EVT_BLK
    core::ptr::write_unaligned(fadt_ptr.add(64) as *mut u32, 0xB004); // PM1a_CNT_BLK
    core::ptr::write_unaligned(fadt_ptr.add(76) as *mut u32, 0xB008); // PM_TMR_BLK
    *fadt_ptr.add(88) = 4; // PM1_EVT_LEN
    *fadt_ptr.add(89) = 2; // PM1_CNT_LEN
    *fadt_ptr.add(91) = 4; // PM_TMR_LEN
    *fadt_ptr.add(9) = acpi_checksum(core::slice::from_raw_parts(fadt_ptr, fadt_len as usize));
    cur += ((fadt_len as usize) + 15) & !15;

    // 3. MCFG ("MCFG" for PCIe ECAM)
    let mcfg_addr = cur as u64;
    let mcfg_ptr = mem.add(cur);
    let mcfg_len = 60u32;
    core::ptr::write_bytes(mcfg_ptr, 0, mcfg_len as usize);
    write_hdr(mcfg_ptr, b"MCFG", mcfg_len, 1);
    core::ptr::write_unaligned(mcfg_ptr.add(44) as *mut u64, ecam_base);
    *mcfg_ptr.add(55) = 255; // end bus 255
    *mcfg_ptr.add(9) = acpi_checksum(core::slice::from_raw_parts(mcfg_ptr, mcfg_len as usize));
    cur += ((mcfg_len as usize) + 15) & !15;

    // 4. RSDT ("RSDT") + XSDT ("XSDT")
    let rsdt_addr = cur as u32;
    let rsdt_ptr = mem.add(cur);
    let rsdt_len = 36 + 3 * 4;
    core::ptr::write_bytes(rsdt_ptr, 0, rsdt_len as usize);
    write_hdr(rsdt_ptr, b"RSDT", rsdt_len, 1);
    core::ptr::write_unaligned(rsdt_ptr.add(36) as *mut u32, madt_addr as u32);
    core::ptr::write_unaligned(rsdt_ptr.add(40) as *mut u32, fadt_addr as u32);
    core::ptr::write_unaligned(rsdt_ptr.add(44) as *mut u32, mcfg_addr as u32);
    *rsdt_ptr.add(9) = acpi_checksum(core::slice::from_raw_parts(rsdt_ptr, rsdt_len as usize));
    cur += ((rsdt_len as usize) + 15) & !15;

    let xsdt_addr = cur as u64;
    let xsdt_ptr = mem.add(cur);
    let xsdt_len = 36 + 3 * 8;
    core::ptr::write_bytes(xsdt_ptr, 0, xsdt_len as usize);
    write_hdr(xsdt_ptr, b"XSDT", xsdt_len, 1);
    core::ptr::write_unaligned(xsdt_ptr.add(36) as *mut u64, madt_addr);
    core::ptr::write_unaligned(xsdt_ptr.add(44) as *mut u64, fadt_addr);
    core::ptr::write_unaligned(xsdt_ptr.add(52) as *mut u64, mcfg_addr);
    *xsdt_ptr.add(9) = acpi_checksum(core::slice::from_raw_parts(xsdt_ptr, xsdt_len as usize));
    cur += ((xsdt_len as usize) + 15) & !15;

    // 5. RSDP ("RSD PTR ") at rsdp_phys
    let rsdp_ptr = mem.add(rsdp_phys as usize);
    core::ptr::write_bytes(rsdp_ptr, 0, 36);
    core::ptr::copy_nonoverlapping(b"RSD PTR ".as_ptr(), rsdp_ptr, 8);
    core::ptr::copy_nonoverlapping(b"V64EMU".as_ptr(), rsdp_ptr.add(9), 6);
    *rsdp_ptr.add(15) = 2; // ACPI 2.0+
    core::ptr::write_unaligned(rsdp_ptr.add(16) as *mut u32, rsdt_addr);
    core::ptr::write_unaligned(rsdp_ptr.add(20) as *mut u32, 36);
    core::ptr::write_unaligned(rsdp_ptr.add(24) as *mut u64, xsdt_addr);
    *rsdp_ptr.add(8) = acpi_checksum(core::slice::from_raw_parts(rsdp_ptr, 20));
    *rsdp_ptr.add(32) = acpi_checksum(core::slice::from_raw_parts(rsdp_ptr, 36));

    cur as u32
}

#[inline(always)]
pub unsafe fn num_cpus() -> usize {
    SMP.num_cpus
}

#[inline(always)]
pub unsafe fn current_apic_id() -> u32 {
    SMP.vcpus[SMP.active_vcpu].apic_id
}

#[inline(always)]
pub unsafe fn has_online_aps() -> bool {
    SMP.online_ap_count > 0
}

unsafe fn save_active_to_slot(idx: usize) {
    let slot = &mut SMP.vcpus[idx];
    core::ptr::copy_nonoverlapping(core::ptr::addr_of!(CPU64), &mut slot.state64, 1);
    let low = slot.low.0.as_mut_ptr();
    for &(a, b) in LOW_RANGES.iter() {
        core::ptr::copy_nonoverlapping(a as *const u8, low.add(a), b - a);
    }
    slot.cr3 = mmu64::TLB64_CR3;
    slot.cr2 = mmu64::TLB64_CR2;
    slot.x2apic = crate::cpu::apic::X2APIC_ENABLED;
    slot.sysenter_hi = crate::cpu::x86_64::SYSENTER_HI;
    slot.halted = *in_hlt;
}

unsafe fn load_slot_to_active(idx: usize) {
    let slot = &mut SMP.vcpus[idx];
    let old = (*cr as u32 & 0x8001_0001, *cr.add(4), *efer, mmu64::TLB64_CR3);
    core::ptr::copy_nonoverlapping(&slot.state64, core::ptr::addr_of_mut!(CPU64), 1);
    let low = slot.low.0.as_ptr();
    for &(a, b) in LOW_RANGES.iter() {
        core::ptr::copy_nonoverlapping(low.add(a), a as *mut u8, b - a);
    }
    mmu64::TLB64_CR2 = slot.cr2;
    crate::cpu::apic::X2APIC_ENABLED = slot.x2apic;
    crate::cpu::x86_64::SYSENTER_HI = slot.sysenter_hi;
    *in_hlt = slot.halted;
    *last_virt_eip = -1;
    invalidate_rip_cache();
    mmu64::jtlb_flush();
    let new = (*cr as u32 & 0x8001_0001, *cr.add(4), *efer, slot.cr3);
    if old != new || *efer & (1 << 10) == 0 {
        // Otro espacio de direcciones: las traducciones guardadas no valen
        crate::cpu::cpu::full_clear_tlb();
        mmu64::tlb64_set_cr3(slot.cr3, *cr.add(4) & (1 << 17) != 0);
    }
}

unsafe fn init_ap_slot(slot: &mut VcpuSlot, sipi_vector: u8) {
    slot.state64.reset();
    slot.low = LowState([0; LOW_SIZE]);
    slot.cr3 = 0;
    slot.cr2 = 0;
    slot.x2apic = false;
    *slot.at(cr) = (CR0_ET | 0x6000_0000) as i32;
    *slot.at(flags) = 2;
    *slot.at(idtr_size) = 0x3FF;
    *slot.at(gdtr_size) = 0xFFFF;
    *slot.at(last_virt_eip) = -1;
    *slot.at(fpu_stack_empty) = 0xFF;
    *slot.at(fpu_control_word) = 0x37F;
    *slot.at(mxcsr) = 0x1F80;
    *slot.at(pat) = 0x0007_0406_0007_0406;
    *slot.at(dreg.add(6)) = 0xFFFF_0FF0u32 as i32;
    *slot.at(dreg.add(7)) = 0x400;
    *slot.at(sreg.add(1)) = (sipi_vector as u16) << 8;
    *slot.at(segment_offsets.add(1)) = (sipi_vector as i32) << 12;
    for i in 0..8 {
        *slot.at(segment_limits.add(i)) = 0xFFFF;
        *slot.at(segment_access_bytes.add(i)) = if i == 1 { 0x9A } else { 0x92 };
    }
    *slot.at(instruction_pointer) = (sipi_vector as i32) << 12;
    slot.halted = false;
    slot.online = true;
    slot.init_received = false;
}

/// Reinicio de la maquina: vuelve a la primera CPU y apaga las demas
pub unsafe fn reset() {
    if SMP.active_vcpu != 0 {
        crate::cpu::apic::switch_vcpu_apic(SMP.active_vcpu, 0);
        SMP.active_vcpu = 0;
    }
    SMP.online_ap_count = 0;
    for i in 1..MAX_VCPUS {
        SMP.vcpus[i].online = false;
        SMP.vcpus[i].halted = false;
    }
}

/// INIT y SIPI. Las demas IPI las reparte apic.rs al APIC de cada destinatario.
pub unsafe fn handle_startup_ipi(i: usize, delivery_mode: u8, vector: u8) {
    if i == 0 || i >= SMP.num_cpus || i == SMP.active_vcpu {
        return;
    }
    match delivery_mode {
        5 => {
            if SMP.vcpus[i].online {
                SMP.online_ap_count = SMP.online_ap_count.saturating_sub(1);
            }
            SMP.vcpus[i].online = false;
            SMP.vcpus[i].init_received = true;
        },
        6 if !SMP.vcpus[i].online => {
            // La segunda SIPI del protocolo no debe reiniciar una CPU que ya arranco
            SMP.online_ap_count += 1;
            init_ap_slot(&mut SMP.vcpus[i], vector);
            crate::cpu::apic::reset_ap_apic(i);
        },
        _ => {},
    }
}

static mut SLICE_SEED: u32 = 0x9E37_79B9;
/// Numero seudoaleatorio (xorshift) para la duracion de los turnos. Con turnos fijos, un bucle de
/// espera cuya longitud divide al turno se interrumpe siempre en la misma instruccion: si ahi
/// tiene un cerrojo tomado, la otra CPU no lo consigue nunca (le pasa a SeaBIOS al contar CPU).
pub unsafe fn slice_jitter() -> u32 {
    SLICE_SEED ^= SLICE_SEED << 13;
    SLICE_SEED ^= SLICE_SEED >> 17;
    SLICE_SEED ^= SLICE_SEED << 5;
    SLICE_SEED
}
pub static mut SLICE_LEFT: u32 = 16;
/// Turno en modo 64 bits, en sondeos de IRQ. Largo, porque cambiar de CPU suele obligar a vaciar
/// las traducciones; las esperas activas ceden antes con PAUSE.
pub static mut SLICE64_LEFT: u32 = 16;
pub static mut YIELD: bool = false;

/// Pasa a la siguiente vCPU en linea que tenga algo que hacer (turno rotatorio): no detenida, o
/// detenida con una interrupcion que puede atender.
pub unsafe fn schedule_next_vcpu() {
    if SMP.online_ap_count == 0 {
        return;
    }
    let cur = SMP.active_vcpu;
    let n = SMP.num_cpus;
    for step in 1..n {
        let cand = (cur + step) % n;
        let slot = &mut SMP.vcpus[cand];
        if !slot.online {
            continue;
        }
        if slot.halted
            && !(slot.interrupts_on()
                && (crate::cpu::apic::bank_has_irq(cand)
                    || cand == 0 && crate::cpu::pic::pic_has_irq()))
        {
            continue;
        }
        save_active_to_slot(cur);
        crate::cpu::apic::switch_vcpu_apic(cur, cand);
        SMP.active_vcpu = cand;
        load_slot_to_active(cand);
        if is_64bit_mode() {
            crate::cpu::x86_64::sync_x64_if_to_legacy_pub();
        }
        crate::cpu::cpu::handle_irqs();
        return;
    }
}
