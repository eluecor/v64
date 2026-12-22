#![allow(static_mut_refs)]

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::time::{SystemTime, UNIX_EPOCH};

static mut COM1_LCR: u8 = 0;
static mut COM1_IER: u8 = 0;
static mut COM1_MCR: u8 = 0;
static mut COM1_SCR: u8 = 0;
static mut PCI_ADDR: u32 = 0;
static mut VIRTIO_BLK_IOBASE: u16 = 0xC000;
static mut VIRTIO_BLK_PFN: u32 = 0;
static mut VIRTIO_BLK_STATUS: u8 = 0;
static mut VIRTIO_BLK_QSEL: u16 = 0;
static mut VIRTIO_NET_IOBASE: u16 = 0xC100;
static mut VIRTIO_NET_PFNS: [u32; 2] = [0; 2];
static mut VIRTIO_NET_STATUS: u8 = 0;
static mut VIRTIO_NET_QSEL: u16 = 0;
static mut VIRTIO_NET_SOCK_INIT: bool = false;
static mut VIRTIO_NET_SOCK: Option<std::net::UdpSocket> = None;
static mut VIRTIO_NET_PEER: Option<String> = None;
static mut VIRTIO_NET_SLIRP: Option<crate::cpu::slirp::SlirpNat> = None;
static mut XHCI_MMIO_BASE: u32 = 0xFE00_0000;
static mut HDA_BAR0_BASE: u32 = 0xFE70_0000;
static mut NVME_BAR0_BASE: u32 = 0xFEA0_0000;
static mut AHCI_ABAR_BASE: u32 = 0xFEB0_0000;
static mut BGA_LFB_BASE: u32 = 0xFD00_0000;
static mut BGA_INDEX: u16 = 0;
static mut BGA_REGS: [u16; 16] = [0xB0C5, 1024, 768, 32, 0, 0, 0, 0, 1024, 768, 256, 0, 0, 0, 0, 0];
static mut BGA_VRAM: Vec<u8> = Vec::new();
static mut PCI_CMD_REGS: [u16; 16] = [0x0007; 16];
static mut PCI_MSI_CTRL: [u16; 16] = [0x0080; 16];
static mut PCI_MSI_ADDR: [u32; 16] = [0; 16];
static mut PCI_MSI_ADDR_HI: [u32; 16] = [0; 16];
static mut PCI_MSI_DATA: [u16; 16] = [0; 16];
static mut ACPI_PM1_STS: u16 = 0;
static mut ACPI_PM1_EN: u16 = 0;
static mut ACPI_PM1_CNT: u16 = 1;
static mut IDE_FEATURES: u8 = 0;
static mut IDE_SECCNT: u8 = 0;
static mut IDE_SECS_REM: u16 = 0;
static mut IDE_LBA: [u8; 6] = [0; 6];
static mut IDE_CMD: u8 = 0;
static mut IDE_BUF: [u8; 512] = [0; 512];
static mut IDE_BUF_IDX: usize = 512;
static mut IDE_CUR_LBA: u64 = 0;
static mut IDE_WRITING: bool = false;
static mut DISK_FILE: Option<File> = None;
static mut DISK_SECTORS: u64 = 0;
static mut UEFI_PFLASH: Vec<u8> = Vec::new();
static mut UEFI_PFLASH_BASE: u32 = 0xFFFF_FFFF;

/// Estado del JIT (lo usa tambien el interprete), sin compilar: los bloques son modulos WebAssembly y
/// este binario no lleva un motor que los ejecute
pub unsafe fn init() {
    crate::jit::rust_init();
    crate::jit::set_jit_config(0, 1);
}

pub unsafe fn attach_uefi_pflash(data: Vec<u8>) {
    let len = data.len() as u64;
    UEFI_PFLASH_BASE = (0x1_0000_0000u64.saturating_sub(len)) as u32;
    UEFI_PFLASH = data;
}

pub unsafe fn attach_disk_image(path: &str) -> std::io::Result<()> {
    let f = File::options().read(true).write(true).open(path)?;
    let len = f.metadata()?.len();
    DISK_SECTORS = len / 512;
    DISK_FILE = Some(f);
    Ok(())
}

pub unsafe fn service_virtio_blk_native() {
    if VIRTIO_BLK_PFN == 0 {
        return;
    }
    let qsize: u16 = 128;
    let desc_addr = VIRTIO_BLK_PFN << 12;
    let avail_addr = desc_addr + (qsize as u32) * 16;
    let used_addr = (avail_addr + 6 + (qsize as u32) * 2 + 4095) & !4095;
    let mut head = 0u16;
    if crate::cpu::virtio_blk::virtio_blk_pop_avail(qsize, avail_addr, &mut head) == 0 {
        return;
    }
    let mut desc = crate::cpu::virtio_blk::VringDesc {
        addr: 0,
        len: 0,
        flags: 0,
        next: 0,
    };
    crate::cpu::virtio_blk::virtio_blk_read_desc(qsize, desc_addr, head, &mut desc);
    let mem = crate::cpu::memory::mem8;
    let hdr_ptr = mem.add(desc.addr as usize);
    let req_type = std::ptr::read_unaligned(hdr_ptr as *const u32);
    let sector = std::ptr::read_unaligned(hdr_ptr.add(8) as *const u64);
    let mut status: u8 = 0;
    let mut written = 1u32;
    let mut cur = desc.next;
    let mut has_data = (desc.flags & 1) != 0;
    while has_data {
        crate::cpu::virtio_blk::virtio_blk_read_desc(qsize, desc_addr, cur, &mut desc);
        let next_has = (desc.flags & 1) != 0;
        if !next_has {
            *mem.add(desc.addr as usize) = status;
            break;
        }
        if let Some(ref mut f) = DISK_FILE {
            let _ = f.seek(SeekFrom::Start(sector * 512));
            let slice = std::slice::from_raw_parts_mut(mem.add(desc.addr as usize), desc.len as usize);
            if req_type == 0 {
                if f.read_exact(slice).is_err() { status = 1; }
                written += desc.len;
            }
            else if req_type == 1 {
                if f.write_all(slice).is_err() { status = 1; }
            }
        }
        else {
            status = 1;
        }
        cur = desc.next;
        has_data = next_has;
    }
    crate::cpu::virtio_blk::virtio_blk_push_used(qsize, used_addr, head, written);
    raise_pci_irq(0x20, 11);
}

