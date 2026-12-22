import { dbg_log } from "./log.js";
import { LOG_PCI } from "./const.js";

// For Types Only
import { CPU } from "./cpu.js";
import { BusConnector } from "./bus.js";

// Controlador USB xHCI 1.0 con un teclado y una tableta (raton de posicion absoluta) conectados.
// Referencias: "eXtensible Host Controller Interface for USB, rev. 1.0", USB 2.0 y "HID 1.11".
// Cuando el sistema configura uno de los dos, deja de recibir ese dispositivo por PS/2 (ver ps2.js).

const XHCI_MMIO_BASE = 0xFE800000;
const XHCI_PCI_ID = 0x0C << 3;
const BAR_SIZE = 0x20000;

const MAX_SLOTS = 8, PORTS = 4; // 1 y 2: USB 2; 3 y 4: USB 3, vacios
const OP = 0x20, PORT_REGS = 0x420, EXT_CAPS = 0x500, RUNTIME = 0x1000, DOORBELLS = 0x2000;

const CMD_RUN = 1, CMD_RESET = 2, CMD_INTE = 4;
const STS_HALTED = 1, STS_EINT = 8, STS_PCD = 16;
const PORT_CCS = 1, PORT_PED = 2, PORT_PR = 1 << 4, PORT_PP = 1 << 9, PORT_LWS = 1 << 16, PORT_CSC = 1 << 17, PORT_PRC = 1 << 21;
const PORT_CHANGES = 0x7F << 17, PORT_WAKE = 7 << 25;
const HIGH_SPEED = 3;

// Tipos de TRB
const NORMAL = 1, SETUP = 2, DATA = 3, STATUS = 4, LINK = 6, EVENT_DATA = 7;
const EV_TRANSFER = 32, EV_COMMAND = 33, EV_PORT = 34;
// Codigos de finalizacion
const OK = 1, TRB_ERROR = 5, STALL = 6, NO_SLOTS = 9, SLOT_OFF = 11, SHORT = 13, CONTEXT_ERROR = 19;
// Estados de un extremo
const EP_RUNNING = 1, EP_HALTED = 2, EP_STOPPED = 3;

const KEYBOARD_REPORT = [
    0x05, 1, 0x09, 6, 0xA1, 1, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2,
    0x95, 1, 0x75, 8, 0x81, 1, 0x95, 5, 0x75, 1, 0x05, 8, 0x19, 1, 0x29, 5, 0x91, 2, 0x95, 1, 0x75, 3, 0x91, 1,
    0x95, 6, 0x75, 8, 0x15, 0, 0x26, 0xFF, 0, 0x05, 7, 0x19, 0, 0x2A, 0xFF, 0, 0x81, 0, 0xC0,
];
const TABLET_REPORT = [
    0x05, 1, 0x09, 2, 0xA1, 1, 0x09, 1, 0xA1, 0, 0x05, 9, 0x19, 1, 0x29, 3, 0x15, 0, 0x25, 1, 0x95, 3, 0x75, 1, 0x81, 2,
    0x95, 1, 0x75, 5, 0x81, 1, 0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x15, 0, 0x26, 0xFF, 0x7F, 0x35, 0, 0x46, 0xFF, 0x7F,
    0x75, 16, 0x95, 2, 0x81, 2, 0x05, 1, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x35, 0, 0x45, 0, 0x75, 8, 0x95, 1, 0x81, 6,
    0xC0, 0xC0,
];

