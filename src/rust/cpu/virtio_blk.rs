#![allow(dead_code)]

use crate::cpu::memory;
use crate::paging::PhysAddr;

pub const VRING_DESC_F_NEXT: u16 = 1;
pub const VRING_DESC_F_WRITE: u16 = 2;

#[derive(Copy, Clone, Debug)]
pub struct VringDesc {
    pub addr: u64,
    pub len: u32,
    pub flags: u16,
    pub next: u16,
}

#[derive(Copy, Clone, Debug)]
pub struct VirtioBlkQueue {
    pub queue_size: u16,
    pub desc_addr: PhysAddr,
    pub avail_addr: PhysAddr,
    pub used_addr: PhysAddr,
    pub last_avail_idx: u16,
}

impl VirtioBlkQueue {
    pub const fn new(
        queue_size: u16,
        desc_addr: PhysAddr,
        avail_addr: PhysAddr,
        used_addr: PhysAddr,
    ) -> Self {
        Self {
            queue_size,
            desc_addr,
            avail_addr,
            used_addr,
            last_avail_idx: 0,
        }
    }

    #[inline]
    pub unsafe fn read_desc(&self, idx: u16) -> VringDesc {
        let base = self.desc_addr + ((idx % self.queue_size) as u32) * 16;
        VringDesc {
            addr: memory::read64s(base) as u64,
            len: memory::read32s(base + 8) as u32,
            flags: memory::read16(base + 12) as u16,
            next: memory::read16(base + 14) as u16,
        }
    }

    /// Pops the next available descriptor head index from the guest's `avail` ring in Rust.
    #[inline]
    pub unsafe fn pop_avail(&mut self) -> Option<u16> {
        let avail_idx = memory::read16(self.avail_addr + 2) as u16;
        if avail_idx == self.last_avail_idx {
            return None;
        }
        let ring_slot = self.last_avail_idx % self.queue_size;
        let head = memory::read16(self.avail_addr + 4 + (ring_slot as u32) * 2) as u16;
        self.last_avail_idx = self.last_avail_idx.wrapping_add(1);
        Some(head)
    }

    /// Pushes a completed descriptor chain into the guest's `used` ring directly in Rust.
    #[inline]
    pub unsafe fn push_used(&self, head: u16, written_bytes: u32) {
        let used_idx = memory::read16(self.used_addr + 2) as u16;
        let ring_slot = used_idx % self.queue_size;
        let elem_addr = self.used_addr + 4 + (ring_slot as u32) * 8;
        memory::write32(elem_addr, head as i32);
        memory::write32(elem_addr + 4, written_bytes as i32);
        memory::write16(self.used_addr + 2, used_idx.wrapping_add(1) as i32);
    }
}

/// C-ABI: Pops the next available descriptor head from guest RAM, returning `-1` if empty.
#[no_mangle]
pub unsafe extern "C" fn virtio_blk_pop_avail(
    queue_size: u16,
    avail_addr: PhysAddr,
    last_avail_idx: *mut u16,
) -> i32 {
    if queue_size == 0 || last_avail_idx.is_null() {
        return -1;
    }
    let avail_idx = memory::read16(avail_addr + 2) as u16;
    let cur = *last_avail_idx;
    if avail_idx == cur {
        return -1;
    }
    let ring_slot = cur % queue_size;
    let head = memory::read16(avail_addr + 4 + (ring_slot as u32) * 2) as u16;
    *last_avail_idx = cur.wrapping_add(1);
    head as i32
}

/// C-ABI: Reads a 16-byte virtqueue descriptor into `out_desc` (`*mut VringDesc`).
#[no_mangle]
pub unsafe extern "C" fn virtio_blk_read_desc(
    queue_size: u16,
    desc_addr: PhysAddr,
    idx: u16,
    out_desc: *mut VringDesc,
) {
    if queue_size == 0 || out_desc.is_null() {
        return;
    }
    let q = VirtioBlkQueue::new(queue_size, desc_addr, 0, 0);
    *out_desc = q.read_desc(idx);
}

/// C-ABI: Pushes a completed descriptor chain to the guest `used` ring.
#[no_mangle]
pub unsafe extern "C" fn virtio_blk_push_used(
    queue_size: u16,
    used_addr: PhysAddr,
    head: u16,
    written_bytes: u32,
) {
    if queue_size == 0 {
        return;
    }
    let q = VirtioBlkQueue::new(queue_size, 0, 0, used_addr);
    q.push_used(head, written_bytes);
}
