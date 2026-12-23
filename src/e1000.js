import { dbg_log } from "./log.js";
import { LOG_NET } from "./const.js";
import { format_mac } from "./ne2k.js";

// For Types Only
import { CPU } from "./cpu.js";
import { BusConnector } from "./bus.js";

// Tarjeta de red Intel PRO/1000 MT (82540EM), la misma que emulan QEMU y VirtualBox: Windows Vista y 7 traen su
// controlador. Referencia: "PCI/PCI-X Family of Gigabit Ethernet Controllers Software Developer's Manual" (Intel).

const PCI_ID = 0x0E << 3;
const MMIO_BASE = 0xFE600000;
const MMIO_SIZE = 0x20000;
const IO_BASE = 0xD100;
const IO_SIZE = 64;

const CTRL = 0x0000, STATUS = 0x0008, EECD = 0x0010, EERD = 0x0014, MDIC = 0x0020, VET = 0x0038;
const ICR = 0x00C0, ICS = 0x00C8, IMS = 0x00D0, IMC = 0x00D8;
const RCTL = 0x0100, TCTL = 0x0400, PBA = 0x1000;
const RDBAL = 0x2800, RDLEN = 0x2808, RDH = 0x2810, RDT = 0x2818;
const TDBAL = 0x3800, TDLEN = 0x3808, TDH = 0x3810, TDT = 0x3818;
const STATS = 0x4000, STATS_END = 0x4100;
const MPC = 0x4010, GPRC = 0x4074, BPRC = 0x4078, MPRC = 0x407C, GPTC = 0x4080, GORCL = 0x4088, GOTCL = 0x4090;
const TORL = 0x40C0, TOTL = 0x40C8, TPR = 0x40D0, TPT = 0x40D4, TSCTC = 0x40F8;
const MTA = 0x5200, RAL0 = 0x5400, RAH0 = 0x5404, VFTA = 0x5600;

const CTRL_RST = 1 << 26, CTRL_VME = 1 << 30, CTRL_PHY_RST = 1 << 31;
const STATUS_LU = 2, STATUS_BITS = 0x80080781; // duplex completo, 1 Gb/s
const EECD_SK = 1, EECD_CS = 2, EECD_DI = 4, EECD_DO = 8, EECD_REQ = 0x40, EECD_GNT = 0x80, EECD_PRESENT = 0x100;
const INT_TXDW = 1, INT_TXQE = 2, INT_LSC = 4, INT_RXDMT0 = 0x10, INT_RXO = 0x40, INT_RXT0 = 0x80, INT_MDAC = 0x200;
const RCTL_EN = 2, RCTL_UPE = 8, RCTL_MPE = 0x10, RCTL_LPE = 0x20, RCTL_BAM = 1 << 15, RCTL_VFE = 1 << 18,
    RCTL_BSEX = 1 << 25, RCTL_SECRC = 1 << 26;
const TCTL_EN = 2;

// ordenes de un descriptor de transmision
const TX_EOP = 1 << 24, TX_IC = 1 << 26, TX_TSE = 1 << 26, TX_RS = 1 << 27, TX_RPS = 1 << 28, TX_DEXT = 1 << 29, TX_VLE = 1 << 30;
const TX_DATA = 1 << 20;
const RXD_DD = 1, RXD_EOP = 2, RXD_IXSM = 4, RXD_VP = 8;

const FIFO_SIZE = 48 * 1024;
const LINK_DELAY = 500;

// PHY Marvell 88E1011
const PHY_CTRL = 0, PHY_STATUS = 1;
const PHY_ANEG_DONE = 0x20, PHY_LINK = 4;
const PHY_DEFAULTS = {
    0: 0x1140, 1: 0x7949 | PHY_ANEG_DONE | PHY_LINK, 2: 0x0141, 3: 0x0C20, 4: 0x0DE1, 5: 0x41E0, 9: 0x0E00, 10: 0x3C00,
    15: 0x3000, 16: 0x0360, 17: 0xAC00, 20: 0x0D60,
};
const PHY_WRITABLE = [0, 4, 7, 9, 16, 18, 20, 29, 30];

