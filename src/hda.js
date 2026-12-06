import { dbg_log } from "./log.js";
import { LOG_PCI } from "./const.js";

// For Types Only
import { CPU } from "./cpu.js";

const HDA_BAR0_BASE = 0xFE700000;
const HDA_IRQ = 11;

/**
 * Browser-side Intel HD Audio Controller (ICH6 HDA, PCI 00:0D.0, BAR0 0xFE700000).
 *
 * @constructor
 * @param {CPU} cpu
 */
export function HDAController(cpu)
{
    this.cpu = cpu;
    this.bar0_base = HDA_BAR0_BASE;

    this.gctl = 0;
    this.wakeen = 0;
    this.statests = 0x0001; // Codec 0 present
    this.intctl = 0;
    this.intsts = 0;
    this.corblbase = 0;
    this.corbubase = 0;
    this.corbwp = 0;
    this.corbrp = 0;
    this.corbctl = 0;
    this.corbsts = 0;
    this.rirblbase = 0;
    this.rirbubase = 0;
    this.rirbwp = 0;
    this.rintcnt = 0;
    this.rirbctl = 0;
    this.rirbsts = 0;
    this.icw = 0;
    this.irr = 0;
    this.ics = 0;

    this.streams = [
        { ctl: 0, lpib: 0, cbl: 0, lvi: 0, fmt: 0, bdpl: 0, bdpu: 0 }, // Input 0
        { ctl: 0, lpib: 0, cbl: 0, lvi: 0, fmt: 0, bdpl: 0, bdpu: 0 }, // Output 0
    ];

    const pci_space = new Array(256).fill(0);
    // 00:0D.0 Audio device: Intel 82801FB/FBM/FR/FW/FRW (ICH6) High Definition Audio
    pci_space[0x00] = 0x86; pci_space[0x01] = 0x80;
    pci_space[0x02] = 0x68; pci_space[0x03] = 0x26;
    pci_space[0x04] = 0x07; pci_space[0x05] = 0x00;
    pci_space[0x06] = 0x10; pci_space[0x07] = 0x00;
    // Class 0x040300 (HD Audio)
    pci_space[0x08] = 0x01; pci_space[0x09] = 0x00; pci_space[0x0A] = 0x03; pci_space[0x0B] = 0x04;
    // BAR0 = 0xFE700004 (64-bit MMIO, 16 KB)
    pci_space[0x10] = 0x04; pci_space[0x11] = 0x00; pci_space[0x12] = 0x70; pci_space[0x13] = 0xFE;
    pci_space[0x34] = 0x40;
    pci_space[0x3C] = HDA_IRQ; pci_space[0x3D] = 0x01;
    // MSI 64-bit capability at 0x40
    pci_space[0x40] = 0x05; pci_space[0x41] = 0x00;
    pci_space[0x42] = 0x80; pci_space[0x43] = 0x00;

    cpu.devices.pci.register_device({
        pci_id: 0x0D << 3,
        pci_space,
        pci_bars: [{ size: 0x20000, on_remap: (from, to) => this.remap_mmio(from, to) }, undefined],
        name: "intel-hda",
    });

    this.register_mmio(this.bar0_base);
    dbg_log("Intel HDA registered at BAR0=" + HDA_BAR0_BASE.toString(16), LOG_PCI);
}

HDAController.prototype.register_mmio = function(base)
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

HDAController.prototype.remap_mmio = function(from, to)
{
    this.cpu.io.mmap_unregister(from >>> 0, 0x20000);
    this.register_mmio(to >>> 0);
};

