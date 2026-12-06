#[macro_use]
mod dbg;

#[macro_use]
mod paging;

pub mod addr;
pub mod cpu;

pub mod js_api;
#[cfg(feature = "native")]
pub mod native_host;
pub mod profiler;
pub mod telemetry;

mod analysis;
mod codegen;
#[cfg(feature = "x86_64")]
mod codegen64;
mod config;
mod control_flow;
mod cpu_context;
mod gen;
mod jit;
pub mod jit_budget;
pub mod jit_chain;
mod jit_instructions;
pub mod jit_scheduler;
pub mod jit_stack_coalesce;
#[cfg(feature = "x86_64")]
pub mod jit64;
mod leb;
mod modrm;
mod opstats;
mod page;
mod prefix;
mod regs;
mod softfloat;
mod state_flags;
mod wasmgen;
mod zstd;
