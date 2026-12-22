import { dbg_log } from "./log.js";
import { LOG_DISK } from "./const.js";

// For Types Only
import { CPU } from "./cpu.js";

// Controlador SATA AHCI 1.3 (Intel ICH9R) con un disco. Referencias: "Serial ATA AHCI 1.3.1" (Intel)
// y ATA8-ACS. Sin colas nativas (NCQ): no se anuncian ni en CAP ni en IDENTIFY.

const AHCI_ABAR_BASE = 0xFE900000;
const AHCI_PCI_ID = 0x0B << 3;
const ABAR_SIZE = 0x20000;

const CAP = 1 << 18 | 3 << 20 | 31 << 8; // solo AHCI, 6 Gb/s, 32 ordenes, 1 puerto
const SIGNATURE_ATA = 0x00000101;
const SSTS_CONNECTED = 0x133;

const GHC_HR = 1, GHC_IE = 2, GHC_AE = 0x80000000 | 0;
const CMD_ST = 1, CMD_SUD = 2, CMD_POD = 4, CMD_CLO = 8, CMD_FRE = 1 << 4, CMD_FR = 1 << 14, CMD_CR = 1 << 15;
const IS_DHRS = 1, IS_PSS = 2, IS_PCS = 1 << 6, IS_TFES = 1 << 30;
const SERR_DIAG_X = 1 << 26;
const ATA_OK = 0x50, ATA_ERROR = 0x51, ATA_ABORTED = 0x04, ATA_NOT_FOUND = 0x10;

/**
 * @constructor
 * @param {CPU} cpu
 * @param {*} disk_buffer
 */
export function AHCIController(cpu, disk_buffer)
{
    this.cpu = cpu;
    this.disk = disk_buffer;
    this.sector_count = disk_buffer ? Math.floor(disk_buffer.byteLength / 512) : 0;
    this.generation = 0; // sube al reiniciar: descarta respuestas del disco de antes
    this.reset();

    const pci_space = new Array(256).fill(0);
    const set = (offset, ...bytes) => bytes.forEach((b, i) => pci_space[offset + i] = b);
    set(0x00, 0x86, 0x80, 0x22, 0x29, 0x07, 0x00, 0x10, 0x00, 0x02, 0x01, 0x06, 0x01); // 82801IR (ICH9R) AHCI
    set(0x24, 0x00, 0x00, 0x90, 0xFE);          // BAR5
    set(0x2C, 0x86, 0x80, 0x22, 0x29);
    pci_space[0x34] = 0x40;
    set(0x3C, 11, 1);
    set(0x40, 0x05, 0x00, 0x80, 0x00);          // MSI de 64 bits

    this.abar_base = AHCI_ABAR_BASE;
    cpu.devices.pci.register_device({
        pci_id: AHCI_PCI_ID,
        pci_space,
        pci_bars: [undefined, undefined, undefined, undefined, undefined,
                   { size: ABAR_SIZE, on_remap: (from, to) => this.remap_mmio(from, to) }],
        name: "ahci",
    });
    this.register_mmio(this.abar_base);
}

AHCIController.prototype.reset = function()
{
    this.generation++;
    this.ghc = GHC_AE;
    this.is = 0;
    this.port_clb = 0;
    this.port_fb = 0;
    this.port_ie = 0;
    this.port_cmd = CMD_SUD | CMD_POD;
    this.port_ci = 0;
    this.current_slot = 0;
    this.port_sctl = 0;
    this.irq_raised = false;
    this.port_reset();
    this.port_is = 0;
};

/** COMRESET o reinicio por software: el disco presenta su firma */
AHCIController.prototype.port_reset = function()
{
    this.generation++;
    this.port_ci = 0;
    this.busy = false;     // hay una orden en el disco
    this.halted = false;   // error: espera a que el sistema reinicie el motor (ST)
    this.srst = false;
    this.port_tfd = this.disk ? ATA_OK | 0x01 << 8 : 0x7F;
    this.port_sig = this.disk ? SIGNATURE_ATA : -1;
    this.port_ssts = this.disk ? SSTS_CONNECTED : 0;
    this.port_serr = this.disk ? SERR_DIAG_X : 0;
    this.port_is = this.disk ? IS_PCS : 0;
};