unsafe fn raise_pci_irq(dev_fn: u32, irq: u8) {
    let dev = (dev_fn >> 3) as usize;
    if dev < 16 && (PCI_MSI_CTRL[dev] & 1) != 0 && (PCI_MSI_ADDR[dev] & 0xFFF0_0000) == 0xFEE0_0000 {
        crate::cpu::apic::apic_deliver_msi(PCI_MSI_ADDR[dev], PCI_MSI_DATA[dev] as u32);
        return;
    }
    crate::cpu::pic::set_irq(irq);
    crate::cpu::ioapic::set_irq(irq);
    poll_virtio_net_rx_native();
    crate::cpu::cpu::handle_irqs_not_in_jit();
}
static mut RAND_STATE: u64 = 0x9E37_79B9_7F4A_7C15;
static mut PORT92_A20: u8 = 0x02;
static mut PORT61_CTRL: u8 = 0x00;
static mut PIC_MASTER_MASK: u8 = 0xFF;
static mut PIC_SLAVE_MASK: u8 = 0xFF;
static mut CMOS_ADDR: u8 = 0;
static mut CMOS_REGS: [u8; 128] = [0; 128];
static mut PIT_RELOAD: [u16; 3] = [0; 3];
static mut PIT_LATCH_HALF: [u8; 3] = [0; 3];
static mut LAST_PIT_TICK_MS: f64 = 0.0;

#[no_mangle]
pub extern "C" fn microtick() -> f64 {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    d.as_secs_f64() * 1000.0
}

#[no_mangle]
pub unsafe extern "C" fn run_hardware_timers(acpi_enabled: bool, t: f64) -> f64 {
    let mut next_ms = 10.0;
    if acpi_enabled {
        let apic_next = crate::cpu::apic::timer_tick(t);
        if apic_next < next_ms {
            next_ms = apic_next;
        }
    }
    let period_ms = if PIT_RELOAD[0] == 0 {
        54.925
    }
    else {
        (PIT_RELOAD[0] as f64) / 1193.182
    };
    if t - LAST_PIT_TICK_MS >= period_ms {
        LAST_PIT_TICK_MS = t;
        if (PIC_MASTER_MASK & 1) == 0 {
            crate::cpu::pic::set_irq(0);
        }
    }
    poll_virtio_net_rx_native();
    crate::cpu::cpu::handle_irqs_not_in_jit();
    next_ms.max(0.5)
}

#[no_mangle]
pub extern "C" fn cpu_exception_hook(_interrupt: i32) -> bool {
    false
}

#[no_mangle]
pub extern "C" fn cpu_event_halt() {}

#[no_mangle]
pub extern "C" fn stop_idling() {}

#[no_mangle]
pub unsafe extern "C" fn get_rand_int() -> i32 {
    RAND_STATE ^= RAND_STATE >> 12;
    RAND_STATE ^= RAND_STATE << 25;
    RAND_STATE ^= RAND_STATE >> 27;
    RAND_STATE.wrapping_mul(0x2545_F491_4F6C_DD1D) as i32
}

unsafe fn bga_vram_slice() -> &'static mut [u8] {
    if BGA_VRAM.is_empty() {
        BGA_VRAM.resize(16 * 1024 * 1024, 0);
    }
    &mut BGA_VRAM
}

unsafe fn ensure_virtio_net_socket() {
    if VIRTIO_NET_SOCK_INIT {
        return;
    }
    VIRTIO_NET_SOCK_INIT = true;
    if let Ok(spec) = std::env::var("V64_NET_UDP") {
        if let Some((local, peer)) = spec.split_once('|') {
            if let Ok(sock) = std::net::UdpSocket::bind(local) {
                let _ = sock.set_nonblocking(true);
                VIRTIO_NET_SOCK = Some(sock);
                VIRTIO_NET_PEER = Some(peer.to_string());
                return;
            }
        }
    }
    if std::env::var("V64_NET_SLIRP").map(|v| v != "0").unwrap_or(true) {
        VIRTIO_NET_SLIRP = Some(crate::cpu::slirp::SlirpNat::new());
    }
}

pub unsafe fn service_virtio_net_tx_native() {
    let tx_pfn = VIRTIO_NET_PFNS[1];
    if tx_pfn == 0 {
        return;
    }
    ensure_virtio_net_socket();
    let mem = crate::cpu::memory::mem8;
    let qsize: u16 = 128;
    let desc_addr = tx_pfn << 12;
    let avail_addr = desc_addr + (qsize as u32) * 16;
    let used_addr = (avail_addr + 6 + (qsize as u32) * 2 + 4095) & !4095;
    let mut head = 0u16;
    let mut sent_any = false;
    while crate::cpu::virtio_blk::virtio_blk_pop_avail(qsize, avail_addr, &mut head) != 0 {
        if !mem.is_null() {
            let mut desc = crate::cpu::virtio_blk::VringDesc { addr: 0, len: 0, flags: 0, next: 0 };
            let mut frame = Vec::new();
            let mut cur = head;
            let mut skip_hdr = 10usize;
            loop {
                crate::cpu::virtio_blk::virtio_blk_read_desc(qsize, desc_addr, cur, &mut desc);
                let slice = std::slice::from_raw_parts(mem.add(desc.addr as usize), desc.len as usize);
                if skip_hdr >= slice.len() {
                    skip_hdr -= slice.len();
                }
                else {
                    frame.extend_from_slice(&slice[skip_hdr..]);
                    skip_hdr = 0;
                }
                if (desc.flags & 1) == 0 { break; }
                cur = desc.next;
            }
            if !frame.is_empty() {
                if let (Some(ref sock), Some(ref peer)) = (&VIRTIO_NET_SOCK, &VIRTIO_NET_PEER) {
                    let _ = sock.send_to(&frame, peer);
                }
                else if let Some(ref mut slirp) = VIRTIO_NET_SLIRP {
                    slirp.tx_frame(&frame);
                }
            }
        }
        crate::cpu::virtio_blk::virtio_blk_push_used(qsize, used_addr, head, 0);
        sent_any = true;
    }
    if sent_any {
        raise_pci_irq(0x28, 10);
    }
}

