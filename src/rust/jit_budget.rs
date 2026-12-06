#![allow(dead_code)]

use crate::addr::PhysPage;

#[derive(Copy, Clone, Debug)]
pub struct FunctionSplitPolicy {
    pub max_instructions: u32,
    pub max_basic_blocks: u32,
    pub max_br_table_targets: u32,
    pub max_cyclomatic_complexity: u32,
}

impl Default for FunctionSplitPolicy {
    fn default() -> Self {
        Self {
            max_instructions: 320,
            max_basic_blocks: 48,
            max_br_table_targets: 36,
            max_cyclomatic_complexity: 42,
        }
    }
}

#[derive(Copy, Clone, Debug, Default)]
pub struct CfgBudgetTracker {
    pub instructions: u32,
    pub basic_blocks: u32,
    pub cfg_edges: u32,
    pub dispatch_targets: u32,
    pub policy: FunctionSplitPolicy,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum SplitDecision {
    Continue,
    CutPartition,
}

impl CfgBudgetTracker {
    #[inline]
    pub fn new(policy: FunctionSplitPolicy) -> Self {
        Self {
            policy,
            ..Default::default()
        }
    }

    #[inline]
    pub fn record_block(
        &mut self,
        instr_count: u32,
        out_edges: u32,
        is_br_table_target: bool,
    ) -> SplitDecision {
        self.basic_blocks += 1;
        self.instructions += instr_count;
        self.cfg_edges += out_edges;
        if is_br_table_target {
            self.dispatch_targets += 1;
        }

        let cyclomatic = self
            .cfg_edges
            .saturating_sub(self.basic_blocks)
            .saturating_add(2);

        if self.instructions >= self.policy.max_instructions
            || self.basic_blocks >= self.policy.max_basic_blocks
            || self.dispatch_targets >= self.policy.max_br_table_targets
            || cyclomatic >= self.policy.max_cyclomatic_complexity
        {
            SplitDecision::CutPartition
        }
        else {
            SplitDecision::Continue
        }
    }

    #[inline]
    pub fn estimated_codegen_work(&self) -> u32 {
        self.instructions
            + self.basic_blocks.saturating_mul(4)
            + self.dispatch_targets.saturating_mul(2)
    }
}

#[derive(Copy, Clone, Debug)]
pub struct CompiledPartitionMeta {
    pub phys_page: PhysPage,
    pub entry_offset: u16,
    pub wasm_table_index: u32,
    pub block_count: u16,
}
