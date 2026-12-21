// SPDX-License-Identifier: MPL-2.0
//! Host-owned data for the passive 3DO Portfolio debugger.

use alloc::{string::String, vec::Vec};

use super::TdoRasterStamp;
use crate::Time;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KernelVersion {
    pub version: u8,
    pub revision: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayoutConfidence {
    ExactV24,
    PreV24Partial,
    UnknownVersion,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TdoPortfolioDiscovery {
    LowMem,
    SwiVector,
    Both,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoPortfolioKernel {
    pub address: u32,
    pub size: u32,
    pub version: KernelVersion,
    pub confidence: LayoutConfidence,
    pub discovery: TdoPortfolioDiscovery,
    pub cpu_flags: u32,
    pub madam_revision: Option<u8>,
    pub clio_revision: Option<u8>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum TdoPortfolioWarning {
    Truncated(u32),
    CycleDetected(u32),
    InvalidPointer(u32),
    BrokenBacklink(u32),
    PreV24Fallback(u32),
    InvalidItem(u32),
    DiscoveryConflict { low_mem: u32, swi_vector: u32 },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioSection<T> {
    pub rows: Vec<T>,
    pub warnings: Vec<TdoPortfolioWarning>,
}

impl<T> Default for TdoPortfolioSection<T> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioItem {
    pub address: u32,
    pub item: u32,
    pub index: u16,
    pub generation: u16,
    pub handle_flags: u8,
    pub item_flags: u8,
    pub node_flags: u8,
    pub subsystem: u8,
    pub node_type: u8,
    pub priority: u8,
    pub owner: u32,
    pub name: Option<String>,
    pub version: KernelVersion,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoPortfolioStack {
    pub base: u32,
    pub top: u32,
    pub limit: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TdoPortfolioRegisters {
    Live {
        regs: [u32; 16],
        cpsr: u32,
    },
    Saved {
        regs: [u32; 16],
        psr: u32,
        supervisor_sp: Option<u32>,
        user: Option<TdoPortfolioUserFrame>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoPortfolioUserFrame {
    pub sp: u32,
    pub lr: u32,
    pub psr: u32,
    pub return_pc: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioTask {
    pub item: TdoPortfolioItem,
    pub ready_position: Option<usize>,
    pub wait_position: Option<usize>,
    /// Zero identifies a process, a nonzero address identifies its parent task.
    pub parent_task: Option<u32>,
    pub user_stack: Option<TdoPortfolioStack>,
    pub supervisor_stack: Option<TdoPortfolioStack>,
    pub registers: Option<TdoPortfolioRegisters>,
    pub memory_list: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioFolio {
    pub item: TdoPortfolioItem,
    pub number: u16,
    pub max_user_functions: Option<u8>,
    pub max_swi_functions: Option<u8>,
    /// User vector `-1` is the first entry.
    pub user_handlers: Vec<Option<u32>>,
    /// Index by SWI number. Empty slots have no readable, nonzero handler.
    pub handlers: Vec<Option<u32>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioMessage {
    pub item: TdoPortfolioItem,
    pub reply_port: Option<u32>,
    pub result: Option<i32>,
    pub data: Option<u32>,
    pub data_size: Option<i32>,
    pub port_or_holder: Option<u32>,
    pub buffer_capacity: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioPort {
    pub item: TdoPortfolioItem,
    pub signal: Option<u32>,
    pub queue: Vec<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioDevice {
    pub item: TdoPortfolioItem,
    pub requests: Vec<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoPortfolioIoBuffer {
    pub address: u32,
    pub length: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TdoPortfolioCompletion {
    Callback(u32),
    Message { item: u32, reply_port: Option<u32> },
    Signal { task: u32, mask: u32 },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioIoReq {
    pub item: TdoPortfolioItem,
    pub link: Option<[u32; 2]>,
    pub device: Option<u32>,
    pub command: Option<u8>,
    pub command_flags: Option<u8>,
    pub unit: Option<u8>,
    pub send: Option<TdoPortfolioIoBuffer>,
    pub receive: Option<TdoPortfolioIoBuffer>,
    pub flags: Option<u32>,
    pub error: Option<i32>,
    pub actual: Option<i32>,
    pub completion: Option<TdoPortfolioCompletion>,
    pub signal_item: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioMemHeader {
    pub address: u32,
    pub name: Option<String>,
    pub types: u32,
    pub base: u32,
    pub top: u32,
    pub page_size: u32,
    pub free_pages: Vec<u32>,
    pub system_free: u32,
    pub system_largest: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TdoPortfolioBlock {
    pub address: u32,
    pub size: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioMemList {
    pub address: u32,
    /// Zero is the supervisor pool.
    pub owner: u32,
    pub header: u32,
    pub owned_bits: Vec<u32>,
    pub write_bits: Vec<u32>,
    pub free_chunks: Vec<TdoPortfolioBlock>,
    /// Present when the guest advertises the V24 tracked-allocation field.
    pub aligned_allocations: Option<Vec<TdoPortfolioBlock>>,
    pub owned: u32,
    pub free: u32,
    pub largest_chunk: u32,
    pub allocated: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioView {
    pub cut: Time,
    /// None means Portfolio was not detected at this cut.
    pub kernel: Option<TdoPortfolioKernel>,
    pub warnings: Vec<TdoPortfolioWarning>,
    pub current_task: Option<u32>,
    pub tasks: TdoPortfolioSection<TdoPortfolioTask>,
    pub items: TdoPortfolioSection<TdoPortfolioItem>,
    pub folios: TdoPortfolioSection<TdoPortfolioFolio>,
    pub ports: TdoPortfolioSection<TdoPortfolioPort>,
    pub messages: TdoPortfolioSection<TdoPortfolioMessage>,
    pub devices: TdoPortfolioSection<TdoPortfolioDevice>,
    pub io_requests: TdoPortfolioSection<TdoPortfolioIoReq>,
    pub mem_headers: TdoPortfolioSection<TdoPortfolioMemHeader>,
    pub mem_lists: TdoPortfolioSection<TdoPortfolioMemList>,
}

impl TdoPortfolioView {
    #[must_use]
    pub fn empty(cut: Time) -> Self {
        Self {
            cut,
            kernel: None,
            warnings: Vec::new(),
            current_task: None,
            tasks: TdoPortfolioSection::default(),
            items: TdoPortfolioSection::default(),
            folios: TdoPortfolioSection::default(),
            ports: TdoPortfolioSection::default(),
            messages: TdoPortfolioSection::default(),
            devices: TdoPortfolioSection::default(),
            io_requests: TdoPortfolioSection::default(),
            mem_headers: TdoPortfolioSection::default(),
            mem_lists: TdoPortfolioSection::default(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoPortfolioSwi {
    pub stamp: TdoRasterStamp,
    pub pc: u32,
    pub imm24: u32,
    pub code: u32,
    pub folio: u8,
    pub index: u8,
    pub folio_name: Option<String>,
    pub function_name: Option<&'static str>,
    pub handler: Option<u32>,
    pub args: [u32; 4],
    pub task: Option<(u32, Option<String>)>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TdoPortfolioTrace {
    pub entries: Vec<TdoPortfolioSwi>,
    pub dropped: u64,
}
