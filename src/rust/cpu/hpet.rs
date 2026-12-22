#![allow(dead_code)]
#![allow(static_mut_refs)]

use crate::cpu::cpu::read_tsc;
use crate::paging::PhysAddr;

pub const HPET_MEM_ADDRESS: PhysAddr = 0xFED0_0000;
pub const HPET_MEM_SIZE: PhysAddr = 0x400;

/// Standard PC HPET period: 69,841,279 fs (~14.31818 MHz).
const HPET_PERIOD_FS: u64 = 69_841_279;

/// Contador del HPET a partir del TSC (1 GHz, cpu::TSC_RATE): 14,31818 MHz, el periodo que se
/// anuncia en la capacidad. Antes era TSC/7 (~143 MHz): el reloj del sistema iba 10 veces mas
/// rapido en los SO que usan el HPET (Windows 7 con ACPI).
#[inline(always)]
unsafe fn tsc_to_hpet(tsc: u64) -> u64 { ((tsc as u128 * 14_318_180) / 1_000_000_000) as u64 }

pub struct HpetState {
    pub config: u64,
    pub isr: u64,
    pub main_counter_offset: u64,
    pub last_counter: u64,
    pub timer_cfg: [u64; 3],
    pub timer_cmp: [u64; 3],
    /// periodo de los temporizadores en modo periodico
    pub timer_period: [u64; 3],
    /// un disparo ya entregado (modo no periodico) hasta que se reescriba el comparador
    pub timer_fired: [u8; 3],
    /// linea de IRQ que mantiene activa cada temporizador por nivel (0xFF = ninguna)
    pub timer_line: [u8; 3],
}

impl HpetState {
    pub const fn new() -> Self {
        Self {
            config: 0,
            isr: 0,
            main_counter_offset: 0,
            last_counter: 0,
            // 64 bits, periodico (solo el 0, como en el chipset), y rutas posibles al IOAPIC
            // (bits 63:32): IRQ 20-23
            timer_cfg: [ROUTE_CAP | 0x0030, ROUTE_CAP | 0x0020, ROUTE_CAP | 0x0020],
            timer_cmp: [0xFFFF_FFFF_FFFF_FFFF; 3],
            timer_period: [0; 3],
            timer_fired: [0; 3],
            timer_line: [0xFF; 3],
        }
    }

    pub unsafe fn current_counter(&mut self) -> u64 {
        if (self.config & 1) == 0 {
            return self.last_counter;
        }
        // Scale 100 MHz-ish TSC down to ~14.318 MHz monotonically
        let scaled = tsc_to_hpet(read_tsc());
        let val = scaled.wrapping_add(self.main_counter_offset);
        if val > self.last_counter {
            self.last_counter = val;
        }
        else {
            self.last_counter = self.last_counter.wrapping_add(1);
        }
        self.last_counter
    }
}

const ROUTE_CAP: u64 = 0x00F0_0000u64 << 32;
const TN_INT_TYPE_LEVEL: u64 = 1 << 1;
const TN_INT_ENB: u64 = 1 << 2;
const TN_TYPE_PERIODIC: u64 = 1 << 3;
const TN_VAL_SET: u64 = 1 << 6;
const TN_32MODE: u64 = 1 << 8;
const CFG_ENABLE: u64 = 1;
const CFG_LEGACY: u64 = 1 << 1;
/// pulsos del contador por milisegundo
const TICKS_PER_MS: f64 = 14_318.18;

pub static mut HPET: HpetState = HpetState::new();

unsafe fn timer_irq_line(n: usize) -> u8 {
    if HPET.config & CFG_LEGACY != 0 && n < 2 {
        // LegacyReplacement: temporizador 0 -> IRQ0 (en el IOAPIC, pin 2 por el INT_SRC_OVR del
        // MADT), temporizador 1 -> IRQ8
        if n == 0 { 0 } else { 8 }
    }
    else {
        ((HPET.timer_cfg[n] >> 9) & 0x1F) as u8
    }
}

