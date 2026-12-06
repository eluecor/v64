import { dbg_log } from "./log.js";
import { LOG_PCI } from "./const.js";

// For Types Only
import { CPU } from "./cpu.js";

const XHCI_MMIO_BASE = 0xFE800000;
const XHCI_IRQ = 11;

/**
 * Browser-side USB 3.0 xHCI Host Controller (PCI 00:0C.0, BAR0 0xFE800000).
 *
 * @constructor
 * @param {CPU} cpu
 */
export function XHCIController(cpu)
{
    this.cpu = cpu;
    this.usbcmd = 0;
    this.usbsts = 1; // HCHalted
    this.dnctrl = 0;
    this.crcr_lo = 0;
    this.crcr_hi = 0;
    this.dcbaap_lo = 0;
    this.dcbaap_hi = 0;
    this.config = 0;
    this.portsc = [0x00001203, 0x000002A0, 0x000002A0, 0x000002A0];
    this.iman = 0;
    this.imod = 0x00000FA0;
    this.erstsz = 0;
    this.erstba_lo = 0;
    this.erstba_hi = 0;
    this.erdp_lo = 0;
    this.erdp_hi = 0;
    this.cmd_ring_idx = 0;
    this.evt_ring_idx = 0;
    this.evt_cycle = 1;
    this.next_slot_id = 1;
    this.slots = {};
    this.bar0_base = XHCI_MMIO_BASE;

    const pci_space = new Array(256).fill(0);
    // 00:0C.0 USB controller: QEMU xHCI
    pci_space[0x00] = 0x36; pci_space[0x01] = 0x1B;
    pci_space[0x02] = 0x0D; pci_space[0x03] = 0x00;
    pci_space[0x04] = 0x07; pci_space[0x05] = 0x00;
    pci_space[0x06] = 0x10; pci_space[0x07] = 0x00;
    pci_space[0x08] = 0x01; pci_space[0x09] = 0x30; pci_space[0x0A] = 0x03; pci_space[0x0B] = 0x0C;
    pci_space[0x10] = 0x00; pci_space[0x11] = 0x00; pci_space[0x12] = 0x80; pci_space[0x13] = 0xFE;
    pci_space[0x34] = 0x40;
    pci_space[0x3C] = XHCI_IRQ; pci_space[0x3D] = 0x01;
    pci_space[0x40] = 0x05; pci_space[0x41] = 0x00;
    pci_space[0x42] = 0x80; pci_space[0x43] = 0x00;

    cpu.devices.pci.register_device({
        pci_id: 0x0C << 3,
        pci_space,
        pci_bars: [{ size: 0x20000, on_remap: (from, to) => this.remap_mmio(from, to) }],
        name: "xhci",
    });

    this.register_mmio(this.bar0_base);

    dbg_log("xHCI USB 3.0 registered at BAR0=" + XHCI_MMIO_BASE.toString(16), LOG_PCI);
}

XHCIController.prototype.register_mmio = function(base)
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

XHCIController.prototype.remap_mmio = function(from, to)
{
    this.cpu.io.mmap_unregister(from >>> 0, 0x20000);
    this.register_mmio(to >>> 0);
};

XHCIController.prototype.read32 = function(off)
{
    switch(off)
    {
        case 0x00: return 0x01000020;
        case 0x04: return 0x04000820;
        case 0x08: return 0x0000000A;
        case 0x0C: return 0;
        case 0x10: return 0x00000001;
        case 0x14: return 0x00000400; // DBOFF
        case 0x18: return 0x00000500; // RTSOFF
        case 0x20: return this.usbcmd;
        case 0x24: return this.usbsts;
        case 0x28: return 1; // PAGESIZE 4K
        case 0x34: return this.dnctrl;
        case 0x38: return this.crcr_lo;
        case 0x3C: return this.crcr_hi;
        case 0x50: return this.dcbaap_lo;
        case 0x54: return this.dcbaap_hi;
        case 0x58: return this.config;
        case 0x420: case 0x430: case 0x440: case 0x450:
            return this.portsc[((off - 0x420) >>> 4) & 3];
        case 0x520: return this.iman;
        case 0x524: return this.imod;
        case 0x528: return this.erstsz;
        case 0x530: return this.erstba_lo;
        case 0x534: return this.erstba_hi;
        case 0x538: return this.erdp_lo;
        case 0x53C: return this.erdp_hi;
        default: return 0;
    }
};

