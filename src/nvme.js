import { dbg_log } from "./log.js";
import { LOG_DISK } from "./const.js";

// For Types Only
import { CPU } from "./cpu.js";

// Controlador NVMe 1.3 con un espacio de nombres. Referencia: "NVM Express Base Specification 1.3".

const NVME_BAR0_BASE = 0xFEA00000;
const NVME_PCI_ID = 0x0A << 3;
const BAR_SIZE = 0x20000;

const MAX_QUEUES = 9;        // la de administracion y 8 de E/S
const MAX_VECTORS = 9;
const MAX_ENTRIES = 1024;
const MSIX_TABLE = 0x2000, MSIX_PBA = 0x3000;
const MDTS = 7;              // 512 KB por orden

const SUCCESS = 0, INVALID_OPCODE = 0x01, INVALID_FIELD = 0x02, LBA_OUT_OF_RANGE = 0x80;
const CQ_INVALID = 0x100, QID_INVALID = 0x101, QUEUE_SIZE_INVALID = 0x102, INVALID_LOG_PAGE = 0x109;
const DO_NOT_RETRY = 0x4000;

/**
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
    this.asq = [0, 0];
    this.acq = [0, 0];
    this.msix_table = new Uint32Array(MAX_VECTORS * 4);
    for(let i = 0; i < MAX_VECTORS; i++) this.msix_table[i * 4 + 3] = 1;
    this.msix_pending = 0;
    this.generation = 0;
    this.reset_queues();

    const pci_space = new Array(256).fill(0);
    const set = (offset, ...bytes) => bytes.forEach((b, i) => pci_space[offset + i] = b);
    set(0x00, 0x36, 0x1B, 0x10, 0x00, 0x07, 0x00, 0x10, 0x00, 0x02, 0x02, 0x08, 0x01); // QEMU NVMe
    set(0x10, 0x04, 0x00, 0xA0, 0xFE);                 // BAR0 de 64 bits
    set(0x2C, 0xF4, 0x1A, 0x00, 0x11);
    pci_space[0x34] = 0x40;
    set(0x3C, 11, 1);
    set(0x40, 0x05, 0x50, 0x80, 0x00);                 // MSI de 64 bits
    set(0x50, 0x11, 0x00, MAX_VECTORS - 1, 0x00, 0x00, MSIX_TABLE >> 8, 0, 0, 0x00, MSIX_PBA >> 8, 0, 0); // MSI-X

    this.bar0_base = NVME_BAR0_BASE;
    cpu.devices.pci.register_device({
        pci_id: NVME_PCI_ID,
        pci_space,
        pci_bars: [{ size: BAR_SIZE, on_remap: (from, to) => this.remap_mmio(from, to) }, undefined],
        name: "nvme",
        msix_read_vector: i => ({
            addr: this.msix_table[i * 4],
            data: this.msix_table[i * 4 + 2],
            masked: (this.msix_table[i * 4 + 3] & 1) !== 0,
        }),
    });
    this.register_mmio(this.bar0_base);
}

NVMeController.prototype.reset_queues = function()
{
    this.generation++; // descarta respuestas del disco de antes
    /** Colas de envio {addr, size, head, tail, cq} y de finalizacion {addr, size, head, tail, phase, irq, vector} */
    this.sq = new Array(MAX_QUEUES).fill(null);
    this.cq = new Array(MAX_QUEUES).fill(null);
    this.irq_raised = false;
    this.pending = new Set();
};

NVMeController.prototype.register_mmio = function(base)
{
    this.bar0_base = base >>> 0;
    this.cpu.io.mmap_register(this.bar0_base, BAR_SIZE,
        addr => this.read32((addr - this.bar0_base & ~3)) >>> ((addr & 3) * 8) & 0xFF,
        (addr, value) => dbg_log("NVMe: escritura de 8 bits sin implementar " + addr.toString(16), LOG_DISK),
        addr => this.read32(addr - this.bar0_base >>> 0) | 0,
        (addr, value) => this.write32(addr - this.bar0_base >>> 0, value >>> 0)
    );
};