/**
 * @constructor
 * @param {CPU} cpu
 * @param {BusConnector} bus
 */
export function E1000(cpu, bus)
{
    this.cpu = cpu;
    this.bus = bus;
    this.id = 0;
    this.mac = Uint8Array.of(0x00, 0x22, 0x15, Math.random() * 255, Math.random() * 255, Math.random() * 255);
    this.regs = new Int32Array(MMIO_SIZE >> 2);
    this.phy = new Uint16Array(32);
    this.link_timer = undefined;
    this.reset();
    this.bus.send("net" + this.id + "-mac", format_mac(this.mac));

    const pci_space = new Array(256).fill(0);
    const set = (offset, ...bytes) => bytes.forEach((b, i) => pci_space[offset + i] = b);
    set(0x00, 0x86, 0x80, 0x0E, 0x10, 0x07, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x02);
    set(0x10, 0x00, 0x00, 0x60, 0xFE);                 // BAR0: memoria
    set(0x14, IO_BASE & 0xFF | 1, IO_BASE >> 8, 0, 0); // BAR1: puertos
    set(0x2C, 0x86, 0x80, 0x1E, 0x00);                 // PRO/1000 MT Desktop Adapter
    set(0x3C, 11, 1);

    this.mmio_base = MMIO_BASE;
    cpu.devices.pci.register_device({
        pci_id: PCI_ID,
        pci_space,
        pci_bars: [{ size: MMIO_SIZE, on_remap: (from, to) =>
        {
            cpu.io.mmap_unregister(from >>> 0, MMIO_SIZE);
            this.register_mmio(to);
        } }, { size: IO_SIZE }],
        name: "e1000",
    });
    this.register_mmio(MMIO_BASE);

    // acceso indirecto por puertos: direccion y dato (los controladores reinician la tarjeta por aqui)
    this.io_address = 0;
    cpu.io.register_read(IO_BASE, this, undefined, undefined, () => this.io_address);
    cpu.io.register_write(IO_BASE, this, undefined, undefined, value => { this.io_address = value; });
    cpu.io.register_read(IO_BASE + 4, this, undefined, undefined, () => this.read32(this.io_address & MMIO_SIZE - 4));
    cpu.io.register_write(IO_BASE + 4, this, undefined, undefined, value => this.write32(this.io_address & MMIO_SIZE - 4, value));

    this.bus.register("net" + this.id + "-receive", data => this.receive(data), this);
}

E1000.prototype.register_mmio = function(base)
{
    this.mmio_base = base >>> 0;
    this.cpu.io.mmap_register(this.mmio_base, MMIO_SIZE,
        addr => this.read32(addr - this.mmio_base & ~3) >>> (addr & 3) * 8 & 0xFF,
        () => dbg_log("e1000: escritura de 8 bits sin efecto", LOG_NET), // el chip solo admite 32 bits
        addr => this.read32(addr - this.mmio_base & ~3),
        (addr, value) => this.write32(addr - this.mmio_base & ~3, value));
};

/** Reinicio completo (encendido o CTRL.RST) */
E1000.prototype.reset = function()
{
    this.regs.fill(0);
    this.reset_phy();
    const r = this.regs;
    r[CTRL >> 2] = 0x00140240;
    r[STATUS >> 2] = STATUS_BITS | STATUS_LU;
    r[PBA >> 2] = 0x00100030;
    r[VET >> 2] = 0x8100;
    r[RAL0 >> 2] = this.mac[0] | this.mac[1] << 8 | this.mac[2] << 16 | this.mac[3] << 24;
    r[RAH0 >> 2] = this.mac[4] | this.mac[5] << 8 | 1 << 31;

    this.rx_queue = [];          // tramas a la espera de descriptores (la memoria interna del chip)
    this.rx_queue_bytes = 0;
    this.tx_parts = [];          // trama a medio enviar
    this.tx_first = null;        // opciones de su primer descriptor
    this.tx_context = [new Uint8Array(16), new Uint8Array(16)]; // [sumas, segmentacion]
    this.eeprom_state = [0, 0, 0, 0]; // [bits recibidos, valor, bits por enviar, dato]
    this.update_irq();
};

