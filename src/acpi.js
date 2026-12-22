// http://www.uefi.org/sites/default/files/resources/ACPI_6_1.pdf

import { v86 } from "./main.js";
import { LOG_ACPI } from "../src/const.js";
import { h } from "./lib.js";
import { dbg_log, dbg_assert } from "./log.js";

// For Types Only
import { CPU } from "./cpu.js";

const PMTIMER_FREQ_SECONDS = 3579545;

/**
 * @constructor
 * @param {CPU} cpu
 * @param {BusConnector=} bus
 */
export function ACPI(cpu, bus)
{
    /** @type {CPU} */
    this.cpu = cpu;
    this.bus = bus;

    var io = cpu.io;

    var acpi = {
        // OVMF espera la gestion de energia donde la tiene PIIX4: 00:01.3
        pci_id: cpu.is_uefi() ? 1 << 3 | 3 : 0x07 << 3,
        pci_space: [
            0x86, 0x80, 0x13, 0x71, 0x07, 0x00, 0x80, 0x02, 0x08, 0x00, 0x80, 0x06, 0x00, 0x00, 0x80, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0x01, 0x00, 0x00,
        ],
        pci_bars: [],
        name: "acpi",
    };

    // 00:07.0 Bridge: Intel Corporation 82371AB/EB/MB PIIX4 ACPI (rev 08)
    cpu.devices.pci.register_device(acpi);
    if(cpu.is_uefi())
    {
        const space = cpu.devices.pci.device_spaces[acpi.pci_id];
        space[0x40 >> 2] = 0xB001;  // PMBA: los puertos de abajo
        space[0x80 >> 2] = 1;       // PMIOSE
    }

    this.timer_last_value = 0;
    this.timer_imprecision_offset = 0;

    this.status = 1;
    this.pm1_status = 0;
    this.pm1_enable = 0;
    this.last_timer = this.get_timer(v86.microtick());

    this.gpe = new Uint8Array(4);

    io.register_read(0xB000, this, undefined, function()
    {
        dbg_log("ACPI pm1_status read", LOG_ACPI);
        return this.pm1_status;
    });
    io.register_write(0xB000, this, undefined, function(value)
    {
        dbg_log("ACPI pm1_status write: " + h(value, 4), LOG_ACPI);
        this.pm1_status &= ~value;
    });

    io.register_read(0xB002, this, undefined, function()
    {
        dbg_log("ACPI pm1_enable read", LOG_ACPI);
        return this.pm1_enable;
    });
    io.register_write(0xB002, this, undefined, function(value)
    {
        dbg_log("ACPI pm1_enable write: " + h(value), LOG_ACPI);
        this.pm1_enable = value;
    });

    // ACPI status
    io.register_read(0xB004, this, function()
    {
        dbg_log("ACPI status read8", LOG_ACPI);
        return this.status & 0xFF;
    }, function()
    {
        dbg_log("ACPI status read", LOG_ACPI);
        return this.status;
    });
    io.register_write(0xB004, this, undefined, function(value)
    {
        dbg_log("ACPI status write: " + h(value), LOG_ACPI);
        // SLP_EN (bit 13) con SLP_TYP (bits 10-12): el SSDT de SeaBIOS define S5 (apagado) = 0.
        // Solo existen S0 y S5; cualquier otra peticion de suspension se trata como apagado.
        if(value & (1 << 13))
        {
            const slp_typ = (value >> 10) & 7;
            console.log("ACPI: el sistema operativo pide apagar (SLP_TYP=" + slp_typ + ")");
            this.status = value & ~(1 << 13);
            this.pm1_status |= 1 << 15; // WAK_STS
            if(this.bus)
            {
                this.bus.send("acpi-poweroff", slp_typ);
            }
            return;
        }
        this.status = value;
    });

    // ACPI, pmtimer
    io.register_read(0xB008, this, undefined, undefined, function()
    {
        var value = this.get_timer(v86.microtick()) & 0xFFFFFF;
        //dbg_log("pmtimer read: " + h(value >>> 0), LOG_ACPI);
        return value;
    });

    // Conexion en caliente PCI de PIIX4 (DSDT/SSDT de SeaBIOS): PCIU (0xAE00, ranuras con
    // dispositivo nuevo), PCID (0xAE04, ranuras a retirar) y B0EJ (0xAE08, expulsar). Sin estos
    // puertos se leia 0xFFFFFFFF: el AML veia "retirar" en todas las ranuras y Linux (acpiphp)
    // desconectaba el controlador IDE (no habia disco con ACPI).
    for(let port = 0xAE00; port < 0xAE10; port++)
    {
        io.register_read(port, this, function() { return 0; }, function() { return 0; }, function() { return 0; });
        io.register_write(port, this, function() {}, function() {}, function(value)
        {
            if(port === 0xAE08 && value)
            {
                dbg_log("ACPI: peticion de expulsion PCI ignorada: " + h(value >>> 0), LOG_ACPI);
            }
        });
    }

    // ACPI, gpe
    io.register_read(0xAFE0, this, function()
    {
        dbg_log("Read gpe#0", LOG_ACPI);
        return this.gpe[0];
    });
    io.register_read(0xAFE1, this, function()
    {
        dbg_log("Read gpe#1", LOG_ACPI);
        return this.gpe[1];
    });
    io.register_read(0xAFE2, this, function()
    {
        dbg_log("Read gpe#2", LOG_ACPI);
        return this.gpe[2];
    });
    io.register_read(0xAFE3, this, function()
    {
        dbg_log("Read gpe#3", LOG_ACPI);
        return this.gpe[3];
    });

    io.register_write(0xAFE0, this, function(value)
    {
        dbg_log("Write gpe#0: " + h(value), LOG_ACPI);
        this.gpe[0] = value;
    });
    io.register_write(0xAFE1, this, function(value)
    {
        dbg_log("Write gpe#1: " + h(value), LOG_ACPI);
        this.gpe[1] = value;
    });
    io.register_write(0xAFE2, this, function(value)
    {
        dbg_log("Write gpe#2: " + h(value), LOG_ACPI);
        this.gpe[2] = value;
    });
    io.register_write(0xAFE3, this, function(value)
    {
        dbg_log("Write gpe#3: " + h(value), LOG_ACPI);
        this.gpe[3] = value;
    });
}

