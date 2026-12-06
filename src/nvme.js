import { dbg_log } from "./log.js";
import { LOG_PCI } from "./const.js";

// For Types Only
import { CPU } from "./cpu.js";

const NVME_BAR0_BASE = 0xFEA00000;
const NVME_IRQ = 11;

/**
 * Browser-side NVMe 1.4 Controller (PCI 00:0A.0, BAR0 0xFEA00000).
 *
 * @constructor
 * @param {CPU} cpu
 * @param {*} disk_buffer
 */
export function NVMeController(cpu, disk_buffer)
{
    this.cpu = cpu;
    this.disk = disk_buffer;
    this.sector_count = disk_buffer ? Math.floor(disk_buffer.byteLength / 512) : 0;

    this.cc = 0;
    this.csts = 0;
    this.intms = 0;
    this.aqa = 0;
    this.asq = 0;
    this.acq = 0;

    this.asq_head = 0;
    this.acq_tail = 0;
    this.acq_phase = 1;

    this.io_sq_base = 0;
    this.io_sq_size = 0;
    this.io_sq_head = 0;

    this.io_cq_base = 0;
    this.io_cq_size = 0;
    this.io_cq_tail = 0;
    this.io_cq_phase = 1;
    this.msix_table = new Uint32Array(16); // 4 vectors x 4 dwords

    const pci_space = new Array(256).fill(0);
    // 00:0A.0 Non-Volatile memory controller: Red Hat / QEMU NVMe 1.4
    // Vendor 0x1B36, Device 0x0010, Cmd 0x0007, Status 0x0010 (Capabilities List)
    pci_space[0x00] = 0x36; pci_space[0x01] = 0x1B;
    pci_space[0x02] = 0x10; pci_space[0x03] = 0x00;
    pci_space[0x04] = 0x07; pci_space[0x05] = 0x00;
    pci_space[0x06] = 0x10; pci_space[0x07] = 0x00;
    // Class 0x010802 (NVMe)
    pci_space[0x09] = 0x02; pci_space[0x0A] = 0x08; pci_space[0x0B] = 0x01;
    // BAR0 = 0xFEA00004 (64-bit MMIO)
    pci_space[0x10] = 0x04; pci_space[0x11] = 0x00; pci_space[0x12] = 0xA0; pci_space[0x13] = 0xFE;
    // Cap Ptr -> 0x40, IRQ 11 Pin A
    pci_space[0x34] = 0x40;
    pci_space[0x3C] = NVME_IRQ; pci_space[0x3D] = 0x01;
    // MSI 64-bit capability at 0x40 (ID 0x05, next 0x50, ctrl 0x0080)
    pci_space[0x40] = 0x05; pci_space[0x41] = 0x50;
    pci_space[0x42] = 0x80; pci_space[0x43] = 0x00;
    // MSI-X capability at 0x50 (ID 0x11, next 0x00, 4 vectors -> size=3)
    pci_space[0x50] = 0x11; pci_space[0x51] = 0x00;
    pci_space[0x52] = 0x03; pci_space[0x53] = 0x00;
    // Table Offset 0x2000, BIR 0
    pci_space[0x54] = 0x00; pci_space[0x55] = 0x20; pci_space[0x56] = 0x00; pci_space[0x57] = 0x00;
    // PBA Offset 0x2800, BIR 0
    pci_space[0x58] = 0x00; pci_space[0x59] = 0x28; pci_space[0x5A] = 0x00; pci_space[0x5B] = 0x00;

    this.bar0_base = NVME_BAR0_BASE;

    cpu.devices.pci.register_device({
        pci_id: 0x0A << 3,
        pci_space,
        pci_bars: [{ size: 0x20000, on_remap: (from, to) => this.remap_mmio(from, to) }, undefined],
        name: "nvme",
        msix_read_vector: idx =>
        {
            const base = (idx & 3) * 4;
            return {
                addr: this.msix_table[base] >>> 0,
                data: this.msix_table[base + 2] >>> 0,
                masked: (this.msix_table[base + 3] & 1) !== 0,
            };
        },
    });

    this.register_mmio(this.bar0_base);

    dbg_log("NVMe 1.4 registered at BAR0=" + NVME_BAR0_BASE.toString(16) +
            " sectors=" + this.sector_count, LOG_PCI);
}

