import { dbg_log } from "./log.js";
import { LOG_BIOS } from "./const.js";
import { DSDT, SSDT } from "./acpi_tables.js";

// For Types Only
import { CPU } from "./cpu.js";

// Arranque con firmware UEFI (OVMF para la maquina i440FX de QEMU): flash con las variables y los datos
// que OVMF pide por fw_cfg. Las tablas ACPI, que SeaBIOS crea por si mismo, se le entregan hechas.

const STATUS_READY = 0x80;
const BLOCK = 4096;

/** Chip de memoria flash paralela con el juego de ordenes de Intel (CFI 01), como la de QEMU
 * @constructor
 * @param {CPU} cpu
 * @param {Uint8Array} image
 */
export function Flash(cpu, image)
{
    this.cpu = cpu;
    this.base = 0x100000000 - image.length;
    // reservada con la memoria (allocate_memory_with_flash), justo delante de ella
    this.size = image.length;
    this.offset = cpu.mem8.byteOffset - image.length;
    this.data().set(image);
    this.dirty = false;
    this.command = 0;        // orden que espera su segundo ciclo
    this.set_status_mode(false);
    this.status = 0;

    cpu.io.mmap_register(this.base, image.length,
        () => this.status,   // los datos los sirve el nucleo (memory.rs)
        (addr, value) => this.write(addr - this.base >>> 0, value),
        () => this.status * 0x01010101 | 0,
        (addr, value) =>
        {
            for(let i = 0; i < 4; i++) this.write((addr - this.base >>> 0) + i, value >>> i * 8 & 0xFF);
        }
    );
}

/** Vista nueva en cada uso: si la memoria de wasm crece, las anteriores dejan de valer */
Flash.prototype.data = function()
{
    return new Uint8Array(this.cpu.wasm_memory.buffer, this.offset, this.size);
};

Flash.prototype.set_status_mode = function(on)
{
    this.status_mode = on;
    this.cpu.wm.exports["flash_set_readable"](on ? 0 : 1);
};

Flash.prototype.write = function(offset, value)
{
    const command = this.command;
    this.command = 0;
    if(command === 0x10) // programar un byte: solo puede pasar bits de 1 a 0
    {
        this.data()[offset] &= value;
        this.dirty = true;
        this.status = STATUS_READY;
        this.set_status_mode(true);
    }
    else if(command === 0x20) // borrar un bloque, con confirmacion
    {
        if(value === 0xD0)
        {
            const start = offset & ~(BLOCK - 1);
            this.data().fill(0xFF, start, start + BLOCK);
            this.dirty = true;
        }
        this.status = STATUS_READY;
        this.set_status_mode(true);
    }
    else switch(value)
    {
        case 0x10: case 0x40: this.command = 0x10; break;
        case 0x20: this.command = 0x20; break;
        case 0x50: this.status = 0; break;
        case 0x70: this.set_status_mode(true); break;
        case 0xFF: this.set_status_mode(false); break;
        default: dbg_log("Flash: orden desconocida " + value.toString(16), LOG_BIOS);
    }
};

Flash.prototype.get_state = function()
{
    return [this.data(), this.command, this.status, this.status_mode];
};

Flash.prototype.set_state = function(state)
{
    this.data().set(state[0]);
    this.command = state[1];
    this.status = state[2];
    this.set_status_mode(state[3]);
};

/**
 * Archivos de fw_cfg con las tablas ACPI y las instrucciones para colocarlas ("etc/table-loader", ver
 * docs/specs/fw_cfg.txt y hw/acpi/bios-linker-loader.c de QEMU).
 */
