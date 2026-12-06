#![allow(dead_code)]

#[repr(u32)]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum FlagOpSize {
    Size8 = 8,
    Size16 = 16,
    Size32 = 32,
    Size64 = 64,
}

#[repr(u32)]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum LazyFlagOp {
    None = 0,
    Add = 1,
    Sub = 2,
    Logic = 3,
    Inc = 4,
    Dec = 5,
    Shl = 6,
    Shr = 7,
    Sar = 8,
    Materialized = 9,
    Adc = 10,
    Sbb = 11,
}

#[repr(C, align(8))]
#[derive(Copy, Clone, Debug)]
pub struct LazyFlags64 {
    pub op1: u64,
    pub op2: u64,
    pub res: u64,
    pub op_kind: u32,
    pub op_size: u32,
    pub saved_cf: u32,
    pub _pad: u32,
}

impl Default for LazyFlags64 {
    fn default() -> Self {
        Self {
            op1: 0,
            op2: 0,
            res: 0,
            op_kind: LazyFlagOp::None as u32,
            op_size: FlagOpSize::Size64 as u32,
            saved_cf: 0,
            _pad: 0,
        }
    }
}

pub const EVEN_PARITY_LUT_16: u32 = 0x9669;

#[inline(always)]
pub const fn eval_pf(res: u64) -> bool {
    let b = (res as u8) ^ ((res as u8) >> 4);
    ((EVEN_PARITY_LUT_16 >> (b & 0xF)) & 1) != 0
}

#[inline(always)]
const fn size_mask(size: u32) -> u64 {
    match size {
        8 => 0xFF,
        16 => 0xFFFF,
        32 => 0xFFFF_FFFF,
        _ => u64::MAX,
    }
}

#[inline(always)]
const fn sign_shift(size: u32) -> u32 {
    match size {
        8 => 7,
        16 => 15,
        32 => 31,
        _ => 63,
    }
}

impl LazyFlags64 {
    /// Stores directly materialized `rflags` bits (after `POPFQ`, `IRETQ`, `SYSRET`, `SAHF`).
    #[inline(always)]
    pub fn set_materialized(&mut self, rflags: u64) {
        self.op1 = rflags;
        self.op_kind = LazyFlagOp::Materialized as u32;
    }

    #[inline(always)]
    pub fn record(&mut self, op: LazyFlagOp, size: FlagOpSize, op1: u64, op2: u64, res: u64) {
        if op == LazyFlagOp::Inc || op == LazyFlagOp::Dec {
            self.saved_cf = self.eval_cf() as u32;
        }
        self.op1 = op1;
        self.op2 = op2;
        self.res = res;
        self.op_kind = op as u32;
        self.op_size = size as u32;
    }

    #[inline(always)]
    pub fn record_with_cf(
        &mut self,
        op: LazyFlagOp,
        size: FlagOpSize,
        op1: u64,
        op2: u64,
        res: u64,
        cf_in: u32,
    ) {
        self.saved_cf = cf_in;
        self.op1 = op1;
        self.op2 = op2;
        self.res = res;
        self.op_kind = op as u32;
        self.op_size = size as u32;
    }

    #[inline(always)]
    pub fn eval_zf(&self) -> bool {
        if self.op_kind == LazyFlagOp::Materialized as u32 {
            return (self.op1 & (1 << 6)) != 0;
        }
        (self.res & size_mask(self.op_size)) == 0
    }

    #[inline(always)]
    pub fn eval_sf(&self) -> bool {
        if self.op_kind == LazyFlagOp::Materialized as u32 {
            return (self.op1 & (1 << 7)) != 0;
        }
        ((self.res >> sign_shift(self.op_size)) & 1) != 0
    }

    #[inline(always)]
    pub fn eval_pf(&self) -> bool {
        if self.op_kind == LazyFlagOp::Materialized as u32 {
            return (self.op1 & (1 << 2)) != 0;
        }
        eval_pf(self.res)
    }

