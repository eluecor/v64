import { dbg_log } from "./log.js";
import { LOG_PCI } from "./const.js";

// For Types Only
import { CPU } from "./cpu.js";

const AHCI_ABAR_BASE = 0xFE900000;
const AHCI_IRQ = 11;

/**
 * Browser-side ICH9 AHCI SATA Controller (PCI 00:0B.0, BAR5 0xFE900000).
 *
 * @constructor
 * @param {CPU} cpu
 * @param {*} disk_buffer
 */
export function AHCIController(cpu, disk_buffer)
{
    this.cpu = cpu;
    this.disk = disk_buffer;
    this.sector_count = disk_buffer ? Math.floor(disk_buffer.byteLength / 512) : 0;

    this.ghc = 0x80000000;
    this.is = 0;
    this.port_clb = 0;
    this.port_fb = 0;
    this.port_is = 0;
    this.port_ie = 0;
    this.port_cmd = 0x0016;
    this.port_tfd = 0x0050;
    this.port_sctl = 0;

    const pci_space = new Array(256).fill(0);
    // 00:0B.0 SATA controller: Intel 82801IR/IO/IH (ICH9R) AHCI
    pci_space[0x00] = 0x86; pci_space[0x01] = 0x80;
    pci_space[0x02] = 0x22; pci_space[0x03] = 0x29;
    pci_space[0x04] = 0x07; pci_space[0x05] = 0x00;
    pci_space[0x06] = 0x10; pci_space[0x07] = 0x00;
    pci_space[0x08] = 0x02; pci_space[0x09] = 0x01; pci_space[0x0A] = 0x06; pci_space[0x0B] = 0x01;
    // BAR5 (0x24) = 0xFE900000
    pci_space[0x24] = 0x00; pci_space[0x25] = 0x00; pci_space[0x26] = 0x90; pci_space[0x27] = 0xFE;
    pci_space[0x34] = 0x40;
    pci_space[0x3C] = AHCI_IRQ; pci_space[0x3D] = 0x01;
    pci_space[0x40] = 0x05; pci_space[0x41] = 0x00;
    pci_space[0x42] = 0x80; pci_space[0x43] = 0x00;

    this.abar_base = AHCI_ABAR_BASE;

    cpu.devices.pci.register_device({
        pci_id: 0x0B << 3,
        pci_space,
        pci_bars: [undefined, undefined, undefined, undefined, undefined, { size: 0x20000, on_remap: (from, to) => this.remap_mmio(from, to) }],
        name: "ahci",
    });

    this.register_mmio(this.abar_base);

    dbg_log("AHCI SATA registered at BAR5=" + AHCI_ABAR_BASE.toString(16), LOG_PCI);
}

AHCIController.prototype.register_mmio = function(base)
{
    this.abar_base = base >>> 0;
    this.cpu.io.mmap_register(this.abar_base, 0x20000,
        addr =>
        {
            const off = (addr - this.abar_base) >>> 0;
            const v = this.read32(off & ~3);
            return (v >>> ((off & 3) * 8)) & 0xFF;
        },
        () => {},
        addr => this.read32((addr - this.abar_base) >>> 0) | 0,
        (addr, value) => this.write32((addr - this.abar_base) >>> 0, value >>> 0)
    );
};

AHCIController.prototype.remap_mmio = function(from, to)
{
    this.cpu.io.mmap_unregister(from >>> 0, 0x20000);
    this.register_mmio(to >>> 0);
};

AHCIController.prototype.read32 = function(off)
{
    switch(off)
    {
        case 0x00: return 0xC330FF00; // CAP
        case 0x04: return this.ghc;
        case 0x08: return this.is;
        case 0x0C: return 1; // PI: Port 0
        case 0x10: return 0x00010300; // VS: 1.3
        case 0x100: return this.port_clb;
        case 0x108: return this.port_fb;
        case 0x110: return this.port_is;
        case 0x114: return this.port_ie;
        case 0x118: return this.port_cmd;
        case 0x120: return this.port_tfd;
        case 0x124: return 0x00000101;
        case 0x128: return this.disk ? 0x00000123 : 0;
        case 0x12C: return this.port_sctl;
        default: return 0;
    }
};

AHCIController.prototype.raise_if_enabled = function()
{
    if((this.is & 1) !== 0 && (this.ghc & 2) !== 0)
    {
        this.cpu.devices.pci.raise_device_irq(0x0B << 3, AHCI_IRQ);
    }
};