export function acpi_files(memory_size, cpus)
{
    const decode = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
    const TABLES = "etc/acpi/tables", RSDP = "etc/acpi/rsdp";
    const parts = [], loader = [];
    let length = 0;

    const name56 = (buffer, at, name) => { for(let i = 0; i < name.length; i++) buffer[at + i] = name.charCodeAt(i); };
    const entry = fill => { const b = new Uint8Array(128); fill(b, new DataView(b.buffer)); loader.push(b); };
    const allocate = (file, align, zone) => entry((b, v) =>
    {
        v.setUint32(0, 1, true); name56(b, 4, file); v.setUint32(60, align, true); b[64] = zone;
    });
    const pointer = (file, source, offset) => entry((b, v) =>
    {
        v.setUint32(0, 2, true); name56(b, 4, file); name56(b, 60, source); v.setUint32(116, offset, true); b[120] = 4;
    });
    const checksum = (file, offset, start, size) => entry((b, v) =>
    {
        v.setUint32(0, 3, true); name56(b, 4, file);
        v.setUint32(60, offset, true); v.setUint32(64, start, true); v.setUint32(68, size, true);
    });
    const add = bytes =>
    {
        const at = length, padded = new Uint8Array(bytes.length + 63 & ~63);
        padded.set(bytes);
        parts.push(padded);
        length += padded.length;
        return at;
    };
    /** Tabla con cabecera estandar; `fill` escribe el cuerpo */
    const table = (signature, revision, size, fill) =>
    {
        const b = new Uint8Array(size), v = new DataView(b.buffer);
        name56(b, 0, signature);
        v.setUint32(4, size, true);
        b[8] = revision;
        name56(b, 10, "V64   "); name56(b, 16, "V64" + signature + " ");
        v.setUint32(24, 1, true); name56(b, 28, "V64 "); v.setUint32(32, 1, true);
        fill(b, v);
        return add(b);
    };

    allocate(RSDP, 16, 2);
    allocate(TABLES, 64, 1);

    const facs = new Uint8Array(64);
    name56(facs, 0, "FACS"); facs[4] = 64;
    const facs_at = add(facs);
    const dsdt_at = add(decode(DSDT));

    const ssdt = decode(SSDT), view = new DataView(ssdt.buffer);
    const values = { 0x8A7A6A51: Math.max(0x80000000, memory_size), 0x8A7A6A52: 0xFEBFFFFF, 0x8A7A6A53: (1 << cpus) - 1 };
    for(let i = 36; i + 4 <= ssdt.length; i++)
    {
        const value = values[view.getUint32(i, true)];
        if(value !== undefined) view.setUint32(i, value, true);
    }
    const ssdt_at = add(ssdt);
    checksum_later(ssdt_at, ssdt.length);

    function checksum_later(at, size)
    {
        parts.checksums = parts.checksums || [];
        parts.checksums.push([at, size]);
    }

    const fadt_at = table("FACP", 1, 116, (b, v) =>
    {
        v.setUint32(36, facs_at, true); v.setUint32(40, dsdt_at, true);
        b[44] = 1;
        v.setUint16(46, 9, true);                                      // SCI
        v.setUint32(48, 0xB2, true); b[52] = 0xF1; b[53] = 0xF0;
        v.setUint32(56, 0xB000, true); v.setUint32(64, 0xB004, true); v.setUint32(76, 0xB008, true); v.setUint32(80, 0xAFE0, true);
        b[88] = 4; b[89] = 2; b[91] = 4; b[92] = 4;
        v.setUint16(96, 0xFFF, true); v.setUint16(98, 0xFFF, true);
        v.setUint32(112, 0x80A5, true);
    });
    checksum_later(fadt_at, 116);

    const madt_size = 44 + cpus * 8 + 12 + 4 * 10 + 6;
    const madt_at = table("APIC", 1, madt_size, (b, v) =>
    {
        v.setUint32(36, 0xFEE00000, true); v.setUint32(40, 1, true);
        let at = 44;
        for(let i = 0; i < cpus; i++, at += 8) { b[at] = 0; b[at + 1] = 8; b[at + 2] = b[at + 3] = i; b[at + 4] = 1; }
        b[at] = 1; b[at + 1] = 12; v.setUint32(at + 4, 0xFEC00000, true); at += 12;
        for(const irq of [5, 9, 10, 11]) // interrupciones PCI: por nivel, activas en alto
        {
            b[at] = 2; b[at + 1] = 10; b[at + 3] = irq; v.setUint32(at + 4, irq, true); v.setUint16(at + 8, 0xD, true); at += 10;
        }
        b[at] = 4; b[at + 1] = 6; b[at + 2] = 0xFF; b[at + 5] = 1;     // NMI en LINT1
    });
    checksum_later(madt_at, madt_size);

    const hpet_at = table("HPET", 1, 56, (b, v) =>
    {
        v.setUint32(36, 0x8086A201, true); v.setUint32(44, 0xFED00000, true);
    });
    checksum_later(hpet_at, 56);

    const list = [fadt_at, ssdt_at, madt_at, hpet_at];
    const rsdt_at = table("RSDT", 1, 36 + list.length * 4, (b, v) => list.forEach((at, i) => v.setUint32(36 + i * 4, at, true)));
    checksum_later(rsdt_at, 36 + list.length * 4);

    const tables = new Uint8Array(length);
    let at = 0;
    for(const p of parts) { tables.set(p, at); at += p.length; }

    // direcciones definitivas primero, sumas de comprobacion despues
    pointer(TABLES, TABLES, fadt_at + 36);
    pointer(TABLES, TABLES, fadt_at + 40);
    list.forEach((_, i) => pointer(TABLES, TABLES, rsdt_at + 36 + i * 4));
    for(const [start, size] of parts.checksums)
    {
        tables[start + 9] = 0;
        checksum(TABLES, start + 9, start, size);
    }
    const rsdp = new Uint8Array(20);
    name56(rsdp, 0, "RSD PTR "); name56(rsdp, 9, "V64   ");
    new DataView(rsdp.buffer).setUint32(16, rsdt_at, true);
    pointer(RSDP, TABLES, 16);
    checksum(RSDP, 8, 0, 20);

    const script = new Uint8Array(loader.length * 128);
    loader.forEach((b, i) => script.set(b, i * 128));
    return [
        { name: RSDP, data: rsdp },
        { name: TABLES, data: tables },
        { name: "etc/table-loader", data: script },
    ];
}

/** Nucleo, initrd y linea de ordenes para que OVMF arranque Linux sin disco (claves de fw_cfg) */
export function kernel_items(kernel, initrd, cmdline)
{
    const u32 = x => new Uint8Array(Uint32Array.of(x).buffer), items = {};
    const bytes = new Uint8Array(kernel), setup = ((bytes[0x1F1] || 4) + 1) * 512;
    const text = new TextEncoder().encode((initrd ? "initrd=initrd " : "") + cmdline + "\0");
    items[0x17] = u32(setup); items[0x18] = bytes.subarray(0, setup);
    items[0x08] = u32(bytes.length - setup); items[0x11] = bytes.subarray(setup);
    if(initrd) { items[0x0B] = u32(initrd.byteLength); items[0x12] = new Uint8Array(initrd); }
    items[0x14] = u32(text.length); items[0x15] = text;
    return items;
}
