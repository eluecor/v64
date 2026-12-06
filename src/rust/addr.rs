//! Abstracción estricta entre direcciones virtuales (lineales) y direcciones físicas.
//!
//! - `VirtAddr` es `u32` en el build clásico de 32 bits y `u64` bajo `--features x86_64`.
//! - `PhysAddr` permanece siempre en `u32` para mapear directamente sobre `WebAssembly.Memory` (`wasm32`)
//!   hasta 4 GB sin sufrir la penalización de `memory64`.

#![allow(dead_code)]

use core::fmt;
use core::ops::{Add, AddAssign, BitAnd, BitOr, Shl, Shr, Sub, SubAssign};

pub const PAGE_SHIFT: u32 = 12;
pub const PAGE_SIZE: u32 = 1 << PAGE_SHIFT;
pub const PAGE_OFFSET_MASK: u32 = PAGE_SIZE - 1;

#[cfg(feature = "x86_64")]
pub type RawVirtAddr = u64;

#[cfg(not(feature = "x86_64"))]
pub type RawVirtAddr = u32;

pub type RawPhysAddr = u32;

#[repr(transparent)]
#[derive(Copy, Clone, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct VirtAddr(pub RawVirtAddr);

#[repr(transparent)]
#[derive(Copy, Clone, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct PhysAddr(pub RawPhysAddr);

#[repr(transparent)]
#[derive(Copy, Clone, Default, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct VirtPage(pub RawVirtAddr);

#[repr(transparent)]
#[derive(Copy, Clone, Default, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct PhysPage(pub u32);

impl VirtAddr {
    pub const ZERO: Self = Self(0);

    #[inline(always)]
    pub const fn new(raw: RawVirtAddr) -> Self { Self(raw) }

    #[inline(always)]
    pub const fn from_u32(raw: u32) -> Self { Self(raw as RawVirtAddr) }

    #[inline(always)]
    pub const fn as_raw(self) -> RawVirtAddr { self.0 }

    #[inline(always)]
    pub const fn as_u64(self) -> u64 { self.0 as u64 }

    #[inline(always)]
    pub const fn as_u32_trunc(self) -> u32 { self.0 as u32 }

    #[inline(always)]
    pub const fn page_offset(self) -> u32 { (self.0 as u32) & PAGE_OFFSET_MASK }

    #[inline(always)]
    pub const fn page_aligned(self) -> Self { Self(self.0 & !(PAGE_OFFSET_MASK as RawVirtAddr)) }

    #[inline(always)]
    pub const fn page(self) -> VirtPage { VirtPage(self.0 >> PAGE_SHIFT) }

    #[inline(always)]
    pub const fn wrapping_add(self, rhs: RawVirtAddr) -> Self { Self(self.0.wrapping_add(rhs)) }

    #[inline(always)]
    pub const fn wrapping_sub(self, rhs: RawVirtAddr) -> Self { Self(self.0.wrapping_sub(rhs)) }

    #[inline(always)]
    pub const fn crosses_page_boundary(self, size: u32) -> bool {
        self.page_offset() > PAGE_SIZE - size
    }

    #[cfg(feature = "x86_64")]
    #[inline(always)]
    pub const fn is_canonical_48(self) -> bool {
        let signed = self.0 as i64;
        ((signed << 16) >> 16) == signed
    }

    #[cfg(not(feature = "x86_64"))]
    #[inline(always)]
    pub const fn is_canonical_48(self) -> bool { true }

    #[inline(always)]
    pub const fn into_phys_identity(self) -> PhysAddr { PhysAddr(self.0 as u32) }
}

impl PhysAddr {
    pub const ZERO: Self = Self(0);

    #[inline(always)]
    pub const fn new(raw: u32) -> Self { Self(raw) }

    #[inline(always)]
    pub const fn as_u32(self) -> u32 { self.0 }

    #[inline(always)]
    pub const fn as_usize(self) -> usize { self.0 as usize }

    #[inline(always)]
    pub const fn page_offset(self) -> u32 { self.0 & PAGE_OFFSET_MASK }

    #[inline(always)]
    pub const fn page_aligned(self) -> Self { Self(self.0 & !PAGE_OFFSET_MASK) }

