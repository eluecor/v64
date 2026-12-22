/// Virtual (linear) address type.
///
/// In classic 32-bit builds this is `u32` (zero overhead). Under `--features x86_64`
/// it expands to `u64` while keeping `PhysAddr` at `u32` for `wasm32` linear memory.
#[cfg(feature = "x86_64")]
pub type VirtAddr = u64;
#[cfg(not(feature = "x86_64"))]
pub type VirtAddr = u32;

/// Physical address type (always 32-bit to address `wasm32` linear memory directly).
pub type PhysAddr = u32;

pub type OrPageFault<T> = Result<T, ()>;

macro_rules! return_on_pagefault {
    ($expr:expr) => {
        match $expr {
            Ok(v) => v,
            Err(()) => return,
        }
    };
    ($expr:expr, $ret:expr) => {
        match $expr {
            Ok(v) => v,
            Err(()) => return $ret,
        }
    };
}

macro_rules! break_on_pagefault {
    ($expr:expr) => {
        match $expr {
            Ok(v) => v,
            Err(()) => break,
        }
    };
}

#[cfg(feature = "x86_64")]
pub mod mmu64 {
    #![allow(dead_code)]
    #![allow(static_mut_refs)]

    use crate::cpu::cpu::{
        is_64bit_mode, trigger_gp, trigger_pagefault, CR0_WP, CR4_PGE, CR4_SMEP, EFER_NXE,
        PAGE_TABLE_ACCESSED_MASK, PAGE_TABLE_DIRTY_MASK, PAGE_TABLE_GLOBAL_MASK,
        PAGE_TABLE_NX_MASK, PAGE_TABLE_PRESENT_MASK, PAGE_TABLE_PSE_MASK, PAGE_TABLE_RW_MASK,
        PAGE_TABLE_USER_MASK,
    };
    use crate::cpu::global_pointers::{cr, efer};
    use crate::cpu::memory;
    use crate::cpu::x86_64::is_canonical_addr;
    use crate::jit;
    use crate::page::Page;
    use crate::paging::{OrPageFault, PhysAddr};

    /// 2^17 = 131,072 entries * 16 bytes = 2 MB direct-mapped tagged TLB.
    pub const TLB64_BITS: usize = 17;
    pub const TLB64_SIZE: usize = 1 << TLB64_BITS;
    pub const TLB64_MASK: usize = TLB64_SIZE - 1;

    pub const TLB64_VALID: u64 = 1 << 0;
    pub const TLB64_USER_OK: u64 = 1 << 1;
    pub const TLB64_WRITE_OK: u64 = 1 << 2;
    pub const TLB64_EXEC_OK: u64 = 1 << 3;
    pub const TLB64_NOT_MMIO: u64 = 1 << 4;
    pub const TLB64_NOT_CODE: u64 = 1 << 5;
    pub const TLB64_GLOBAL: u64 = 1 << 6;
    pub const TLB64_GEN_SHIFT: u32 = 7;
    pub const TLB64_GEN_MASK: u64 = 0x1F << TLB64_GEN_SHIFT;

    #[repr(C, align(16))]
    #[derive(Copy, Clone)]
    pub struct TlbEntry64 {
        /// Bits 12..63: virtual page address (`vaddr & !0xFFF`).
        /// Bits 0..11: pre-validated permission/status bits (`TLB64_*`).
        /// Invalid entries have `tag_and_perms == 0`.
        pub tag_and_perms: u64,
        /// Physical 4KB page base address in `wasm32` (`u32`).
        pub phys_page_addr: PhysAddr,
        /// Pre-baked `phys_page_addr.wrapping_add(memory::mem8 as u32)` for JIT fast-path.
        pub mem8_page_addr: u32,
    }

    impl TlbEntry64 {
        pub const INVALID: Self = Self {
            tag_and_perms: 0,
            phys_page_addr: 0,
            mem8_page_addr: 0,
        };
    }