// Codigos de teclado de la tabla 1 (PS/2) a codigos de uso HID
const KEYS = {}, EXTENDED_KEYS = {
    0x1C: 88, 0x1D: 228, 0x35: 84, 0x37: 70, 0x38: 230, 0x46: 72, 0x47: 74, 0x48: 82, 0x49: 75, 0x4B: 80, 0x4D: 79,
    0x4F: 77, 0x50: 81, 0x51: 78, 0x52: 73, 0x53: 76, 0x5B: 227, 0x5C: 231, 0x5D: 101,
};
[
    0, 41, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 45, 46, 42, 43,           // Esc 1-0 - = retroceso tab
    20, 26, 8, 21, 23, 28, 24, 12, 18, 19, 47, 48, 40, 224, 4, 22,          // QWERTYUIOP [ ] intro ctrl A S
    7, 9, 10, 11, 13, 14, 15, 51, 52, 53, 225, 49, 29, 27, 6, 25,           // DFGHJKL ; ' ` mayus \ ZXCV
    5, 17, 16, 54, 55, 56, 229, 85, 226, 44, 57, 58, 59, 60, 61, 62,        // BNM , . / mayus * alt espacio bloq F1-F5
    63, 64, 65, 66, 67, 83, 71, 95, 96, 97, 86, 92, 93, 94, 87, 89,         // F6-F10 num despl 789-456+1
    90, 91, 98, 99, 0, 0, 100, 68, 69,                                       // 2 3 0 . < F11 F12
].forEach((usage, code) => { if(usage) KEYS[code] = usage; });

/** Dispositivo HID con un extremo de interrupcion. `next` devuelve el siguiente informe o undefined. */
function HidDevice(name, product, protocol, report_descriptor, report_size)
{
    this.name = name;
    this.product = product;
    this.protocol = protocol;
    this.report_descriptor = report_descriptor;
    this.report_size = report_size;
    this.reset();
}

HidDevice.prototype.reset = function()
{
    this.configuration = 0;
    this.idle = 0;
    this.boot = 1;
    this.queue = [];
    this.last = new Array(this.report_size).fill(0);
};

HidDevice.prototype.hid_descriptor = function()
{
    return [9, 0x21, 0x11, 1, 0, 1, 0x22, this.report_descriptor.length, 0];
};

HidDevice.prototype.descriptor = function(type, index)
{
    const string = s => [2 + s.length * 2, 3, ...[...s].flatMap(c => [c.charCodeAt(0), 0])];
    switch(type)
    {
        case 1: return [18, 1, 0, 2, 0, 0, 0, 64, 0x27, 0x06, this.product, 0, 0, 1, 1, 2, 3, 1];
        case 2: return [
            9, 2, 34, 0, 1, 1, 0, 0xA0, 50,
            9, 4, 0, 0, 1, 3, this.protocol ? 1 : 0, this.protocol, 0,
            ...this.hid_descriptor(),
            7, 5, 0x81, 3, this.report_size, 0, 7, // cada 8 ms
        ];
        case 3: return index === 0 ? [4, 3, 9, 4] : index <= 3 ? string(["v64", this.name, "1"][index - 1]) : undefined;
        case 6: return [10, 6, 0, 2, 0, 0, 0, 64, 1, 0];
        case 0x21: return this.hid_descriptor();
        case 0x22: return this.report_descriptor;
    }
};

/** Peticion de control. Devuelve los datos para el sistema ([] si no hay) o undefined si se rechaza. */
HidDevice.prototype.control = function(type, request, value, index)
{
    if((type & 0x60) === 0x20) switch(request) // de la clase HID
    {
        case 1: return this.last;
        case 2: return [this.idle];
        case 3: return [this.boot];
        case 9: return [];               // luces del teclado
        case 0x0A: this.idle = value >> 8; return [];
        case 0x0B: this.boot = value; return [];
        default: return undefined;
    }
    switch(request)
    {
        case 0: return [(type & 0x1F) === 0 ? 1 : 0, 0];
        case 1: case 3: return [];
        case 6: return this.descriptor(value >> 8, value & 0xFF);
        case 8: return [this.configuration];
        case 9: this.configuration = value & 0xFF; return [];
        case 0x0A: return [0];
        case 0x0B: return [];
    }
};

HidDevice.prototype.push = function(report)
{
    this.last = report;
    this.queue.push(report);
    if(this.queue.length > 256) this.queue.shift();
};

/**
 * @constructor
 * @param {CPU} cpu
 * @param {BusConnector} bus
 */