AHCIController.prototype.register_mmio = function(base)
{
    this.abar_base = base >>> 0;
    this.cpu.io.mmap_register(this.abar_base, ABAR_SIZE,
        addr => this.read32((addr - this.abar_base & ~3)) >>> ((addr & 3) * 8) & 0xFF,
        (addr, value) =>
        {
            // los registros RW1C no se pueden recomponer leyendo: se escribe solo el byte
            this.write32((addr - this.abar_base & ~3), value << (addr & 3) * 8);
        },
        addr => this.read32(addr - this.abar_base >>> 0) | 0,
        (addr, value) => this.write32(addr - this.abar_base >>> 0, value | 0)
    );
};

AHCIController.prototype.remap_mmio = function(from, to)
{
    this.cpu.io.mmap_unregister(from >>> 0, ABAR_SIZE);
    this.register_mmio(to >>> 0);
};

AHCIController.prototype.read32 = function(off)
{
    switch(off)
    {
        case 0x00: return CAP;
        case 0x04: return this.ghc;
        case 0x08: return this.is;
        case 0x0C: return 1;          // PI: puerto 0
        case 0x10: return 0x00010300; // 1.3
        case 0x100: return this.port_clb;
        case 0x108: return this.port_fb;
        case 0x110: return this.port_is;
        case 0x114: return this.port_ie;
        case 0x118: return this.port_cmd | this.current_slot << 8;
        case 0x120: return this.port_tfd;
        case 0x124: return this.port_sig;
        case 0x128: return this.port_ssts;
        case 0x12C: return this.port_sctl;
        case 0x130: return this.port_serr;
        case 0x138: return this.port_ci;
        default: return 0;
    }
};

AHCIController.prototype.write32 = function(off, val)
{
    switch(off)
    {
        case 0x04:
            if(val & GHC_HR) this.reset();
            else this.ghc = val & GHC_IE | GHC_AE;
            break;
        case 0x08: this.is &= ~val; break;
        case 0x100: this.port_clb = val & ~0x3FF; break;
        case 0x108: this.port_fb = val & ~0xFF; break;
        case 0x110: this.port_is &= ~val; break;
        case 0x114: this.port_ie = val; break;
        case 0x118: this.write_port_cmd(val); break;
        case 0x12C:
            if((val & 0xF) === 1) { this.port_reset(); this.port_ssts = 0; }
            else if((this.port_sctl & 0xF) === 1) { this.port_reset(); this.send_d2h_fis(); }
            this.port_sctl = val;
            break;
        case 0x130:
            this.port_serr &= ~val;
            if(!(this.port_serr & SERR_DIAG_X)) this.port_is &= ~IS_PCS;
            break;
        case 0x138:
            if(this.port_cmd & CMD_ST) { this.port_ci |= val; this.run(); }
            break;
    }
    this.update_irq();
};

AHCIController.prototype.write_port_cmd = function(val)
{
    const old = this.port_cmd;
    let cmd = val & ~(CMD_CLO | CMD_FR | CMD_CR | 0x1F << 8);
    if(val & CMD_CLO) this.port_tfd &= ~0x88;
    if(cmd & CMD_FRE) cmd |= CMD_FR;
    if(cmd & CMD_ST) cmd |= CMD_CR;
    this.port_cmd = cmd;
    if(cmd & CMD_FRE && !(old & CMD_FRE) && !this.busy) this.send_d2h_fis();
    if(!(cmd & CMD_ST) && old & CMD_ST)
    {
        this.generation++;
        this.port_ci = 0;
        this.busy = this.halted = false;
        this.current_slot = 0;
    }
};

AHCIController.prototype.update_irq = function()
{
    if(this.port_is & this.port_ie) this.is |= 1;
    const level = !!(this.is && this.ghc & GHC_IE), pci = this.cpu.devices.pci;
    if(level === this.irq_raised) return;
    this.irq_raised = level;
    if(!level) pci.lower_irq(AHCI_PCI_ID);
    else if(!pci.send_msi(AHCI_PCI_ID)) pci.raise_irq(AHCI_PCI_ID);
};

AHCIController.prototype.write_fis = function(offset, bytes)
{
    if(this.port_cmd & CMD_FRE && this.port_fb) this.cpu.write_blob(Uint8Array.from(bytes), (this.port_fb >>> 0) + offset);
};

