use std::ops::RangeInclusive;

use crate::paging::{PhysAddr, VirtAddr};

#[derive(Copy, Clone, Eq, Hash, PartialEq)]
pub struct Page(u32);
#[allow(dead_code)]
pub type PhysPage = Page;

impl Page {
    pub fn page_of(address: PhysAddr) -> Page { Page(address >> 12) }
    pub fn to_address(self) -> PhysAddr { self.0 << 12 }

    pub fn to_u32(self) -> u32 { self.0 }
    pub fn of_u32(page: u32) -> Page { Page(page) }

    pub fn address_range(self) -> RangeInclusive<PhysAddr> {
        self.to_address()..=self.to_address() + 4095
    }
}

#[allow(dead_code)]
#[derive(Copy, Clone, Eq, Hash, PartialEq)]
pub struct VirtPage(VirtAddr);
#[allow(dead_code)]
impl VirtPage {
    pub fn page_of(address: VirtAddr) -> VirtPage { VirtPage(address >> 12) }
    pub fn to_address(self) -> VirtAddr { self.0 << 12 }

    pub fn to_raw(self) -> VirtAddr { self.0 }
    pub fn of_raw(page: VirtAddr) -> VirtPage { VirtPage(page) }

    pub fn address_range(self) -> RangeInclusive<VirtAddr> {
        self.to_address()..=self.to_address() + 4095
    }
}