NVMeController.prototype.remap_mmio = function(from, to)
{
    this.cpu.io.mmap_unregister(from >>> 0, BAR_SIZE);
    this.register_mmio(to >>> 0);
};

NVMeController.prototype.read32 = function(off)
{
    switch(off)
    {
        case 0x00: return 20 << 24 | 1 << 16 | MAX_ENTRIES - 1; // 10 s de espera, colas contiguas
        case 0x04: return 1 << 5;                               // juego de ordenes NVM, paginas de 4 KB
        case 0x08: return 0x00010300;
        case 0x0C: case 0x10: return this.intms;
        case 0x14: return this.cc;
        case 0x1C: return this.csts;
        case 0x24: return this.aqa;
        case 0x28: return this.asq[0];
        case 0x2C: return this.asq[1];
        case 0x30: return this.acq[0];
        case 0x34: return this.acq[1];
        case MSIX_PBA: return this.msix_pending;
        default:
            if(off >= MSIX_TABLE && off < MSIX_TABLE + MAX_VECTORS * 16) return this.msix_table[off - MSIX_TABLE >> 2];
            return 0;
    }
};

NVMeController.prototype.write32 = function(off, val)
{
    switch(off)
    {
        case 0x0C: this.intms |= val; this.update_intx(); break;
        case 0x10: this.intms &= ~val; this.update_intx(); break;
        case 0x14: this.write_cc(val); break;
        case 0x24: this.aqa = val; break;
        case 0x28: this.asq[0] = val & ~0xFFF; break;
        case 0x2C: this.asq[1] = val; break;
        case 0x30: this.acq[0] = val & ~0xFFF; break;
        case 0x34: this.acq[1] = val; break;
        default:
            if(off >= 0x1000 && off < 0x1000 + MAX_QUEUES * 8)
            {
                const q = off - 0x1000 >> 3, value = val & 0xFFFF;
                if(off & 4)
                {
                    if(this.cq[q] && value < this.cq[q].size) { this.cq[q].head = value; this.update_intx(); this.schedule(); }
                }
                else if(this.sq[q] && value < this.sq[q].size) { this.sq[q].tail = value; this.schedule(); }
            }
            else if(off >= MSIX_TABLE && off < MSIX_TABLE + MAX_VECTORS * 16)
            {
                this.msix_table[off - MSIX_TABLE >> 2] = val;
                const v = off - MSIX_TABLE >> 4;
                if(!(this.msix_table[v * 4 + 3] & 1) && this.msix_pending >>> v & 1)
                {
                    this.msix_pending &= ~(1 << v);
                    this.interrupt(v);
                }
            }
    }
};

NVMeController.prototype.write_cc = function(val)
{
    const was = this.cc;
    this.cc = val;
    if(val & 1 && !(was & 1))
    {
        this.reset_queues();
        this.sq[0] = { addr: this.asq[0], size: (this.aqa & 0xFFF) + 1, head: 0, tail: 0, cq: 0 };
        this.cq[0] = { addr: this.acq[0], size: (this.aqa >>> 16 & 0xFFF) + 1, head: 0, tail: 0, phase: 1, irq: true, vector: 0 };
        this.csts = 1;
    }
    else if(!(val & 1) && was & 1)
    {
        const raised = this.irq_raised;
        this.reset_queues();
        if(raised) this.cpu.devices.pci.lower_irq(NVME_PCI_ID);
        this.csts = 0;
    }
    // apagado ordenado: las escrituras ya estan en el disco
    this.csts = this.csts & ~0xC | (val >>> 14 & 3 ? 2 << 2 : 0);
};

NVMeController.prototype.interrupt = function(vector)
{
    if(this.cpu.devices.pci.send_msi(NVME_PCI_ID, vector) === "masked") this.msix_pending |= 1 << vector;
};