export function XHCIController(cpu, bus)
{
    this.cpu = cpu;
    this.keyboard = new HidDevice("v64 USB Keyboard", 1, 1, KEYBOARD_REPORT, 8);
    this.tablet = new HidDevice("v64 USB Tablet", 2, 0, TABLET_REPORT, 6);
    this.port_devices = [this.keyboard, this.tablet];
    this.dnctrl = 0;
    this.reset();

    // entrada del anfitrion
    this.modifiers = 0;
    this.pressed = [];
    this.extended = false;
    this.x = this.y = 0x4000;
    this.buttons = 0;
    this.absolute_seen = false;
    bus.register("keyboard-code", function(code) { this.on_key(code); }, this);
    bus.register("mouse-absolute", function(data)
    {
        this.absolute_seen = true;
        this.move_to(data[0] / data[2] * 0x7FFF, data[1] / data[3] * 0x7FFF);
    }, this);
    bus.register("mouse-delta", function(data)
    {
        // el navegador envia los dos: el relativo solo vale si no hay posicion absoluta
        if(!this.absolute_seen) this.move_to(this.x + data[0] * 32, this.y - data[1] * 32);
    }, this);
    bus.register("mouse-click", function(data)
    {
        this.buttons = (data[0] ? 1 : 0) | (data[1] ? 4 : 0) | (data[2] ? 2 : 0);
        this.send_pointer(0);
    }, this);
    bus.register("mouse-wheel", function(data) { this.send_pointer(Math.sign(-data[0])); }, this);

    const pci_space = new Array(256).fill(0);
    const set = (offset, ...bytes) => bytes.forEach((b, i) => pci_space[offset + i] = b);
    set(0x00, 0x36, 0x1B, 0x0D, 0x00, 0x07, 0x00, 0x10, 0x00, 0x01, 0x30, 0x03, 0x0C); // QEMU xHCI
    set(0x10, 0x00, 0x00, 0x80, 0xFE);
    set(0x2C, 0xF4, 0x1A, 0x00, 0x11);
    pci_space[0x34] = 0x40;
    set(0x3C, 11, 1);
    set(0x40, 0x05, 0x00, 0x80, 0x00); // MSI de 64 bits
    pci_space[0x60] = 0x30;            // SBRN: USB 3.0

    this.bar0_base = XHCI_MMIO_BASE;
    cpu.devices.pci.register_device({
        pci_id: XHCI_PCI_ID,
        pci_space,
        pci_bars: [{ size: BAR_SIZE, on_remap: (from, to) => this.remap_mmio(from, to) }],
        name: "xhci",
    });
    this.register_mmio(this.bar0_base);
}

XHCIController.prototype.reset = function()
{
    this.usbcmd = 0;
    this.usbsts = STS_HALTED;
    this.crcr = [0, 0];
    this.command_ring = { deq: 0, ccs: 1 };
    this.command_running = false;
    this.dcbaap = 0;
    this.config = 0;
    this.portsc = [];
    for(let i = 0; i < PORTS; i++)
    {
        this.portsc[i] = i < this.port_devices.length ? PORT_CCS | PORT_CSC | PORT_PP | 7 << 5 | HIGH_SPEED << 10 : PORT_PP | 5 << 5;
    }
    this.iman = 0;
    this.imod = 4000;
    this.erstsz = 0;
    this.erstba = 0;
    this.erdp = 0;
    this.event = { segment: 0, index: 0, cycle: 1 };
    this.slots = new Array(MAX_SLOTS + 1).fill(null); // {port, eps: {dci: {deq, ccs, state}}}
    this.port_devices.forEach(d => d.reset());
    this.set_irq(false);
};

XHCIController.prototype.set_irq = function(level)
{
    if(level === !!this.irq_raised) return;
    this.irq_raised = level;
    const pci = this.cpu.devices.pci;
    if(!level) pci.lower_irq(XHCI_PCI_ID);
    else if(pci.send_msi(XHCI_PCI_ID)) { this.iman &= ~1; this.irq_raised = false; } // con MSI, IP se borra solo
    else pci.raise_irq(XHCI_PCI_ID);
};

XHCIController.prototype.update_irq = function()
{
    this.set_irq(!!(this.iman & 1 && this.iman & 2 && this.usbcmd & CMD_INTE));
};

XHCIController.prototype.register_mmio = function(base)
{
    this.bar0_base = base >>> 0;
    this.cpu.io.mmap_register(this.bar0_base, BAR_SIZE,
        addr => this.read32((addr - this.bar0_base & ~3)) >>> ((addr & 3) * 8) & 0xFF,
        (addr, value) => dbg_log("xHCI: escritura de 8 bits sin implementar " + addr.toString(16), LOG_PCI),
        addr => this.read32(addr - this.bar0_base >>> 0) | 0,
        (addr, value) => this.write32(addr - this.bar0_base >>> 0, value | 0)
    );
};