HDAController.prototype.codec_eval_verb = function(cmd)
{
    const nid = (cmd >>> 20) & 0x7F;
    const verb = (cmd >>> 8) & 0xFFF;
    const param = cmd & 0xFF;
    if(verb === 0xF00)
    {
        switch(param)
        {
            case 0x00: return 0x1AF40022;
            case 0x02: return 0x00010000;
            case 0x04: return nid === 0 ? 0x00010001 : (nid === 1 ? 0x00020004 : 0);
            case 0x05: return 0x00000001;
            case 0x08: return 0x00000001;
            case 0x09:
                if(nid === 2) return 0x000D0401;
                if(nid === 3) return 0x00400181;
                if(nid === 4) return 0x001D0401;
                if(nid === 5) return 0x00400081;
                return 0;
            case 0x0A: return 0x000E07FF;
            case 0x0B: return 0x00000001;
            case 0x0C: return 0x00000010;
            case 0x0E: return 0x00000001;
            default: return 0;
        }
    }
    if(verb === 0xF02) return 0x00000002;
    if(verb === 0xF07) return 0x00000040;
    if(verb === 0xF09) return 0x80000000;
    if(verb === 0xF1C) return 0x01014010;
    return 0;
};

HDAController.prototype.push_rirb = function(resp)
{
    const mem = this.cpu.mem8;
    if(!this.rirblbase) return;
    const next_wp = (this.rirbwp + 1) & 0xFF;
    const addr = (this.rirblbase + next_wp * 8) >>> 0;
    if(addr + 8 > mem.length) return;
    const dv = new DataView(mem.buffer, mem.byteOffset + addr, 8);
    dv.setUint32(0, resp >>> 0, true);
    dv.setUint32(4, 0, true);
    this.rirbwp = next_wp;
    this.rirbsts |= 1;
    this.intsts |= 1 << 30;
    if((this.rirbctl & 1) !== 0 && (this.intctl & (1 << 30)) !== 0 && (this.intctl & (1 << 31)) !== 0)
    {
        this.cpu.devices.pci.raise_device_irq(0x0D << 3, HDA_IRQ);
    }
};

HDAController.prototype.read32 = function(off)
{
    switch(off)
    {
        case 0x00: return 0x44010001 | (1 << 12) | (1 << 8);
        case 0x08: return this.gctl;
        case 0x0C: return ((this.statests & 0xFFFF) << 16) | (this.wakeen & 0xFFFF);
        case 0x20: return this.intctl;
        case 0x24: return this.intsts;
        case 0x40: return this.corblbase;
        case 0x44: return this.corbubase;
        case 0x48: return ((this.corbrp & 0xFFFF) << 16) | (this.corbwp & 0xFFFF);
        case 0x4C: return (0x42 << 16) | ((this.corbsts & 0xFF) << 8) | (this.corbctl & 0xFF);
        case 0x50: return this.rirblbase;
        case 0x54: return this.rirbubase;
        case 0x58: return ((this.rintcnt & 0xFFFF) << 16) | (this.rirbwp & 0xFFFF);
        case 0x5C: return (0x42 << 16) | ((this.rirbsts & 0xFF) << 8) | (this.rirbctl & 0xFF);
        case 0x60: return this.icw;
        case 0x64: return this.irr;
        case 0x68: return this.ics;
        case 0x80: return this.streams[0].ctl;
        case 0x84: return this.streams[0].lpib;
        case 0x88: return this.streams[0].cbl;
        case 0x8C: return ((this.streams[0].fmt & 0xFFFF) << 16) | (this.streams[0].lvi & 0xFFFF);
        case 0x98: return this.streams[0].bdpl;
        case 0x9C: return this.streams[0].bdpu;
        case 0xA0: return this.streams[1].ctl;
        case 0xA4: return this.streams[1].lpib;
        case 0xA8: return this.streams[1].cbl;
        case 0xAC: return ((this.streams[1].fmt & 0xFFFF) << 16) | (this.streams[1].lvi & 0xFFFF);
        case 0xB8: return this.streams[1].bdpl;
        case 0xBC: return this.streams[1].bdpu;
        default: return 0;
    }
};