E1000.prototype.reset_phy = function()
{
    clearTimeout(this.link_timer);
    this.phy.fill(0);
    for(const k in PHY_DEFAULTS) this.phy[k] = PHY_DEFAULTS[k];
};

E1000.prototype.update_irq = function()
{
    const level = !!(this.regs[ICR >> 2] & this.regs[IMS >> 2]);
    if(level === !!this.irq_raised) return;
    this.irq_raised = level;
    if(level) this.cpu.devices.pci.raise_irq(PCI_ID);
    else this.cpu.devices.pci.lower_irq(PCI_ID);
};

E1000.prototype.interrupt = function(cause)
{
    this.regs[ICR >> 2] |= cause;
    this.update_irq();
};

E1000.prototype.read32 = function(offset)
{
    const r = this.regs, value = r[offset >> 2];
    switch(offset)
    {
        case ICR:
            r[ICR >> 2] = 0;
            this.update_irq();
            return value;
        case ICS: case IMC:
            return 0;
        case EECD:
            return value & (EECD_SK | EECD_CS | EECD_DI | EECD_REQ) | EECD_PRESENT |
                (value & EECD_REQ ? EECD_GNT : 0) | (this.eeprom_state[3] ? EECD_DO : 0);
    }
    if(offset >= STATS && offset < STATS_END) r[offset >> 2] = 0; // los contadores se borran al leerlos
    return value;
};

E1000.prototype.write32 = function(offset, value)
{
    const r = this.regs, i = offset >> 2;
    switch(offset)
    {
        case CTRL:
            if(value & CTRL_RST) { this.reset(); return; }
            if(value & CTRL_PHY_RST) { this.reset_phy(); this.set_link(false); this.negotiate(); }
            r[i] = value & ~CTRL_PHY_RST;
            break;
        case STATUS: break;
        case EECD: this.write_eecd(value); break;
        case EERD:
            if(value & 1) r[i] = value & 0xFF00 | 0x10 | this.eeprom_word(value >> 8 & 0xFF) << 16;
            break;
        case MDIC: this.write_mdic(value); break;
        case ICR: r[i] &= ~value; this.update_irq(); break;
        case ICS: this.interrupt(value); break;
        case IMS: r[i] |= value; this.update_irq(); break;
        case IMC: r[IMS >> 2] &= ~value; this.update_irq(); break;
        case RCTL: case RDT:
            r[i] = offset === RDT ? value & 0xFFFF : value;
            this.deliver();
            break;
        case TCTL: case TDT:
            r[i] = offset === TDT ? value & 0xFFFF : value;
            this.transmit();
            break;
        case RDBAL: case TDBAL: r[i] = value & ~0xF; break;
        case RDLEN: case TDLEN: r[i] = value & 0xFFF80; break;
        case RDH: case TDH: r[i] = value & 0xFFFF; break;
        default:
            if(offset < STATS || offset >= STATS_END) r[i] = value;
    }
};

// ---- EEPROM y PHY ----

E1000.prototype.eeprom_word = function(index)
{
    if(index < 3) return this.mac[index * 2] | this.mac[index * 2 + 1] << 8;
    const words = {
        0x05: 0xFFFF, 0x08: 0x3000, 0x09: 0x1000, 0x0A: 0x6403, 0x0B: 0x001E, 0x0C: 0x8086, 0x0D: 0x100E, 0x0E: 0x8086,
        0x0F: 0x3040, 0x10: 0x0008, 0x11: 0x2000, 0x12: 0x7E14, 0x13: 0x0048, 0x14: 0x1000, 0x15: 0x00D8, 0x17: 0x2700,
        0x21: 0x7863,
    };
    if(index === 0x3F) // la suma de las 64 palabras tiene que dar 0xBABA
    {
        let sum = 0;
        for(let i = 0; i < 0x3F; i++) sum += this.eeprom_word(i);
        return 0xBABA - sum & 0xFFFF;
    }
    return words[index] || 0;
};