    pub static mut TLB64: [TlbEntry64; TLB64_SIZE] = [TlbEntry64::INVALID; TLB64_SIZE];
    pub static mut TLB64_CR3: u64 = 0;
    pub static mut TLB64_CR2: u64 = 0;
    pub static mut TLB64_PCID: u16 = 0;
    /// Copia de `TLB64_PCID` como u32, leida por el codigo generado por el JIT64.
    pub static mut TLB64_PCID32: u32 = 0;
    /// Current non-global TLB generation (1..=31) stored in `tag_and_perms` bits 7..11.
    pub static mut TLB64_NONGLOBAL_GEN: u64 = 1;

    // --- TLB compacta del codigo generado (JTLB) ---------------------------------------------
    // Copia de las traducciones de TLB64 para el contexto actual, con todo ya comprobado: una
    // tabla por (escritura, usuario) y una sola comparacion de 64 bits en el codigo generado.
    // La etiqueta es la pagina virtual | JTLB_CTX; cambiar JTLB_CTX invalida todo de golpe. Toda
    // operacion que quite o cambie entradas de TLB64 (o cambie de CR3/PCID) la invalida.
    pub const JTLB_SIZE: usize = 1024;
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    pub struct JtlbEntry {
        pub tag: u64,
        /// se suma a los 32 bits bajos de la direccion virtual y da el puntero en la memoria Wasm
        pub addend: u32,
        _pad: u32,
    }
    pub static mut JTLB: [[JtlbEntry; JTLB_SIZE]; 4] =
        [[JtlbEntry { tag: 0, addend: 0, _pad: 0 }; JTLB_SIZE]; 4];
    /// 1..=4095
    pub static mut JTLB_CTX: u64 = 1;

    unsafe fn dispatch_epoch_bump() {
        crate::jit::JIT64_DISPATCH_EPOCH = crate::jit::JIT64_DISPATCH_EPOCH.wrapping_add(1).max(1);
    }

    pub unsafe fn jtlb_flush() {
        dispatch_epoch_bump();
        JTLB_CTX += 1;
        if JTLB_CTX > 0xFFF {
            JTLB_CTX = 1;
            for t in (*(&raw mut JTLB)).iter_mut() {
                t.fill(JtlbEntry { tag: 0, addend: 0, _pad: 0 });
            }
        }
    }

    unsafe fn jtlb_flush_page(vaddr: u64) {
        dispatch_epoch_bump();
        let i = (vaddr >> 12) as usize & (JTLB_SIZE - 1);
        for t in (*(&raw mut JTLB)).iter_mut() {
            t[i].tag = 0;
        }
    }

    /// Si TLB64 tiene la traduccion con los permisos que exige el codigo generado, la copia a la
    /// JTLB y devuelve el puntero en la memoria Wasm.
    #[inline(always)]
    pub unsafe fn jtlb_fill(vaddr: u64, write: bool, user: bool) -> Option<u32> {
        let perms = TLB64_VALID
            | TLB64_NOT_MMIO
            | if user { TLB64_USER_OK } else { 0 }
            | if write { TLB64_WRITE_OK | TLB64_NOT_CODE } else { 0 };
        let phys = tlb64_lookup(vaddr, perms)?;
        let host = (memory::mem8 as u32).wrapping_add(phys);
        JTLB[write as usize | (user as usize) << 1][(vaddr >> 12) as usize & (JTLB_SIZE - 1)] = JtlbEntry {
            tag: (vaddr & !0xFFF) | JTLB_CTX,
            addend: host.wrapping_sub(vaddr as u32),
            _pad: 0,
        };
        Some(host)
    }

    /// Switches `CR3` with optional PCID (`CR4.PCIDE`).
    /// When `pcide` is true and bit 63 (`NO_FLUSH`) is set, existing TLB entries
    /// for other PCIDs are preserved without flushing.
    pub unsafe fn tlb64_set_cr3(new_cr3: u64, pcide: bool) {
        jtlb_flush();
        crate::cpu::x86_64::invalidate_rip_cache_keep_dc();
        if pcide {
            let new_pcid = (new_cr3 & 0xFFF) as u16;
            let no_flush = (new_cr3 & (1u64 << 63)) != 0;
            TLB64_CR3 = new_cr3 & !(1u64 << 63);
            TLB64_PCID = new_pcid;
            TLB64_PCID32 = new_pcid as u32;
            if !no_flush {
                tlb64_clear_pcid(new_pcid);
            }
        }
        else {
            TLB64_CR3 = new_cr3;
            TLB64_PCID = 0;
            TLB64_PCID32 = 0;
            tlb64_clear_non_global();
        }
    }

