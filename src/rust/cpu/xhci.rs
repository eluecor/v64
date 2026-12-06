#![allow(dead_code)]

/// Foundational USB 3.0 xHCI Host Controller (PCI class `0x0C0330`, MMIO BAR0).
pub struct XhciState {
    pub usbcmd: u32,
    pub usbsts: u32,
    pub pagesize: u32,
    pub dnctrl: u32,
    pub crcr: u64,
    pub dcbaap: u64,
    pub config: u32,
    pub portsc: [u32; 4],
    pub iman: u32,
    pub imod: u32,
    pub erstsz: u32,
    pub erstba: u64,
    pub erdp: u64,
    pub mfindex: u32,
    pub cmd_cycle: u32,
    pub evt_cycle: u32,
    pub evt_idx: u32,
    pub next_slot: u8,
}

impl XhciState {
    pub const fn new() -> Self {
        Self {
            usbcmd: 0,
            usbsts: 1, // HCH (Halted)
            pagesize: 1, // 4KB pages
            dnctrl: 0,
            crcr: 0,
            dcbaap: 0,
            config: 0,
            portsc: [0x2A0; 4], // PP=1, PLS=RxDetect
            iman: 0,
            imod: 0x0FA0,
            erstsz: 0,
            erstba: 0,
            erdp: 0,
            mfindex: 0,
            cmd_cycle: 1,
            evt_cycle: 1,
            evt_idx: 0,
            next_slot: 1,
        }
    }
}

pub static mut XHCI: XhciState = XhciState::new();

pub unsafe fn xhci_mmio_read32(off: u32) -> u32 {
    match off {
        // Capability Registers (0x00..0x1F)
        0x00 => (0x0100 << 16) | 0x20, // HCIVERSION=1.0, CAPLENGTH=0x20
        0x04 => (4 << 24) | (1 << 8) | 32, // MaxPorts=4, MaxIntrs=1, MaxSlots=32
        0x08 => 0x0000_0000,
        0x0C => 0x0000_0000,
        0x10 => 0x0000_0001, // HCCPARAMS1: AC64=1
        0x14 => 0x0000_0200, // DBOFF = 0x200
        0x18 => 0x0000_0100, // RTSOFF = 0x100
        // Operational Registers (0x20..)
        0x20 => XHCI.usbcmd,
        0x24 => XHCI.usbsts,
        0x28 => XHCI.pagesize,
        0x34 => XHCI.dnctrl,
        0x38 => XHCI.crcr as u32,
        0x3C => (XHCI.crcr >> 32) as u32,
        0x50 => XHCI.dcbaap as u32,
        0x54 => (XHCI.dcbaap >> 32) as u32,
        0x58 => XHCI.config,
        // Port Status & Control (4 ports @ 0x420 + i*0x10)
        0x420 | 0x430 | 0x440 | 0x450 => XHCI.portsc[((off - 0x420) >> 4) as usize],
        // Runtime Registers (0x100..)
        0x100 => {
            XHCI.mfindex = XHCI.mfindex.wrapping_add(1) & 0x3FFF;
            XHCI.mfindex
        },
        0x120 => XHCI.iman,
        0x124 => XHCI.imod,
        0x128 => XHCI.erstsz,
        0x130 => XHCI.erstba as u32,
        0x134 => (XHCI.erstba >> 32) as u32,
        0x138 => XHCI.erdp as u32,
        0x13C => (XHCI.erdp >> 32) as u32,
        _ => 0,
    }
}

