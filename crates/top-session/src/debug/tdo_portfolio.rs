// SPDX-License-Identifier: MPL-2.0
//! Passive Portfolio inspection at an exclusive 3DO debugger cut.
//! Guest memory layouts and confidence limits are in
//! `docs/specs/3do-portfolio-os-debug.md` §§1–4.

mod memory;
mod objects;
#[cfg(test)]
mod tests;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use top_core::{
    System,
    tdo::{
        Tdo,
        debug::{ArmMemory, Debugger, Error, SwiTrace},
        prelude::*,
    },
};
use top_host_api::{
    KernelVersion, LayoutConfidence, TdoPortfolioDiscovery, TdoPortfolioItem, TdoPortfolioKernel,
    TdoPortfolioSection, TdoPortfolioSwi, TdoPortfolioTrace, TdoPortfolioView, TdoPortfolioWarning,
};
use top_probe::tdo_portfolio::{
    Detection, DiscoveryPath, KernelBase, LayoutConfidence as ProbeConfidence, LinkRegion,
    MAX_LIST_NODES, Node, Warning, decode_swi, discover, item_index, read_node, resolve_swi,
    walk_list,
};

/// Portfolio views and SWI recording for the existing 3DO debugger.
pub trait TdoPortfolioDebugger {
    /// # Errors
    /// Refuses integrity sessions.
    fn portfolio_view(&self) -> Result<TdoPortfolioView, Error>;

    /// # Errors
    /// Refuses integrity sessions.
    fn record_portfolio_swi(&mut self, enabled: bool) -> Result<(), Error>;

    /// # Errors
    /// Refuses integrity sessions.
    fn portfolio_trace(&self) -> Result<TdoPortfolioTrace, Error>;
}

impl TdoPortfolioDebugger for Debugger {
    fn portfolio_view(&self) -> Result<TdoPortfolioView, Error> {
        self.system_view().map(tdo_portfolio_view)
    }

    fn record_portfolio_swi(&mut self, enabled: bool) -> Result<(), Error> {
        self.record_swi(enabled.then_some(resolve_swi))
    }

    fn portfolio_trace(&self) -> Result<TdoPortfolioTrace, Error> {
        self.swi_trace().map(portfolio_trace)
    }
}

pub(crate) fn portfolio_trace(trace: &SwiTrace) -> TdoPortfolioTrace {
    let entries = trace
        .entries()
        .iter()
        .filter_map(|row| {
            let swi = decode_swi(row.event.opcode, row.event.r12)?;
            Some(TdoPortfolioSwi {
                stamp: row.event.stamp,
                pc: row.event.pc,
                imm24: swi.imm24,
                code: swi.code,
                folio: swi.folio,
                index: swi.index,
                folio_name: row.context.folio_name.clone(),
                function_name: row.context.function_name,
                handler: row.context.handler,
                args: row.event.args,
                task: row.context.task.clone(),
            })
        })
        .collect();
    TdoPortfolioTrace {
        entries,
        dropped: trace.dropped(),
    }
}

/// Read the Portfolio inspector once, without installing observers.
#[must_use]
pub fn tdo_portfolio_view(system: &System<Tdo>) -> TdoPortfolioView {
    let mut view = TdoPortfolioView::empty(system.cut());
    let memory = system.tdo_arm_memory();
    let kernel = match discover(memory) {
        Detection::Detected(kernel) => kernel,
        Detection::NotDetected => return view,
        Detection::Conflict {
            low_mem,
            swi_vector,
        } => {
            view.warnings.push(TdoPortfolioWarning::DiscoveryConflict {
                low_mem,
                swi_vector,
            });
            return view;
        }
    };
    let Some(node) = kernel.node(memory) else {
        return view;
    };
    let confidence = match kernel.confidence {
        ProbeConfidence::ExactV24 => LayoutConfidence::ExactV24,
        ProbeConfidence::PreV24Partial => LayoutConfidence::PreV24Partial,
        ProbeConfidence::UnknownVersion => LayoutConfidence::UnknownVersion,
    };
    let version = KernelVersion {
        version: kernel.version.version,
        revision: kernel.version.revision,
    };
    view.kernel = Some(TdoPortfolioKernel {
        address: kernel.address,
        size: kernel.size,
        version,
        confidence,
        discovery: match kernel.path {
            DiscoveryPath::LowMem => TdoPortfolioDiscovery::LowMem,
            DiscoveryPath::SwiVector => TdoPortfolioDiscovery::SwiVector,
            DiscoveryPath::Both => TdoPortfolioDiscovery::Both,
        },
        cpu_flags: kernel.cpu_flags,
        madam_revision: node.byte(0xf0),
        clio_revision: node.byte(0xf1),
    });
    let mut inspect = Inspector {
        memory,
        kernel,
        node,
        links_left: 8192,
    };
    let items = inspect.items(&mut view.items);
    view.current_task = node.word(0x98).filter(|&address| address != 0);
    inspect.tasks(system, view.current_task, &mut view.tasks);
    inspect.folios(&items, &mut view.folios);
    inspect.messages(&items, &mut view.ports, &mut view.messages);
    inspect.io(&items, &mut view.devices, &mut view.io_requests);
    inspect.memory(&view.tasks, &mut view.mem_headers, &mut view.mem_lists);
    view
}

