#![allow(non_snake_case)]

use crate::cpu_context::CpuContext;
use crate::gen;
use crate::modrm;
use crate::prefix::{PREFIX_66, PREFIX_67, PREFIX_F2, PREFIX_F3, PREFIX_MASK_SEGMENT};
use crate::regs::{CS, DS, ES, FS, GS, SS};

#[derive(PartialEq, Eq)]
pub enum AnalysisType {
    Normal,
    BlockBoundary,
    Jump {
        offset: i32,
        is_32: bool,
        condition: Option<u8>,
    },
}

pub struct Analysis {
    pub no_next_instruction: bool,
    pub absolute_jump: bool,
    pub inhibits_interrupts: bool,
    pub ty: AnalysisType,
}

pub fn analyze_step(mut cpu: &mut CpuContext) -> Analysis {
    let mut analysis = Analysis {
        no_next_instruction: false,
        absolute_jump: false,
        inhibits_interrupts: false,
        ty: AnalysisType::Normal,
    };
    cpu.prefixes = 0;
    analyze_step_handle_prefix(&mut cpu, &mut analysis);
    analysis
}

/// Instrucciones que en modo de 32 bits ejecuta el interprete de 64 (x86_64::compat_step). El
/// opcode (0F + `op`, o C4/C5) ya esta leido. Si es una de ellas, avanza hasta el final.
pub fn skip_modern(cpu: &mut CpuContext, two_byte: bool, op: u8) -> bool {
    if !cfg!(feature = "x86_64") {
        return false;
    }
    let (map, op) = if two_byte {
        match op {
            0x38 => (2, cpu.read_imm8()),
            0x3A => (3, cpu.read_imm8()),
            0xD0 if cpu.prefixes & (PREFIX_66 | PREFIX_F2) != 0 => (0, op), // ADDSUBPD/PS
            // XGETBV y XSETBV
            0x01 if matches!(crate::cpu::memory::read8(cpu.eip), 0xD0 | 0xD1) => (0, op),
            // XSAVE, XRSTOR y XSAVEOPT
            0xAE if cpu.prefixes & (PREFIX_66 | PREFIX_F2 | PREFIX_F3) == 0
                && matches!(crate::cpu::memory::read8(cpu.eip), 0x20..=0x37 | 0x60..=0x77 | 0xA0..=0xB7) => (0, op),
            0xF0 if cpu.prefixes & PREFIX_F2 != 0 && crate::cpu::memory::read8(cpu.eip) < 0xC0 => (0, op), // LDDQU
            _ => return false,
        }
    }
    else {
        // con mod != 3, C4/C5 son LES/LDS
        if !matches!(op, 0xC4 | 0xC5) || crate::cpu::memory::read8(cpu.eip) < 0xC0 {
            return false;
        }
        let b = cpu.read_imm8();
        let map = if op == 0xC4 {
            cpu.read_imm8();
            b & 0x1F
        }
        else {
            1
        };
        (map, cpu.read_imm8())
    };
    if map == 1 && op == 0x77 {
        return true; // VZEROUPPER/VZEROALL
    }
    let modrm_byte = cpu.read_imm8();
    if modrm_byte < 0xC0 {
        modrm::skip(cpu, modrm_byte);
    }
    if map == 3 || map == 1 && matches!(op, 0x70..=0x73 | 0xC2 | 0xC4..=0xC6) {
        cpu.read_imm8();
    }
    true
}

pub fn analyze_step_handle_prefix(cpu: &mut CpuContext, analysis: &mut Analysis) {
    let opcode = cpu.read_imm8();
    if !skip_modern(cpu, false, opcode) {
        gen::analyzer::analyzer(
            opcode as u32 | (cpu.osize_32() as u32) << 8,
            cpu,
            analysis,
        )
    }
}
pub fn analyze_step_handle_segment_prefix(
    segment: u32,
    cpu: &mut CpuContext,
    analysis: &mut Analysis,
) {
    dbg_assert!(segment <= 5);
    cpu.prefixes = cpu.prefixes & !PREFIX_MASK_SEGMENT | (segment as u8 + 1);
    analyze_step_handle_prefix(cpu, analysis)
}

pub fn instr16_0F_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    let opcode = cpu.read_imm8();
    if !skip_modern(cpu, true, opcode) {
        gen::analyzer0f::analyzer(opcode as u32, cpu, analysis)
    }
}
pub fn instr32_0F_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    let opcode = cpu.read_imm8();
    if !skip_modern(cpu, true, opcode) {
        gen::analyzer0f::analyzer(opcode as u32 | 0x100, cpu, analysis)
    }
}
pub fn instr_26_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    analyze_step_handle_segment_prefix(ES, cpu, analysis)
}
pub fn instr_2E_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    analyze_step_handle_segment_prefix(CS, cpu, analysis)
}
pub fn instr_36_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    analyze_step_handle_segment_prefix(SS, cpu, analysis)
}
pub fn instr_3E_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    analyze_step_handle_segment_prefix(DS, cpu, analysis)
}
pub fn instr_64_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    analyze_step_handle_segment_prefix(FS, cpu, analysis)
}
pub fn instr_65_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    analyze_step_handle_segment_prefix(GS, cpu, analysis)
}
pub fn instr_66_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    cpu.prefixes |= PREFIX_66;
    analyze_step_handle_prefix(cpu, analysis)
}
pub fn instr_67_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    cpu.prefixes |= PREFIX_67;
    analyze_step_handle_prefix(cpu, analysis)
}
pub fn instr_F0_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    // lock: Ignored
    analyze_step_handle_prefix(cpu, analysis)
}
pub fn instr_F2_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    cpu.prefixes |= PREFIX_F2;
    analyze_step_handle_prefix(cpu, analysis)
}
pub fn instr_F3_analyze(cpu: &mut CpuContext, analysis: &mut Analysis) {
    cpu.prefixes |= PREFIX_F3;
    analyze_step_handle_prefix(cpu, analysis)
}

pub fn modrm_analyze(ctx: &mut CpuContext, modrm_byte: u8) { modrm::skip(ctx, modrm_byte); }
