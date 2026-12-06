#![allow(dead_code)]

use crate::addr::PhysPage;
use crate::telemetry;

pub const COMPILE_QUEUE_CAPACITY: usize = 256;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct CompileJob {
    pub phys_page: PhysPage,
    pub entry_offset: u16,
    pub mode_flags: u16,
}

#[derive(Copy, Clone, Debug)]
pub struct TimeSliceConfig {
    pub max_pages_per_tick: u32,
    pub max_work_units_per_tick: u32,
    pub max_ms_per_tick: f64,
}

impl Default for TimeSliceConfig {
    fn default() -> Self {
        Self {
            max_pages_per_tick: 4,
            max_work_units_per_tick: 1600,
            max_ms_per_tick: 2.0,
        }
    }
}

pub struct JitCompileScheduler {
    queue: [Option<CompileJob>; COMPILE_QUEUE_CAPACITY],
    head: usize,
    tail: usize,
    len: usize,
    pub config: TimeSliceConfig,
}

impl JitCompileScheduler {
    pub const fn new() -> Self {
        Self {
            queue: [None; COMPILE_QUEUE_CAPACITY],
            head: 0,
            tail: 0,
            len: 0,
            config: TimeSliceConfig {
                max_pages_per_tick: 4,
                max_work_units_per_tick: 1600,
                max_ms_per_tick: 2.0,
            },
        }
    }

    #[inline]
    pub fn len(&self) -> usize { self.len }

    #[inline]
    pub fn is_empty(&self) -> bool { self.len == 0 }

    pub fn enqueue(&mut self, job: CompileJob) -> bool {
        if self.len >= COMPILE_QUEUE_CAPACITY {
            return false;
        }
        let mut idx = self.head;
        for _ in 0..self.len {
            if self.queue[idx] == Some(job) {
                return false;
            }
            idx = (idx + 1) % COMPILE_QUEUE_CAPACITY;
        }

        self.queue[self.tail] = Some(job);
        self.tail = (self.tail + 1) % COMPILE_QUEUE_CAPACITY;
        self.len += 1;
        true
    }

    pub fn pop(&mut self) -> Option<CompileJob> {
        if self.len == 0 {
            return None;
        }
        let job = self.queue[self.head].take();
        self.head = (self.head + 1) % COMPILE_QUEUE_CAPACITY;
        self.len -= 1;
        job
    }

    pub fn cancel_page(&mut self, phys_page: PhysPage) {
        let mut idx = self.head;
        for _ in 0..self.len {
            if let Some(job) = self.queue[idx] {
                if job.phys_page == phys_page {
                    self.queue[idx] = None;
                }
            }
            idx = (idx + 1) % COMPILE_QUEUE_CAPACITY;
        }
    }

    pub fn clear(&mut self) {
        for slot in self.queue.iter_mut() {
            *slot = None;
        }
        self.head = 0;
        self.tail = 0;
        self.len = 0;
    }

    pub fn drain_slice<F>(&mut self, mut compile_fn: F) -> u32
    where
        F: FnMut(CompileJob) -> u32,
    {
        if self.is_empty() {
            return 0;
        }

        let t_start = telemetry::now_ms();
        let mut pages_done: u32 = 0;
        let mut work_done: u32 = 0;

        while pages_done < self.config.max_pages_per_tick
            && work_done < self.config.max_work_units_per_tick
        {
            let Some(job) = self.pop()
            else {
                if self.is_empty() {
                    break;
                }
                continue;
            };

            let work = compile_fn(job);
            pages_done += 1;
            work_done = work_done.saturating_add(work);

            #[cfg(feature = "profiler")]
            if telemetry::now_ms() - t_start >= self.config.max_ms_per_tick {
                break;
            }
        }
        let _ = t_start;
        pages_done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dedup_and_budget() {
        let mut sched = JitCompileScheduler::new();
        sched.config.max_pages_per_tick = 2;

        let j1 = CompileJob {
            phys_page: PhysPage::from_u32(10),
            entry_offset: 0,
            mode_flags: 1,
        };
        let j2 = CompileJob {
            phys_page: PhysPage::from_u32(11),
            entry_offset: 0,
            mode_flags: 1,
        };
        let j3 = CompileJob {
            phys_page: PhysPage::from_u32(12),
            entry_offset: 0,
            mode_flags: 1,
        };

        assert!(sched.enqueue(j1));
        assert!(!sched.enqueue(j1));
        assert!(sched.enqueue(j2));
        assert!(sched.enqueue(j3));
        assert_eq!(sched.len(), 3);

        let compiled = sched.drain_slice(|_| 200);
        assert_eq!(compiled, 2);
        assert_eq!(sched.len(), 1);
    }
}