struct Inspector<'a> {
    memory: ArmMemory<'a>,
    kernel: KernelBase,
    node: Node<'a>,
    links_left: usize,
}

impl<'a> Inspector<'a> {
    fn list<T>(
        &mut self,
        address: Option<u32>,
        cap: usize,
        region: LinkRegion,
        section: &mut TdoPortfolioSection<T>,
    ) -> Vec<u32> {
        let Some(address) = address.filter(|&value| value != 0) else {
            return Vec::new();
        };
        let walk = walk_list(self.memory, address, cap.min(self.links_left), region);
        self.links_left -= walk.links.len();
        for warning in walk.warnings {
            warn(section, warning);
        }
        walk.links
    }

    fn kernel_list<T>(&mut self, offset: u32, section: &mut TdoPortfolioSection<T>) -> Vec<u32> {
        self.list(
            self.node.word(offset),
            MAX_LIST_NODES,
            LinkRegion::Dram,
            section,
        )
    }

    fn typed<T>(
        &self,
        address: u32,
        kind: u8,
        item: bool,
        section: &mut TdoPortfolioSection<T>,
    ) -> Option<Node<'a>> {
        match read_node(self.memory, address, item) {
            Ok(node) if node.is_kernel_type(kind) => Some(node),
            Ok(_) => {
                warn(section, Warning::InvalidItem(address));
                None
            }
            Err(warning) => {
                warn(section, warning);
                None
            }
        }
    }

    fn items(
        &self,
        section: &mut TdoPortfolioSection<TdoPortfolioItem>,
    ) -> BTreeMap<u32, Node<'a>> {
        let mut items = BTreeMap::new();
        for index in 0..self.kernel.item_slots {
            match self.kernel.item_at(self.memory, index) {
                Ok(Some(node)) => {
                    if let Some(item) = item(node, section) {
                        items.insert(item.item, node);
                        section.rows.push(item);
                    }
                }
                Ok(None) => {}
                Err(warning) => warn(section, warning),
            }
        }
        items
    }

    fn objects<T>(
        &mut self,
        items: &BTreeMap<u32, Node<'_>>,
        kind: u8,
        list: Option<u32>,
        section: &mut TdoPortfolioSection<T>,
    ) -> BTreeSet<u32> {
        let addresses = items
            .values()
            .filter(|node| node.is_kernel_type(kind))
            .map(|node| node.address());
        self.list(list, MAX_LIST_NODES, LinkRegion::Dram, section)
            .into_iter()
            .chain(addresses)
            .collect()
    }
}

fn warn<T>(section: &mut TdoPortfolioSection<T>, warning: Warning) {
    const MAX_WARNINGS: usize = 64;
    let warning = match warning {
        Warning::Truncated(addr) => TdoPortfolioWarning::Truncated(addr),
        Warning::CycleDetected(addr) => TdoPortfolioWarning::CycleDetected(addr),
        Warning::InvalidPointer(addr) => TdoPortfolioWarning::InvalidPointer(addr),
        Warning::BrokenBacklink(addr) => TdoPortfolioWarning::BrokenBacklink(addr),
        Warning::PreV24Fallback(addr) => TdoPortfolioWarning::PreV24Fallback(addr),
        Warning::InvalidItem(addr) => TdoPortfolioWarning::InvalidItem(addr),
    };
    if section.warnings.contains(&warning) {
        return;
    }
    if section.warnings.len() < MAX_WARNINGS {
        section.warnings.push(warning);
    } else if section.warnings.len() == MAX_WARNINGS {
        section.warnings.push(TdoPortfolioWarning::Truncated(0));
    }
}

fn check_length<T>(node: Node<'_>, length: u32, section: &mut TdoPortfolioSection<T>) {
    if node.size() < length {
        warn(section, Warning::Truncated(node.address()));
    }
}

fn item<T>(node: Node<'_>, section: &mut TdoPortfolioSection<T>) -> Option<TdoPortfolioItem> {
    let item = node.word(0x18)?;
    if item >> 31 != 0 {
        warn(section, Warning::InvalidItem(node.address()));
        return None;
    }
    let (subsystem, node_type) = node.kind();
    let [_, flags, generation_lo, generation_hi] = item.to_le_bytes();
    Some(TdoPortfolioItem {
        address: node.address(),
        item,
        subsystem,
        node_type,
        index: u16::try_from(item_index(item)).ok()?,
        generation: u16::from_le_bytes([generation_lo, generation_hi]),
        handle_flags: flags >> 4,
        item_flags: node.byte(0x17)?,
        node_flags: node.flags(),
        priority: node.byte(0xa)?,
        owner: node.word(0x1c)?,
        name: name(node, true, section),
        version: KernelVersion {
            version: node.byte(0x14)?,
            revision: node.byte(0x15)?,
        },
    })
}

fn name<T>(
    node: Node<'_>,
    item: bool,
    section: &mut TdoPortfolioSection<T>,
) -> Option<alloc::string::String> {
    match node.name(item) {
        Ok(name) => name,
        Err(warning) => {
            warn(section, warning);
            None
        }
    }
}

fn signed(word: u32) -> i32 {
    i32::from_ne_bytes(word.to_ne_bytes())
}