/** Sin MSI, la linea sigue activa mientras quede alguna finalizacion sin leer */
NVMeController.prototype.update_intx = function()
{
    const level = this.cq.some(q => q && q.irq && q.head !== q.tail && !(this.intms >>> q.vector & 1));
    if(level === this.irq_raised) return;
    const pci = this.cpu.devices.pci, space = pci.device_spaces[NVME_PCI_ID];
    if(level && (space[0x50 >> 2] >>> 31 || space[0x40 >> 2] >>> 16 & 1)) return; // hay MSI o MSI-X
    this.irq_raised = level;
    if(level) pci.raise_irq(NVME_PCI_ID);
    else pci.lower_irq(NVME_PCI_ID);
};

/** Atiende las colas fuera de la instruccion que ha escrito el registro */
NVMeController.prototype.schedule = function()
{
    if(this.scheduled) return;
    this.scheduled = true;
    Promise.resolve().then(() =>
    {
        this.scheduled = false;
        for(let q = 0; q < MAX_QUEUES; q++) this.process(q);
    });
};

NVMeController.prototype.process = function(id)
{
    const q = this.sq[id];
    while(q && q === this.sq[id] && q.head !== q.tail && this.csts & 1)
    {
        const bytes = this.cpu.read_blob(q.addr + q.head * 64, 64).slice();
        q.head = (q.head + 1) % q.size;
        this.execute(q, id, bytes);
    }
};

NVMeController.prototype.execute = function(q, id, bytes)
{
    const cmd = new DataView(bytes.buffer), cid = cmd.getUint16(2, true), generation = this.generation;
    // ordenes que esperan al disco: si se guarda el estado ahora, al restaurarlo se repiten
    const pending = [id, bytes];
    this.pending.add(pending);
    const done = (status, dw0) =>
    {
        this.pending.delete(pending);
        if(generation === this.generation && q === this.sq[id]) this.post(q, id, cid, status, dw0 || 0);
    };
    if(id) this.io_command(cmd, done);
    else this.admin_command(cmd, done);
};

NVMeController.prototype.post = function(q, sq_id, cid, status, dw0)
{
    const cq = this.cq[q.cq];
    if(!cq) return;
    if(status) status |= DO_NOT_RETRY;
    this.cpu.write_blob(new Uint8Array(Uint32Array.of(dw0, 0, q.head | sq_id << 16, cid | (status << 1 | cq.phase) << 16).buffer),
                        cq.addr + cq.tail * 16);
    if(++cq.tail === cq.size)
    {
        cq.tail = 0;
        cq.phase ^= 1;
    }
    if(cq.irq) { this.interrupt(cq.vector); this.update_intx(); }
};

/** Trozos de memoria [direccion, longitud] que describen PRP1 y PRP2 */
NVMeController.prototype.prp = function(cmd, length)
{
    const prp1 = cmd.getUint32(24, true), prp2 = cmd.getUint32(32, true), list = [];
    const add = (addr, n) =>
    {
        const last = list[list.length - 1];
        if(last && last[0] + last[1] === addr) last[1] += n;
        else list.push([addr, n]);
    };
    let n = Math.min(length, 4096 - (prp1 & 0xFFF));
    add(prp1, n);
    length -= n;
    if(length > 0 && length <= 4096) add(prp2, length);
    else if(length > 0)
    {
        for(let at = prp2; length > 0; )
        {
            const entry = new DataView(this.cpu.mem8.buffer, this.cpu.mem8.byteOffset + at, 4).getUint32(0, true);
            if((at & 0xFFF) === 0xFF8 && length > 4096) { at = entry; continue; } // sigue en otra pagina
            n = Math.min(length, 4096);
            add(entry, n);
            length -= n;
            at += 8;
        }
    }
    return list;
};

NVMeController.prototype.to_guest = function(cmd, data)
{
    let pos = 0;
    for(const [addr, n] of this.prp(cmd, data.length))
    {
        this.cpu.write_blob(data.subarray(pos, pos + n), addr);
        pos += n;
    }
};