XHCIController.prototype.remap_mmio = function(from, to)
{
    this.cpu.io.mmap_unregister(from >>> 0, BAR_SIZE);
    this.register_mmio(to >>> 0);
};

XHCIController.prototype.read32 = function(off)
{
    if(off >= PORT_REGS && off < PORT_REGS + PORTS * 16) return off & 0xF ? 0 : this.portsc[off - PORT_REGS >> 4];
    switch(off)
    {
        case 0x00: return 0x0100 << 16 | OP;
        case 0x04: return PORTS << 24 | 1 << 8 | MAX_SLOTS;
        case 0x08: return 0;                         // un segmento de eventos, sin paginas auxiliares
        case 0x10: return EXT_CAPS >> 2 << 16;       // contextos de 32 bytes, direcciones de 32 bits
        case 0x14: return DOORBELLS;
        case 0x18: return RUNTIME;
        case OP: return this.usbcmd;
        case OP + 0x04: return this.usbsts;
        case OP + 0x08: return 1;                    // paginas de 4 KB
        case OP + 0x14: return this.dnctrl;
        case OP + 0x18: return this.command_running ? 8 : 0;
        case OP + 0x30: return this.dcbaap;
        case OP + 0x38: return this.config;
        // Protocolos: puertos 1-2 USB 2.0 y 3-4 USB 3.0
        case EXT_CAPS: return 0x0200 << 16 | 4 << 8 | 2;
        case EXT_CAPS + 0x10: return 0x0300 << 16 | 2;
        case EXT_CAPS + 0x04: case EXT_CAPS + 0x14: return 0x20425355; // "USB "
        case EXT_CAPS + 0x08: return 2 << 8 | 1;
        case EXT_CAPS + 0x18: return 2 << 8 | 3;
        case RUNTIME: return Math.floor(performance.now() * 8) & 0x3FFF; // microtramas
        case RUNTIME + 0x20: return this.iman;
        case RUNTIME + 0x24: return this.imod;
        case RUNTIME + 0x28: return this.erstsz;
        case RUNTIME + 0x30: return this.erstba;
        case RUNTIME + 0x38: return this.erdp;
        default: return 0;
    }
};

XHCIController.prototype.write32 = function(off, val)
{
    if(off >= PORT_REGS && off < PORT_REGS + PORTS * 16)
    {
        if(!(off & 0xF)) this.write_port(off - PORT_REGS >> 4, val);
        return;
    }
    if(off >= DOORBELLS && off <= DOORBELLS + MAX_SLOTS * 4)
    {
        const slot = off - DOORBELLS >> 2;
        if(slot === 0) { this.command_running = true; this.schedule(); }
        else if(this.slots[slot])
        {
            const ep = this.slots[slot].eps[val & 0x1F];
            if(ep && ep.state === EP_STOPPED) this.set_ep_state(slot, val & 0x1F, EP_RUNNING);
            this.schedule();
        }
        return;
    }
    switch(off)
    {
        case OP: this.write_usbcmd(val); break;
        case OP + 0x04:
            this.usbsts &= ~(val & (STS_EINT | STS_PCD | 1 << 10));
            break;
        case OP + 0x14: this.dnctrl = val; break;
        case OP + 0x18:
            if(val & 6) // parar o abortar los comandos
            {
                if(this.command_running) this.post_event(this.command_ring.deq, 24 << 24, EV_COMMAND << 10);
                this.command_running = false;
            }
            else if(!this.command_running) this.command_ring = { deq: (val & ~0x3F) >>> 0, ccs: val & 1 };
            break;
        case OP + 0x30: this.dcbaap = (val & ~0x3F) >>> 0; break;
        case OP + 0x38: this.config = val; break;
        case RUNTIME + 0x20:
            this.iman = this.iman & ~(val & 1) & 1 | val & 2;
            this.update_irq();
            break;
        case RUNTIME + 0x24: this.imod = val; break;
        case RUNTIME + 0x28: this.erstsz = val & 0xFFFF; break;
        case RUNTIME + 0x30:
            this.erstba = (val & ~0x3F) >>> 0;
            this.event = { segment: 0, index: 0, cycle: 1 };
            break;
        case RUNTIME + 0x38:
            this.erdp = (val & ~8) >>> 0 | this.erdp & 8 & ~val;
            this.erdp >>>= 0;
            // quedan eventos sin leer: nueva interrupcion
            if(!(this.erdp & 8) && this.event_address() !== (this.erdp & ~0xF) >>> 0) this.signal_event();
            break;
    }
};