/** EEPROM Microwire de 64 palabras, bit a bit: 1, orden (2 bits), direccion (6) y 16 bits de vuelta */
E1000.prototype.write_eecd = function(value)
{
    const old = this.regs[EECD >> 2], s = this.eeprom_state;
    this.regs[EECD >> 2] = value;
    if(!(value & EECD_CS)) { s.fill(0); return; }
    if(!(old & EECD_CS)) s.fill(0);
    if(!(value & EECD_SK) || old & EECD_SK) return; // solo cuenta el flanco de subida
    if(s[2])
    {
        s[2]--;
        s[3] = s[1] >> s[2] & 1;
        return;
    }
    const bit = value & EECD_DI ? 1 : 0;
    if(!s[0] && !bit) return; // a la espera del bit de inicio
    s[1] = s[1] << 1 | bit;
    if(++s[0] < 9) return;
    const opcode = s[1] >> 6 & 3, address = s[1] & 0x3F;
    s[0] = s[1] = 0;
    s[3] = 0;
    if(opcode === 2) { s[1] = this.eeprom_word(address); s[2] = 16; } // solo lectura: no hay grabacion
};

E1000.prototype.write_mdic = function(value)
{
    const reg = value >> 16 & 0x1F, op = value >> 26 & 3, phy = value >> 21 & 0x1F;
    let data = value & 0xFFFF, error = 0;
    if(phy !== 1) error = 1 << 30;
    else if(op === 2) data = this.phy[reg];
    else if(op === 1 && PHY_WRITABLE.includes(reg)) this.write_phy(reg, data);
    this.regs[MDIC >> 2] = value & 0x23FF0000 | data | error | 1 << 28;
    if(value & 1 << 29) this.interrupt(INT_MDAC);
};

E1000.prototype.write_phy = function(reg, value)
{
    if(reg !== PHY_CTRL) { this.phy[reg] = value; return; }
    if(value & 0x8000) this.reset_phy();
    else this.phy[PHY_CTRL] = value & ~0x0200;
    if(value & 0x8200 && this.phy[PHY_CTRL] & 0x1000)
    {
        this.set_link(false);
        this.negotiate();
    }
};

E1000.prototype.set_link = function(up)
{
    if(up) { this.phy[PHY_STATUS] |= PHY_LINK | PHY_ANEG_DONE; this.regs[STATUS >> 2] |= STATUS_LU; }
    else { this.phy[PHY_STATUS] &= ~(PHY_LINK | PHY_ANEG_DONE); this.regs[STATUS >> 2] &= ~STATUS_LU; }
};

/** El enlace vuelve al cabo de un momento, con su interrupcion: hay controladores que la esperan */
E1000.prototype.negotiate = function()
{
    clearTimeout(this.link_timer);
    this.link_timer = setTimeout(() =>
    {
        this.set_link(true);
        this.interrupt(INT_LSC);
        this.deliver();
    }, LINK_DELAY);
};

// ---- Transmision ----

E1000.prototype.count = function(reg, n)
{
    this.regs[reg >> 2] = this.regs[reg >> 2] + n | 0;
};

E1000.prototype.count64 = function(reg, n)
{
    const low = (this.regs[reg >> 2] >>> 0) + n;
    this.regs[reg >> 2] = low | 0;
    if(low > 0xFFFFFFFF) this.regs[(reg >> 2) + 1]++;
};

