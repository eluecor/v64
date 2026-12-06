use crate::cpu::cpu::{
    call_interrupt_vector, is_64bit_mode, update_cs_size, CR0_ET, FLAG_INTERRUPT,
};
use crate::cpu::global_pointers::{
    cpl, cr, efer, flags, in_hlt, instruction_pointer, protected_mode, segment_access_bytes,
    segment_limits, segment_offsets, sreg,
};
use crate::cpu::x86_64::{
    call_interrupt_vector64, invalidate_rip_cache, Cpu64State, CPU64,
};
use crate::paging::mmu64;

pub const MAX_VCPUS: usize = 8;

pub struct VcpuSlot {
    pub state64: Cpu64State,
    pub apic_id: u32,
    pub online: bool,
    pub halted: bool,
    pub init_received: bool,
    pub cr: [i32; 8],
    pub efer: u64,
    pub instruction_pointer: i32,
    pub flags: i32,
    pub sreg: [u16; 8],
    pub segment_offsets: [i32; 8],
    pub segment_limits: [u32; 8],
    pub segment_access_bytes: [u8; 8],
    pub protected_mode: bool,
    pub cpl: u8,
    pub pending_ipi_vector: Option<u8>,
}

impl VcpuSlot {
    pub const fn new(apic_id: u32) -> Self {
        Self {
            state64: Cpu64State::new(),
            apic_id,
            online: apic_id == 0,
            halted: false,
            init_received: false,
            cr: [0; 8],
            efer: 0,
            instruction_pointer: 0,
            flags: 2,
            sreg: [0; 8],
            segment_offsets: [0; 8],
            segment_limits: [0xFFFF; 8],
            segment_access_bytes: [0x92; 8],
            protected_mode: false,
            cpl: 0,
            pending_ipi_vector: None,
        }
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
    for i in 0..8 {
        slot.cr[i] = *cr.offset(i as isize);
        slot.sreg[i] = *sreg.offset(i as isize);
        slot.segment_offsets[i] = *segment_offsets.offset(i as isize);
        slot.segment_limits[i] = *segment_limits.offset(i as isize);
        slot.segment_access_bytes[i] = *segment_access_bytes.offset(i as isize);
    }
    slot.efer = *efer;
    slot.instruction_pointer = *instruction_pointer;
    slot.flags = *flags;
    slot.protected_mode = *protected_mode;
    slot.cpl = *cpl;
    slot.halted = *in_hlt;
}

unsafe fn load_slot_to_active(idx: usize) {
    let slot = &SMP.vcpus[idx];
    core::ptr::copy_nonoverlapping(&slot.state64, core::ptr::addr_of_mut!(CPU64), 1);
    for i in 0..8 {
        *cr.offset(i as isize) = slot.cr[i];
        *sreg.offset(i as isize) = slot.sreg[i];
        *segment_offsets.offset(i as isize) = slot.segment_offsets[i];
        *segment_limits.offset(i as isize) = slot.segment_limits[i];
        *segment_access_bytes.offset(i as isize) = slot.segment_access_bytes[i];
    }
    *efer = slot.efer;
    *instruction_pointer = slot.instruction_pointer;
    *flags = slot.flags;
    *protected_mode = slot.protected_mode;
    *cpl = slot.cpl;
    *in_hlt = slot.halted;
    update_cs_size((slot.segment_access_bytes[1] & 0x40) != 0);
    invalidate_rip_cache();
    let cr3 = (slot.cr[3] as u32) as u64;
    let pcide = (slot.cr[4] & (1 << 17)) != 0;
    mmu64::tlb64_set_cr3(cr3, pcide);
}

unsafe fn init_ap_slot(slot: &mut VcpuSlot, sipi_vector: u8) {
    slot.state64.reset();
    slot.cr = [0; 8];
    slot.cr[0] = (CR0_ET | 0x6000_0000) as i32;
    slot.efer = 0;
    slot.flags = 2;
    slot.protected_mode = false;
    slot.cpl = 0;
    slot.sreg = [0; 8];
    slot.sreg[1] = (sipi_vector as u16) << 8;
    slot.segment_offsets = [0; 8];
    slot.segment_offsets[1] = (sipi_vector as i32) << 12;
    slot.segment_limits = [0xFFFF; 8];
    slot.segment_access_bytes = [0x92; 8];
    slot.segment_access_bytes[1] = 0x9A;
    slot.instruction_pointer = (sipi_vector as i32) << 12;
    slot.halted = false;
    slot.online = true;
    slot.pending_ipi_vector = None;
}

/// Handles ICR IPIs (INIT, SIPI, Fixed/NMI to APs or all-but-self) for SMP.
pub unsafe fn handle_icr_ipi(shorthand: u8, dest_apic_id: u8, delivery_mode: u8, vector: u8) {
    let n = SMP.num_cpus;
    if n <= 1 {
        return;
    }
    let cur = SMP.active_vcpu;
    for i in 0..n {
        let matches = match shorthand {
            0 => {
                if SMP.vcpus[i].apic_id == dest_apic_id as u32 {
                    true
                }
                else {
                    dest_apic_id == 0xFF
                }
            },
            2 => true,
            3 => i != cur,
            _ => i == cur,
        };
        if !matches || i == cur {
            continue;
        }
        match delivery_mode {
            5 => {
                // INIT
                if SMP.vcpus[i].online && i != 0 {
                    SMP.online_ap_count = SMP.online_ap_count.saturating_sub(1);
                }
                SMP.vcpus[i].online = false;
                SMP.vcpus[i].init_received = true;
            },
            6 => {
                // SIPI (Start-Up IPI)
                if !SMP.vcpus[i].online && i != 0 {
                    SMP.online_ap_count += 1;
                }
                init_ap_slot(&mut SMP.vcpus[i], vector);
                crate::cpu::apic::reset_ap_apic(i);
            },
            0 | 4 => {
                // Fixed / NMI
                if SMP.vcpus[i].online {
                    SMP.vcpus[i].halted = false;
                    SMP.vcpus[i].pending_ipi_vector = Some(vector);
                }
            },
            _ => {},
        }
    }
}

/// Switches execution to the next online, non-halted vCPU in round-robin order.
pub unsafe fn schedule_next_vcpu() {
    if SMP.online_ap_count == 0 {
        return;
    }
    let cur = SMP.active_vcpu;
    let n = SMP.num_cpus;
    let mut next = None;
    for step in 1..=n {
        let cand = (cur + step) % n;
        if SMP.vcpus[cand].online && !SMP.vcpus[cand].halted {
            next = Some(cand);
            break;
        }
    }
    let Some(target) = next else { return; };
    if target != cur {
        save_active_to_slot(cur);
        crate::cpu::apic::switch_vcpu_apic(cur, target);
        SMP.active_vcpu = target;
        load_slot_to_active(target);
    }
    if let Some(vec) = SMP.vcpus[target].pending_ipi_vector.take() {
        if is_64bit_mode() {
            if (CPU64.rflags & (FLAG_INTERRUPT as u64)) != 0 {
                let _ = call_interrupt_vector64(vec as i32, false, None);
            }
        }
        else if (*flags & FLAG_INTERRUPT) != 0 {
            call_interrupt_vector(vec as i32, false, None);
        }
    }
}