XHCIController.prototype.write_usbcmd = function(val)
{
    if(val & CMD_RESET) { this.reset(); return; }
    const started = val & CMD_RUN && !(this.usbcmd & CMD_RUN);
    this.usbcmd = val;
    if(val & CMD_RUN) this.usbsts &= ~STS_HALTED;
    else this.usbsts |= STS_HALTED;
    if(started) for(let i = 0; i < PORTS; i++) if(this.portsc[i] & PORT_CHANGES) this.port_changed(i);
    this.update_irq();
};

XHCIController.prototype.port_changed = function(i)
{
    this.usbsts |= STS_PCD;
    if(this.usbcmd & CMD_RUN) this.post_event(i + 1 << 24, OK << 24, EV_PORT << 10);
};

XHCIController.prototype.write_port = function(i, val)
{
    let port = this.portsc[i];
    port &= ~(val & PORT_CHANGES);                    // RW1C
    if(val & PORT_PED) port &= ~PORT_PED;             // escribir 1 lo desactiva
    port = port & ~(PORT_WAKE | PORT_PP) | val & (PORT_WAKE | PORT_PP);
    if(val & PORT_LWS && port & PORT_PED) port = port & ~(0xF << 5) | val & 0xF << 5;
    this.portsc[i] = port;
    if(val & (PORT_PR | 1 << 31) && port & PORT_CCS)
    {
        this.port_devices[i].reset();
        this.portsc[i] = port & ~(0xF << 5) | PORT_PED | PORT_PRC;
        this.port_changed(i);
    }
};

// --- Anillo de eventos ---

XHCIController.prototype.event_address = function()
{
    if(!this.erstba || !this.erstsz) return 0;
    const dv = new DataView(this.cpu.mem8.buffer, this.cpu.mem8.byteOffset + this.erstba + this.event.segment * 16, 16);
    return (dv.getUint32(0, true) & ~0x3F) + this.event.index * 16 >>> 0;
};

XHCIController.prototype.post_event = function(param, status, control)
{
    const addr = this.event_address();
    if(!addr) return;
    this.cpu.write_blob(new Uint8Array(Uint32Array.of(param, 0, status, control & ~1 | this.event.cycle).buffer), addr);
    const segment = new DataView(this.cpu.mem8.buffer, this.cpu.mem8.byteOffset + this.erstba + this.event.segment * 16, 16);
    if(++this.event.index >= (segment.getUint32(8, true) & 0xFFFF))
    {
        this.event.index = 0;
        if(++this.event.segment >= this.erstsz) { this.event.segment = 0; this.event.cycle ^= 1; }
    }
    if(!(this.erdp & 8)) this.signal_event();
};

XHCIController.prototype.signal_event = function()
{
    this.erdp = (this.erdp | 8) >>> 0;
    this.usbsts |= STS_EINT;
    this.iman |= 1;
    this.update_irq();
};

// --- Anillos de ordenes y transferencias ---

/** TRB en la posicion actual de un anillo, o null si no hay. Sigue los enlaces. */
XHCIController.prototype.peek = function(ring)
{
    for(let links = 0; links < 16; links++)
    {
        const w = new Uint32Array(this.cpu.read_blob(ring.deq, 16).slice().buffer);
        if((w[3] & 1) !== ring.ccs) return null;
        const type = w[3] >>> 10 & 0x3F;
        if(type !== LINK) return { addr: ring.deq, param: w[0], param2: w[1], status: w[2], control: w[3], type };
        ring.deq = (w[0] & ~0xF) >>> 0;
        if(w[3] & 2) ring.ccs ^= 1;
    }
    return null;
};