unsafe fn raise_line(line: u8) {
    if line < 16 {
        crate::cpu::cpu::device_raise_irq_pub(line);
    }
    else {
        crate::cpu::ioapic::set_irq(line);
        crate::cpu::cpu::device_irq_changed_pub();
    }
}

unsafe fn lower_line(line: u8) {
    if line < 16 {
        crate::cpu::cpu::device_lower_irq_pub(line);
    }
    else {
        crate::cpu::ioapic::clear_irq(line);
    }
}

/// Comprueba los comparadores y entrega las interrupciones vencidas. Devuelve los milisegundos
/// hasta el siguiente vencimiento (como los demas temporizadores de `run_hardware_timers`).
#[no_mangle]
pub unsafe extern "C" fn hpet_timer(_now: f64) -> f64 {
    if HPET.config & CFG_ENABLE == 0 {
        return 100.0;
    }
    let counter = HPET.current_counter();
    let mut next = 100.0f64;
    for n in 0..3 {
        let cfg = HPET.timer_cfg[n];
        if cfg & TN_INT_ENB == 0 {
            continue;
        }
        let m32 = cfg & TN_32MODE != 0;
        let (cnt, cmp) = if m32 { (counter & 0xFFFF_FFFF, HPET.timer_cmp[n] & 0xFFFF_FFFF) } else { (counter, HPET.timer_cmp[n]) };
        let periodic = cfg & TN_TYPE_PERIODIC != 0 && HPET.timer_period[n] != 0;
        let due = if m32 { (cnt.wrapping_sub(cmp) as u32 as i32) >= 0 } else { (cnt.wrapping_sub(cmp) as i64) >= 0 };
        if due && (periodic || HPET.timer_fired[n] == 0) {
            let line = timer_irq_line(n);
            if cfg & TN_INT_TYPE_LEVEL != 0 {
                HPET.isr |= 1 << n;
                HPET.timer_line[n] = line;
                raise_line(line);
            }
            else {
                raise_line(line);
                lower_line(line);
            }
            if periodic {
                // avanzar el comparador hasta pasar el contador (sin rafagas si nos retrasamos)
                let p = HPET.timer_period[n];
                let mut c = HPET.timer_cmp[n];
                let behind = counter.wrapping_sub(c);
                c = c.wrapping_add((behind / p + 1) * p);
                HPET.timer_cmp[n] = if m32 { c & 0xFFFF_FFFF } else { c };
            }
            else {
                HPET.timer_fired[n] = 1;
            }
        }
        if periodic || HPET.timer_fired[n] == 0 {
            let cmp = if m32 { HPET.timer_cmp[n] & 0xFFFF_FFFF } else { HPET.timer_cmp[n] };
            let left = if m32 { (cmp.wrapping_sub(counter & 0xFFFF_FFFF) as u32) as f64 } else { cmp.wrapping_sub(counter) as f64 };
            let ms = left / TICKS_PER_MS;
            if ms < next {
                next = ms;
            }
        }
    }
    next.max(0.0)
}

pub unsafe fn read64(offset: u32) -> u64 {
    match offset & !7 {
        0x00 => {
            // General Capabilities and ID Register:
            // Bits 63:32 = period in fs, Bit 15 = LegacyReplacement, Bit 13 = 64-bit counter,
            // Bits 12:8 = num_timers - 1 (2 => 3 timers), Bits 7:0 = rev (1)
            (HPET_PERIOD_FS << 32) | (1 << 15) | (1 << 13) | (2 << 8) | 0x8086_0001
        },
        0x10 => HPET.config,
        0x20 => HPET.isr,
        0xF0 => HPET.current_counter(),
        0x100 => HPET.timer_cfg[0],
        0x108 => HPET.timer_cmp[0],
        0x120 => HPET.timer_cfg[1],
        0x128 => HPET.timer_cmp[1],
        0x140 => HPET.timer_cfg[2],
        0x148 => HPET.timer_cmp[2],
        _ => 0,
    }
}