XHCIController.prototype.post_event = function(param_lo, param_hi, status_dw, ctrl_dw)
{
    const mem = this.cpu.mem8;
    const erstba = (this.erstba_lo & ~0x3F) >>> 0;
    if(!erstba || erstba + 16 > mem.length) return;
    const erst_dv = new DataView(mem.buffer, mem.byteOffset + erstba, 16);
    const seg_base = erst_dv.getUint32(0, true);
    const seg_size = Math.max(1, erst_dv.getUint32(8, true) & 0xFFFF);
    if(!seg_base || seg_base + seg_size * 16 > mem.length) return;

    const evt_addr = (seg_base + this.evt_ring_idx * 16) >>> 0;
    const evt = new DataView(mem.buffer, mem.byteOffset + evt_addr, 16);
    evt.setUint32(0, param_lo >>> 0, true);
    evt.setUint32(4, param_hi >>> 0, true);
    evt.setUint32(8, status_dw >>> 0, true);
    evt.setUint32(12, (ctrl_dw & ~1) | (this.evt_cycle & 1), true);

    this.evt_ring_idx += 1;
    if(this.evt_ring_idx >= seg_size)
    {
        this.evt_ring_idx = 0;
        this.evt_cycle ^= 1;
    }
    this.usbsts |= 1 << 3;
    this.iman |= 1;
    if((this.usbcmd & 4) !== 0)
    {
        this.cpu.devices.pci.raise_device_irq(0x0C << 3, XHCI_IRQ);
    }
};

XHCIController.prototype.get_usb_descriptor = function(wValue)
{
    const desc_type = (wValue >>> 8) & 0xFF;
    if(desc_type === 1)
    {
        // USB 2.0/3.0 HID Mouse Device Descriptor (18 bytes)
        return new Uint8Array([
            18, 1, 0x00, 0x02, 0, 0, 0, 64,
            0x27, 0x06, 0x01, 0x00, 0x00, 0x01, 1, 2, 0, 1,
        ]);
    }
    if(desc_type === 2)
    {
        // Configuration + Interface (HID Mouse) + HID + Endpoint IN 0x81 (34 bytes)
        return new Uint8Array([
            9, 2, 34, 0, 1, 1, 0, 0xA0, 50,
            9, 4, 0, 0, 1, 3, 1, 2, 0,
            9, 0x21, 0x11, 0x01, 0, 1, 0x22, 52, 0,
            7, 5, 0x81, 0x03, 8, 0, 10,
        ]);
    }
    if(desc_type === 3)
    {
        return new Uint8Array([4, 3, 0x09, 0x04]);
    }
    if(desc_type === 0x22)
    {
        // Standard 3-button HID mouse report descriptor (52 bytes)
        return new Uint8Array([
            0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00,
            0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00, 0x25, 0x01,
            0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05,
            0x81, 0x01, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38,
            0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x03, 0x81, 0x06,
            0xC0, 0xC0,
        ]);
    }
    return new Uint8Array(0);
};