XHCIController.prototype.schedule = function()
{
    if(this.scheduled) return;
    this.scheduled = true;
    Promise.resolve().then(() =>
    {
        this.scheduled = false;
        if(!(this.usbcmd & CMD_RUN)) return;
        for(let trb; this.command_running && (trb = this.peek(this.command_ring)); )
        {
            this.command_ring.deq += 16;
            this.command(trb);
        }
        for(let slot = 1; slot <= MAX_SLOTS; slot++)
        {
            if(this.slots[slot]) for(const dci of Object.keys(this.slots[slot].eps)) this.transfer(slot, +dci);
        }
    });
};

XHCIController.prototype.output_context = function(slot)
{
    return new DataView(this.cpu.read_blob(this.dcbaap + slot * 8, 4).slice().buffer).getUint32(0, true) & ~0x3F;
};

XHCIController.prototype.read_dword = function(addr)
{
    return new DataView(this.cpu.read_blob(addr >>> 0, 4).slice().buffer).getUint32(0, true);
};

XHCIController.prototype.write_dword = function(addr, value)
{
    this.cpu.write_blob(new Uint8Array(Uint32Array.of(value).buffer), addr >>> 0);
};

XHCIController.prototype.set_ep_state = function(slot, dci, state)
{
    const ep = this.slots[slot].eps[dci], ctx = this.output_context(slot) + dci * 32;
    ep.state = state;
    this.write_dword(ctx, this.read_dword(ctx) & ~7 | state);
    this.write_dword(ctx + 8, ep.deq | ep.ccs);
};

XHCIController.prototype.add_endpoint = function(slot, dci, input)
{
    const from = input + 32 * (dci + 1), to = this.output_context(slot) + 32 * dci;
    this.cpu.write_blob(this.cpu.read_blob(from >>> 0, 32).slice(), to >>> 0);
    const deq = this.read_dword(from + 8);
    this.slots[slot].eps[dci] = { deq: (deq & ~0xF) >>> 0, ccs: deq & 1, state: EP_RUNNING, setup: null, pending: null, total: 0 };
    this.set_ep_state(slot, dci, EP_RUNNING);
};

XHCIController.prototype.command = function(trb)
{
    let slot = trb.control >>> 24;
    const input = (trb.param & ~0xF) >>> 0, dci = trb.control >>> 16 & 0x1F;
    const dev = this.slots[slot], ep = dev && dev.eps[dci];
    let code = OK;
    const slot_state = state =>
    {
        const ctx = this.output_context(slot);
        this.write_dword(ctx + 12, this.read_dword(ctx + 12) & 0x07FFFFFF | state << 27);
    };

    if(trb.type === 9) // activar una ranura
    {
        slot = this.slots.findIndex((s, i) => i > 0 && !s);
        if(slot < 0) { slot = 0; code = NO_SLOTS; }
        else this.slots[slot] = { port: -1, eps: {} };
    }
    else if(trb.type === 23) {} // sin operacion
    else if(!dev) code = SLOT_OFF;
    else switch(trb.type)
    {
        case 10: // desactivar
            this.release(slot);
            this.slots[slot] = null;
            break;
        case 11: // asignar direccion
        {
            const port = (this.read_dword(input + 32 + 4) >>> 16 & 0xFF) - 1;
            if(!this.port_devices[port]) { code = TRB_ERROR; break; }
            dev.port = port;
            const ctx = this.output_context(slot);
            this.cpu.write_blob(this.cpu.read_blob(input + 32, 32).slice(), ctx >>> 0);
            this.add_endpoint(slot, 1, input);
            const default_state = trb.control >>> 9 & 1;
            this.write_dword(ctx + 12, default_state ? 1 << 27 : 2 << 27 | slot);
            break;
        }
        case 12: // configurar extremos
        {
            if(trb.control >>> 9 & 1)
            {
                for(const i of Object.keys(dev.eps)) if(+i > 1) { this.set_ep_state(slot, +i, 0); delete dev.eps[i]; }
                slot_state(2);
                break;
            }
            const drop = this.read_dword(input), add = this.read_dword(input + 4), ctx = this.output_context(slot);
            for(let i = 2; i < 32; i++)
            {
                if(drop >>> i & 1 && dev.eps[i]) { this.set_ep_state(slot, i, 0); delete dev.eps[i]; }
                if(add >>> i & 1) this.add_endpoint(slot, i, input);
            }
            this.write_dword(ctx, this.read_dword(input + 32));
            slot_state(3);
            break;
        }
        case 13: // evaluar contexto
        {
            const add = this.read_dword(input + 4), ctx = this.output_context(slot);
            if(add & 1) for(const i of [4, 8]) this.write_dword(ctx + i, this.read_dword(input + 32 + i));
            if(add & 2) this.write_dword(ctx + 32 + 4, this.read_dword(input + 64 + 4));
            break;
        }
        case 14: // reiniciar un extremo detenido por error
            if(!ep || ep.state !== EP_HALTED) code = CONTEXT_ERROR;
            else this.set_ep_state(slot, dci, EP_STOPPED);
            break;
        case 15: // parar
            if(!ep || ep.state !== EP_RUNNING) code = CONTEXT_ERROR;
            else this.set_ep_state(slot, dci, EP_STOPPED);
            break;
        case 16: // mover el puntero del anillo
            if(!ep || ep.state === EP_RUNNING) { code = CONTEXT_ERROR; break; }
            ep.deq = input;
            ep.ccs = trb.param & 1;
            this.set_ep_state(slot, dci, EP_STOPPED);
            break;
        case 17: // reiniciar dispositivo
            for(const i of Object.keys(dev.eps)) if(+i > 1) { this.set_ep_state(slot, +i, 0); delete dev.eps[i]; }
            slot_state(1);
            this.release(slot);
            break;
        default:
            dbg_log("xHCI: orden sin implementar " + trb.type, LOG_PCI);
            code = TRB_ERROR;
    }
    this.post_event(trb.addr, code << 24, slot << 24 | EV_COMMAND << 10);
};

