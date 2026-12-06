#![allow(dead_code)]
#![allow(static_mut_refs)]

use crate::cpu::cpu::read_tsc;
use crate::paging::PhysAddr;

pub const HPET_MEM_ADDRESS: PhysAddr = 0xFED0_0000;
pub const HPET_MEM_SIZE: PhysAddr = 0x400;

/// Standard PC HPET period: 69,841,279 fs (~14.31818 MHz).
const HPET_PERIOD_FS: u64 = 69_841_279;

pub struct HpetState {
    pub config: u64,
    pub isr: u64,
    pub main_counter_offset: u64,
    pub last_counter: u64,
    pub timer_cfg: [u64; 3],
    pub timer_cmp: [u64; 3],
}

impl HpetState {
    pub const fn new() -> Self {
        Self {
            config: 0,
            isr: 0,
            main_counter_offset: 0,
            last_counter: 0,
            timer_cfg: [0x0034; 3], // 64-bit capable, periodic capable
            timer_cmp: [0xFFFF_FFFF_FFFF_FFFF; 3],
        }
    }

    pub unsafe fn current_counter(&mut self) -> u64 {
        if (self.config & 1) == 0 {
            return self.last_counter;
        }
        // Scale 100 MHz-ish TSC down to ~14.318 MHz monotonically
        let scaled = read_tsc() / 7;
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

pub static mut HPET: HpetState = HpetState::new();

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
                HPET.main_counter_offset = HPET.last_counter.wrapping_sub(read_tsc() / 7);
            }
            HPET.config = val & 0x3;
        },
        0x20 => HPET.isr &= !val,
        0xF0 => {
            if (HPET.config & 1) == 0 {
                HPET.last_counter = val;
                HPET.main_counter_offset = val.wrapping_sub(read_tsc() / 7);
            }
        },
        0x100 => HPET.timer_cfg[0] = (HPET.timer_cfg[0] & !0x7F4E) | (val & 0x7F4E),
        0x108 => HPET.timer_cmp[0] = val,
        0x120 => HPET.timer_cfg[1] = (HPET.timer_cfg[1] & !0x7F4E) | (val & 0x7F4E),
        0x128 => HPET.timer_cmp[1] = val,
        0x140 => HPET.timer_cfg[2] = (HPET.timer_cfg[2] & !0x7F4E) | (val & 0x7F4E),
        0x148 => HPET.timer_cmp[2] = val,
        _ => {},
    }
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
