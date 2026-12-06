#![allow(dead_code, static_mut_refs)]

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

/// Foundational NVMe 1.4 Controller (PCI class `0x010802`, MMIO BAR0).
pub struct NvmeState {
    pub cc: u32,
    pub csts: u32,
    pub aqa: u32,
    pub asq: u64,
    pub acq: u64,
    pub asq_head: u16,
    pub acq_tail: u16,
    pub acq_phase: u16,
    pub io_sq_base: u64,
    pub io_cq_base: u64,
    pub io_sq_size: u16,
    pub io_cq_size: u16,
    pub io_sq_head: u16,
    pub io_cq_tail: u16,
    pub io_cq_phase: u16,
}

impl NvmeState {
    pub const fn new() -> Self {
        Self {
            cc: 0,
            csts: 0,
            aqa: 0,
            asq: 0,
            acq: 0,
            asq_head: 0,
            acq_tail: 0,
            acq_phase: 1,
            io_sq_base: 0,
            io_cq_base: 0,
            io_sq_size: 64,
            io_cq_size: 64,
            io_sq_head: 0,
            io_cq_tail: 0,
            io_cq_phase: 1,
        }
    }
}

pub static mut NVME: NvmeState = NvmeState::new();

pub unsafe fn nvme_mmio_read32(off: u32) -> u32 {
    match off {
        0x00 => (63) | (1 << 16) | (1 << 24), // CAP lo: MQES=63, CQR=1, TO=1
        0x04 => 1 << 5,                       // CAP hi: CSS=NVM (bit 37 -> bit 5)
        0x08 => 0x0001_0400,                  // VS: NVMe 1.4
        0x14 => NVME.cc,
        0x1C => NVME.csts,
        0x24 => NVME.aqa,
        0x28 => NVME.asq as u32,
        0x2C => (NVME.asq >> 32) as u32,
        0x30 => NVME.acq as u32,
        0x34 => (NVME.acq >> 32) as u32,
        _ => 0,
    }
}

unsafe fn post_cqe(
    cq_base: u64,
    cq_size: u16,
    tail: &mut u16,
    phase: &mut u16,
    sq_head: u16,
    sq_id: u16,
    cid: u16,
    dw0: u32,
    status: u16,
) {
    let mem = crate::cpu::memory::mem8;
    if mem.is_null() || cq_base == 0 {
        return;
    }
    let ptr = mem.add((cq_base as usize) + (*tail as usize) * 16);
    core::ptr::write_unaligned(ptr as *mut u32, dw0);
    core::ptr::write_unaligned(ptr.add(4) as *mut u32, 0);
    core::ptr::write_unaligned(ptr.add(8) as *mut u16, sq_head);
    core::ptr::write_unaligned(ptr.add(10) as *mut u16, sq_id);
    core::ptr::write_unaligned(ptr.add(12) as *mut u16, cid);
    core::ptr::write_unaligned(ptr.add(14) as *mut u16, (status << 1) | (*phase & 1));
    *tail += 1;
    if *tail >= cq_size {
        *tail = 0;
        *phase ^= 1;
    }
}

unsafe fn nvme_xfer_prps(
    mem: *mut u8,
    f: &mut File,
    is_read: bool,
    prp1: u64,
    prp2: u64,
    total_bytes: usize,
) -> std::io::Result<()> {
    let mut rem = total_bytes;
    let first_chunk = rem.min(4096 - ((prp1 as usize) & 0xFFF));
    if prp1 != 0 && first_chunk > 0 {
        let s1 = core::slice::from_raw_parts_mut(mem.add(prp1 as usize), first_chunk);
        if is_read { f.read_exact(s1)?; } else { f.write_all(s1)?; }
    }
    rem -= first_chunk;
    if rem == 0 || prp2 == 0 {
        return Ok(());
    }
    if rem <= 4096 {
        let s2 = core::slice::from_raw_parts_mut(mem.add(prp2 as usize), rem);
        if is_read { f.read_exact(s2)?; } else { f.write_all(s2)?; }
        return Ok(());
    }
    let mut list_addr = prp2;
    let mut guard = 0usize;
    while rem > 0 && list_addr != 0 && guard < 64 {
        guard += 1;
        let list_off = (list_addr as usize) & 0xFFF;
        let max_entries = (4096 - list_off) / 8;
        for i in 0..max_entries {
            if rem == 0 { break; }
            let ent = core::ptr::read_unaligned(mem.add((list_addr as usize) + i * 8) as *const u64);
            if i == max_entries - 1 && rem > 4096 {
                list_addr = ent;
                break;
            }
            let chunk = rem.min(4096);
            if ent != 0 {
                let s = core::slice::from_raw_parts_mut(mem.add(ent as usize), chunk);
                if is_read { f.read_exact(s)?; } else { f.write_all(s)?; }
            }
            rem -= chunk;
        }
    }
    Ok(())
}