    pub unsafe fn tlb64_clear_pcid(pcid: u16) {
        jtlb_flush();
        crate::cpu::x86_64::invalidate_rip_cache();
        let pcid_u32 = (pcid & 0xFFF) as u32;
        for entry in TLB64.iter_mut() {
            if entry.tag_and_perms != 0
                && (entry.tag_and_perms & TLB64_GLOBAL) == 0
                && (entry.phys_page_addr & 0xFFF) == pcid_u32
            {
                *entry = TlbEntry64::INVALID;
            }
        }
    }

    /// Fast inline hash index mixing PT/PD bits (12..28) with PDPT/PML4 bits (29..45)
    /// to avoid collisions between kernel (`0xFFFF8000...`) and user (`0x00007FFF...`).
    #[inline(always)]
    pub fn tlb64_index(vaddr: u64) -> usize {
        (((vaddr >> 12) ^ (vaddr >> 29)) as usize) & TLB64_MASK
    }

    #[inline(always)]
    pub unsafe fn tlb64_lookup(vaddr: u64, required_perms: u64) -> Option<PhysAddr> {
        let entry = &TLB64[tlb64_index(vaddr)];
        let page_vaddr = vaddr & !0xFFF;
        let required = page_vaddr | required_perms;
        let is_global = (entry.tag_and_perms & TLB64_GLOBAL) != 0;
        let gen_ok =
            is_global || ((entry.tag_and_perms & TLB64_GEN_MASK) >> TLB64_GEN_SHIFT) == TLB64_NONGLOBAL_GEN;
        if (entry.tag_and_perms & (!0xFFF | required_perms)) == required
            && gen_ok
            && (is_global || (entry.phys_page_addr & 0xFFF) == TLB64_PCID as u32)
        {
            Some((entry.phys_page_addr & !0xFFF) | (vaddr as u32 & 0xFFF))
        }
        else {
            None
        }
    }

    #[inline(always)]
    pub unsafe fn tlb64_insert(vaddr: u64, perms: u64, phys_page_addr: PhysAddr) {
        let idx = tlb64_index(vaddr);
        let phys_aligned = phys_page_addr & !0xFFF;
        let gen_bits = if (perms & TLB64_GLOBAL) != 0 {
            0
        }
        else {
            TLB64_NONGLOBAL_GEN << TLB64_GEN_SHIFT
        };
        TLB64[idx] = TlbEntry64 {
            tag_and_perms: (vaddr & !0xFFF) | perms | gen_bits,
            phys_page_addr: phys_aligned | (TLB64_PCID as u32 & 0xFFF),
            mem8_page_addr: phys_aligned.wrapping_add(memory::mem8 as u32),
        };
    }

    pub unsafe fn tlb64_invlpg(vaddr: u64) {
        jtlb_flush_page(vaddr);
        crate::cpu::x86_64::JIT64_SLOWWHY[7] += 1;
        crate::cpu::x86_64::invalidate_rip_cache();
        let idx = tlb64_index(vaddr);
        if (TLB64[idx].tag_and_perms & !0xFFF) == (vaddr & !0xFFF) {
            TLB64[idx] = TlbEntry64::INVALID;
        }
    }

    pub unsafe fn tlb64_clear_non_global() {
        jtlb_flush();
        crate::cpu::x86_64::invalidate_rip_cache();
        if TLB64_NONGLOBAL_GEN < 31 {
            TLB64_NONGLOBAL_GEN += 1;
            return;
        }
        TLB64_NONGLOBAL_GEN = 1;
        for entry in TLB64.iter_mut() {
            if entry.tag_and_perms != 0 && (entry.tag_and_perms & TLB64_GLOBAL) == 0 {
                *entry = TlbEntry64::INVALID;
            }
        }
    }