pub unsafe fn write64(offset: u32, val: u64) {
    match offset & !7 {
        0x10 => {
            let was_enabled = (HPET.config & 1) != 0;
            let now_enabled = (val & 1) != 0;
            if !was_enabled && now_enabled {
                HPET.main_counter_offset = HPET.last_counter.wrapping_sub(tsc_to_hpet(read_tsc()));
            }
            HPET.config = val & 0x3;
        },
        0x20 => {
            for n in 0..3 {
                if val & (1 << n) != 0 && HPET.isr & (1 << n) != 0 && HPET.timer_line[n] != 0xFF {
                    lower_line(HPET.timer_line[n]);
                    HPET.timer_line[n] = 0xFF;
                }
            }
            HPET.isr &= !val;
        },
        0xF0 => {
            if (HPET.config & 1) == 0 {
                HPET.last_counter = val;
                HPET.main_counter_offset = val.wrapping_sub(tsc_to_hpet(read_tsc()));
            }
        },
        0x100 => write_cfg(0, val),
        0x108 => write_cmp(0, val),
        0x120 => write_cfg(1, val),
        0x128 => write_cmp(1, val),
        0x140 => write_cfg(2, val),
        0x148 => write_cmp(2, val),
        _ => {},
    }
}

unsafe fn write_cfg(n: usize, val: u64) {
    let old = HPET.timer_cfg[n];
    // escribibles: tipo de IRQ, habilitar, periodico (solo T0), VAL_SET, 32 bits, ruta, FSB
    let mask = 0x7F4E & if n == 0 { !0 } else { !TN_TYPE_PERIODIC };
    HPET.timer_cfg[n] = (old & !mask) | (val & mask);
    if old & TN_INT_ENB != 0 && val & TN_INT_ENB == 0 && HPET.timer_line[n] != 0xFF {
        lower_line(HPET.timer_line[n]);
        HPET.timer_line[n] = 0xFF;
        HPET.isr &= !(1 << n);
    }
}

unsafe fn write_cmp(n: usize, val: u64) {
    let cfg = HPET.timer_cfg[n];
    if cfg & TN_TYPE_PERIODIC != 0 {
        if cfg & TN_VAL_SET != 0 {
            // con VAL_SET la escritura fija el comparador; el periodo es la siguiente
            HPET.timer_cmp[n] = val;
            HPET.timer_cfg[n] &= !TN_VAL_SET;
        }
        else {
            HPET.timer_period[n] = val;
        }
        if HPET.timer_period[n] == 0 {
            HPET.timer_period[n] = val;
        }
    }
    else {
        HPET.timer_cmp[n] = val;
    }
    HPET.timer_fired[n] = 0;
}

pub unsafe fn read32(offset: u32) -> u32 {
    let val64 = read64(offset & !7);
    if (offset & 4) != 0 {
        (val64 >> 32) as u32
    }
    else {
        val64 as u32
    }
}

pub unsafe fn write32(offset: u32, val: u32) {
    let aligned = offset & !7;
    if aligned == 0x20 {
        // W1C register: only clear bits explicitly written as 1 in the targeted half
        let clear_mask = if (offset & 4) != 0 {
            (val as u64) << 32
        }
        else {
            val as u64
        };
        HPET.isr &= !clear_mask;
        return;
    }
    let cur = read64(aligned);
    let next = if (offset & 4) != 0 {
        (cur & 0xFFFF_FFFF) | ((val as u64) << 32)
    }
    else {
        (cur & !0xFFFF_FFFF) | (val as u64)
    };
    write64(aligned, next);
}

#[no_mangle]
pub unsafe extern "C" fn hpet_state_ptr() -> *mut HpetState { core::ptr::addr_of_mut!(HPET) }

#[no_mangle]
pub extern "C" fn hpet_state_size() -> u32 { core::mem::size_of::<HpetState>() as u32 }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hpet_w1c_32bit_preserves_other_half() {
        unsafe {
            HPET.isr = (1u64 << 32) | 1u64;
            write32(0x20, 1);
            assert_eq!(HPET.isr, 1u64 << 32);
            write32(0x24, 1);
            assert_eq!(HPET.isr, 0);
        }
    }
}