E1000.prototype.transmit = function()
{
    const r = this.regs, count = r[TDLEN >> 2] >> 4;
    if(!(r[TCTL >> 2] & TCTL_EN) || !count || r[TDH >> 2] >= count || r[TDT >> 2] >= count) return;
    if(r[TDH >> 2] === r[TDT >> 2]) return;
    let cause = 0;
    while(r[TDH >> 2] !== r[TDT >> 2])
    {
        const address = (r[TDBAL >> 2] >>> 0) + r[TDH >> 2] * 16;
        const bytes = this.cpu.read_blob(address, 16).slice(), d = new DataView(bytes.buffer);
        const command = d.getUint32(8, true);
        if((command & (TX_DEXT | TX_DATA)) === TX_DEXT) this.tx_context[command & TX_TSE ? 1 : 0] = bytes;
        else this.transmit_data(d, command);
        if(command & (TX_RS | TX_RPS))
        {
            this.cpu.write_blob(Uint8Array.of(bytes[12] | RXD_DD), address + 12);
            cause |= INT_TXDW;
        }
        r[TDH >> 2] = (r[TDH >> 2] + 1) % count;
    }
    this.interrupt(cause | INT_TXQE);
};

E1000.prototype.transmit_data = function(d, command)
{
    const extended = !!(command & TX_DEXT);
    const address = d.getUint32(0, true), length = command & (extended ? 0xFFFFF : 0xFFFF);
    if(!this.tx_first)
    {
        this.tx_first = { extended, segment: extended && !!(command & TX_TSE), sums: extended ? d.getUint8(13) & 3 : 0 };
    }
    if(length) this.tx_parts.push(this.cpu.read_blob(address, length).slice());
    if(!(command & TX_EOP)) return;

    const first = this.tx_first, parts = this.tx_parts;
    this.tx_first = null;
    this.tx_parts = [];
    let frame = parts[0] || new Uint8Array(0);
    if(parts.length > 1)
    {
        frame = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
        let at = 0;
        for(const p of parts) { frame.set(p, at); at += p.length; }
    }
    if(frame.length < 14) return;
    const tag = command & TX_VLE && this.regs[CTRL >> 2] & CTRL_VME ? d.getUint16(14, true) : -1;

    if(first.segment) this.transmit_segments(frame, first.sums, tag);
    else
    {
        if(first.extended) this.transmit_sums(frame, first.sums, this.tx_context[0]);
        else if(command & TX_IC) checksum(frame, d.getUint8(13), 0, d.getUint8(10));
        this.send(frame, tag);
    }
};

/** Sumas de IP (bit 0) y de TCP o UDP (bit 1) que pide el descriptor de contexto */
E1000.prototype.transmit_sums = function(frame, sums, context)
{
    const c = new DataView(context.buffer, context.byteOffset, 16);
    if(sums & 2) checksum(frame, context[4], c.getUint16(6, true), context[5]);
    if(sums & 1) checksum(frame, context[0], c.getUint16(2, true), context[1]);
};

/** Segmentacion TCP: el sistema entrega hasta 64 KB con una sola cabecera */
E1000.prototype.transmit_segments = function(data, sums, tag)
{
    const context = this.tx_context[1], c = new DataView(context.buffer, context.byteOffset, 16);
    const ip = context[0], transport = context[4], tcp = context[11] & 1, ipv4 = context[11] & 2;
    const header = context[13], mss = c.getUint16(14, true);
    if(!mss || header < transport + 8 || data.length < header) { dbg_log("e1000: segmentacion incorrecta", LOG_NET); return; }

    for(let at = header, n = 0; at < data.length || !n; at += mss, n++)
    {
        const payload = data.subarray(at, at + mss), last = at + mss >= data.length;
        const frame = new Uint8Array(header + payload.length), v = new DataView(frame.buffer);
        frame.set(data.subarray(0, header));
        frame.set(payload, header);
        if(ipv4)
        {
            v.setUint16(ip + 2, frame.length - ip);
            v.setUint16(ip + 4, v.getUint16(ip + 4) + n);
        }
        else v.setUint16(ip + 4, frame.length - ip - 40);
        const length = frame.length - transport;
        if(tcp)
        {
            v.setUint32(transport + 4, v.getUint32(transport + 4) + at - header);
            if(!last) frame[transport + 13] &= ~9; // FIN y PSH, solo en el ultimo
        }
        else v.setUint16(transport + 4, length);
        if(sums & 2)
        {
            // el sistema deja la suma de la pseudocabecera sin la longitud
            const sum = v.getUint16(context[5]) + length;
            v.setUint16(context[5], (sum & 0xFFFF) + (sum >> 16));
        }
        this.transmit_sums(frame, sums, context);
        this.send(frame, tag);
    }
    this.count(TSCTC, 1);
};

