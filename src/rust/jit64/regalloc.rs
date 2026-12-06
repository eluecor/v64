#![allow(dead_code)]

#[derive(Copy, Clone, Debug)]
pub struct ScratchLocals64 {
    pub vaddr_i64: u32,
    pub scratch_i64: u32,
    pub scratch2_i64: u32,
    pub page_off_i32: u32,
    pub entry_ptr_i32: u32,
    pub scratch_i32: u32,
}

#[derive(Copy, Clone, Default, Debug)]
pub struct RegUsageMask64 {
    pub gpr_read: u16,
    pub gpr_written: u16,
    pub xmm_read: u16,
    pub xmm_written: u16,
}

impl RegUsageMask64 {
    #[inline(always)]
    pub fn mark_gpr_read(&mut self, reg: u8) { self.gpr_read |= 1u16 << (reg & 0xF); }

    #[inline(always)]
    pub fn mark_gpr_write(&mut self, reg: u8) { self.gpr_written |= 1u16 << (reg & 0xF); }

    #[inline(always)]
    pub fn mark_gpr_rw(&mut self, reg: u8) {
        let bit = 1u16 << (reg & 0xF);
        self.gpr_read |= bit;
        self.gpr_written |= bit;
    }

    #[inline(always)]
    pub fn mark_xmm_read(&mut self, xmm: u8) { self.xmm_read |= 1u16 << (xmm & 0xF); }

    #[inline(always)]
    pub fn mark_xmm_write(&mut self, xmm: u8) { self.xmm_written |= 1u16 << (xmm & 0xF); }

    #[inline(always)]
    pub fn gpr_used(&self) -> u16 { self.gpr_read | self.gpr_written }

    #[inline(always)]
    pub fn xmm_used(&self) -> u16 { self.xmm_read | self.xmm_written }
}

#[derive(Clone, Debug)]
pub struct LazyRegAlloc64 {
    pub scratch: ScratchLocals64,
    pub gpr_local: [Option<u32>; 16],
    pub xmm_local: [Option<u32>; 16],
    pub usage: RegUsageMask64,
    pub num_i32_locals: u32,
    pub num_i64_locals: u32,
    pub num_v128_locals: u32,
}

impl LazyRegAlloc64 {
    pub fn build(usage: RegUsageMask64, first_local_idx: u32) -> Self {
        let page_off_i32 = first_local_idx;
        let entry_ptr_i32 = first_local_idx + 1;
        let scratch_i32 = first_local_idx + 2;
        let num_i32_locals = 3;

        let i64_start = first_local_idx + num_i32_locals;
        let vaddr_i64 = i64_start;
        let scratch_i64 = i64_start + 1;
        let scratch2_i64 = i64_start + 2;
        let mut next_idx = i64_start + 3;

        let mut gpr_local = [None; 16];
        let used_gprs = usage.gpr_used();
        for reg in 0..16u8 {
            if (used_gprs & (1 << reg)) != 0 {
                gpr_local[reg as usize] = Some(next_idx);
                next_idx += 1;
            }
        }
        let num_i64_locals = next_idx - i64_start;

        let v128_start = next_idx;
        let mut xmm_local = [None; 16];
        let used_xmms = usage.xmm_used();
        for xmm in 0..16u8 {
            if (used_xmms & (1 << xmm)) != 0 {
                xmm_local[xmm as usize] = Some(next_idx);
                next_idx += 1;
            }
        }
        let num_v128_locals = next_idx - v128_start;

        Self {
            scratch: ScratchLocals64 {
                vaddr_i64,
                scratch_i64,
                scratch2_i64,
                page_off_i32,
                entry_ptr_i32,
                scratch_i32,
            },
            gpr_local,
            xmm_local,
            usage,
            num_i32_locals,
            num_i64_locals,
            num_v128_locals,
        }
    }

    #[inline(always)]
    pub fn gpr(&self, reg: u8) -> u32 {
        self.gpr_local[(reg & 0xF) as usize]
            .expect("GPR no marcado en RegUsageMask64 durante la Pasada 1")
    }

    #[inline(always)]
    pub fn xmm(&self, reg: u8) -> u32 {
        self.xmm_local[(reg & 0xF) as usize]
            .expect("XMM no marcado en RegUsageMask64 durante la Pasada 1")
    }

    pub fn prologue_gprs(&self) -> impl Iterator<Item = (u8, u32)> + '_ {
        (0..16u8).filter_map(move |r| self.gpr_local[r as usize].map(|l| (r, l)))
    }

    pub fn epilogue_dirty_gprs(&self) -> impl Iterator<Item = (u8, u32)> + '_ {
        let written = self.usage.gpr_written;
        (0..16u8).filter_map(move |r| {
            if (written & (1 << r)) != 0 {
                self.gpr_local[r as usize].map(|l| (r, l))
            }
            else {
                None
            }
        })
    }

    pub fn prologue_xmms(&self) -> impl Iterator<Item = (u8, u32)> + '_ {
        (0..16u8).filter_map(move |x| self.xmm_local[x as usize].map(|l| (x, l)))
    }

    pub fn epilogue_dirty_xmms(&self) -> impl Iterator<Item = (u8, u32)> + '_ {
        let written = self.usage.xmm_written;
        (0..16u8).filter_map(move |x| {
            if (written & (1 << x)) != 0 {
                self.xmm_local[x as usize].map(|l| (x, l))
            }
            else {
                None
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lazy_local_allocation_counts() {
        let mut usage = RegUsageMask64::default();
        usage.mark_gpr_read(0);
        usage.mark_gpr_rw(4);
        usage.mark_gpr_write(12);
        usage.mark_xmm_read(15);

        let alloc = LazyRegAlloc64::build(usage, 0);
        assert_eq!(alloc.num_i32_locals, 3);
        assert_eq!(alloc.num_i64_locals, 6);
        assert_eq!(alloc.num_v128_locals, 1);

        let dirty_gprs: Vec<u8> = alloc.epilogue_dirty_gprs().map(|(r, _)| r).collect();
        assert_eq!(dirty_gprs, vec![4, 12]);
        assert_eq!(alloc.epilogue_dirty_xmms().count(), 0);
    }
}