XHCIController.prototype.process_cmd_ring = function()
{
    const mem = this.cpu.mem8;
    const ring_base = (this.crcr_lo & ~0x3F) >>> 0;
    if(!ring_base || ring_base + 16 > mem.length) return;

    for(let step = 0; step < 32; step++)
    {
        const trb_addr = (ring_base + this.cmd_ring_idx * 16) >>> 0;
        if(trb_addr + 16 > mem.length) break;
        const dv = new DataView(mem.buffer, mem.byteOffset + trb_addr, 16);
        const ctrl = dv.getUint32(12, true);
        const trb_type = (ctrl >>> 10) & 0x3F;
        if(trb_type === 0) break;
        this.cmd_ring_idx = (this.cmd_ring_idx + 1) % 64;

        let slot_id = (ctrl >>> 24) & 0xFF;
        if(trb_type === 9)
        {
            slot_id = this.next_slot_id <= 32 ? this.next_slot_id++ : 1;
            this.slots[slot_id] = { eps: {}, last_setup: null };
        }
        else if((trb_type === 11 || trb_type === 12 || trb_type === 13) && slot_id > 0)
        {
            const input_ctx = dv.getUint32(0, true);
            if(!this.slots[slot_id]) this.slots[slot_id] = { eps: {}, last_setup: null };
            if(input_ctx && input_ctx + 160 <= mem.length)
            {
                const add_flags = new DataView(mem.buffer, mem.byteOffset + input_ctx, 8).getUint32(4, true);
                for(let dci = 1; dci <= 4; dci++)
                {
                    if((add_flags & (1 << dci)) !== 0)
                    {
                        const ep_off = input_ctx + 32 * (dci + 1);
                        if(ep_off + 32 <= mem.length)
                        {
                            const deq = new DataView(mem.buffer, mem.byteOffset + ep_off, 32).getUint32(8, true) & ~0xF;
                            if(deq) this.slots[slot_id].eps[dci] = { base: deq >>> 0, idx: 0 };
                        }
                    }
                }
                const dcbaap = (this.dcbaap_lo & ~0x3F) >>> 0;
                if(dcbaap && dcbaap + (slot_id + 1) * 8 <= mem.length)
                {
                    const dev_ctx = new DataView(mem.buffer, mem.byteOffset + dcbaap + slot_id * 8, 8).getUint32(0, true);
                    if(dev_ctx && dev_ctx + 128 <= mem.length)
                    {
                        mem.set(mem.subarray(input_ctx + 32, input_ctx + 160), dev_ctx);
                    }
                }
            }
        }

        this.post_event(trb_addr, 0, 1 << 24, ((slot_id & 0xFF) << 24) | (33 << 10));
    }
};

XHCIController.prototype.process_transfer_ring = function(slot_id, dci)
{
    const mem = this.cpu.mem8;
    const slot = this.slots[slot_id];
    const ep = slot && slot.eps[dci];
    if(!ep || !ep.base || ep.base + 16 > mem.length) return;

    for(let step = 0; step < 32; step++)
    {
        const trb_addr = (ep.base + ep.idx * 16) >>> 0;
        if(trb_addr + 16 > mem.length) break;
        const dv = new DataView(mem.buffer, mem.byteOffset + trb_addr, 16);
        const ctrl = dv.getUint32(12, true);
        const trb_type = (ctrl >>> 10) & 0x3F;
        if(trb_type === 0) break;
        if(trb_type === 6)
        {
            // Link TRB
            ep.base = dv.getUint32(0, true) & ~0xF;
            ep.idx = 0;
            continue;
        }
        ep.idx = (ep.idx + 1) % 64;

        let rem = 0;
        if(trb_type === 2)
        {
            // Setup Stage TRB
            slot.last_setup = {
                bRequest: dv.getUint8(1),
                wValue: dv.getUint16(2, true),
                wLength: dv.getUint16(6, true),
            };
        }
        else if(trb_type === 3 && slot.last_setup && slot.last_setup.bRequest === 6)
        {
            // Data Stage TRB for GET_DESCRIPTOR
            const buf = dv.getUint32(0, true);
            const len = dv.getUint32(8, true) & 0x1FFFF;
            const desc = this.get_usb_descriptor(slot.last_setup.wValue);
            const copy_len = Math.min(len, desc.length);
            if(buf && buf + copy_len <= mem.length)
            {
                mem.set(desc.subarray(0, copy_len), buf);
            }
            rem = Math.max(0, len - copy_len);
        }
        else if(trb_type === 1 && dci > 1)
        {
            // Interrupt IN (HID Mouse 4-byte report)
            const buf = dv.getUint32(0, true);
            if(buf && buf + 4 <= mem.length)
            {
                mem.fill(0, buf, buf + 4);
            }
        }

        if((ctrl & (1 << 5)) !== 0)
        {
            // IOC -> Transfer Event (type = 32)
            this.post_event(
                trb_addr,
                0,
                (1 << 24) | (rem & 0xFFFFFF),
                ((slot_id & 0xFF) << 24) | ((dci & 0x1F) << 16) | (32 << 10)
            );
        }
    }
};