AHCIController.prototype.process_cmd = function(ci_mask)
{
    const mem = this.cpu.mem8;
    const clb = this.port_clb >>> 0;
    if(!clb || clb + 32 > mem.length) return;

    for(let slot = 0; slot < 32; slot++)
    {
        if((ci_mask & (1 << slot)) === 0) continue;
        const hdr_addr = clb + slot * 32;
        const hdr_dv = new DataView(mem.buffer, mem.byteOffset + hdr_addr, 32);
        const flags = hdr_dv.getUint16(0, true);
        const prdtl = hdr_dv.getUint16(2, true);
        const ctba = hdr_dv.getUint32(8, true);
        if(!ctba || ctba + 0x80 > mem.length) continue;

        const fis = new DataView(mem.buffer, mem.byteOffset + ctba, 20);
        const cmd = fis.getUint8(2);
        const lba =
            fis.getUint8(4) |
            (fis.getUint8(5) << 8) |
            (fis.getUint8(6) << 16) |
            (fis.getUint8(8) << 24) +
            fis.getUint8(9) * 0x100000000 +
            fis.getUint8(10) * 0x10000000000;
        const is_write = (flags & (1 << 6)) !== 0;

        if(cmd === 0xEC && prdtl > 0)
        {
            const dba = new DataView(mem.buffer, mem.byteOffset + ctba + 0x80, 16).getUint32(0, true);
            if(dba + 512 <= mem.length)
            {
                mem.fill(0, dba, dba + 512);
                const id = new DataView(mem.buffer, mem.byteOffset + dba, 512);
                id.setUint16(120, this.sector_count & 0xFFFF, true);
                id.setUint16(122, (this.sector_count >>> 16) & 0xFFFF, true);
                id.setUint16(200, this.sector_count & 0xFFFF, true);
                id.setUint16(202, (this.sector_count >>> 16) & 0xFFFF, true);
                hdr_dv.setUint32(4, 512, true);
            }
        }
        else if((cmd === 0x25 || cmd === 0xC8 || cmd === 0x35 || cmd === 0xCA) && this.disk)
        {
            let cur_off = lba * 512;
            let total_bytes = 0;
            for(let p = 0; p < prdtl; p++)
            {
                const prd_addr = ctba + 0x80 + p * 16;
                if(prd_addr + 16 > mem.length) break;
                const prd = new DataView(mem.buffer, mem.byteOffset + prd_addr, 16);
                const dba = prd.getUint32(0, true);
                const dbc = (prd.getUint32(12, true) & 0x3FFFFF) + 1;
                if(dba + dbc > mem.length) break;
                const off = cur_off;
                if(is_write || cmd === 0x35 || cmd === 0xCA)
                {
                    const copy = mem.slice(dba, dba + dbc);
                    this.disk.set(off, copy, () => {});
                }
                else
                {
                    this.disk.get(off, dbc, slice => mem.set(slice, dba));
                }
                cur_off += dbc;
                total_bytes += dbc;
            }
            hdr_dv.setUint32(4, total_bytes, true);
        }

        this.port_is |= 1;
        this.is |= 1;
        this.raise_if_enabled();
    }
};

AHCIController.prototype.write32 = function(off, val)
{
    switch(off)
    {
        case 0x04:
            if((val & 1) !== 0)
            {
                this.ghc = 0x80000000;
                this.is = 0;
                this.port_is = 0;
            }
            else
            {
                this.ghc = (val & 2) | 0x80000000;
            }
            break;
        case 0x08: this.is &= ~val; break;
        case 0x100: this.port_clb = val; break;
        case 0x108: this.port_fb = val; break;
        case 0x110: this.port_is &= ~val; break;
        case 0x114: this.port_ie = val; break;
        case 0x118:
            this.port_cmd = val;
            if((val & 1) !== 0) this.port_cmd |= 1 << 15;
            if((val & (1 << 4)) !== 0) this.port_cmd |= 1 << 14;
            break;
        case 0x12C: this.port_sctl = val; break;
        case 0x138: this.process_cmd(val); break;
    }
};

AHCIController.prototype.get_state = function()
{
    return [
        this.ghc,
        this.is,
        this.port_clb,
        this.port_fb,
        this.port_is,
        this.port_ie,
        this.port_cmd,
        this.port_tfd,
        this.port_sctl,
        this.abar_base,
    ];
};

AHCIController.prototype.set_state = function(state)
{
    if(!state) return;
    this.ghc = state[0];
    this.is = state[1];
    this.port_clb = state[2];
    this.port_fb = state[3];
    this.port_is = state[4];
    this.port_ie = state[5];
    this.port_cmd = state[6];
    this.port_tfd = state[7];
    this.port_sctl = state[8];
    if(state[9] && state[9] !== this.abar_base)
    {
        this.remap_mmio(this.abar_base, state[9]);
    }
};
