#![allow(dead_code)]

use crate::addr::PhysPage;

#[repr(transparent)]
#[derive(Copy, Clone, Default, Debug, Eq, PartialEq, Hash)]
pub struct JitModeKey(pub u16);

impl JitModeKey {
    const BIT_IS_64BIT: u16 = 1 << 0;
    const BIT_IS_32BIT: u16 = 1 << 1;
    const BIT_IS_USER: u16 = 1 << 2;
    const BIT_LONG_ACTIVE: u16 = 1 << 3;
    const BIT_STACK_32: u16 = 1 << 4;

    #[inline(always)]
    pub const fn new(
        is_64bit: bool,
        is_32bit: bool,
        is_user: bool,
        long_active: bool,
        stack_32: bool,
    ) -> Self {
        let mut bits = 0u16;
        if is_64bit {
            bits |= Self::BIT_IS_64BIT | Self::BIT_LONG_ACTIVE;
        }
        else {
            if long_active {
                bits |= Self::BIT_LONG_ACTIVE;
            }
            if is_32bit {
                bits |= Self::BIT_IS_32BIT;
            }
            if stack_32 {
                bits |= Self::BIT_STACK_32;
            }
        }
        if is_user {
            bits |= Self::BIT_IS_USER;
        }
        Self(bits)
    }

    #[inline(always)]
    pub const fn is_64bit(self) -> bool { (self.0 & Self::BIT_IS_64BIT) != 0 }

    #[inline(always)]
    pub const fn is_user(self) -> bool { (self.0 & Self::BIT_IS_USER) != 0 }

    #[inline(always)]
    pub const fn uses_pml4_tlb(self) -> bool { (self.0 & Self::BIT_LONG_ACTIVE) != 0 }

    #[inline(always)]
    pub const fn as_u16(self) -> u16 { self.0 }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct JitBlockKey {
    pub phys_page: PhysPage,
    pub page_offset: u16,
    pub mode: JitModeKey,
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum SlotState {
    Empty = 0,
    Occupied = 1,
    Tombstone = 2,
}

#[derive(Copy, Clone, Debug)]
struct CacheSlot {
    key: JitBlockKey,
    wasm_table_index: u32,
    state: SlotState,
}

// Debe ser holgada respecto a WASM_TABLE_SIZE: con 16384 huecos para 16000 bloques las cadenas
// se llenaban y las inserciones pisaban bloques vivos, que se recompilaban continuamente.
const CACHE_SIZE: usize = 1 << 17;
const CACHE_MASK: usize = CACHE_SIZE - 1;
const MAX_PROBE: usize = 8;

pub struct ModeAwareJitCache {
    slots: Box<[CacheSlot; CACHE_SIZE]>,
    /// claves registradas de cada pagina (para invalidarla sin recorrer toda la tabla)
    by_page: std::collections::HashMap<u32, Vec<(u16, JitModeKey)>>,
}

impl ModeAwareJitCache {
    pub fn new() -> Self {
        let empty = CacheSlot {
            key: JitBlockKey {
                phys_page: PhysPage::from_u32(0),
                page_offset: 0,
                mode: JitModeKey(0),
            },
            wasm_table_index: 0,
            state: SlotState::Empty,
        };
        let vec = vec![empty; CACHE_SIZE];
        let slots: Box<[CacheSlot; CACHE_SIZE]> = vec
            .into_boxed_slice()
            .try_into()
            .unwrap_or_else(|_| unreachable!());
        Self { slots, by_page: std::collections::HashMap::new() }
    }

    #[inline(always)]
    fn hash(key: JitBlockKey) -> usize {
        let x = (key.phys_page.as_u32() as usize)
            .wrapping_mul(0x9E37_79B1)
            ^ ((key.page_offset as usize) << 5)
            ^ ((key.mode.as_u16() as usize) << 11);
        (x ^ (x >> 14)) & CACHE_MASK
    }

    #[inline]
    pub fn lookup(&self, key: JitBlockKey) -> Option<u32> {
        let base = Self::hash(key);
        for d in 0..MAX_PROBE {
            let slot = &self.slots[(base + d) & CACHE_MASK];
            match slot.state {
                SlotState::Empty => return None,
                SlotState::Occupied if slot.key == key => return Some(slot.wasm_table_index),
                SlotState::Occupied | SlotState::Tombstone => {},
            }
        }
        None
    }

    pub fn insert(&mut self, key: JitBlockKey, wasm_table_index: u32) {
        let keys = self.by_page.entry(key.phys_page.as_u32()).or_default();
        if !keys.contains(&(key.page_offset, key.mode)) {
            keys.push((key.page_offset, key.mode));
        }
        let base = Self::hash(key);
        let mut first_tombstone: Option<usize> = None;
        for d in 0..MAX_PROBE {
            let idx = (base + d) & CACHE_MASK;
            match self.slots[idx].state {
                SlotState::Empty => {
                    let target = first_tombstone.unwrap_or(idx);
                    self.slots[target] = CacheSlot {
                        key,
                        wasm_table_index,
                        state: SlotState::Occupied,
                    };
                    return;
                },
                SlotState::Occupied if self.slots[idx].key == key => {
                    self.slots[idx].wasm_table_index = wasm_table_index;
                    return;
                },
                SlotState::Tombstone if first_tombstone.is_none() => {
                    first_tombstone = Some(idx);
                },
                SlotState::Occupied | SlotState::Tombstone => {},
            }
        }
        let target = first_tombstone.unwrap_or(base);
        self.slots[target] = CacheSlot {
            key,
            wasm_table_index,
            state: SlotState::Occupied,
        };
    }

    pub fn invalidate_page(&mut self, phys_page: PhysPage) {
        let Some(keys) = self.by_page.remove(&phys_page.as_u32()) else { return };
        for (page_offset, mode) in keys {
            let key = JitBlockKey { phys_page, page_offset, mode };
            let base = Self::hash(key);
            for d in 0..MAX_PROBE {
                let slot = &mut self.slots[(base + d) & CACHE_MASK];
                if slot.state == SlotState::Occupied && slot.key == key {
                    slot.state = SlotState::Tombstone;
                    slot.wasm_table_index = 0;
                }
            }
        }
    }

    pub fn clear(&mut self) {
        self.by_page.clear();
        for slot in self.slots.iter_mut() {
            slot.state = SlotState::Empty;
            slot.wasm_table_index = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tombstone_preserves_collision_chain() {
        let mut cache = ModeAwareJitCache::new();
        let mode = JitModeKey::new(true, false, false, true, false);
        let p1 = PhysPage::from_u32(1);
        let p2 = PhysPage::from_u32(2);

        // Find two keys that collide into the exact same bucket
        let mut colliding_offset = 0u16;
        let k1_base = JitBlockKey { phys_page: p1, page_offset: 0, mode };
        let b1 = ModeAwareJitCache::hash(k1_base);
        for off in 1..16384u16 {
            let k2 = JitBlockKey { phys_page: p2, page_offset: off, mode };
            if ModeAwareJitCache::hash(k2) == b1 {
                colliding_offset = off;
                break;
            }
        }
        let k2 = JitBlockKey { phys_page: p2, page_offset: colliding_offset, mode };
        cache.insert(k1_base, 101);
        cache.insert(k2, 202);
        assert_eq!(cache.lookup(k1_base), Some(101));
        assert_eq!(cache.lookup(k2), Some(202));

        // Invalidating p1 creates a Tombstone; k2 must still be found
        cache.invalidate_page(p1);
        assert_eq!(cache.lookup(k1_base), None);
        assert_eq!(cache.lookup(k2), Some(202));
    }
}