    #[inline(always)]
    pub fn eval_af(&self) -> bool {
        if self.op_kind == LazyFlagOp::Materialized as u32 {
            return (self.op1 & (1 << 4)) != 0;
        }
        (((self.op1 ^ self.op2 ^ self.res) >> 4) & 1) != 0
    }

    #[inline(always)]
    pub fn eval_cf(&self) -> bool {
        let mask = size_mask(self.op_size);
        let a = self.op1 & mask;
        let b = self.op2 & mask;
        let r = self.res & mask;
        match self.op_kind {
            x if x == LazyFlagOp::Add as u32 => r < a,
            x if x == LazyFlagOp::Adc as u32 => {
                if self.saved_cf != 0 { r <= a } else { r < a }
            },
            x if x == LazyFlagOp::Sub as u32 => a < b,
            x if x == LazyFlagOp::Sbb as u32 => {
                if self.saved_cf != 0 { a <= b } else { a < b }
            },
            x if x == LazyFlagOp::Logic as u32 => false,
            x if x == LazyFlagOp::Inc as u32 || x == LazyFlagOp::Dec as u32 => self.saved_cf != 0,
            x if x == LazyFlagOp::Shl as u32 => {
                let cnt = (self.op2 & 63) as u32;
                if cnt == 0 {
                    self.saved_cf != 0
                }
                else if cnt > self.op_size {
                    false
                }
                else {
                    ((a >> (self.op_size - cnt)) & 1) != 0
                }
            },
            x if x == LazyFlagOp::Shr as u32 => {
                let cnt = (self.op2 & 63) as u32;
                if cnt == 0 {
                    self.saved_cf != 0
                }
                else if cnt > self.op_size {
                    false
                }
                else {
                    ((a >> (cnt - 1)) & 1) != 0
                }
            },
            x if x == LazyFlagOp::Sar as u32 => {
                let cnt = (self.op2 & 63) as u32;
                if cnt == 0 {
                    self.saved_cf != 0
                }
                else if cnt > self.op_size {
                    ((a >> sign_shift(self.op_size)) & 1) != 0
                }
                else {
                    ((a >> (cnt - 1)) & 1) != 0
                }
            },
            x if x == LazyFlagOp::Materialized as u32 => (self.op1 & 1) != 0,
            _ => false,
        }
    }

    #[inline(always)]
    pub fn eval_of(&self) -> bool {
        let sh = sign_shift(self.op_size);
        match self.op_kind {
            x if x == LazyFlagOp::Add as u32 || x == LazyFlagOp::Adc as u32 => {
                ((((self.op1 ^ self.res) & (self.op2 ^ self.res)) >> sh) & 1) != 0
            },
            x if x == LazyFlagOp::Sub as u32 || x == LazyFlagOp::Sbb as u32 => {
                ((((self.op1 ^ self.op2) & (self.op1 ^ self.res)) >> sh) & 1) != 0
            },
            x if x == LazyFlagOp::Inc as u32 => {
                (self.res & size_mask(self.op_size)) == (1u64 << sh)
            },
            x if x == LazyFlagOp::Dec as u32 => {
                (self.op1 & size_mask(self.op_size)) == (1u64 << sh)
            },
            x if x == LazyFlagOp::Logic as u32 => false,
            x if x == LazyFlagOp::Shl as u32 => self.eval_sf() ^ self.eval_cf(),
            x if x == LazyFlagOp::Shr as u32 => ((self.op1 >> sh) & 1) != 0,
            x if x == LazyFlagOp::Sar as u32 => false,
            x if x == LazyFlagOp::Materialized as u32 => (self.op1 & (1 << 11)) != 0,
            _ => false,
        }
    }