/** El sistema deja de usar el dispositivo: la entrada vuelve a PS/2 */
XHCIController.prototype.release = function(slot)
{
    const device = this.port_devices[this.slots[slot].port];
    if(device) device.configuration = 0;
};

XHCIController.prototype.transfer = function(slot, dci)
{
    const dev = this.slots[slot], ep = dev.eps[dci], device = this.port_devices[dev.port];
    if(!device) return;

    const report = (trb, code, length) =>
        this.post_event(trb.addr, code << 24 | length, slot << 24 | dci << 16 | EV_TRANSFER << 10);
    for(let trb; ep.state === EP_RUNNING && (trb = this.peek(ep)); )
    {
        const length = trb.status & 0x1FFFF, ioc = trb.control & 1 << 5, isp = trb.control & 1 << 2;
        if(trb.type === EVENT_DATA)
        {
            ep.deq += 16;
            if(ioc) this.post_event_data(trb, slot, dci, ep.short ? SHORT : OK, ep.total);
            ep.total = 0;
            ep.short = false;
            continue;
        }
        if(dci === 1)
        {
            if(trb.type === SETUP)
            {
                const type = trb.param & 0xFF, request = trb.param >>> 8 & 0xFF, value = trb.param >>> 16;
                const wlength = trb.param2 >>> 16;
                const answer = device.control(type, request, value, trb.param2 & 0xFFFF);
                ep.data = answer && answer.slice(0, wlength);
                ep.total = 0;
                ep.short = false;
                ep.deq += 16;
                if(ioc) report(trb, OK, 0);
                continue;
            }
            if(!ep.data) // peticion rechazada
            {
                this.set_ep_state(slot, dci, EP_HALTED);
                report(trb, STALL, length);
                return;
            }
        }
        let left = 0;
        if(trb.type === DATA || trb.type === NORMAL)
        {
            let data;
            if(dci === 1)
            {
                if(trb.control & 1 << 16 || trb.type === NORMAL) data = ep.data.splice(0, length);
                else data = null; // hacia el dispositivo: no hace falta leerlo
            }
            else if(dci & 1)
            {
                if(!device.queue.length) return; // el TRB espera a que haya un informe
                data = device.queue.shift().slice(0, length);
            }
            if(data)
            {
                this.cpu.write_blob(Uint8Array.from(data), trb.param);
                left = length - data.length;
                ep.total += data.length;
            }
        }
        ep.deq += 16;
        if(left) ep.short = true;
        if(ioc || left && isp) report(trb, left ? SHORT : OK, left);
    }
};

