#![allow(dead_code)]

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

/// Foundational AHCI 1.3 SATA Host Controller (ICH9 `0x8086:0x2922`, class `0x010601`).
pub struct AhciState {
    pub ghc: u32,
    pub is: u32,
    pub pi: u32,
    pub clb: u64,
    pub fb: u64,
    pub pis: u32,
    pub pie: u32,
    pub pcmd: u32,
    pub psctl: u32,
    pub pserr: u32,
    pub pci: u32,
}

impl AhciState {
    pub const fn new() -> Self {
        Self {
            ghc: 0x8000_0000, // AE (AHCI Enable)
            is: 0,
            pi: 1, // Port 0 implemented
            clb: 0,
            fb: 0,
            pis: 0,
            pie: 0,
            pcmd: 0,
            psctl: 0,
            pserr: 0,
            pci: 0,
        }
    }
}

pub static mut AHCI: AhciState = AhciState::new();

pub unsafe fn ahci_mmio_read32(off: u32, disk_present: bool) -> u32 {
    match off {
        // Generic Host Control (0x00..0x28)
        0x00 => (31 << 8) | (1 << 31) | 0x00, // CAP: S64A=1, 32 command slots, 1 port
        0x04 => AHCI.ghc,
        0x08 => AHCI.is,
        0x0C => if disk_present { AHCI.pi } else { 0 },
        0x10 => 0x0001_0300, // VS: AHCI 1.3
        0x24 => 0,           // CAP2
        // Port 0 Registers (0x100..0x17F)
        0x100 => AHCI.clb as u32,
        0x104 => (AHCI.clb >> 32) as u32,
        0x108 => AHCI.fb as u32,
        0x10C => (AHCI.fb >> 32) as u32,
        0x110 => AHCI.pis,
        0x114 => AHCI.pie,
        0x118 => AHCI.pcmd,
        0x120 => 0x0000_0050, // PxTFD: DRDY | DSC
        0x124 => if disk_present { 0x0000_0101 } else { 0xFFFF_FFFF }, // PxSIG: SATA drive
        0x128 => if disk_present { 0x0000_0123 } else { 0 }, // PxSSTS: DET=3, SPD=2, IPM=1
        0x12C => AHCI.psctl,
        0x130 => AHCI.pserr,
        0x138 => AHCI.pci,
        _ => 0,
    }
}

pub unsafe fn ahci_mmio_write32(
    off: u32,
    val: u32,
    disk: &mut Option<File>,
    disk_sectors: u64,
) {
    match off {
        0x04 => {
            if (val & 1) != 0 {
                AHCI = AhciState::new();
                return;
            }
            AHCI.ghc = val | 0x8000_0000;
        },
        0x08 => AHCI.is &= !val,
        0x100 => AHCI.clb = (AHCI.clb & 0xFFFF_FFFF_0000_0000) | (val as u64),
        0x104 => AHCI.clb = (AHCI.clb & 0xFFFF_FFFF) | ((val as u64) << 32),
        0x108 => AHCI.fb = (AHCI.fb & 0xFFFF_FFFF_0000_0000) | (val as u64),
        0x10C => AHCI.fb = (AHCI.fb & 0xFFFF_FFFF) | ((val as u64) << 32),
        0x110 => AHCI.pis &= !val,
        0x114 => AHCI.pie = val,
        0x118 => {
            let mut pcmd = val & !((1 << 15) | (1 << 14));
            if (val & 1) != 0 {
                pcmd |= 1 << 15; // CR (Command List Running)
            }
            if (val & (1 << 4)) != 0 {
                pcmd |= 1 << 14; // FR (FIS Receive Running)
            }
            AHCI.pcmd = pcmd;
        },
        0x12C => AHCI.psctl = val,
        0x130 => AHCI.pserr &= !val,
        0x138 => {
            AHCI.pci |= val;
            let mem = crate::cpu::memory::mem8;
            if mem.is_null() || AHCI.clb == 0 {
                AHCI.pci = 0;
                return;
            }
            for slot in 0..32u32 {
                if ((AHCI.pci >> slot) & 1) == 0 {
                    continue;
                }
                let hdr_ptr = mem.add((AHCI.clb as usize) + (slot as usize) * 32);
                let flags = core::ptr::read_unaligned(hdr_ptr as *const u16);
                let prdtl = core::ptr::read_unaligned(hdr_ptr.add(2) as *const u16);
                let ctba = core::ptr::read_unaligned(hdr_ptr.add(8) as *const u64);
                if ctba == 0 || prdtl == 0 {
                    continue;
                }
                let cfis = mem.add(ctba as usize);
                let cmd = *cfis.add(2);
                let lba = (*cfis.add(4) as u64)
                    | ((*cfis.add(5) as u64) << 8)
                    | ((*cfis.add(6) as u64) << 16)
                    | ((*cfis.add(8) as u64) << 24)
                    | ((*cfis.add(9) as u64) << 32)
                    | ((*cfis.add(10) as u64) << 40);
                let is_write = (flags & (1 << 6)) != 0;
                let mut total_bytes = 0u32;
                let mut cur_lba = lba;
                for p in 0..prdtl as usize {
                    let prd = mem.add((ctba as usize) + 0x80 + p * 16);
                    let dba = core::ptr::read_unaligned(prd as *const u64);
                    let dbc = (core::ptr::read_unaligned(prd.add(12) as *const u32) & 0x3F_FFFF) + 1;
                    let dst = core::slice::from_raw_parts_mut(mem.add(dba as usize), dbc as usize);
                    if cmd == 0xEC {
                        // IDENTIFY DEVICE
                        dst.fill(0);
                        if dst.len() >= 208 {
                            dst[120..124].copy_from_slice(&(disk_sectors as u32).to_le_bytes());
                            dst[200..208].copy_from_slice(&disk_sectors.to_le_bytes());
                        }
                    }
                    else if let Some(ref mut f) = disk {
                        let _ = f.seek(SeekFrom::Start(cur_lba * 512));
                        if is_write {
                            let _ = f.write_all(dst);
                        }
                        else {
                            let _ = f.read_exact(dst);
                        }
                        cur_lba += (dbc as u64 + 511) / 512;
                    }
                    total_bytes = total_bytes.wrapping_add(dbc);
                }
                core::ptr::write_unaligned(hdr_ptr.add(4) as *mut u32, total_bytes);
                AHCI.pis |= 1; // D2H Register FIS Interrupt
                AHCI.is |= 1;
            }
            AHCI.pci = 0;
        },
        _ => {},
    }
}