pub unsafe fn poll_virtio_net_rx_native() {
    let rx_pfn = VIRTIO_NET_PFNS[0];
    if rx_pfn == 0 {
        return;
    }
    ensure_virtio_net_socket();
    let mem = crate::cpu::memory::mem8;
    if mem.is_null() {
        return;
    }
    let qsize: u16 = 128;
    let desc_addr = rx_pfn << 12;
    let avail_addr = desc_addr + (qsize as u32) * 16;
    let used_addr = (avail_addr + 6 + (qsize as u32) * 2 + 4095) & !4095;
    let mut got_any = false;
    let mut push_rx_frame = |frame: &[u8]| {
        let mut head = 0u16;
        if crate::cpu::virtio_blk::virtio_blk_pop_avail(qsize, avail_addr, &mut head) == 0 {
            return false;
        }
        let mut desc = crate::cpu::virtio_blk::VringDesc { addr: 0, len: 0, flags: 0, next: 0 };
        crate::cpu::virtio_blk::virtio_blk_read_desc(qsize, desc_addr, head, &mut desc);
        let max_len = (desc.len as usize).saturating_sub(10);
        let copy_len = frame.len().min(max_len);
        let dst = mem.add(desc.addr as usize);
        std::ptr::write_bytes(dst, 0, 10.min(desc.len as usize));
        std::ptr::copy_nonoverlapping(frame.as_ptr(), dst.add(10), copy_len);
        crate::cpu::virtio_blk::virtio_blk_push_used(qsize, used_addr, head, (10 + copy_len) as u32);
        got_any = true;
        true
    };
    if let Some(ref sock) = VIRTIO_NET_SOCK {
        let mut buf = [0u8; 2048];
        while let Ok((n, _)) = sock.recv_from(&mut buf) {
            if !push_rx_frame(&buf[..n]) { break; }
        }
    }
    else if let Some(ref mut slirp) = VIRTIO_NET_SLIRP {
        for pkt in slirp.poll_rx() {
            if !push_rx_frame(&pkt) { break; }
        }
    }
    if got_any {
        raise_pci_irq(0x28, 10);
    }
}

unsafe fn pci_read32(bus: u32, dev_fn: u32, reg: u8) -> u32 {
    if bus != 0 {
        return 0xFFFF_FFFF;
    }
    let dev = (dev_fn >> 3) as usize;
    if reg == 0x04 && dev < 16 {
        let cap_bit = if (0x20..=0x48).contains(&dev_fn) { 1u32 << 20 } else { 0 };
        return (PCI_CMD_REGS[dev] as u32) | cap_bit;
    }
    if dev < 16 && (0x20..=0x48).contains(&dev_fn) {
        match reg {
            0x34 => return 0x40,
            0x40 => return ((PCI_MSI_CTRL[dev] as u32) << 16) | 0x0005,
            0x44 => return PCI_MSI_ADDR[dev],
            0x48 => return PCI_MSI_ADDR_HI[dev],
            0x4C => return PCI_MSI_DATA[dev] as u32,
            _ => {},
        }
    }
    match dev_fn {
        0 => match reg {
            0x00 => 0x29C0_8086, // Q35 PCIe Host Bridge
            0x08 => 0x0600_0002,
            _ => 0,
        },
        0x10 => match reg {
            // 00:02.0 Bochs VGA / BGA GPU
            0x00 => 0x1111_1234,
            0x08 => 0x0300_0002,
            0x10 => BGA_LFB_BASE,
            0x3C => 0x010A,
            _ => 0,
        },
        0x20 if DISK_FILE.is_some() => match reg {
            // 00:04.0 VirtIO-Blk
            0x00 => 0x1001_1AF4,
            0x08 => 0x0180_0000,
            0x10 => (VIRTIO_BLK_IOBASE as u32) | 1,
            0x2C => 0x0002_1AF4,
            0x34 => 0x40,
            0x3C => 0x010B,
            0x40 => 0x0080_0005, // MSI 64-bit capability
            _ => 0,
        },
        0x28 => match reg {
            // 00:05.0 VirtIO-Net
            0x00 => 0x1000_1AF4,
            0x08 => 0x0200_0000,
            0x10 => (VIRTIO_NET_IOBASE as u32) | 1,
            0x2C => 0x0001_1AF4,
            0x34 => 0x40,
            0x3C => 0x010A,
            0x40 => 0x0080_0005,
            _ => 0,
        },
        0x30 => match reg {
            // 00:06.0 USB 3.0 xHCI
            0x00 => 0x000D_1B36,
            0x08 => 0x0C03_3001,
            0x10 => XHCI_MMIO_BASE,
            0x34 => 0x40,
            0x3C => 0x010B,
            0x40 => 0x0080_0005,
            _ => 0,
        },
        0x38 if DISK_FILE.is_some() => match reg {
            // 00:07.0 ICH9 AHCI SATA
            0x00 => 0x2922_8086,
            0x08 => 0x0106_0102,
            0x24 => AHCI_ABAR_BASE,
            0x34 => 0x40,
            0x3C => 0x010B,
            0x40 => 0x0080_0005,
            _ => 0,
        },
        0x40 if DISK_FILE.is_some() => match reg {
            // 00:08.0 NVMe 1.4 Controller
            0x00 => 0x0010_1B36,
            0x08 => 0x0108_0200,
            0x10 => NVME_BAR0_BASE,
            0x34 => 0x40,
            0x3C => 0x010B,
            0x40 => 0x0080_0005,
            _ => 0,
        },
        0x48 => match reg {
            // 00:09.0 Intel ICH6 HD Audio
            0x00 => 0x2668_8086,
            0x08 => 0x0403_0001,
            0x10 => HDA_BAR0_BASE | 0x04,
            0x34 => 0x40,
            0x3C => 0x010B,
            0x40 => 0x0080_0005,
            _ => 0,
        },
        _ => 0xFFFF_FFFF,
    }
}