NVMeController.prototype.register_mmio = function(base)
{
    this.bar0_base = base >>> 0;
    this.cpu.io.mmap_register(this.bar0_base, 0x20000,
        addr =>
        {
            const off = (addr - this.bar0_base) >>> 0;
            const v = this.read32(off & ~3);
            return (v >>> ((off & 3) * 8)) & 0xFF;
        },
        () => {},
        addr => this.read32((addr - this.bar0_base) >>> 0) | 0,
        (addr, value) => this.write32((addr - this.bar0_base) >>> 0, value >>> 0)
    );
};

NVMeController.prototype.remap_mmio = function(from, to)
{
    this.cpu.io.mmap_unregister(from >>> 0, 0x20000);
    this.register_mmio(to >>> 0);
};

NVMeController.prototype.read32 = function(off)
{
    switch(off)
    {
        case 0x00: return 0x000100FF; // CAP low: MQES=255, CQR=1
        case 0x04: return 0x00000001; // CAP high: CSS=NVM
        case 0x08: return 0x00010400; // VS = 1.4.0
        case 0x0C: return this.intms;
        case 0x10: return this.intms;
        case 0x14: return this.cc;
        case 0x1C: return this.csts;
        case 0x24: return this.aqa;
        case 0x28: return this.asq >>> 0;
        case 0x2C: return Math.floor(this.asq / 0x100000000) >>> 0;
        case 0x30: return this.acq >>> 0;
        case 0x34: return Math.floor(this.acq / 0x100000000) >>> 0;
        default:
            if(off >= 0x2000 && off < 0x2040)
            {
                return this.msix_table[(off - 0x2000) >>> 2];
            }
            return 0;
    }
};

NVMeController.prototype.post_cqe = function(cq_base, cq_size, tail_key, phase_key, sq_head, sq_id, cid, status, dw0)
{
    const mem = this.cpu.mem8;
    const addr = (cq_base + this[tail_key] * 16) >>> 0;
    if(addr + 16 > mem.length) return;

    const dv = new DataView(mem.buffer, mem.byteOffset + addr, 16);
    dv.setUint32(0, dw0 >>> 0, true);
    dv.setUint32(4, 0, true);
    dv.setUint16(8, sq_head & 0xFFFF, true);
    dv.setUint16(10, sq_id & 0xFFFF, true);
    dv.setUint16(12, cid & 0xFFFF, true);
    dv.setUint16(14, (((status & 0x7FFF) << 1) | (this[phase_key] & 1)) & 0xFFFF, true);

    this[tail_key] += 1;
    if(this[tail_key] >= cq_size)
    {
        this[tail_key] = 0;
        this[phase_key] ^= 1;
    }
    this.cpu.devices.pci.raise_device_irq(0x0A << 3, NVME_IRQ);
};