    #[inline]
    pub fn eval_cc(&self, cc: u8) -> bool {
        let base = match cc & 0xE {
            0x0 => self.eval_of(),
            0x2 => self.eval_cf(),
            0x4 => self.eval_zf(),
            0x6 => self.eval_cf() || self.eval_zf(),
            0x8 => self.eval_sf(),
            0xA => self.eval_pf(),
            0xC => self.eval_sf() != self.eval_of(),
            0xE => self.eval_zf() || (self.eval_sf() != self.eval_of()),
            _ => unreachable!(),
        };
        if (cc & 1) != 0 { !base } else { base }
    }

    pub fn materialize_into_rflags(&self, rflags: u64) -> u64 {
        const ARITH_MASK: u64 = (1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 11);
        let mut f = rflags & !ARITH_MASK;
        if self.eval_cf() {
            f |= 1 << 0;
        }
        if self.eval_pf() {
            f |= 1 << 2;
        }
        if self.eval_af() {
            f |= 1 << 4;
        }
        if self.eval_zf() {
            f |= 1 << 6;
        }
        if self.eval_sf() {
            f |= 1 << 7;
        }
        if self.eval_of() {
            f |= 1 << 11;
        }
        f | 0x2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_64bit_add_sub_overflow_carry_parity() {
        let mut f = LazyFlags64::default();

        let a = i64::MAX as u64;
        let r = a.wrapping_add(1);
        f.record(LazyFlagOp::Add, FlagOpSize::Size64, a, 1, r);
        assert!(f.eval_of());
        assert!(!f.eval_cf());
        assert!(f.eval_sf());
        assert!(!f.eval_zf());
        assert!(f.eval_pf());

        let r2 = u64::MAX.wrapping_add(1);
        f.record(LazyFlagOp::Add, FlagOpSize::Size64, u64::MAX, 1, r2);
        assert!(f.eval_cf());
        assert!(!f.eval_of());
        assert!(f.eval_zf());
        assert!(!f.eval_sf());

        f.record(LazyFlagOp::Sub, FlagOpSize::Size64, 5, 10, 5u64.wrapping_sub(10));
        assert!(f.eval_cc(0x2));
        assert!(f.eval_cc(0xC));
        assert!(!f.eval_cc(0xF));

        f.record(LazyFlagOp::Inc, FlagOpSize::Size64, 0, 1, 1);
        assert!(f.eval_cf());
        assert!(!f.eval_pf());
    }

    #[test]
    fn test_adc_sbb_max_operand_with_carry() {
        let mut f = LazyFlags64::default();
        // ADC(5, u64::MAX, cf_in=1) -> 5, CF=1, OF=0
        let res = 5u64.wrapping_add(u64::MAX).wrapping_add(1);
        f.record_with_cf(LazyFlagOp::Adc, FlagOpSize::Size64, 5, u64::MAX, res, 1);
        assert_eq!(res, 5);
        assert!(f.eval_cf());
        assert!(!f.eval_of());

        // SBB(5, u64::MAX, cf_in=1) -> 5, CF=1, OF=0
        let res_sbb = 5u64.wrapping_sub(u64::MAX).wrapping_sub(1);
        f.record_with_cf(LazyFlagOp::Sbb, FlagOpSize::Size64, 5, u64::MAX, res_sbb, 1);
        assert_eq!(res_sbb, 5);
        assert!(f.eval_cf());
        assert!(!f.eval_of());
    }

    #[test]
    fn test_8bit_shift_count_gt_8() {
        let mut f = LazyFlags64::default();
        // SHL 0x80 by 9 (8-bit): res=0, CF=0
        f.record(LazyFlagOp::Shl, FlagOpSize::Size8, 0x80, 9, 0);
        assert!(!f.eval_cf());
        assert!(f.eval_zf());

        // SAR 0x80 by 9 (8-bit): res=0xFF, CF=1
        f.record(LazyFlagOp::Sar, FlagOpSize::Size8, 0x80, 9, 0xFF);
        assert!(f.eval_cf());
        assert!(f.eval_sf());
    }
}