unsafe fn pci_write32(bus: u32, dev_fn: u32, reg: u8, val: u32) {
    if bus != 0 {
        return;
    }
    let dev = (dev_fn >> 3) as usize;
    if reg == 0x04 && dev < 16 {
        PCI_CMD_REGS[dev] = val as u16;
        return;
    }
    if dev < 16 && (0x20..=0x48).contains(&dev_fn) {
        match reg {
            0x40 => {
                PCI_MSI_CTRL[dev] = (PCI_MSI_CTRL[dev] & !1) | (((val >> 16) as u16) & 1);
                return;
            },
            0x44 => { PCI_MSI_ADDR[dev] = val; return; },
            0x48 => { PCI_MSI_ADDR_HI[dev] = val; return; },
            0x4C => { PCI_MSI_DATA[dev] = val as u16; return; },
            _ => {},
        }
    }
    if reg == 0x10 {
        match dev_fn {
            0x10 => BGA_LFB_BASE = val & !0xFFF,
            0x20 => VIRTIO_BLK_IOBASE = ((val as u16) & !0x3F).max(0x1000),
            0x28 => VIRTIO_NET_IOBASE = ((val as u16) & !0x3F).max(0x1000),
            0x30 => XHCI_MMIO_BASE = val & !0xFFF,
            0x40 => NVME_BAR0_BASE = val & !0xFFF,
            0x48 => HDA_BAR0_BASE = val & !0x3FFF,
            _ => {},
        }
    }
    else if reg == 0x24 && dev_fn == 0x38 {
        AHCI_ABAR_BASE = val & !0xFFF;
    }
}

#[no_mangle]
pub unsafe extern "C" fn io_port_read8(port: i32) -> i32 {
    if DISK_FILE.is_some() && port >= VIRTIO_BLK_IOBASE as i32 && port < (VIRTIO_BLK_IOBASE as i32 + 0x20) {
        let off = port - VIRTIO_BLK_IOBASE as i32;
        return match off {
            0x0C => 128,
            0x0E => (VIRTIO_BLK_QSEL & 0xFF) as i32,
            0x12 => VIRTIO_BLK_STATUS as i32,
            0x13 => 0,
            0x14..=0x1B => ((DISK_SECTORS >> (((off - 0x14) * 8) as u32)) & 0xFF) as i32,
            _ => 0,
        };
    }
    if port >= VIRTIO_NET_IOBASE as i32 && port < (VIRTIO_NET_IOBASE as i32 + 0x20) {
        let off = port - VIRTIO_NET_IOBASE as i32;
        return match off {
            0x0C => 128,
            0x12 => VIRTIO_NET_STATUS as i32,
            0x14..=0x19 => [0x52, 0x54, 0x00, 0x12, 0x34, 0x56][(off - 0x14) as usize] as i32,
            _ => 0,
        };
    }
    match port {
        0x1F0..=0x1F7 if DISK_FILE.is_some() => match port {
            0x1F0 => {
                if IDE_BUF_IDX < 512 {
                    let b = IDE_BUF[IDE_BUF_IDX];
                    IDE_BUF_IDX += 1;
                    b as i32
                }
                else {
                    0
                }
            },
            0x1F2 => IDE_SECCNT as i32,
            0x1F3..=0x1F6 => IDE_LBA[(port - 0x1F3) as usize] as i32,
            0x1F7 => if IDE_BUF_IDX < 512 { 0x58 } else { 0x50 }, // DRDY | DSC | DRQ
            _ => 0,
        },
        0x3F6 => 0x50,
        0xB000 => (ACPI_PM1_STS & 0xFF) as i32,
        0xB001 => (ACPI_PM1_STS >> 8) as i32,
        0xB002 => (ACPI_PM1_EN & 0xFF) as i32,
        0xB003 => (ACPI_PM1_EN >> 8) as i32,
        0xB004 => (ACPI_PM1_CNT & 0xFF) as i32,
        0xB005 => (ACPI_PM1_CNT >> 8) as i32,
        0xB008..=0xB00B => {
            let t = ((microtick() * 3579.545) as u32) & 0xFFFFFF;
            ((t >> (((port - 0xB008) * 8) as u32)) & 0xFF) as i32
        },
        0x20 => 0x00,
        0x21 => PIC_MASTER_MASK as i32,
        0xA0 => 0x00,
        0xA1 => PIC_SLAVE_MASK as i32,
        0x40..=0x42 => {
            let ch = (port - 0x40) as usize;
            let ticks = (microtick() * 1193.182) as u32;
            let val = if PIT_RELOAD[ch] == 0 {
                (0x10000 - (ticks & 0xFFFF)) as u16
            }
            else {
                (PIT_RELOAD[ch] as u32 - (ticks % PIT_RELOAD[ch] as u32)) as u16
            };
            PIT_LATCH_HALF[ch] ^= 1;
            if PIT_LATCH_HALF[ch] == 1 { (val & 0xFF) as i32 } else { (val >> 8) as i32 }
        },
        0x60 => 0x00,
        0x64 => 0x1C,
        0x61 => {
            PORT61_CTRL ^= 0x10;
            PORT61_CTRL as i32
        },
        0x70 => CMOS_ADDR as i32,
        0x71 => {
            let idx = (CMOS_ADDR & 0x7F) as usize;
            match idx {
                0x0A => 0x26, // RTC UIP=0
                0x0B => 0x02, // 24-hour mode
                0x0C | 0x0D => 0x80,
                _ => CMOS_REGS[idx] as i32,
            }
        },
        0x92 => PORT92_A20 as i32,
        0x402 => 0xE9, // SeaBIOS escribe ahi sus mensajes si lee este valor
        0x3F8..=0x3FF => match port - 0x3F8 {
            2 => 0x01, // IIR: no interrupt pending
            3 => COM1_LCR as i32,
            4 => COM1_MCR as i32,
            5 => 0x60, // LSR: THR empty + transmitter empty
            6 => 0xB0, // MSR: DCD + DSR + CTS
            7 => COM1_SCR as i32,
            _ => 0,
        },
        0xCF8..=0xCFB => ((PCI_ADDR >> (((port - 0xCF8) * 8) as u32)) & 0xFF) as i32,
        0xCFC..=0xCFF => {
            let bus = (PCI_ADDR >> 16) & 0xFF;
            let dev_fn = (PCI_ADDR >> 8) & 0xFF;
            let reg = (PCI_ADDR & 0xFC) as u8;
            let val32 = pci_read32(bus, dev_fn, reg);
            ((val32 >> (((port - 0xCFC) * 8) as u32)) & 0xFF) as i32
        },
        _ => 0xFF,
    }
}