XHCIController.prototype.post_event_data = function(trb, slot, dci, code, total)
{
    const addr = this.event_address();
    this.post_event(trb.param, code << 24 | total, slot << 24 | dci << 16 | EV_TRANSFER << 10 | 1 << 2);
    if(addr) this.write_dword(addr + 4, trb.param2);
};

// --- Entrada del anfitrion ---

/** Si es true, el sistema usa este dispositivo por USB y PS/2 no debe repetirlo */
XHCIController.prototype.has_keyboard = function() { return this.keyboard.configuration !== 0; };
XHCIController.prototype.has_pointer = function() { return this.tablet.configuration !== 0; };

XHCIController.prototype.on_key = function(code)
{
    if(code === 0xE0) { this.extended = true; return; }
    const usage = (this.extended ? EXTENDED_KEYS : KEYS)[code & 0x7F], down = !(code & 0x80);
    this.extended = false;
    if(!usage) return;
    if(usage >= 224) this.modifiers = this.modifiers & ~(1 << usage - 224) | (down ? 1 << usage - 224 : 0);
    else
    {
        if(down && this.pressed.includes(usage)) return; // la repeticion la hace el sistema
        this.pressed = this.pressed.filter(u => u !== usage);
        if(down) this.pressed.push(usage);
    }
    if(!this.has_keyboard()) return;
    const keys = this.pressed.slice(-6);
    this.keyboard.push([this.modifiers, 0, ...keys, ...new Array(6 - keys.length).fill(0)]);
    this.schedule();
};

XHCIController.prototype.move_to = function(x, y)
{
    this.x = Math.max(0, Math.min(0x7FFF, Math.round(x)));
    this.y = Math.max(0, Math.min(0x7FFF, Math.round(y)));
    this.send_pointer(0);
};

XHCIController.prototype.send_pointer = function(wheel)
{
    if(!this.has_pointer()) return;
    const report = [this.buttons, this.x & 0xFF, this.x >> 8, this.y & 0xFF, this.y >> 8, wheel & 0xFF];
    // si el sistema va retrasado, basta con la ultima posicion
    const queue = this.tablet.queue, last = queue[queue.length - 1];
    if(last && last[0] === report[0] && !last[5] && !wheel) queue.pop();
    this.tablet.push(report);
    this.schedule();
};

XHCIController.prototype.get_state = function()
{
    return [
        2, this.usbcmd, this.usbsts, this.dnctrl, this.command_ring.deq, this.command_ring.ccs, this.command_running, this.dcbaap,
        this.config, this.portsc, this.iman, this.imod, this.erstsz, this.erstba, this.erdp,
        [this.event.segment, this.event.index, this.event.cycle],
        this.slots.map(s => s && [s.port, Object.entries(s.eps).map(([dci, e]) => [+dci, e.deq, e.ccs, e.state, e.data || null, e.total, !!e.short])]),
        this.port_devices.map(d => [d.configuration, d.idle, d.boot]),
        !!this.irq_raised, this.bar0_base,
    ];
};

XHCIController.prototype.set_state = function(state)
{
    if(state[0] !== 2) return; // estados de la version anterior
    let deq, ccs, event, slots, devices, base;
    [, this.usbcmd, this.usbsts, this.dnctrl, deq, ccs, this.command_running, this.dcbaap,
     this.config, this.portsc, this.iman, this.imod, this.erstsz, this.erstba, this.erdp,
     event, slots, devices, this.irq_raised, base] = state;
    this.command_ring = { deq, ccs };
    this.event = { segment: event[0], index: event[1], cycle: event[2] };
    this.slots = slots.map(s => s && {
        port: s[0],
        eps: Object.fromEntries(s[1].map(e => [e[0], { deq: e[1], ccs: e[2], state: e[3], data: e[4] || undefined, total: e[5], short: e[6] }])),
    });
    this.port_devices.forEach((d, i) => { d.reset(); [d.configuration, d.idle, d.boot] = devices[i]; });
    if(base !== this.bar0_base) this.remap_mmio(this.bar0_base, base);
    this.schedule();
};