ACPI.prototype.timer = function(now)
{
    var timer = this.get_timer(now);
    var highest_bit_changed = ((timer ^ this.last_timer) & (1 << 23)) !== 0;

    if((this.pm1_enable & 1) && highest_bit_changed)
    {
        dbg_log("ACPI raise irq", LOG_ACPI);
        this.pm1_status |= 1;
        this.cpu.device_raise_irq(9);
    }
    else
    {
        this.cpu.device_lower_irq(9);
    }

    this.last_timer = timer;
    return 100; // TODO
};

ACPI.prototype.get_timer = function(now)
{
    const t = Math.round(now * (PMTIMER_FREQ_SECONDS / 1000));

    // Due to the low precision of JavaScript's time functions we increment the
    // returned timer value every time it is read

    if(t <= this.timer_last_value)
    {
        // don't go past 1ms or backwards on clock jitter

        if(this.timer_imprecision_offset < PMTIMER_FREQ_SECONDS / 1000)
        {
            this.timer_imprecision_offset++;
        }
    }
    else
    {
        const previous_timer = this.timer_last_value + this.timer_imprecision_offset;

        // don't go back in time

        if(previous_timer <= t)
        {
            this.timer_imprecision_offset = 0;
            this.timer_last_value = t;
        }
        else
        {
            dbg_log("Warning: Overshot pmtimer, waiting;" +
                    " current=" + t +
                    " last=" + this.timer_last_value +
                    " offset=" + this.timer_imprecision_offset, LOG_ACPI);
        }
    }

    return this.timer_last_value + this.timer_imprecision_offset;
};

/**
 * Builds a minimal 56-byte ACPI HPET description table pointing at 0xFED00000
 * for 64-bit Windows 7 / Linux kernels.
 */
ACPI.prototype.get_hpet_table = function()
{
    const table = new Uint8Array(56);
    // Signature "HPET"
    table[0] = 0x48; table[1] = 0x50; table[2] = 0x45; table[3] = 0x54;
    table[4] = 56; // Length
    table[8] = 1;  // Revision
    // OEM ID "V86X64"
    table[10] = 0x56; table[11] = 0x38; table[12] = 0x36;
    table[13] = 0x58; table[14] = 0x36; table[15] = 0x34;
    // Event Timer Block ID: 0x8086A201 (Intel, 3 timers, 64-bit)
    table[36] = 0x01; table[37] = 0xA2; table[38] = 0x86; table[39] = 0x80;
    // Base Address Generic Address Structure (System Memory, 64-bit @ 0xFED00000)
    table[40] = 0;  // Address Space ID: System Memory
    table[41] = 64; // Register Bit Width
    table[44] = 0x00; table[45] = 0x00; table[46] = 0xD0; table[47] = 0xFE;
    // Checksum
    let sum = 0;
    for(let i = 0; i < 56; i++) sum = (sum + table[i]) & 0xFF;
    table[9] = (-sum) & 0xFF;
    return table;
};

ACPI.prototype.get_state = function()
{
    var state = [];
    state[0] = this.status;
    state[1] = this.pm1_status;
    state[2] = this.pm1_enable;
    state[3] = this.gpe;
    return state;
};

ACPI.prototype.set_state = function(state)
{
    this.status = state[0];
    this.pm1_status = state[1];
    this.pm1_enable = state[2];
    this.gpe = state[3];
};