#[no_mangle]
pub unsafe extern "C" fn io_port_read16(port: i32) -> i32 {
    if port == 0x1CF {
        return BGA_REGS[(BGA_INDEX as usize).min(15)] as i32;
    }
    if port == 0x1F0 && DISK_FILE.is_some() && IDE_BUF_IDX + 1 < 512 {
        let lo = IDE_BUF[IDE_BUF_IDX] as i32;
        let hi = IDE_BUF[IDE_BUF_IDX + 1] as i32;
        IDE_BUF_IDX += 2;
        if IDE_BUF_IDX >= 512 && IDE_SECS_REM > 1 {
            IDE_SECS_REM -= 1;
            IDE_CUR_LBA += 1;
            if let Some(ref mut f) = DISK_FILE {
                let _ = f.seek(SeekFrom::Start(IDE_CUR_LBA * 512));
                let _ = f.read_exact(&mut IDE_BUF);
                IDE_BUF_IDX = 0;
            }
        }
        return lo | (hi << 8);
    }
    (io_port_read8(port) & 0xFF) | ((io_port_read8(port + 1) & 0xFF) << 8)
}

#[no_mangle]
pub unsafe extern "C" fn io_port_read32(port: i32) -> i32 {
    if port == 0xCF8 {
        return PCI_ADDR as i32;
    }
    if port == 0xCFC {
        let bus = (PCI_ADDR >> 16) & 0xFF;
        let dev_fn = (PCI_ADDR >> 8) & 0xFF;
        let reg = (PCI_ADDR & 0xFC) as u8;
        return pci_read32(bus, dev_fn, reg) as i32;
    }
    if port == 0xB008 {
        return (((microtick() * 3579.545) as u32) & 0xFFFFFF) as i32;
    }
    (io_port_read16(port) & 0xFFFF) | ((io_port_read16(port + 2) & 0xFFFF) << 16)
}

#[no_mangle]
pub unsafe extern "C" fn io_port_write8(port: i32, value: i32) {
    let v = (value & 0xFF) as u8;
    match port {
        0x21 => PIC_MASTER_MASK = v,
        0xA1 => PIC_SLAVE_MASK = v,
        0x40..=0x42 => {
            let ch = (port - 0x40) as usize;
            PIT_LATCH_HALF[ch] ^= 1;
            if PIT_LATCH_HALF[ch] == 1 {
                PIT_RELOAD[ch] = (PIT_RELOAD[ch] & 0xFF00) | (v as u16);
            }
            else {
                PIT_RELOAD[ch] = (PIT_RELOAD[ch] & 0x00FF) | ((v as u16) << 8);
            }
        },
        0x61 => PORT61_CTRL = (PORT61_CTRL & 0xF0) | (v & 0x0F),
        0x70 => CMOS_ADDR = v,
        0x71 => CMOS_REGS[(CMOS_ADDR & 0x7F) as usize] = v,
        0x92 => PORT92_A20 = v,
        0xB000 => ACPI_PM1_STS &= !(v as u16),
        0xB001 => ACPI_PM1_STS &= !((v as u16) << 8),
        0xB002 => ACPI_PM1_EN = (ACPI_PM1_EN & 0xFF00) | (v as u16),
        0xB003 => ACPI_PM1_EN = (ACPI_PM1_EN & 0x00FF) | ((v as u16) << 8),
        0xB004 => ACPI_PM1_CNT = (ACPI_PM1_CNT & 0xFF00) | (v as u16),
        0xB005 => ACPI_PM1_CNT = (ACPI_PM1_CNT & 0x00FF) | ((v as u16) << 8),
        0x1F1..=0x1F7 if DISK_FILE.is_some() => match port {
            0x1F1 => IDE_FEATURES = v,
            0x1F2 => IDE_SECCNT = v,
            0x1F3..=0x1F5 => {
                let idx = (port - 0x1F3) as usize;
                IDE_LBA[idx + 3] = IDE_LBA[idx];
                IDE_LBA[idx] = v;
            },
            0x1F6 => IDE_LBA[3] = v,
            0x1F7 => {
                IDE_CMD = v;
                let lba28 = (IDE_LBA[0] as u64)
                    | ((IDE_LBA[1] as u64) << 8)
                    | ((IDE_LBA[2] as u64) << 16)
                    | (((IDE_LBA[3] & 0x0F) as u64) << 24);
                let lba48 = (IDE_LBA[0] as u64)
                    | ((IDE_LBA[1] as u64) << 8)
                    | ((IDE_LBA[2] as u64) << 16)
                    | ((IDE_LBA[3] as u64) << 24)
                    | ((IDE_LBA[4] as u64) << 32)
                    | ((IDE_LBA[5] as u64) << 40);
                let secs = if IDE_SECCNT == 0 { 256 } else { IDE_SECCNT as u16 };
                match v {
                    0xEC => {
                        IDE_BUF = [0; 512];
                        IDE_BUF[120..124].copy_from_slice(&(DISK_SECTORS as u32).to_le_bytes());
                        IDE_BUF[200..208].copy_from_slice(&DISK_SECTORS.to_le_bytes());
                        IDE_BUF_IDX = 0;
                        IDE_SECS_REM = 1;
                        IDE_WRITING = false;
                    },
                    0x20 | 0x24 => {
                        IDE_CUR_LBA = if v == 0x24 { lba48 } else { lba28 };
                        if let Some(ref mut f) = DISK_FILE {
                            let _ = f.seek(SeekFrom::Start(IDE_CUR_LBA * 512));
                            let _ = f.read_exact(&mut IDE_BUF);
                            IDE_BUF_IDX = 0;
                            IDE_SECS_REM = secs;
                            IDE_WRITING = false;
                        }
                    },
                    0x30 | 0x34 => {
                        IDE_CUR_LBA = if v == 0x34 { lba48 } else { lba28 };
                        IDE_BUF_IDX = 0;
                        IDE_SECS_REM = secs;
                        IDE_WRITING = true;
                    },
                    _ => {},
                }
            },
            _ => {},
        },
        0x3F8 => {
            if (COM1_LCR & 0x80) == 0 {
                let mut out = std::io::stdout();
                let _ = out.write_all(&[v]);
                let _ = out.flush();
            }
        },
        0x3F9 => COM1_IER = v,
        0x3FB => COM1_LCR = v,
        0x3FC => COM1_MCR = v,
        0x3FF => COM1_SCR = v,
        0xE9 | 0x402 => {
            // Bochs/QEMU debugcon port
            let mut out = std::io::stdout();
            let _ = out.write_all(&[v]);
            let _ = out.flush();
        },
        _ => {},
    }
}

