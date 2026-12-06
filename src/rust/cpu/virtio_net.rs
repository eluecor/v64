#![allow(dead_code)]

use crate::cpu::memory;
use crate::cpu::virtio_blk::{VirtioBlkQueue, VRING_DESC_F_NEXT};
use crate::paging::PhysAddr;

/// Zero-copy RX/TX packet ring helper for `virtio-net` operating directly on `memory::mem8`.
pub struct VirtioNetQueues {
    pub rx: VirtioBlkQueue,
    pub tx: VirtioBlkQueue,
}

impl VirtioNetQueues {
    pub const fn new(rx: VirtioBlkQueue, tx: VirtioBlkQueue) -> Self { Self { rx, tx } }

    /// Copies a TX packet descriptor chain directly from guest physical RAM into `out_buf`,
    /// marks the chain as used, and returns the byte count.
    pub unsafe fn pop_tx_packet(&mut self, out_buf: &mut [u8]) -> Option<usize> {
        let head = self.tx.pop_avail()?;
        let mut idx = head;
        let mut offset = 0usize;

        loop {
            let desc = self.tx.read_desc(idx);
            let copy_len = (desc.len as usize).min(out_buf.len().saturating_sub(offset));
            if copy_len > 0 && (desc.addr >> 32) == 0 {
                let phys = desc.addr as PhysAddr;
                if !memory::in_mapped_range(phys) {
                    core::ptr::copy_nonoverlapping(
                        memory::mem8.offset(phys as isize),
                        out_buf.as_mut_ptr().add(offset),
                        copy_len,
                    );
                }
                offset += copy_len;
            }
            if (desc.flags & VRING_DESC_F_NEXT) == 0 {
                break;
            }
            idx = desc.next;
        }

        self.tx.push_used(head, 0);
        Some(offset)
    }

    /// Writes an incoming RX packet into the next available guest RX descriptor chain.
    pub unsafe fn push_rx_packet(&mut self, packet: &[u8]) -> bool {
        let Some(head) = self.rx.pop_avail()
        else {
            return false;
        };
        let mut idx = head;
        let mut offset = 0usize;

        while offset < packet.len() {
            let desc = self.rx.read_desc(idx);
            let copy_len = (desc.len as usize).min(packet.len() - offset);
            if copy_len > 0 && (desc.addr >> 32) == 0 {
                let phys = desc.addr as PhysAddr;
                if !memory::in_mapped_range(phys) {
                    core::ptr::copy_nonoverlapping(
                        packet.as_ptr().add(offset),
                        memory::mem8.offset(phys as isize),
                        copy_len,
                    );
                }
                offset += copy_len;
            }
            if (desc.flags & VRING_DESC_F_NEXT) == 0 {
                break;
            }
            idx = desc.next;
        }

        self.rx.push_used(head, offset as u32);
        true
    }
}

/// C-ABI: Pops a TX packet descriptor chain directly from guest RAM into `out_ptr[..out_cap]`.
/// Returns byte count copied, or `-1` if the TX ring is empty.
#[no_mangle]
pub unsafe extern "C" fn virtio_net_pop_tx(
    queue_size: u16,
    desc_addr: PhysAddr,
    avail_addr: PhysAddr,
    used_addr: PhysAddr,
    last_avail_idx: *mut u16,
    out_ptr: *mut u8,
    out_cap: u32,
) -> i32 {
    if queue_size == 0 || last_avail_idx.is_null() || out_ptr.is_null() {
        return -1;
    }
    let mut net = VirtioNetQueues::new(
        VirtioBlkQueue::new(queue_size, 0, 0, 0),
        VirtioBlkQueue {
            queue_size,
            desc_addr,
            avail_addr,
            used_addr,
            last_avail_idx: *last_avail_idx,
        },
    );
    let out_slice = core::slice::from_raw_parts_mut(out_ptr, out_cap as usize);
    let res = net.pop_tx_packet(out_slice);
    *last_avail_idx = net.tx.last_avail_idx;
    match res {
        Some(n) => n as i32,
        None => -1,
    }
}

/// C-ABI: Pushes an incoming RX packet `in_ptr[..in_len]` into the guest RX virtqueue.
/// Returns `1` on success, `0` if no RX descriptor was available.
#[no_mangle]
pub unsafe extern "C" fn virtio_net_push_rx(
    queue_size: u16,
    desc_addr: PhysAddr,
    avail_addr: PhysAddr,
    used_addr: PhysAddr,
    last_avail_idx: *mut u16,
    in_ptr: *const u8,
    in_len: u32,
) -> i32 {
    if queue_size == 0 || last_avail_idx.is_null() || in_ptr.is_null() {
        return 0;
    }
    let mut net = VirtioNetQueues::new(
        VirtioBlkQueue {
            queue_size,
            desc_addr,
            avail_addr,
            used_addr,
            last_avail_idx: *last_avail_idx,
        },
        VirtioBlkQueue::new(queue_size, 0, 0, 0),
    );
    let pkt = core::slice::from_raw_parts(in_ptr, in_len as usize);
    let ok = net.push_rx_packet(pkt);
    *last_avail_idx = net.rx.last_avail_idx;
    if ok { 1 } else { 0 }
}