    /// Invalida las entradas TLB64 que apuntan a la pagina fisica `phys` (la pagina pasa a
    /// contener codigo compilado y hay que recalcular NOT_CODE).
    pub unsafe fn tlb64_drop_phys_page(phys: u32) {
        jtlb_flush();
        crate::cpu::x86_64::invalidate_rip_cache();
        let target = phys & !0xFFF;
        for entry in TLB64.iter_mut() {
            if entry.tag_and_perms != 0 && (entry.phys_page_addr & !0xFFF) == target {
                *entry = TlbEntry64::INVALID;
            }
        }
    }

    pub unsafe fn tlb64_clear_all() {
        jtlb_flush();
        crate::cpu::x86_64::JIT64_SLOWWHY[6] += 1;
        crate::cpu::x86_64::invalidate_rip_cache();
        TLB64_NONGLOBAL_GEN = 1;
        for entry in TLB64.iter_mut() {
            if entry.tag_and_perms != 0 {
                *entry = TlbEntry64::INVALID;
            }
        }
    }

    #[inline(always)]
    unsafe fn pf64(
        vaddr: u64,
        present: bool,
        write: bool,
        user: bool,
        jit: bool,
        is_instruction_fetch: bool,
        rsvd: bool,
        side_effects: bool,
    ) -> OrPageFault<PhysAddr> {
        if side_effects {
            TLB64_CR2 = vaddr;
            trigger_pagefault(
                vaddr as i32,
                present,
                write,
                user,
                jit,
                is_instruction_fetch,
                rsvd,
            );
        }
        Err(())
    }

    /// Translates a 64-bit virtual address through the tagged TLB or 4-level PML4 page walk.
    #[inline(always)]
    pub unsafe fn translate_address64(
        vaddr: u64,
        for_writing: bool,
        user: bool,
        jit: bool,
        side_effects: bool,
        is_instruction_fetch: bool,
    ) -> OrPageFault<PhysAddr> {
        if is_64bit_mode() {
            let la57 = (*cr.offset(4) & (1 << 12)) != 0;
            let canonical = if la57 {
                ((vaddr as i64) << 7 >> 7) as u64 == vaddr
            }
            else {
                is_canonical_addr(vaddr)
            };
            if !canonical {
                if side_effects {
                    trigger_gp(0);
                }
                return Err(());
            }
        }

        let mut required = TLB64_VALID;
        if user {
            required |= TLB64_USER_OK;
        }
        if for_writing {
            required |= TLB64_WRITE_OK;
        }
        if is_instruction_fetch {
            required |= TLB64_EXEC_OK;
        }

        if let Some(phys) = tlb64_lookup(vaddr, required) {
            return Ok(phys);
        }

        do_page_walk64(
            vaddr,
            for_writing,
            user,
            jit,
            side_effects,
            is_instruction_fetch,
        )
    }

    /// 4-level x86-64 page walk: PML4 -> PDPT (1GB) -> PD (2MB) -> PT (4KB).
    pub unsafe fn do_page_walk64(
        vaddr: u64,
        for_writing: bool,
        user: bool,
        jit: bool,
        side_effects: bool,
        is_instruction_fetch: bool,
    ) -> OrPageFault<PhysAddr> {
        let nxe = (*efer & EFER_NXE) != 0;
        let wp = (*cr.offset(0) & CR0_WP) != 0;
        let smep = (*cr.offset(4) & CR4_SMEP) != 0;
        let smap = (*cr.offset(4) & (1 << 21)) != 0;
        let pke = (*cr.offset(4) & (1 << 22)) != 0;
        let la57 = (*cr.offset(4) & (1 << 12)) != 0;
        let pge = (*cr.offset(4) & CR4_PGE) != 0;

        // Reserved bits in 64-bit paging: bits 36..51 (MAXPHYADDR=36 in CPUID 0x80000008),
        // leaving OS-available/PKE bits 52..62 unreserved, plus bit 63 if EFER.NXE == 0.
        let rsvd_mask: u64 = 0x000F_FFF0_0000_0000 | if nxe { 0 } else { PAGE_TABLE_NX_MASK };

        let cr3 = if TLB64_CR3 != 0 {
            TLB64_CR3
        }
        else {
            (*cr.offset(3) as u32) as u64
        };
        let mut root_write = true;
        let mut root_user = true;
        let mut root_nx = false;
        let mut pml5e_addr = 0u32;
        let mut pml5e = 0u64;
        let pml4_base = if la57 {
            let pml5_base = (cr3 as PhysAddr) & !0xFFF;
            let pml5_idx = ((vaddr >> 48) & 0x1FF) as u32;
            pml5e_addr = pml5_base + (pml5_idx << 3);
            pml5e = memory::read64s(pml5e_addr) as u64;
            if (pml5e as i32 & PAGE_TABLE_PRESENT_MASK) == 0 {
                return pf64(vaddr, false, for_writing, user, jit, is_instruction_fetch, false, side_effects);
            }
            if (pml5e & (rsvd_mask | PAGE_TABLE_PSE_MASK as u64)) != 0 {
                return pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, true, side_effects);
            }
            root_write = (pml5e as i32 & PAGE_TABLE_RW_MASK) != 0;
            root_user = (pml5e as i32 & PAGE_TABLE_USER_MASK) != 0;
            root_nx = (pml5e & PAGE_TABLE_NX_MASK) != 0;
            (pml5e as PhysAddr) & !0xFFF
        }
        else {
            (cr3 as PhysAddr) & !0xFFF
        };