#[no_mangle]
pub unsafe extern "C" fn io_port_write16(port: i32, value: i32) {
    if port == 0x1CE {
        BGA_INDEX = value as u16;
        return;
    }
    if port == 0x1CF {
        BGA_REGS[(BGA_INDEX as usize).min(15)] = value as u16;
        return;
    }
    if port == 0x1F0 && DISK_FILE.is_some() && IDE_WRITING && IDE_BUF_IDX + 1 < 512 {
        IDE_BUF[IDE_BUF_IDX] = (value & 0xFF) as u8;
        IDE_BUF[IDE_BUF_IDX + 1] = ((value >> 8) & 0xFF) as u8;
        IDE_BUF_IDX += 2;
        if IDE_BUF_IDX >= 512 {
            if let Some(ref mut f) = DISK_FILE {
                let _ = f.seek(SeekFrom::Start(IDE_CUR_LBA * 512));
                let _ = f.write_all(&IDE_BUF);
            }
            if IDE_SECS_REM > 1 {
                IDE_SECS_REM -= 1;
                IDE_CUR_LBA += 1;
                IDE_BUF_IDX = 0;
            }
            else {
                IDE_WRITING = false;
            }
        }
        return;
    }
    if DISK_FILE.is_some() && port == VIRTIO_BLK_IOBASE as i32 + 0x0E {
        VIRTIO_BLK_QSEL = value as u16;
        return;
    }
    if port == VIRTIO_NET_IOBASE as i32 + 0x0E {
        VIRTIO_NET_QSEL = value as u16;
        return;
    }
    io_port_write8(port, value & 0xFF);
    io_port_write8(port + 1, (value >> 8) & 0xFF);
}

#[no_mangle]
pub unsafe extern "C" fn io_port_write32(port: i32, value: i32) {
    if port == 0xCF8 {
        PCI_ADDR = value as u32;
        return;
    }
    if port == 0xCFC {
        let bus = (PCI_ADDR >> 16) & 0xFF;
        let dev_fn = (PCI_ADDR >> 8) & 0xFF;
        let reg = (PCI_ADDR & 0xFC) as u8;
        pci_write32(bus, dev_fn, reg, value as u32);
        return;
    }
    if DISK_FILE.is_some() && port >= VIRTIO_BLK_IOBASE as i32 && port < (VIRTIO_BLK_IOBASE as i32 + 0x20) {
        let off = port - VIRTIO_BLK_IOBASE as i32;
        if off == 0x08 {
            VIRTIO_BLK_PFN = value as u32;
        }
        else if off == 0x10 {
            service_virtio_blk_native();
        }
        else if off == 0x12 {
            VIRTIO_BLK_STATUS = value as u8;
        }
        return;
    }
    if port >= VIRTIO_NET_IOBASE as i32 && port < (VIRTIO_NET_IOBASE as i32 + 0x20) {
        let off = port - VIRTIO_NET_IOBASE as i32;
        if off == 0x08 {
            VIRTIO_NET_PFNS[(VIRTIO_NET_QSEL as usize).min(1)] = value as u32;
        }
        else if off == 0x10 {
            service_virtio_net_tx_native();
        }
        else if off == 0x12 {
            VIRTIO_NET_STATUS = value as u8;
        }
        return;
    }
    io_port_write16(port, value & 0xFFFF);
    io_port_write16(port + 2, (value >> 16) & 0xFFFF);
}

#[no_mangle]
pub unsafe extern "C" fn mmap_read8(addr: u32) -> i32 {
    if (0xE000_0000..0xF000_0000).contains(&addr) {
        let rel = addr - 0xE000_0000;
        let bus = (rel >> 20) & 0xFF;
        let dev_fn = (rel >> 12) & 0xFF;
        let reg = (rel & 0xFFC) as u8;
        let v = pci_read32(bus, dev_fn, reg & !3);
        return ((v >> ((reg & 3) * 8)) & 0xFF) as i32;
    }
    if addr >= BGA_LFB_BASE && addr < BGA_LFB_BASE.saturating_add(16 * 1024 * 1024) {
        let off = (addr - BGA_LFB_BASE) as usize;
        return bga_vram_slice()[off] as i32;
    }
    if addr >= XHCI_MMIO_BASE && addr < XHCI_MMIO_BASE + 0x1000 {
        let off = addr - XHCI_MMIO_BASE;
        let v = crate::cpu::xhci::xhci_mmio_read32(off & !3);
        return ((v >> ((off & 3) * 8)) & 0xFF) as i32;
    }
    if addr >= AHCI_ABAR_BASE && addr < AHCI_ABAR_BASE + 0x1000 {
        let off = addr - AHCI_ABAR_BASE;
        let v = crate::cpu::ahci::ahci_mmio_read32(off & !3, DISK_FILE.is_some());
        return ((v >> ((off & 3) * 8)) & 0xFF) as i32;
    }
    if addr >= NVME_BAR0_BASE && addr < NVME_BAR0_BASE + 0x2000 {
        let off = addr - NVME_BAR0_BASE;
        let v = crate::cpu::nvme::nvme_mmio_read32(off & !3);
        return ((v >> ((off & 3) * 8)) & 0xFF) as i32;
    }
    if addr >= HDA_BAR0_BASE && addr < HDA_BAR0_BASE + 0x4000 {
        let off = addr - HDA_BAR0_BASE;
        let v = crate::cpu::hda::hda_mmio_read32(off & !3);
        return ((v >> ((off & 3) * 8)) & 0xFF) as i32;
    }
    if !UEFI_PFLASH.is_empty() && addr >= UEFI_PFLASH_BASE {
        let off = (addr - UEFI_PFLASH_BASE) as usize;
        if off < UEFI_PFLASH.len() {
            return UEFI_PFLASH[off] as i32;
        }
    }
    -1
}

