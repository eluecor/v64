#![allow(dead_code)]

use crate::addr::PhysPage;

pub const MAX_CHAIN_SLOTS: usize = 8192;
pub const INVALID_WASM_INDEX: u32 = 0;
pub const DEFAULT_CHAIN_FUEL: u32 = 16;

const NO_NEXT_SLOT: u32 = u32::MAX;

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct ChainTargetKey {
    pub phys_page: PhysPage,
    pub page_offset: u16,
    pub mode_flags: u16,
}

#[derive(Copy, Clone, Debug)]
struct SlotMeta {
    target: ChainTargetKey,
    next_in_page: u32,
    in_use: bool,
}

impl SlotMeta {
    const EMPTY: Self = Self {
        target: ChainTargetKey {
            phys_page: PhysPage::from_u32(0),
            page_offset: 0,
            mode_flags: 0,
        },
        next_in_page: NO_NEXT_SLOT,
        in_use: false,
    };
}

#[no_mangle]
pub static mut CHAIN_TARGETS: [u32; MAX_CHAIN_SLOTS] = [INVALID_WASM_INDEX; MAX_CHAIN_SLOTS];

#[no_mangle]
pub static mut JIT_CHAIN_FUEL: u32 = DEFAULT_CHAIN_FUEL;

/// Indicates whether the current Wasm target supports native `return_call_indirect`.
#[inline(always)]
pub const fn supports_wasm_tail_call() -> bool {
    cfg!(target_feature = "tail-call")
}

pub struct ChainDirectory {
    slots: [SlotMeta; MAX_CHAIN_SLOTS],
    page_heads: [u32; 4096],
    next_alloc: usize,
}

impl ChainDirectory {
    pub const fn new() -> Self {
        Self {
            slots: [SlotMeta::EMPTY; MAX_CHAIN_SLOTS],
            page_heads: [NO_NEXT_SLOT; 4096],
            next_alloc: 1,
        }
    }

    #[inline(always)]
    fn bucket(page: PhysPage) -> usize { (page.as_u32() as usize) & 0xFFF }

    #[inline(always)]
    pub fn slot_linear_addr(slot: u32) -> i32 {
        let base = core::ptr::addr_of!(CHAIN_TARGETS) as usize;
        (base + (slot as usize) * core::mem::size_of::<u32>()) as i32
    }

    pub fn alloc_or_get_slot(&mut self, target: ChainTargetKey, current_wasm_idx: u32) -> Option<u32> {
        let bucket = Self::bucket(target.phys_page);

        let mut cursor = self.page_heads[bucket];
        while cursor != NO_NEXT_SLOT {
            let meta = &self.slots[cursor as usize];
            if meta.in_use && meta.target == target {
                if current_wasm_idx != INVALID_WASM_INDEX {
                    unsafe {
                        CHAIN_TARGETS[cursor as usize] = current_wasm_idx;
                    }
                }
                return Some(cursor);
            }
            cursor = meta.next_in_page;
        }

        if self.next_alloc >= MAX_CHAIN_SLOTS {
            return None;
        }
        let slot = self.next_alloc as u32;
        self.next_alloc += 1;

        self.slots[slot as usize] = SlotMeta {
            target,
            next_in_page: self.page_heads[bucket],
            in_use: true,
        };
        self.page_heads[bucket] = slot;

        unsafe {
            CHAIN_TARGETS[slot as usize] = current_wasm_idx;
        }
        Some(slot)
    }

    pub fn bind_compiled_target(&mut self, target: ChainTargetKey, wasm_table_index: u32) {
        let bucket = Self::bucket(target.phys_page);
        let mut cursor = self.page_heads[bucket];
        while cursor != NO_NEXT_SLOT {
            let meta = &self.slots[cursor as usize];
            if meta.in_use && meta.target == target {
                unsafe {
                    CHAIN_TARGETS[cursor as usize] = wasm_table_index;
                }
            }
            cursor = meta.next_in_page;
        }
    }

    pub fn invalidate_page(&mut self, phys_page: PhysPage) {
        let bucket = Self::bucket(phys_page);
        let mut cursor = self.page_heads[bucket];
        while cursor != NO_NEXT_SLOT {
            let meta = &self.slots[cursor as usize];
            if meta.in_use && meta.target.phys_page == phys_page {
                unsafe {
                    CHAIN_TARGETS[cursor as usize] = INVALID_WASM_INDEX;
                }
            }
            cursor = meta.next_in_page;
        }
    }

    pub fn clear_all(&mut self) {
        unsafe {
            #[allow(static_mut_refs)]
            for entry in CHAIN_TARGETS.iter_mut() {
                *entry = INVALID_WASM_INDEX;
            }
        }
        for head in self.page_heads.iter_mut() {
            *head = NO_NEXT_SLOT;
        }
        for slot in self.slots.iter_mut() {
            *slot = SlotMeta::EMPTY;
        }
        self.next_alloc = 1;
    }
}