XHCIController.prototype.write32 = function(off, val)
{
    switch(off)
    {
        case 0x20:
            if((val & 2) !== 0)
            {
                this.usbcmd = 0;
                this.usbsts = 1;
                this.cmd_ring_idx = 0;
                this.evt_ring_idx = 0;
                this.evt_cycle = 1;
            }
            else
            {
                this.usbcmd = val;
                if((val & 1) !== 0) this.usbsts &= ~1;
                else this.usbsts |= 1;
            }
            break;
        case 0x24: this.usbsts &= ~(val & 0x1C); break;
        case 0x34: this.dnctrl = val; break;
        case 0x38: this.crcr_lo = val; break;
        case 0x3C: this.crcr_hi = val; break;
        case 0x50: this.dcbaap_lo = val; break;
        case 0x54: this.dcbaap_hi = val; break;
        case 0x58: this.config = val; break;
        case 0x420: case 0x430: case 0x440: case 0x450:
        {
            const idx = ((off - 0x420) >>> 4) & 3;
            this.portsc[idx] = (this.portsc[idx] & ~0x00FE0000) | (val & 0x0000021E);
            break;
        }
        case 0x520: this.iman = (this.iman & ~1) | (val & 2); break;
        case 0x524: this.imod = val; break;
        case 0x528: this.erstsz = val; break;
        case 0x530: this.erstba_lo = val; break;
        case 0x534: this.erstba_hi = val; break;
        case 0x538: this.erdp_lo = val; break;
        case 0x53C: this.erdp_hi = val; break;
        case 0x400: this.process_cmd_ring(); break;
        default:
            if(off >= 0x404 && off < 0x484)
            {
                const slot_id = (off - 0x400) >>> 2;
                const dci = val & 0xFF;
                if(dci > 0) this.process_transfer_ring(slot_id, dci);
            }
            break;
    }
};

XHCIController.prototype.get_state = function()
{
    return [
        this.usbcmd,
        this.usbsts,
        this.dnctrl,
        this.crcr_lo,
        this.crcr_hi,
        this.dcbaap_lo,
        this.dcbaap_hi,
        this.config,
        this.portsc,
        this.iman,
        this.imod,
        this.erstsz,
        this.erstba_lo,
        this.erstba_hi,
        this.erdp_lo,
        this.erdp_hi,
        this.cmd_ring_idx,
        this.evt_ring_idx,
        this.evt_cycle,
        this.next_slot_id,
        this.bar0_base,
    ];
};

XHCIController.prototype.set_state = function(state)
{
    if(!state) return;
    this.usbcmd = state[0];
    this.usbsts = state[1];
    this.dnctrl = state[2];
    this.crcr_lo = state[3];
    this.crcr_hi = state[4];
    this.dcbaap_lo = state[5];
    this.dcbaap_hi = state[6];
    this.config = state[7];
    this.portsc = state[8];
    this.iman = state[9];
    this.imod = state[10];
    this.erstsz = state[11];
    this.erstba_lo = state[12];
    this.erstba_hi = state[13];
    this.erdp_lo = state[14];
    this.erdp_hi = state[15];
    this.cmd_ring_idx = state[16];
    this.evt_ring_idx = state[17];
    this.evt_cycle = state[18];
    this.next_slot_id = state[19];
    if(state[20] && state[20] !== this.bar0_base)
    {
        this.remap_mmio(this.bar0_base, state[20]);
    }
};