/** Registro del dispositivo al anfitrion: estado, error y (tras un reinicio) la firma */
AHCIController.prototype.send_d2h_fis = function()
{
    this.write_fis(0x40, [0x34, 0x40, this.port_tfd & 0xFF, this.port_tfd >> 8 & 0xFF, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
};

/** Ejecuta las ordenes pendientes, de una en una */
AHCIController.prototype.run = function()
{
    if(this.busy || this.halted || !this.port_ci) return;
    this.busy = true;
    const generation = this.generation;
    // fuera de la instruccion que ha escrito el registro
    Promise.resolve().then(() =>
    {
        if(generation !== this.generation) return;
        while(!(this.port_ci >>> this.current_slot & 1)) this.current_slot = this.current_slot + 1 & 31;
        this.execute(this.current_slot, generation);
    });
};

AHCIController.prototype.execute = function(slot, generation)
{
    const header_addr = (this.port_clb >>> 0) + slot * 32;
    const header = new DataView(this.cpu.read_blob(header_addr, 16).slice().buffer);
    const prd_count = header.getUint16(2, true), table = header.getUint32(8, true) & ~0x7F;
    const fis = this.cpu.read_blob(table >>> 0, 64).slice();

    const finish = (transferred, pio) =>
    {
        if(generation !== this.generation) return;
        this.cpu.write_blob(new Uint8Array(Uint32Array.of(transferred).buffer), header_addr + 4);
        this.port_tfd = ATA_OK;
        if(pio) this.write_fis(0x20, [0x5F, 0x60, 0x58, 0, fis[4], fis[5], fis[6], fis[7], fis[8], fis[9], fis[10], 0,
                                      fis[12], fis[13], 0, ATA_OK, transferred & 0xFF, transferred >> 8 & 0xFF, 0, 0]);
        else this.send_d2h_fis();
        this.complete(slot, pio ? IS_PSS : IS_DHRS);
    };
    const fail = error =>
    {
        if(generation !== this.generation) return;
        this.port_tfd = ATA_ERROR | error << 8;
        this.send_d2h_fis();
        this.busy = false;
        this.halted = true; // CI conserva la orden que ha fallado
        this.port_is |= IS_TFES | IS_DHRS;
        this.update_irq();
    };

    if(fis[0] !== 0x27) return fail(ATA_ABORTED);
    if(!(fis[1] & 0x80))
    {
        // Registro de control: SRST a 1 y luego a 0 reinicia el disco
        const srst = !!(fis[15] & 4), was = this.srst;
        this.srst = srst;
        if(!srst && was) { this.port_sig = SIGNATURE_ATA; this.port_tfd = ATA_OK | 1 << 8; this.send_d2h_fis(); }
        this.complete(slot, srst ? 0 : IS_DHRS);
        return;
    }

    const cmd = fis[2];
    const lba28 = fis[4] | fis[5] << 8 | fis[6] << 16 | (fis[7] & 0xF) << 24;
    const lba48 = (fis[4] | fis[5] << 8 | fis[6] << 16) + (fis[8] + fis[9] * 0x100 + fis[10] * 0x10000) * 0x1000000;
    const ext = [0x24, 0x25, 0x29, 0x34, 0x35, 0x39, 0x3D, 0x42, 0xEA].includes(cmd);
    const lba = ext ? lba48 : lba28;
    const sectors = ext ? (fis[12] | fis[13] << 8) || 65536 : fis[12] || 256;

    switch(cmd)
    {
        case 0xEC: // IDENTIFY DEVICE
            finish(this.scatter(table, prd_count, this.identify()), true);
            break;
        case 0x20: case 0x24: case 0x29: case 0xC4: // READ SECTORS / MULTIPLE (PIO)
        case 0xC8: case 0x25:                       // READ DMA
            if(lba + sectors > this.sector_count) return fail(ATA_NOT_FOUND);
            this.disk.get(lba * 512, sectors * 512, data =>
            {
                if(generation !== this.generation) return;
                finish(this.scatter(table, prd_count, data), cmd !== 0xC8 && cmd !== 0x25);
            });
            break;
        case 0x30: case 0x34: case 0x39: case 0xC5: // WRITE SECTORS / MULTIPLE (PIO)
        case 0xCA: case 0x35: case 0x3D:            // WRITE DMA (3D: FUA)
            if(lba + sectors > this.sector_count) return fail(ATA_NOT_FOUND);
            this.disk.set(lba * 512, this.gather(table, prd_count, sectors * 512), () => finish(sectors * 512, false));
            break;
        case 0x40: case 0x42: // READ VERIFY
            if(lba + sectors > this.sector_count) return fail(ATA_NOT_FOUND);
            finish(0, false);
            break;
        case 0xE7: case 0xEA: // FLUSH CACHE
        case 0xEF: case 0xC6: // SET FEATURES, SET MULTIPLE MODE
        case 0xE0: case 0xE1: case 0xE2: case 0xE3: case 0xE5: // energia
        case 0x91: case 0x10:
            finish(0, false);
            break;
        default:
            dbg_log("AHCI: orden ATA sin implementar " + cmd.toString(16), LOG_DISK);
            fail(ATA_ABORTED);
    }
};

AHCIController.prototype.complete = function(slot, irq)
{
    this.port_ci &= ~(1 << slot);
    this.current_slot = slot + 1 & 31;
    this.busy = false;
    this.port_is |= irq;
    this.update_irq();
    this.run();
};

AHCIController.prototype.prdt = function(table, count)
{
    const list = [], dv = new DataView(this.cpu.read_blob((table >>> 0) + 0x80, count * 16).slice().buffer);
    for(let i = 0; i < count; i++) list.push([dv.getUint32(i * 16, true), (dv.getUint32(i * 16 + 12, true) & 0x3FFFFF) + 1]);
    return list;
};

AHCIController.prototype.scatter = function(table, count, data)
{
    let pos = 0;
    for(const [addr, size] of this.prdt(table, count))
    {
        const n = Math.min(size, data.length - pos);
        if(n <= 0) break;
        this.cpu.write_blob(data.subarray(pos, pos + n), addr);
        pos += n;
    }
    return pos;
};

AHCIController.prototype.gather = function(table, count, length)
{
    const data = new Uint8Array(length);
    let pos = 0;
    for(const [addr, size] of this.prdt(table, count))
    {
        const n = Math.min(size, length - pos);
        if(n <= 0) break;
        data.set(this.cpu.read_blob(addr, n), pos);
        pos += n;
    }
    return data;
};

AHCIController.prototype.identify = function()
{
    const w = new Uint16Array(256), n = this.sector_count, n28 = Math.min(n, 0x0FFFFFFF);
    const cylinders = Math.min(16383, Math.floor(n / (16 * 63)) || 1);
    const text = (at, words, str) =>
    {
        for(let i = 0; i < words; i++) w[at + i] = (str.charCodeAt(i * 2) || 32) << 8 | (str.charCodeAt(i * 2 + 1) || 32);
    };
    w[0] = 0x0040; w[1] = w[54] = cylinders; w[3] = w[55] = 16; w[6] = w[56] = 63;
    text(10, 10, "V64-AHCI-0"); text(23, 4, "1.0"); text(27, 20, "v64 SATA HD");
    w[47] = 0x8010; w[49] = 0x0F00; w[50] = 0x4000; w[53] = 7;  // LBA, DMA e IORDY
    const chs = cylinders * 16 * 63;
    w[57] = chs; w[58] = chs >>> 16;
    w[59] = 0x0110; w[60] = n28; w[61] = n28 >>> 16;
    w[63] = 0x0007; w[64] = 0x0003; w[65] = w[66] = w[67] = w[68] = 120;
    w[76] = 0x000E;                                 // SATA 1, 2 y 3; sin NCQ
    w[80] = 0x01F0;                                 // ATA-4 a ATA8
    w[82] = w[85] = 1 << 14 | 1 << 5;               // NOP, cache de escritura
    w[83] = w[86] = 1 << 14 | 1 << 13 | 1 << 12 | 1 << 10; // FLUSH, FLUSH EXT, LBA de 48 bits
    w[84] = w[87] = 1 << 14;
    w[88] = 0x407F;                                 // UDMA 6
    w[100] = n; w[101] = Math.floor(n / 0x10000); w[102] = Math.floor(n / 0x100000000);
    w[217] = 1;                                     // sin rotacion (SSD)
    return new Uint8Array(w.buffer);
};

AHCIController.prototype.get_state = function()
{
    // Una orden a medias se repite entera al restaurar: CI todavia la conserva
    return [
        this.ghc, this.is, this.port_clb, this.port_fb, this.port_is, this.port_ie, this.port_cmd, this.port_tfd,
        this.port_sctl, this.abar_base, this.port_sig, this.port_ssts, this.port_serr, this.port_ci,
        this.current_slot, this.halted, this.srst, this.irq_raised, this.disk,
    ];
};

AHCIController.prototype.set_state = function(state)
{
    if(state.length < 19) return; // estados de la version anterior, que ningun sistema podia usar
    let base, disk;
    [this.ghc, this.is, this.port_clb, this.port_fb, this.port_is, this.port_ie, this.port_cmd, this.port_tfd,
     this.port_sctl, base, this.port_sig, this.port_ssts, this.port_serr, this.port_ci,
     this.current_slot, this.halted, this.srst, this.irq_raised, disk] = state;
    if(this.disk && disk) this.disk.set_state(disk);
    if(base !== this.abar_base) this.remap_mmio(this.abar_base, base);
    this.generation++;
    this.busy = false;
    this.run();
};