NVMeController.prototype.process_admin = function(sq_tail)
{
    const qsize = (this.aqa & 0xFFF) + 1;
    const cq_size = ((this.aqa >>> 16) & 0xFFF) + 1;
    const mem = this.cpu.mem8;

    while(this.asq_head !== sq_tail)
    {
        const sqe_addr = (this.asq + this.asq_head * 64) >>> 0;
        this.asq_head = (this.asq_head + 1) % qsize;
        if(sqe_addr + 64 > mem.length) break;

        const dv = new DataView(mem.buffer, mem.byteOffset + sqe_addr, 64);
        const cdw0 = dv.getUint32(0, true);
        const opc = cdw0 & 0xFF;
        const cid = (cdw0 >>> 16) & 0xFFFF;
        const prp1 = Number(dv.getBigUint64(24, true));
        const cdw10 = dv.getUint32(40, true);
        const cdw11 = dv.getUint32(44, true);

        let status = 0;
        let dw0 = 0;

        if(opc === 0x06)
        {
            // Identify
            const cns = cdw10 & 0xFF;
            if(prp1 > 0 && prp1 + 4096 <= mem.length)
            {
                mem.fill(0, prp1, prp1 + 4096);
                const id = new DataView(mem.buffer, mem.byteOffset + prp1, 4096);
                if(cns === 1)
                {
                    id.setUint16(0, 0x1B36, true);
                    id.setUint16(2, 0x1B36, true);
                    id.setUint32(80, 0x00010400, true); // NVMe 1.4
                    id.setUint8(77, 6); // MDTS
                    id.setUint32(516, 1, true); // NN = 1
                }
                else if(cns === 0)
                {
                    id.setBigUint64(0, BigInt(this.sector_count), true);
                    id.setBigUint64(8, BigInt(this.sector_count), true);
                    id.setBigUint64(16, BigInt(this.sector_count), true);
                    id.setUint8(26, 0); // FLBAS
                    id.setUint8(128 + 2, 9); // 512B LBA
                }
                else if(cns === 2)
                {
                    id.setUint32(0, 1, true);
                }
            }
        }
        else if(opc === 0x05)
        {
            this.io_cq_base = prp1;
            this.io_cq_size = (cdw10 >>> 16) + 1;
            this.io_cq_tail = 0;
            this.io_cq_phase = 1;
        }
        else if(opc === 0x01)
        {
            this.io_sq_base = prp1;
            this.io_sq_size = (cdw10 >>> 16) + 1;
            this.io_sq_head = 0;
        }
        else if(opc === 0x09)
        {
            if((cdw10 & 0xFF) === 0x07) dw0 = 0x00000000;
        }
        else if(opc === 0x0A)
        {
            if((cdw10 & 0xFF) === 0x07) dw0 = 0x00000000;
        }
        else if(opc === 0x00 || opc === 0x02 || opc === 0x04)
        {
            status = 0;
        }
        else
        {
            status = 1;
        }

        this.post_cqe(this.acq, cq_size, "acq_tail", "acq_phase", this.asq_head, 0, cid, status, dw0);
    }
};

NVMeController.prototype.collect_prp_segments = function(prp1, prp2, total_bytes)
{
    const mem = this.cpu.mem8;
    const segs = [];
    let rem = total_bytes;
    const first_len = Math.min(rem, 4096 - (prp1 & 0xFFF));
    if(prp1 > 0 && prp1 + first_len <= mem.length)
    {
        segs.push([prp1, first_len]);
    }
    rem -= first_len;

    if(rem <= 0 || prp2 === 0) return segs;

    if(rem <= 4096)
    {
        if(prp2 + rem <= mem.length) segs.push([prp2, rem]);
        return segs;
    }

    let list_addr = prp2;
    let guard = 0;
    while(rem > 0 && list_addr > 0 && list_addr + 8 <= mem.length && guard++ < 64)
    {
        const list_off = list_addr & 0xFFF;
        const max_entries = Math.floor((4096 - list_off) / 8);
        for(let i = 0; i < max_entries && rem > 0; i++)
        {
            const ent_addr = list_addr + i * 8;
            if(ent_addr + 8 > mem.length) return segs;
            const ent = Number(new DataView(mem.buffer, mem.byteOffset + ent_addr, 8).getBigUint64(0, true));
            if(i === max_entries - 1 && rem > 4096)
            {
                list_addr = ent;
                break;
            }
            const chunk = Math.min(rem, 4096);
            if(ent > 0 && ent + chunk <= mem.length) segs.push([ent, chunk]);
            rem -= chunk;
        }
    }
    return segs;
};