pub unsafe fn xhci_mmio_write32(off: u32, val: u32) {
    match off {
        0x20 => {
            if (val & 0x02) != 0 {
                // HCRST: Host Controller Reset
                XHCI = XhciState::new();
                return;
            }
            XHCI.usbcmd = val & !0x02;
            if (val & 0x01) != 0 {
                XHCI.usbsts &= !1; // Clear HCH (Running)
            }
            else {
                XHCI.usbsts |= 1; // Set HCH (Halted)
            }
        },
        0x24 => {
            // W1C on EINT/HSE/PCD
            XHCI.usbsts &= !(val & 0x1C);
        },
        0x34 => XHCI.dnctrl = val,
        0x38 => XHCI.crcr = (XHCI.crcr & 0xFFFF_FFFF_0000_0000) | ((val as u64) & !0x3F),
        0x3C => {
            XHCI.crcr = (XHCI.crcr & 0xFFFF_FFFF) | ((val as u64) << 32);
            XHCI.cmd_cycle = 1;
        },
        0x50 => XHCI.dcbaap = (XHCI.dcbaap & 0xFFFF_FFFF_0000_0000) | (val as u64),
        0x54 => XHCI.dcbaap = (XHCI.dcbaap & 0xFFFF_FFFF) | ((val as u64) << 32),
        0x58 => XHCI.config = val & 0x3F,
        0x420 | 0x430 | 0x440 | 0x450 => {
            let p = ((off - 0x420) >> 4) as usize;
            if (val & 0x10) != 0 {
                // Port Reset (PR) completes immediately
                XHCI.portsc[p] = (XHCI.portsc[p] & !0x10) | (1 << 21);
            }
            XHCI.portsc[p] &= !(val & 0x00FE_0000); // W1C change bits
        },
        0x120 => XHCI.iman = val,
        0x124 => XHCI.imod = val,
        0x128 => XHCI.erstsz = val,
        0x130 => XHCI.erstba = (XHCI.erstba & 0xFFFF_FFFF_0000_0000) | (val as u64),
        0x134 => XHCI.erstba = (XHCI.erstba & 0xFFFF_FFFF) | ((val as u64) << 32),
        0x138 => XHCI.erdp = (XHCI.erdp & 0xFFFF_FFFF_0000_0000) | ((val as u64) & !0x8),
        0x13C => XHCI.erdp = (XHCI.erdp & 0xFFFF_FFFF) | ((val as u64) << 32),
        0x200 => {
            // Doorbell 0: Command Ring
            let mem = crate::cpu::memory::mem8;
            if mem.is_null() || XHCI.crcr == 0 || XHCI.erstba == 0 {
                return;
            }
            let erst_base = core::ptr::read_unaligned(mem.add(XHCI.erstba as usize) as *const u64) & !0x3F;
            let erst_size = (core::ptr::read_unaligned(mem.add((XHCI.erstba as usize) + 8) as *const u32) & 0xFFFF).max(1);
            for _ in 0..64 {
                let trb_addr = (XHCI.crcr & !0x3F) as usize;
                let ctrl = core::ptr::read_unaligned(mem.add(trb_addr + 12) as *const u32);
                if (ctrl & 1) != XHCI.cmd_cycle {
                    break;
                }
                let trb_type = (ctrl >> 10) & 0x3F;
                if trb_type == 6 {
                    // Link TRB
                    let next = core::ptr::read_unaligned(mem.add(trb_addr) as *const u64) & !0xF;
                    if (ctrl & (1 << 1)) != 0 {
                        XHCI.cmd_cycle ^= 1;
                    }
                    XHCI.crcr = next;
                    continue;
                }
                let slot_id = if trb_type == 9 {
                    // Enable Slot
                    let s = XHCI.next_slot.min(32);
                    if XHCI.next_slot < 32 {
                        XHCI.next_slot += 1;
                    }
                    s
                }
                else {
                    ((ctrl >> 24) & 0xFF) as u8
                };
                if erst_base != 0 {
                    let evt_ptr = mem.add((erst_base as usize) + (XHCI.evt_idx as usize) * 16);
                    core::ptr::write_unaligned(evt_ptr as *mut u64, trb_addr as u64);
                    core::ptr::write_unaligned(evt_ptr.add(8) as *mut u32, 1 << 24); // Completion Code = 1 (Success)
                    let evt_ctrl = ((slot_id as u32) << 24) | (33 << 10) | XHCI.evt_cycle; // Command Completion Event
                    core::ptr::write_unaligned(evt_ptr.add(12) as *mut u32, evt_ctrl);
                    XHCI.evt_idx += 1;
                    if XHCI.evt_idx >= erst_size {
                        XHCI.evt_idx = 0;
                        XHCI.evt_cycle ^= 1;
                    }
                    XHCI.usbsts |= 1 << 3; // EINT
                    XHCI.iman |= 1; // IP
                }
                XHCI.crcr = (trb_addr as u64) + 16;
            }
        },
        _ => {},
    }
}