E1000.prototype.send = function(frame, tag)
{
    if(tag >= 0)
    {
        const tagged = new Uint8Array(frame.length + 4);
        tagged.set(frame.subarray(0, 12));
        new DataView(tagged.buffer).setUint32(12, (this.regs[VET >> 2] & 0xFFFF) << 16 | tag);
        tagged.set(frame.subarray(12), 16);
        frame = tagged;
    }
    this.count(TPT, 1); this.count(GPTC, 1);
    this.count64(TOTL, frame.length + 4); this.count64(GOTCL, frame.length + 4);
    if((this.phy[PHY_CTRL] & 0x4000) !== 0) { this.receive(frame); return; } // bucle interno, para diagnostico
    this.bus.send("net" + this.id + "-send", frame);
    this.bus.send("eth-transmit-end", [frame.length]);
};

/** Suma de comprobacion de internet de frame[start..end], escrita en `at`. Con end = 0, hasta el final */
function checksum(frame, start, end, at)
{
    const n = end && end < frame.length ? end + 1 : frame.length;
    if(at + 1 >= n || start >= n) return;
    let sum = 0, i = start;
    for(; i + 1 < n; i += 2) sum += frame[i] << 8 | frame[i + 1];
    if(i < n) sum += frame[i] << 8;
    while(sum > 0xFFFF) sum = (sum & 0xFFFF) + (sum >>> 16);
    sum = ~sum & 0xFFFF || 0xFFFF; // 0 significa "sin suma" en UDP; en los demas casos equivale
    frame[at] = sum >> 8;
    frame[at + 1] = sum;
}

// ---- Recepcion ----

E1000.prototype.accepts = function(frame)
{
    const r = this.regs, rctl = r[RCTL >> 2];
    if(rctl & RCTL_VFE && (frame[12] << 8 | frame[13]) === (r[VET >> 2] & 0xFFFF))
    {
        const vlan = (frame[14] << 8 | frame[15]) & 0xFFF;
        if(!(r[(VFTA >> 2) + (vlan >> 5)] >>> (vlan & 31) & 1)) return false;
    }
    const multicast = frame[0] & 1;
    if(multicast)
    {
        if(rctl & RCTL_BAM && frame[0] === 0xFF && frame.subarray(0, 6).every(b => b === 0xFF)) return true;
        if(rctl & RCTL_MPE) return true;
    }
    else if(rctl & RCTL_UPE) return true;

    const low = frame[0] | frame[1] << 8 | frame[2] << 16 | frame[3] << 24, high = frame[4] | frame[5] << 8;
    for(let i = 0; i < 16; i++)
    {
        const h = r[(RAH0 >> 2) + i * 2];
        if(h < 0 && (h & 0xFFFF) === high && r[(RAL0 >> 2) + i * 2] === low) return true;
    }
    if(!multicast) return false;
    const hash = high >> [4, 3, 2, 0][rctl >> 12 & 3] & 0xFFF;
    return !!(r[(MTA >> 2) + (hash >> 5)] >>> (hash & 31) & 1);
};

E1000.prototype.receive = function(data)
{
    const r = this.regs, rctl = r[RCTL >> 2];
    this.bus.send("eth-receive-end", [data.length]);
    if(!(rctl & RCTL_EN) || !(r[STATUS >> 2] & STATUS_LU) || data.length < 14 || !this.accepts(data)) return;
    if(data.length > (rctl & RCTL_LPE ? 16384 : 1522) - 4) { this.count(0x40AC, 1); return; } // ROC
    if(this.rx_queue_bytes + data.length > FIFO_SIZE)
    {
        this.count(MPC, 1);
        this.interrupt(INT_RXO);
        return;
    }
    this.rx_queue.push(new Uint8Array(data));
    this.rx_queue_bytes += data.length;
    this.deliver();
};