NVMeController.prototype.process_io = function(sq_tail)
{
    if(this.io_sq_size === 0 || this.io_cq_size === 0) return;
    const mem = this.cpu.mem8;

    while(this.io_sq_head !== sq_tail)
    {
        const sqe_addr = (this.io_sq_base + this.io_sq_head * 64) >>> 0;
        this.io_sq_head = (this.io_sq_head + 1) % this.io_sq_size;
        if(sqe_addr + 64 > mem.length) break;

        const dv = new DataView(mem.buffer, mem.byteOffset + sqe_addr, 64);
        const cdw0 = dv.getUint32(0, true);
        const opc = cdw0 & 0xFF;
        const cid = (cdw0 >>> 16) & 0xFFFF;
        const prp1 = Number(dv.getBigUint64(24, true));
        const prp2 = Number(dv.getBigUint64(32, true));
        const slba = Number(dv.getBigUint64(40, true));
        const nlb = (dv.getUint32(48, true) & 0xFFFF) + 1;
        const byte_len = nlb * 512;

        if((opc === 0x01 || opc === 0x02) && this.disk && prp1 > 0)
        {
            const segs = this.collect_prp_segments(prp1, prp2, byte_len);
            const offset = slba * 512;
            const sq_head = this.io_sq_head;
            if(opc === 0x02)
            {
                this.disk.get(offset, byte_len, slice =>
                {
                    let pos = 0;
                    for(const [addr, len] of segs)
                    {
                        mem.set(slice.subarray(pos, pos + len), addr);
                        pos += len;
                    }
                    this.post_cqe(this.io_cq_base, this.io_cq_size, "io_cq_tail", "io_cq_phase", sq_head, 1, cid, 0, 0);
                });
                continue;
            }
            else
            {
                const copy = new Uint8Array(byte_len);
                let pos = 0;
                for(const [addr, len] of segs)
                {
                    copy.set(mem.subarray(addr, addr + len), pos);
                    pos += len;
                }
                this.disk.set(offset, copy, () =>
                {
                    this.post_cqe(this.io_cq_base, this.io_cq_size, "io_cq_tail", "io_cq_phase", sq_head, 1, cid, 0, 0);
                });
                continue;
            }
        }

        this.post_cqe(this.io_cq_base, this.io_cq_size, "io_cq_tail", "io_cq_phase", this.io_sq_head, 1, cid, 0, 0);
    }
};

NVMeController.prototype.write32 = function(off, val)
{
    switch(off)
    {
        case 0x0C: this.intms |= val; break;
        case 0x10: this.intms &= ~val; break;
        case 0x14:
            this.cc = val;
            if((val & 1) !== 0)
            {
                this.csts |= 1;
            }
            else
            {
                this.csts &= ~1;
                this.asq_head = 0;
                this.acq_tail = 0;
                this.acq_phase = 1;
            }
            break;
        case 0x24: this.aqa = val; break;
        case 0x28: this.asq = (this.asq & ~0xFFFFFFFF) | val; break;
        case 0x2C: this.asq = (this.asq & 0xFFFFFFFF) + val * 0x100000000; break;
        case 0x30: this.acq = (this.acq & ~0xFFFFFFFF) | val; break;
        case 0x34: this.acq = (this.acq & 0xFFFFFFFF) + val * 0x100000000; break;
        case 0x1000: this.process_admin(val & 0xFFFF); break;
        case 0x1008: this.process_io(val & 0xFFFF); break;
        default:
            if(off >= 0x2000 && off < 0x2040)
            {
                this.msix_table[(off - 0x2000) >>> 2] = val;
            }
            break;
    }
};

NVMeController.prototype.get_state = function()
{
    return [
        this.cc,
        this.csts,
        this.intms,
        this.aqa,
        this.asq,
        this.acq,
        this.asq_head,
        this.acq_tail,
        this.acq_phase,
        this.io_sq_base,
        this.io_sq_size,
        this.io_sq_head,
        this.io_cq_base,
        this.io_cq_size,
        this.io_cq_tail,
        this.io_cq_phase,
        this.bar0_base,
    ];
};

NVMeController.prototype.set_state = function(state)
{
    if(!state) return;
    this.cc = state[0];
    this.csts = state[1];
    this.intms = state[2];
    this.aqa = state[3];
    this.asq = state[4];
    this.acq = state[5];
    this.asq_head = state[6];
    this.acq_tail = state[7];
    this.acq_phase = state[8];
    this.io_sq_base = state[9];
    this.io_sq_size = state[10];
    this.io_sq_head = state[11];
    this.io_cq_base = state[12];
    this.io_cq_size = state[13];
    this.io_cq_tail = state[14];
    this.io_cq_phase = state[15];
    if(state[16] && state[16] !== this.bar0_base)
    {
        this.remap_mmio(this.bar0_base, state[16]);
    }
};