#[no_mangle]
pub unsafe extern "C" fn mmap_read32(addr: u32) -> i32 {
    if (0xE000_0000..0xF000_0000).contains(&addr) {
        let rel = addr - 0xE000_0000;
        let bus = (rel >> 20) & 0xFF;
        let dev_fn = (rel >> 12) & 0xFF;
        let reg = (rel & 0xFFC) as u8;
        return pci_read32(bus, dev_fn, reg & !3) as i32;
    }
    if addr >= BGA_LFB_BASE && addr + 4 <= BGA_LFB_BASE.saturating_add(16 * 1024 * 1024) {
        let off = (addr - BGA_LFB_BASE) as usize;
        return core::ptr::read_unaligned(bga_vram_slice().as_ptr().add(off) as *const i32);
    }
    if addr >= XHCI_MMIO_BASE && addr < XHCI_MMIO_BASE + 0x1000 {
        return crate::cpu::xhci::xhci_mmio_read32(addr - XHCI_MMIO_BASE) as i32;
    }
    if addr >= AHCI_ABAR_BASE && addr < AHCI_ABAR_BASE + 0x1000 {
        return crate::cpu::ahci::ahci_mmio_read32(addr - AHCI_ABAR_BASE, DISK_FILE.is_some()) as i32;
    }
    if addr >= NVME_BAR0_BASE && addr < NVME_BAR0_BASE + 0x2000 {
        return crate::cpu::nvme::nvme_mmio_read32(addr - NVME_BAR0_BASE) as i32;
    }
    if addr >= HDA_BAR0_BASE && addr < HDA_BAR0_BASE + 0x4000 {
        return crate::cpu::hda::hda_mmio_read32(addr - HDA_BAR0_BASE) as i32;
    }
    if !UEFI_PFLASH.is_empty() && addr >= UEFI_PFLASH_BASE {
        let off = (addr - UEFI_PFLASH_BASE) as usize;
        if off + 4 <= UEFI_PFLASH.len() {
            return core::ptr::read_unaligned(UEFI_PFLASH.as_ptr().add(off) as *const i32);
        }
    }
    -1
}

#[no_mangle]
pub unsafe extern "C" fn mmap_write8(addr: u32, value: i32) {
    if !UEFI_PFLASH.is_empty() && addr >= UEFI_PFLASH_BASE {
        let off = (addr - UEFI_PFLASH_BASE) as usize;
        if off < UEFI_PFLASH.len() {
            UEFI_PFLASH[off] = value as u8;
            return;
        }
    }
    if addr >= BGA_LFB_BASE && addr < BGA_LFB_BASE.saturating_add(16 * 1024 * 1024) {
        bga_vram_slice()[(addr - BGA_LFB_BASE) as usize] = value as u8;
    }
}

#[no_mangle]
pub unsafe extern "C" fn mmap_write16(addr: u32, value: i32) {
    if addr >= BGA_LFB_BASE && addr + 2 <= BGA_LFB_BASE.saturating_add(16 * 1024 * 1024) {
        let off = (addr - BGA_LFB_BASE) as usize;
        core::ptr::write_unaligned(bga_vram_slice().as_mut_ptr().add(off) as *mut u16, value as u16);
    }
}

