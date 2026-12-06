#![allow(dead_code)]

pub const REG_ESP: u8 = 4;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum StackOp {
    PushReg32(u8),
    PushImm32(i32),
    PopReg32(u8),
    Other,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum CoalescedDirection {
    Push,
    Pop,
}

#[derive(Clone, Debug)]
pub struct CoalescedStackRun {
    pub start_idx: usize,
    pub len: usize,
    pub direction: CoalescedDirection,
    pub total_bytes: u32,
}

pub fn find_coalesced_stack_runs(
    ops: &[StackOp],
    stack_size_32: bool,
    ss_base_is_zero: bool,
) -> Vec<CoalescedStackRun> {
    let mut runs = Vec::new();
    if !stack_size_32 || !ss_base_is_zero || ops.len() < 2 {
        return runs;
    }

    const MAX_RUN_LEN: usize = 16;
    let mut i = 0;

    while i < ops.len() {
        let dir = match ops[i] {
            StackOp::PushReg32(r) if r != REG_ESP => Some(CoalescedDirection::Push),
            StackOp::PushImm32(_) => Some(CoalescedDirection::Push),
            StackOp::PopReg32(r) if r != REG_ESP => Some(CoalescedDirection::Pop),
            _ => None,
        };

        let Some(direction) = dir
        else {
            i += 1;
            continue;
        };

        let start = i;
        i += 1;

        while i < ops.len() && (i - start) < MAX_RUN_LEN {
            let compatible = match (direction, ops[i]) {
                (CoalescedDirection::Push, StackOp::PushReg32(r)) => r != REG_ESP,
                (CoalescedDirection::Push, StackOp::PushImm32(_)) => true,
                (CoalescedDirection::Pop, StackOp::PopReg32(r)) => r != REG_ESP,
                _ => false,
            };
            if !compatible {
                break;
            }
            i += 1;
        }

        let len = i - start;
        if len >= 2 {
            runs.push(CoalescedStackRun {
                start_idx: start,
                len,
                direction,
                total_bytes: (len as u32) * 4,
            });
        }
    }

    runs
}

#[inline(always)]
pub const fn push_run_within_single_page(esp: u32, total_bytes: u32) -> bool {
    let low = esp.wrapping_sub(total_bytes);
    let high = esp.wrapping_sub(1);
    ((low ^ high) & !0xFFF) == 0
}

#[inline(always)]
pub const fn pop_run_within_single_page(esp: u32, total_bytes: u32) -> bool {
    let low = esp;
    let high = esp.wrapping_add(total_bytes - 1);
    ((low ^ high) & !0xFFF) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_push_page_boundary_math() {
        assert!(push_run_within_single_page(0x2000, 8));
        assert!(!push_run_within_single_page(0x2004, 8));
        assert!(push_run_within_single_page(0x2008, 8));
        assert!(!push_run_within_single_page(0x0004, 8));
    }

    #[test]
    fn test_pop_page_boundary_math() {
        assert!(pop_run_within_single_page(0x1FF8, 8));
        assert!(!pop_run_within_single_page(0x1FFC, 8));
    }

    #[test]
    fn test_detect_prologue_and_break_on_esp() {
        let ops = [
            StackOp::PushReg32(5),
            StackOp::PushReg32(3),
            StackOp::PushReg32(6),
            StackOp::PushReg32(4),
            StackOp::PushReg32(7),
            StackOp::Other,
            StackOp::PopReg32(7),
            StackOp::PopReg32(6),
        ];
        let runs = find_coalesced_stack_runs(&ops, true, true);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].start_idx, 0);
        assert_eq!(runs[0].len, 3);
        assert_eq!(runs[0].direction, CoalescedDirection::Push);
        assert_eq!(runs[1].start_idx, 6);
        assert_eq!(runs[1].len, 2);
        assert_eq!(runs[1].direction, CoalescedDirection::Pop);
    }
}