pub unsafe fn nvme_mmio_write32(
    off: u32,
    val: u32,
    disk: &mut Option<File>,
    disk_sectors: u64,
) -> bool {
    let mut raise_irq = false;
    match off {
        0x14 => {
            NVME.cc = val;
            if (val & 1) != 0 {
                NVME.csts |= 1; // RDY
            }
            else {
                NVME.csts &= !1;
            }
        },
        0x24 => NVME.aqa = val,
        0x28 => NVME.asq = (NVME.asq & 0xFFFF_FFFF_0000_0000) | (val as u64),
        0x2C => NVME.asq = (NVME.asq & 0xFFFF_FFFF) | ((val as u64) << 32),
        0x30 => NVME.acq = (NVME.acq & 0xFFFF_FFFF_0000_0000) | (val as u64),
        0x34 => NVME.acq = (NVME.acq & 0xFFFF_FFFF) | ((val as u64) << 32),
        0x1000 => {
            // Admin SQ Tail Doorbell
            let mem = crate::cpu::memory::mem8;
            let asq_size = ((NVME.aqa & 0xFFF) as u16).saturating_add(1).max(2);
            let acq_size = (((NVME.aqa >> 16) & 0xFFF) as u16).saturating_add(1).max(2);
            let new_tail = (val as u16) % asq_size;
            while NVME.asq_head != new_tail && !mem.is_null() && NVME.asq != 0 {
                let cmd_ptr = mem.add((NVME.asq as usize) + (NVME.asq_head as usize) * 64);
                let opc = *cmd_ptr;
                let cid = core::ptr::read_unaligned(cmd_ptr.add(2) as *const u16);
                let prp1 = core::ptr::read_unaligned(cmd_ptr.add(24) as *const u64);
                let cdw10 = core::ptr::read_unaligned(cmd_ptr.add(40) as *const u32);
                let cdw11 = core::ptr::read_unaligned(cmd_ptr.add(44) as *const u32);
                match opc {
                    0x06 => {
                        // Identify (CNS in cdw10[7:0])
                        if prp1 != 0 {
                            let buf = core::slice::from_raw_parts_mut(mem.add(prp1 as usize), 4096);
                            buf.fill(0);
                            match cdw10 & 0xFF {
                                1 => {
                                    // Identify Controller
                                    buf[0..4].copy_from_slice(&0x1B36_1B36u32.to_le_bytes());
                                    buf[77] = 6; // MDTS
                                    buf[512] = 0x66; // SQES
                                    buf[513] = 0x44; // CQES
                                    buf[516..520].copy_from_slice(&1u32.to_le_bytes()); // NN = 1 namespace
                                },
                                0 => {
                                    // Identify Namespace 1
                                    buf[0..8].copy_from_slice(&disk_sectors.to_le_bytes());
                                    buf[8..16].copy_from_slice(&disk_sectors.to_le_bytes());
                                    buf[16..24].copy_from_slice(&disk_sectors.to_le_bytes());
                                    buf[130] = 9; // LBADS = 512 bytes (2^9)
                                },
                                2 => {
                                    // Active Namespace ID list
                                    buf[0..4].copy_from_slice(&1u32.to_le_bytes());
                                },
                                _ => {},
                            }
                        }
                    },
                    0x05 => {
                        // Create I/O CQ
                        NVME.io_cq_base = prp1;
                        NVME.io_cq_size = ((cdw10 >> 16) as u16).saturating_add(1).max(2);
                        NVME.io_cq_tail = 0;
                        NVME.io_cq_phase = 1;
                    },
                    0x01 => {
                        // Create I/O SQ
                        NVME.io_sq_base = prp1;
                        NVME.io_sq_size = ((cdw10 >> 16) as u16).saturating_add(1).max(2);
                        NVME.io_sq_head = 0;
                    },
                    0x09 => {
                        // Set Features (e.g. Number of Queues)
                    },
                    _ => {
                        let _ = cdw11;
                    },
                }
                NVME.asq_head = (NVME.asq_head + 1) % asq_size;
                post_cqe(
                    NVME.acq,
                    acq_size,
                    &mut NVME.acq_tail,
                    &mut NVME.acq_phase,
                    NVME.asq_head,
                    0,
                    cid,
                    if opc == 0x09 { 0 } else { 0 },
                    0,
                );
                raise_irq = true;
            }
        },
        0x1008 => {
            // I/O SQ1 Tail Doorbell
            let mem = crate::cpu::memory::mem8;
            let new_tail = (val as u16) % NVME.io_sq_size.max(2);
            while NVME.io_sq_head != new_tail && !mem.is_null() && NVME.io_sq_base != 0 {
                let cmd_ptr = mem.add((NVME.io_sq_base as usize) + (NVME.io_sq_head as usize) * 64);
                let opc = *cmd_ptr;
                let cid = core::ptr::read_unaligned(cmd_ptr.add(2) as *const u16);
                let prp1 = core::ptr::read_unaligned(cmd_ptr.add(24) as *const u64);
                let prp2 = core::ptr::read_unaligned(cmd_ptr.add(32) as *const u64);
                let slba = core::ptr::read_unaligned(cmd_ptr.add(40) as *const u64);
                let nlb = (core::ptr::read_unaligned(cmd_ptr.add(48) as *const u32) & 0xFFFF) + 1;
                let total_bytes = (nlb as usize) * 512;
                if let Some(ref mut f) = disk {
                    let _ = f.seek(SeekFrom::Start(slba * 512));
                    let _ = nvme_xfer_prps(mem, f, opc == 0x02, prp1, prp2, total_bytes);
                }
                NVME.io_sq_head = (NVME.io_sq_head + 1) % NVME.io_sq_size.max(2);
                post_cqe(
                    NVME.io_cq_base,
                    NVME.io_cq_size,
                    &mut NVME.io_cq_tail,
                    &mut NVME.io_cq_phase,
                    NVME.io_sq_head,
                    1,
                    cid,
                    0,
                    0,
                );
                raise_irq = true;
            }
        },
        _ => {},
    }
    raise_irq
}