HDAController.prototype.write32 = function(off, val)
{
    switch(off)
    {
        case 0x08:
            if((val & 1) === 0)
            {
                this.gctl = 0;
                this.corbwp = 0;
                this.corbrp = 0;
                this.rirbwp = 0;
            }
            else
            {
                this.gctl = val;
            }
            this.statests = 0x0001;
            break;
        case 0x0C:
            this.wakeen = val & 0xFFFF;
            this.statests &= ~(val >>> 16);
            break;
        case 0x20: this.intctl = val; break;
        case 0x24: this.intsts &= ~val; break;
        case 0x40: this.corblbase = val & ~0x7F; break;
        case 0x44: this.corbubase = val; break;
        case 0x48:
        {
            this.corbwp = val & 0xFF;
            if(((val >>> 16) & 0x8000) !== 0) this.corbrp = 0;
            const mem = this.cpu.mem8;
            while(this.corbrp !== this.corbwp && this.corblbase && (this.corbctl & 2) !== 0)
            {
                this.corbrp = (this.corbrp + 1) & 0xFF;
                const addr = (this.corblbase + this.corbrp * 4) >>> 0;
                if(addr + 4 > mem.length) break;
                const cmd = new DataView(mem.buffer, mem.byteOffset + addr, 4).getUint32(0, true);
                this.push_rirb(this.codec_eval_verb(cmd));
            }
            break;
        }
        case 0x4C:
            this.corbctl = val & 0xFF;
            this.corbsts &= ~(val >>> 8);
            break;
        case 0x50: this.rirblbase = val & ~0x7F; break;
        case 0x54: this.rirbubase = val; break;
        case 0x58:
            if((val & 0x8000) !== 0) this.rirbwp = 0;
            this.rintcnt = (val >>> 16) & 0xFFFF;
            break;
        case 0x5C:
            this.rirbctl = val & 0xFF;
            this.rirbsts &= ~(val >>> 8);
            break;
        case 0x60: this.icw = val; break;
        case 0x68:
            if((val & 1) !== 0)
            {
                this.irr = this.codec_eval_verb(this.icw);
                this.ics = 0x0002;
            }
            else
            {
                this.ics &= ~0x0002;
            }
            break;
        case 0x80: this.streams[0].ctl = val & 0x00FFFFFF; break;
        case 0x88: this.streams[0].cbl = val; break;
        case 0x8C: this.streams[0].lvi = val & 0xFFFF; this.streams[0].fmt = val >>> 16; break;
        case 0x98: this.streams[0].bdpl = val; break;
        case 0x9C: this.streams[0].bdpu = val; break;
        case 0xA0:
            this.streams[1].ctl = (val & 1) !== 0 ? 0 : (val & 0x00FFFFFF);
            if((val & 1) !== 0) this.streams[1].lpib = 0;
            break;
        case 0xA8: this.streams[1].cbl = val; break;
        case 0xAC: this.streams[1].lvi = val & 0xFFFF; this.streams[1].fmt = val >>> 16; break;
        case 0xB8: this.streams[1].bdpl = val; break;
        case 0xBC: this.streams[1].bdpu = val; break;
    }
};

HDAController.prototype.get_state = function()
{
    return [
        this.gctl, this.wakeen, this.statests, this.intctl, this.intsts,
        this.corblbase, this.corbubase, this.corbwp, this.corbrp, this.corbctl,
        this.rirblbase, this.rirbubase, this.rirbwp, this.rintcnt, this.rirbctl,
        this.icw, this.irr, this.ics, this.streams, this.bar0_base,
    ];
};

HDAController.prototype.set_state = function(state)
{
    if(!state) return;
    this.gctl = state[0]; this.wakeen = state[1]; this.statests = state[2];
    this.intctl = state[3]; this.intsts = state[4];
    this.corblbase = state[5]; this.corbubase = state[6]; this.corbwp = state[7];
    this.corbrp = state[8]; this.corbctl = state[9];
    this.rirblbase = state[10]; this.rirbubase = state[11]; this.rirbwp = state[12];
    this.rintcnt = state[13]; this.rirbctl = state[14];
    this.icw = state[15]; this.irr = state[16]; this.ics = state[17];
    if(state[18]) this.streams = state[18];
    if(state[19] && state[19] !== this.bar0_base) this.remap_mmio(this.bar0_base, state[19]);
};
