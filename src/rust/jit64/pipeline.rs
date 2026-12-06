#![allow(dead_code)]

use crate::addr::PhysPage;
use crate::jit64::flags64::LazyFlags64;
use crate::jit64::mode_cache::{JitBlockKey, JitModeKey, ModeAwareJitCache};
use crate::jit64::regalloc::{LazyRegAlloc64, RegUsageMask64};

/// Unified 64-bit JIT compilation & dispatch engine coordinating:
/// - Mode-isolated block cache (`CS.L`, `CS.D`, `CPL`)
/// - Lazy register local allocation (`RAX..R15`, `XMM0..XMM15`)
/// - 64-bit lazy flags (`OPSZ_64`)
pub struct Jit64Engine {
    pub cache: ModeAwareJitCache,
    pub lazy_flags: LazyFlags64,
}

impl Jit64Engine {
    pub fn new() -> Self {
        Self {
            cache: ModeAwareJitCache::new(),
            lazy_flags: LazyFlags64::default(),
        }
    }

    #[inline]
    pub fn lookup_block(&self, phys_page: PhysPage, page_offset: u16, mode: JitModeKey) -> Option<u32> {
        self.cache.lookup(JitBlockKey {
            phys_page,
            page_offset,
            mode,
        })
    }

    #[inline]
    pub fn register_block(
        &mut self,
        phys_page: PhysPage,
        page_offset: u16,
        mode: JitModeKey,
        wasm_table_index: u32,
    ) {
        self.cache.insert(
            JitBlockKey {
                phys_page,
                page_offset,
                mode,
            },
            wasm_table_index,
        );
    }

    #[inline]
    pub fn invalidate_page(&mut self, phys_page: PhysPage) {
        self.cache.invalidate_page(phys_page);
    }

    #[inline]
    pub fn allocate_locals(&self, usage: RegUsageMask64) -> LazyRegAlloc64 {
        LazyRegAlloc64::build(usage, 0)
    }
}