        // Level 4: PML4 (bits 39..47)
        let pml4_idx = ((vaddr >> 39) & 0x1FF) as u32;
        let pml4e_addr = pml4_base + (pml4_idx << 3);
        let pml4e = memory::read64s(pml4e_addr) as u64;
        if (pml4e as i32 & PAGE_TABLE_PRESENT_MASK) == 0 {
            return pf64(vaddr, false, for_writing, user, jit, is_instruction_fetch, false, side_effects);
        }
        if (pml4e & (rsvd_mask | PAGE_TABLE_PSE_MASK as u64)) != 0 {
            return pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, true, side_effects);
        }

        // Level 3: PDPT (bits 30..38)
        let pdpt_base = (pml4e as PhysAddr) & !0xFFF;
        let pdpt_idx = ((vaddr >> 30) & 0x1FF) as u32;
        let pdpte_addr = pdpt_base + (pdpt_idx << 3);
        let pdpte = memory::read64s(pdpte_addr) as u64;
        if (pdpte as i32 & PAGE_TABLE_PRESENT_MASK) == 0 {
            return pf64(vaddr, false, for_writing, user, jit, is_instruction_fetch, false, side_effects);
        }
        if (pdpte & rsvd_mask) != 0 {
            return pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, true, side_effects);
        }

        let mut allow_write = root_write && ((pml4e & pdpte) as i32 & PAGE_TABLE_RW_MASK != 0);
        let mut allow_user = root_user && ((pml4e & pdpte) as i32 & PAGE_TABLE_USER_MASK != 0);
        let mut no_exec = root_nx || (((pml4e | pdpte) & PAGE_TABLE_NX_MASK) != 0);

        let phys_page_base: PhysAddr;
        let global: bool;
        let leaf_pte: u64;

        if (pdpte as i32 & PAGE_TABLE_PSE_MASK) != 0 {
            // 1 GB huge page
            if (pdpte & 0x3FFF_E000) != 0 {
                // bit 12 = PAT (no reservado)
                return pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, true, side_effects);
            }
            if !check_perms(
                vaddr,
                allow_write,
                allow_user,
                no_exec,
                for_writing,
                user,
                wp,
                smep,
                smap,
                nxe,
                jit,
                is_instruction_fetch,
                side_effects,
            )? {
                return Err(());
            }
            if side_effects {
                if la57 {
                    mark_accessed(pml5e_addr, pml5e);
                }
                mark_accessed(pml4e_addr, pml4e);
                mark_accessed_dirty(pdpte_addr, pdpte, for_writing);
            }
            phys_page_base =
                ((pdpte as PhysAddr) & 0xC000_0000) | ((vaddr as PhysAddr) & 0x3FFF_F000);
            global = (pdpte as i32 & PAGE_TABLE_GLOBAL_MASK) != 0;
            leaf_pte = pdpte;
        }
        else {
            // Level 2: PD (bits 21..29)
            let pd_base = (pdpte as PhysAddr) & !0xFFF;
            let pd_idx = ((vaddr >> 21) & 0x1FF) as u32;
            let pde_addr = pd_base + (pd_idx << 3);
            let pde = memory::read64s(pde_addr) as u64;
            if (pde as i32 & PAGE_TABLE_PRESENT_MASK) == 0 {
                return pf64(vaddr, false, for_writing, user, jit, is_instruction_fetch, false, side_effects);
            }
            if (pde & rsvd_mask) != 0 {
                return pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, true, side_effects);
            }

            allow_write &= (pde as i32 & PAGE_TABLE_RW_MASK) != 0;
            allow_user &= (pde as i32 & PAGE_TABLE_USER_MASK) != 0;
            no_exec |= (pde & PAGE_TABLE_NX_MASK) != 0;

            if (pde as i32 & PAGE_TABLE_PSE_MASK) != 0 {
                // 2 MB huge page
                if (pde & 0x1F_E000) != 0 {
                    // bit 12 = PAT (no reservado)
                    return pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, true, side_effects);
                }
                if !check_perms(
                    vaddr,
                    allow_write,
                    allow_user,
                    no_exec,
                    for_writing,
                    user,
                    wp,
                    smep,
                    smap,
                    nxe,
                    jit,
                    is_instruction_fetch,
                    side_effects,
                )? {
                    return Err(());
                }
                if side_effects {
                    if la57 {
                        mark_accessed(pml5e_addr, pml5e);
                    }
                    mark_accessed(pml4e_addr, pml4e);
                    mark_accessed(pdpte_addr, pdpte);
                    mark_accessed_dirty(pde_addr, pde, for_writing);
                }
                phys_page_base =
                    ((pde as PhysAddr) & 0xFFE0_0000) | ((vaddr as PhysAddr) & 0x1F_F000);
                global = (pde as i32 & PAGE_TABLE_GLOBAL_MASK) != 0;
                leaf_pte = pde;
            }
            else {
                // Level 1: PT (bits 12..20)
                let pt_base = (pde as PhysAddr) & !0xFFF;
                let pt_idx = ((vaddr >> 12) & 0x1FF) as u32;
                let pte_addr = pt_base + (pt_idx << 3);
                let pte = memory::read64s(pte_addr) as u64;
                if (pte as i32 & PAGE_TABLE_PRESENT_MASK) == 0 {
                    return pf64(vaddr, false, for_writing, user, jit, is_instruction_fetch, false, side_effects);
                }
                if (pte & rsvd_mask) != 0 {
                    return pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, true, side_effects);
                }

                allow_write &= (pte as i32 & PAGE_TABLE_RW_MASK) != 0;
                allow_user &= (pte as i32 & PAGE_TABLE_USER_MASK) != 0;
                no_exec |= (pte & PAGE_TABLE_NX_MASK) != 0;

                if !check_perms(
                    vaddr,
                    allow_write,
                    allow_user,
                    no_exec,
                    for_writing,
                    user,
                    wp,
                    smep,
                    smap,
                    nxe,
                    jit,
                    is_instruction_fetch,
                    side_effects,
                )? {
                    return Err(());
                }
                if side_effects {
                    if la57 {
                        mark_accessed(pml5e_addr, pml5e);
                    }
                    mark_accessed(pml4e_addr, pml4e);
                    mark_accessed(pdpte_addr, pdpte);
                    mark_accessed(pde_addr, pde);
                    mark_accessed_dirty(pte_addr, pte, for_writing);
                }
                phys_page_base = (pte as PhysAddr) & !0xFFF;
                global = (pte as i32 & PAGE_TABLE_GLOBAL_MASK) != 0;
                leaf_pte = pte;
            }
        }

        if pke && allow_user && !is_instruction_fetch {
            let key = ((leaf_pte >> 59) & 0xF) as u32;
            let pkru = crate::cpu::x86_64::CPU64.pkru;
            let ad = ((pkru >> (key * 2)) & 1) != 0;
            let wd = ((pkru >> (key * 2 + 1)) & 1) != 0;
            if ad || (for_writing && wd && (user || wp)) {
                pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, false, side_effects)?;
            }
        }

        // Claves de proteccion: la entrada de TLB se cachea si la clave de la pagina permite
        // leer (sin escritura si WD esta activo). WRPKRU vacia la TLB, asi que la entrada
        // nunca sobrevive a un cambio de PKRU. Antes no se cacheaba ninguna pagina de usuario
        // con PKRU != 0, que es lo normal en Linux: todo acceso en modo usuario recorria tablas.
        let (pk_ad, pk_wd) = if pke && allow_user {
            let key = ((leaf_pte >> 59) & 0xF) as u32;
            let pkru = crate::cpu::x86_64::CPU64.pkru;
            (((pkru >> (key * 2)) & 1) != 0, ((pkru >> (key * 2 + 1)) & 1) != 0)
        }
        else {
            (false, false)
        };
        if side_effects && !(smap && allow_user && !user) && !pk_ad {
            let is_mmio = memory::in_mapped_range(phys_page_base);
            let has_code = !is_mmio && jit::jit_page_has_code(Page::page_of(phys_page_base));
            let mut perms = TLB64_VALID;
            if allow_user {
                perms |= TLB64_USER_OK;
            }
            // Solo se concede escritura en la TLB si la PTE ya tiene el bit Dirty (o si este
            // acceso es una escritura, que lo acaba de marcar). Si no, una escritura posterior
            // no pasaria por el recorrido de tablas y el bit Dirty nunca se activaria.
            if allow_write
                && !pk_wd
                && (for_writing || (!is_mmio && leaf_pte & PAGE_TABLE_DIRTY_MASK as u64 != 0))
            {
                perms |= TLB64_WRITE_OK;
            }
            if !(no_exec && nxe) && !(smep && allow_user) {
                perms |= TLB64_EXEC_OK;
            }
            if !is_mmio {
                perms |= TLB64_NOT_MMIO;
            }
            if !has_code {
                perms |= TLB64_NOT_CODE;
            }
            if global && pge {
                perms |= TLB64_GLOBAL;
            }
            tlb64_insert(vaddr, perms, phys_page_base);
        }

        Ok(phys_page_base | (vaddr as u32 & 0xFFF))
    }

    #[inline(always)]
    unsafe fn check_perms(
        vaddr: u64,
        allow_write: bool,
        allow_user: bool,
        no_exec: bool,
        for_writing: bool,
        user: bool,
        wp: bool,
        smep: bool,
        smap: bool,
        nxe: bool,
        jit: bool,
        is_instruction_fetch: bool,
        side_effects: bool,
    ) -> OrPageFault<bool> {
        if user && !allow_user {
            pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, false, side_effects)?;
        }
        if smap
            && !user
            && !is_instruction_fetch
            && allow_user
            && (crate::cpu::x86_64::CPU64.rflags & (1 << 18)) == 0
        {
            pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, false, side_effects)?;
        }
        if for_writing && !allow_write && (user || wp) {
            pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, false, side_effects)?;
        }
        if is_instruction_fetch && ((no_exec && nxe) || (!user && smep && allow_user)) {
            pf64(vaddr, true, for_writing, user, jit, is_instruction_fetch, false, side_effects)?;
        }
        Ok(true)
    }

    #[inline(always)]
    unsafe fn mark_accessed(addr: PhysAddr, entry: u64) {
        let new_byte = (entry as u8) | (PAGE_TABLE_ACCESSED_MASK as u8);
        if new_byte != (entry as u8) {
            memory::write8(addr, new_byte as i32);
        }
    }

    #[inline(always)]
    unsafe fn mark_accessed_dirty(addr: PhysAddr, entry: u64, for_writing: bool) {
        let dirty = if for_writing {
            PAGE_TABLE_DIRTY_MASK as u8
        }
        else {
            0
        };
        let new_byte = (entry as u8) | (PAGE_TABLE_ACCESSED_MASK as u8) | dirty;
        if new_byte != (entry as u8) {
            memory::write8(addr, new_byte as i32);
        }
    }
}