NVMeController.prototype.io_command = function(cmd, done)
{
    const opcode = cmd.getUint8(0);
    if(opcode === 0x00) return done(SUCCESS); // FLUSH
    if(opcode !== 0x01 && opcode !== 0x02) return done(INVALID_OPCODE);

    const lba = cmd.getUint32(40, true) + cmd.getUint32(44, true) * 0x100000000;
    const sectors = cmd.getUint16(48, true) + 1, length = sectors * 512;
    if(lba + sectors > this.sector_count) return done(LBA_OUT_OF_RANGE);
    if(length > 4096 << MDTS) return done(INVALID_FIELD);
    if(opcode === 0x02)
    {
        const generation = this.generation;
        this.disk.get(lba * 512, length, data =>
        {
            if(generation !== this.generation) return;
            this.to_guest(cmd, data);
            done(SUCCESS);
        });
    }
    else
    {
        const data = new Uint8Array(length);
        let pos = 0;
        for(const [addr, n] of this.prp(cmd, length))
        {
            data.set(this.cpu.read_blob(addr, n), pos);
            pos += n;
        }
        this.disk.set(lba * 512, data, () => done(SUCCESS));
    }
};

NVMeController.prototype.admin_command = function(cmd, done)
{
    const opcode = cmd.getUint8(0), prp1 = cmd.getUint32(24, true);
    const dw10 = cmd.getUint32(40, true), dw11 = cmd.getUint32(44, true);
    const qid = dw10 & 0xFFFF, size = (dw10 >>> 16) + 1;
    switch(opcode)
    {
        case 0x05: // crear cola de finalizacion
            if(!qid || qid >= MAX_QUEUES || this.cq[qid]) return done(QID_INVALID);
            if(size < 2 || size > MAX_ENTRIES) return done(QUEUE_SIZE_INVALID);
            if(!(dw11 & 1) || (dw11 >>> 16) >= MAX_VECTORS) return done(INVALID_FIELD);
            this.cq[qid] = { addr: prp1, size, head: 0, tail: 0, phase: 1, irq: !!(dw11 & 2), vector: dw11 >>> 16 };
            return done(SUCCESS);
        case 0x01: // crear cola de envio
            if(!qid || qid >= MAX_QUEUES || this.sq[qid]) return done(QID_INVALID);
            if(!(dw11 >>> 16) || !this.cq[dw11 >>> 16]) return done(CQ_INVALID);
            if(size < 2 || size > MAX_ENTRIES) return done(QUEUE_SIZE_INVALID);
            this.sq[qid] = { addr: prp1, size, head: 0, tail: 0, cq: dw11 >>> 16 };
            return done(SUCCESS);
        case 0x00: // borrar cola de envio
            if(!qid || !this.sq[qid]) return done(QID_INVALID);
            this.sq[qid] = null;
            return done(SUCCESS);
        case 0x04: // borrar cola de finalizacion
            if(!qid || !this.cq[qid] || this.sq.some(q => q && q.cq === qid)) return done(QID_INVALID);
            this.cq[qid] = null;
            this.update_intx();
            return done(SUCCESS);
        case 0x06: return this.identify(cmd, dw10 & 0xFF, cmd.getUint32(4, true), done);
        case 0x02: // paginas de registro: errores, estado SMART y firmware
        {
            const page = dw10 & 0xFF, length = Math.min(4096, ((dw10 >>> 16 & 0xFFF) + 1) * 4);
            if(page < 1 || page > 3) return done(INVALID_LOG_PAGE);
            const data = new Uint8Array(4096);
            if(page === 2) { data[1] = 300 & 0xFF; data[2] = 300 >> 8; data[3] = 100; data[4] = 10; } // 27 C, 100 % libre
            this.to_guest(cmd, data.subarray(0, length));
            return done(SUCCESS);
        }
        case 0x09: case 0x0A: // SET / GET FEATURES
        {
            const feature = dw10 & 0xFF;
            if(feature === 0x07) return done(SUCCESS, MAX_QUEUES - 2 | MAX_QUEUES - 2 << 16);
            if(feature === 0x06) return done(SUCCESS, opcode === 0x0A ? 1 : 0); // cache de escritura
            if([0x01, 0x02, 0x04, 0x05, 0x08, 0x09, 0x0A, 0x0B].includes(feature)) return done(SUCCESS);
            return done(INVALID_FIELD);
        }
        case 0x08: return done(SUCCESS, 1); // ABORT: no se ha abortado
        case 0x0C: return;                  // aviso asincrono: queda pendiente para siempre
        default:
            dbg_log("NVMe: orden de administracion sin implementar " + opcode.toString(16), LOG_DISK);
            return done(INVALID_OPCODE);
    }
};