/** Pasa las tramas pendientes a los descriptores que haya libres */
E1000.prototype.deliver = function()
{
    const r = this.regs, rctl = r[RCTL >> 2], count = r[RDLEN >> 2] >> 4;
    if(!this.rx_queue.length || !(rctl & RCTL_EN) || !count || r[RDH >> 2] >= count) return;
    const buffer_size = (2048 >> (rctl >> 16 & 3)) * (rctl & RCTL_BSEX ? 16 : 1);
    let cause = 0;

    while(this.rx_queue.length)
    {
        let frame = this.rx_queue[0], status = RXD_DD | RXD_IXSM, tag = 0;
        const raw_length = frame.length;
        if(r[CTRL >> 2] & CTRL_VME && (frame[12] << 8 | frame[13]) === (r[VET >> 2] & 0xFFFF))
        {
            tag = frame[14] << 8 | frame[15];
            status |= RXD_VP;
            const untagged = new Uint8Array(frame.length - 4);
            untagged.set(frame.subarray(0, 12));
            untagged.set(frame.subarray(16), 12);
            frame = untagged;
        }
        // relleno hasta 60 bytes y, si no se quita, hueco para el CRC (nadie lo comprueba)
        const length = Math.max(60, frame.length) + (rctl & RCTL_SECRC ? 0 : 4);
        const free = (r[RDT >> 2] - r[RDH >> 2] + count) % count;
        if(Math.ceil(length / buffer_size) > free) break;
        const padded = new Uint8Array(length);
        padded.set(frame);

        for(let at = 0; at < length; at += buffer_size)
        {
            const address = (r[RDBAL >> 2] >>> 0) + r[RDH >> 2] * 16;
            const d = new DataView(this.cpu.read_blob(address, 16).slice().buffer);
            const part = padded.subarray(at, at + buffer_size), buffer = d.getUint32(0, true);
            if(buffer || d.getUint32(4, true)) this.cpu.write_blob(part, buffer);
            const end = at + buffer_size >= length;
            d.setUint16(8, part.length, true);
            d.setUint16(10, 0, true);
            d.setUint8(12, end ? status | RXD_EOP : status);
            d.setUint8(13, 0);
            d.setUint16(14, tag, true);
            this.cpu.write_blob(new Uint8Array(d.buffer, 8, 8), address + 8);
            r[RDH >> 2] = (r[RDH >> 2] + 1) % count;
        }
        this.rx_queue.shift();
        this.rx_queue_bytes -= raw_length;

        this.count(TPR, 1); this.count(GPRC, 1);
        this.count64(TORL, raw_length + 4); this.count64(GORCL, raw_length + 4);
        if(frame[0] & 1) this.count(frame[0] === 0xFF ? BPRC : MPRC, 1);
        cause |= INT_RXT0;
        const left = (r[RDT >> 2] - r[RDH >> 2] + count) % count;
        if(left <= count >> (rctl >> 8 & 3) + 1) cause |= INT_RXDMT0;
    }
    if(cause) this.interrupt(cause);
};

// ---- Estado guardado ----

E1000.prototype.get_state = function()
{
    return [1, this.mac, this.regs, this.phy, this.io_address, this.irq_raised, this.eeprom_state,
        this.tx_context[0], this.tx_context[1]];
};

E1000.prototype.set_state = function(state)
{
    this.mac.set(state[1]);
    this.regs.set(state[2]);
    this.phy.set(state[3]);
    this.io_address = state[4];
    this.irq_raised = state[5];
    this.eeprom_state = state[6];
    this.tx_context = [state[7], state[8]];
    // las tramas a medias se pierden, como en un cable: los protocolos las repiten
    this.tx_parts = [];
    this.tx_first = null;
    this.rx_queue = [];
    this.rx_queue_bytes = 0;
    if(!(this.regs[STATUS >> 2] & STATUS_LU)) this.negotiate();
    this.bus.send("net" + this.id + "-mac", format_mac(this.mac));
};