#[no_mangle]
pub unsafe extern "C" fn mmap_write32(addr: u32, value: i32) {
    if (0xE000_0000..0xF000_0000).contains(&addr) {
        let rel = addr - 0xE000_0000;
        let bus = (rel >> 20) & 0xFF;
        let dev_fn = (rel >> 12) & 0xFF;
        let reg = (rel & 0xFFC) as u8;
        pci_write32(bus, dev_fn, reg & !3, value as u32);
        return;
    }
    if addr >= BGA_LFB_BASE && addr + 4 <= BGA_LFB_BASE.saturating_add(16 * 1024 * 1024) {
        let off = (addr - BGA_LFB_BASE) as usize;
        core::ptr::write_unaligned(bga_vram_slice().as_mut_ptr().add(off) as *mut i32, value);
        return;
    }
    if addr >= XHCI_MMIO_BASE && addr < XHCI_MMIO_BASE + 0x1000 {
        crate::cpu::xhci::xhci_mmio_write32(addr - XHCI_MMIO_BASE, value as u32);
        if (crate::cpu::xhci::XHCI.usbsts & (1 << 3)) != 0
            && (crate::cpu::xhci::XHCI.usbcmd & 4) != 0
        {
            raise_pci_irq(0x30, 11);
        }
        return;
    }
    if addr >= AHCI_ABAR_BASE && addr < AHCI_ABAR_BASE + 0x1000 {
        crate::cpu::ahci::ahci_mmio_write32(addr - AHCI_ABAR_BASE, value as u32, &mut DISK_FILE, DISK_SECTORS);
        if (crate::cpu::ahci::AHCI.is & 1) != 0 && (crate::cpu::ahci::AHCI.ghc & 2) != 0 {
            raise_pci_irq(0x38, 11);
        }
        return;
    }
    if addr >= NVME_BAR0_BASE && addr < NVME_BAR0_BASE + 0x2000 {
        if crate::cpu::nvme::nvme_mmio_write32(addr - NVME_BAR0_BASE, value as u32, &mut DISK_FILE, DISK_SECTORS) {
            raise_pci_irq(0x40, 11);
        }
        return;
    }
    if addr >= HDA_BAR0_BASE && addr < HDA_BAR0_BASE + 0x4000 {
        if crate::cpu::hda::hda_mmio_write32(addr - HDA_BAR0_BASE, value as u32) {
            raise_pci_irq(0x48, 11);
        }
        return;
    }
    if !UEFI_PFLASH.is_empty() && addr >= UEFI_PFLASH_BASE {
        let off = (addr - UEFI_PFLASH_BASE) as usize;
        if off + 4 <= UEFI_PFLASH.len() {
            core::ptr::write_unaligned(UEFI_PFLASH.as_mut_ptr().add(off) as *mut i32, value);
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn mmap_write64(addr: u32, v0: i32, v1: i32) {
    mmap_write32(addr, v0);
    mmap_write32(addr.wrapping_add(4), v1);
}

#[no_mangle]
pub unsafe extern "C" fn mmap_write128(addr: u32, v0: i32, v1: i32, v2: i32, v3: i32) {
    mmap_write32(addr, v0);
    mmap_write32(addr.wrapping_add(4), v1);
    mmap_write32(addr.wrapping_add(8), v2);
    mmap_write32(addr.wrapping_add(12), v3);
}

#[no_mangle]
pub extern "C" fn codegen_finalize(
    _wasm_table_index: u32,
    _phys_addr: u32,
    _state_flags: u32,
    _ptr: u32,
    _len: u32,
) {
}

#[no_mangle]
pub extern "C" fn jit_clear_func(_wasm_table_index: u32) {}

#[no_mangle]
pub extern "C" fn codegen_finalize_batch(_id: u32, _ptr: u32, _len: u32, _idx_ptr: u32, _count: u32) {}

// Pure-Rust SoftFloat F80 host shims for standalone native builds
#[no_mangle]
pub static mut softfloat_roundingMode: u8 = 0;
#[no_mangle]
pub static mut extF80_roundingPrecision: u8 = 80;
#[no_mangle]
pub static mut softfloat_exceptionFlags: u8 = 0;

#[repr(C)]
pub struct NativeF80 {
    pub significand: u64,
    pub sign_exp: u16,
}

unsafe fn f80_to_f64(x: *const NativeF80) -> f64 {
    let r = &*x;
    let sign = if (r.sign_exp & 0x8000) != 0 { -1.0f64 } else { 1.0f64 };
    let exp = (r.sign_exp & 0x7FFF) as i32;
    if exp == 0 && r.significand == 0 {
        return 0.0 * sign;
    }
    if exp == 0x7FFF {
        return if (r.significand & 0x7FFF_FFFF_FFFF_FFFF) != 0 { f64::NAN } else { sign * f64::INFINITY };
    }
    let mant = (r.significand as f64) / ((1u64 << 63) as f64);
    sign * mant * (2.0f64).powi(exp - 16383)
}

unsafe fn f64_to_f80(val: f64, dst: *mut NativeF80) {
    let bits = val.to_bits();
    let sign_bit = ((bits >> 63) as u16) << 15;
    let exp = ((bits >> 52) & 0x7FF) as i32;
    let frac = bits & 0xF_FFFF_FFFF_FFFF;
    if exp == 0 && frac == 0 {
        *dst = NativeF80 { significand: 0, sign_exp: sign_bit };
        return;
    }
    if exp == 0x7FF {
        *dst = NativeF80 {
            significand: 0x8000_0000_0000_0000 | (frac << 11),
            sign_exp: sign_bit | 0x7FFF,
        };
        return;
    }
    let (e80, sig) = if exp == 0 {
        let lz = frac.leading_zeros() as i32 - 11;
        ((16383 - 1022 - lz) as u16, (frac << (11 + lz)) | 0x8000_0000_0000_0000)
    }
    else {
        ((exp - 1023 + 16383) as u16, (frac << 11) | 0x8000_0000_0000_0000)
    };
    *dst = NativeF80 { significand: sig, sign_exp: sign_bit | e80 };
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_add(x: *const NativeF80, y: *const NativeF80, ptr: *mut NativeF80) {
    f64_to_f80(f80_to_f64(x) + f80_to_f64(y), ptr);
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_sub(x: *const NativeF80, y: *const NativeF80, ptr: *mut NativeF80) {
    f64_to_f80(f80_to_f64(x) - f80_to_f64(y), ptr);
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_mul(x: *const NativeF80, y: *const NativeF80, ptr: *mut NativeF80) {
    f64_to_f80(f80_to_f64(x) * f80_to_f64(y), ptr);
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_div(x: *const NativeF80, y: *const NativeF80, ptr: *mut NativeF80) {
    f64_to_f80(f80_to_f64(x) / f80_to_f64(y), ptr);
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_sqrt(x: *const NativeF80, ptr: *mut NativeF80) {
    f64_to_f80(f80_to_f64(x).sqrt(), ptr);
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_roundToInt(
    x: *const NativeF80,
    _rounding_mode: u8,
    _raise_inexact: bool,
    dst: *mut NativeF80,
) {
    f64_to_f80(f80_to_f64(x).round_ties_even(), dst);
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_eq(x: *const NativeF80, y: *const NativeF80) -> bool {
    f80_to_f64(x) == f80_to_f64(y)
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_lt(x: *const NativeF80, y: *const NativeF80) -> bool {
    f80_to_f64(x) < f80_to_f64(y)
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_lt_quiet(x: *const NativeF80, y: *const NativeF80) -> bool {
    f80_to_f64(x) < f80_to_f64(y)
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_to_i32(
    src: *const NativeF80,
    _rounding_mode: u8,
    _raise_inexact: bool,
) -> i32 {
    f80_to_f64(src) as i32
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_to_i64(
    src: *const NativeF80,
    _rounding_mode: u8,
    _raise_inexact: bool,
) -> i64 {
    f80_to_f64(src) as i64
}

#[no_mangle]
pub unsafe extern "C" fn i32_to_extF80M(src: i32, dst: *mut NativeF80) {
    f64_to_f80(src as f64, dst);
}

#[no_mangle]
pub unsafe extern "C" fn i64_to_extF80M(src: i64, dst: *mut NativeF80) {
    f64_to_f80(src as f64, dst);
}

#[no_mangle]
pub unsafe extern "C" fn f32_to_extF80M(src: i32, dst: *mut NativeF80) {
    f64_to_f80(f32::from_bits(src as u32) as f64, dst);
}

#[no_mangle]
pub unsafe extern "C" fn f64_to_extF80M(src: u64, dst: *mut NativeF80) {
    f64_to_f80(f64::from_bits(src), dst);
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_to_f32(src: *const NativeF80) -> i32 {
    (f80_to_f64(src) as f32).to_bits() as i32
}

#[no_mangle]
pub unsafe extern "C" fn extF80M_to_f64(src: *const NativeF80) -> u64 {
    f80_to_f64(src).to_bits()
}

#[no_mangle]
pub extern "C" fn ZSTD_createDStream() -> u32 { 0 }

#[no_mangle]
pub extern "C" fn ZSTD_freeDStream(_ctx: u32) -> i32 { 0 }

#[no_mangle]
pub extern "C" fn ZSTD_decompressStream_simpleArgs(
    _ctx: u32,
    _dst: *mut u8,
    _dst_capacity: u32,
    _dst_pos: *mut u32,
    _src: *const u8,
    _src_size: u32,
    _src_pos: *mut u32,
) -> i32 {
    -1
}

#[no_mangle]
pub extern "C" fn ZSTD_isError(_err: i32) -> bool { true }