NVMeController.prototype.identify = function(cmd, cns, nsid, done)
{
    const data = new Uint8Array(4096), dv = new DataView(data.buffer);
    const text = (at, length, str) =>
    {
        for(let i = 0; i < length; i++) data[at + i] = str.charCodeAt(i) || 32;
    };
    if(cns === 1) // controlador
    {
        dv.setUint16(0, 0x1B36, true);
        dv.setUint16(2, 0x1AF4, true);
        text(4, 20, "V64-NVME-0");
        text(24, 40, "v64 NVMe SSD");
        text(64, 8, "1.0");
        data[72] = 6;
        data[73] = 0x00; data[74] = 0x54; data[75] = 0x52; // OUI
        data[77] = MDTS;
        dv.setUint32(80, 0x00010300, true);
        data[259] = 3;                       // avisos asincronos (4)
        data[260] = 0x03;                    // una ranura de firmware, de solo lectura
        dv.setUint16(266, 343, true);        // temperatura de aviso
        dv.setUint16(268, 353, true);
        data[512] = 0x66; data[513] = 0x44;  // entradas de 64 y 16 bytes
        dv.setUint32(516, 1, true);          // un espacio de nombres
        data[525] = 1;                       // tiene cache de escritura
        const nqn = "nqn.2026-01.org.v64:nvme0";
        for(let i = 0; i < nqn.length; i++) data[768 + i] = nqn.charCodeAt(i);
        dv.setUint16(2048, 900, true);       // consumo
    }
    else if(cns === 0) // espacio de nombres
    {
        if(nsid !== 1 && nsid !== 0xFFFFFFFF) return done(0x0B);
        for(const at of [0, 8, 16])
        {
            dv.setUint32(at, this.sector_count >>> 0, true);
            dv.setUint32(at + 4, Math.floor(this.sector_count / 0x100000000), true);
        }
        data[128 + 2] = 9; // sectores de 512 bytes
    }
    else if(cns === 2) // lista de espacios de nombres con identificador mayor que nsid
    {
        if(nsid < 1) dv.setUint32(0, 1, true);
    }
    else if(cns === 3) // descriptores: un UUID
    {
        data[0] = 3; data[1] = 16;
        text(4, 16, "v64-nvme-ns-0001");
    }
    else return done(INVALID_FIELD);
    this.to_guest(cmd, data);
    done(SUCCESS);
};

NVMeController.prototype.get_state = function()
{
    const queue = q => q && Object.values(q).map(Number);
    return [
        2, this.cc, this.csts, this.intms, this.aqa, this.asq, this.acq,
        this.sq.map(queue), this.cq.map(queue), this.msix_table, this.msix_pending, this.irq_raised, this.bar0_base,
        [...this.pending], this.disk,
    ];
};

NVMeController.prototype.set_state = function(state)
{
    if(state[0] !== 2) return; // estados de la version anterior
    let sq, cq, base, pending, disk;
    [, this.cc, this.csts, this.intms, this.aqa, this.asq, this.acq, sq, cq, this.msix_table, this.msix_pending,
     this.irq_raised, base, pending, disk] = state;
    if(this.disk && disk) this.disk.set_state(disk);
    this.generation++;
    this.sq = sq.map(q => q && { addr: q[0], size: q[1], head: q[2], tail: q[3], cq: q[4] });
    this.cq = cq.map(q => q && { addr: q[0], size: q[1], head: q[2], tail: q[3], phase: q[4], irq: !!q[5], vector: q[6] });
    if(base !== this.bar0_base) this.remap_mmio(this.bar0_base, base);
    this.pending = new Set();
    for(const [id, bytes] of pending) this.sq[id] && this.execute(this.sq[id], id, bytes.slice());
    this.schedule();
};