    #[inline(always)]
    pub const fn page(self) -> PhysPage { PhysPage(self.0 >> PAGE_SHIFT) }

    #[inline(always)]
    pub const fn wrapping_add(self, rhs: u32) -> Self { Self(self.0.wrapping_add(rhs)) }
}

impl VirtPage {
    #[inline(always)]
    pub const fn from_raw(page: RawVirtAddr) -> Self { Self(page) }

    #[inline(always)]
    pub const fn as_raw(self) -> RawVirtAddr { self.0 }

    #[inline(always)]
    pub const fn to_addr(self) -> VirtAddr { VirtAddr(self.0 << PAGE_SHIFT) }
}

impl PhysPage {
    #[inline(always)]
    pub const fn from_u32(page: u32) -> Self { Self(page) }

    #[inline(always)]
    pub const fn as_u32(self) -> u32 { self.0 }

    #[inline(always)]
    pub const fn to_addr(self) -> PhysAddr { PhysAddr(self.0 << PAGE_SHIFT) }
}

impl Add<RawVirtAddr> for VirtAddr {
    type Output = Self;
    #[inline(always)]
    fn add(self, rhs: RawVirtAddr) -> Self { Self(self.0.wrapping_add(rhs)) }
}

impl AddAssign<RawVirtAddr> for VirtAddr {
    #[inline(always)]
    fn add_assign(&mut self, rhs: RawVirtAddr) { self.0 = self.0.wrapping_add(rhs); }
}

impl Sub<RawVirtAddr> for VirtAddr {
    type Output = Self;
    #[inline(always)]
    fn sub(self, rhs: RawVirtAddr) -> Self { Self(self.0.wrapping_sub(rhs)) }
}

impl SubAssign<RawVirtAddr> for VirtAddr {
    #[inline(always)]
    fn sub_assign(&mut self, rhs: RawVirtAddr) { self.0 = self.0.wrapping_sub(rhs); }
}

impl BitAnd<RawVirtAddr> for VirtAddr {
    type Output = Self;
    #[inline(always)]
    fn bitand(self, rhs: RawVirtAddr) -> Self { Self(self.0 & rhs) }
}

impl BitOr<RawVirtAddr> for VirtAddr {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: RawVirtAddr) -> Self { Self(self.0 | rhs) }
}

impl Shl<u32> for VirtAddr {
    type Output = Self;
    #[inline(always)]
    fn shl(self, rhs: u32) -> Self { Self(self.0 << rhs) }
}

impl Shr<u32> for VirtAddr {
    type Output = Self;
    #[inline(always)]
    fn shr(self, rhs: u32) -> Self { Self(self.0 >> rhs) }
}

impl Add<u32> for PhysAddr {
    type Output = Self;
    #[inline(always)]
    fn add(self, rhs: u32) -> Self { Self(self.0.wrapping_add(rhs)) }
}

impl fmt::Debug for VirtAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(feature = "x86_64")]
        return write!(f, "VirtAddr(0x{:016x})", self.0);
        #[cfg(not(feature = "x86_64"))]
        return write!(f, "VirtAddr(0x{:08x})", self.0);
    }
}

impl fmt::Debug for PhysAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PhysAddr(0x{:08x})", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_page_boundary_checks() {
        let a = VirtAddr::from_u32(0x1000_0FFC);
        assert!(!a.crosses_page_boundary(4));
        assert!(a.crosses_page_boundary(8));
        assert_eq!(a.page_offset(), 0xFFC);
    }

    #[cfg(feature = "x86_64")]
    #[test]
    fn test_canonical_addresses() {
        assert!(VirtAddr::new(0x0000_7FFF_FFFF_FFFF).is_canonical_48());
        assert!(VirtAddr::new(0xFFFF_8000_0000_0000).is_canonical_48());
        assert!(!VirtAddr::new(0x0000_8000_0000_0000).is_canonical_48());
        assert!(!VirtAddr::new(0xFFFF_7FFF_FFFF_FFFF).is_canonical_48());
        assert!(!VirtAddr::new(0x1234_5678_9ABC_DEF0).is_canonical_48());
    }
}
