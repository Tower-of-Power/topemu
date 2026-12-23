// SPDX-License-Identifier: MPL-2.0
//! Portfolio tasks, folios, IPC and device I/O (spec §§2.4–2.7).

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use top_core::{
    System,
    tdo::{Tdo, prelude::*},
};
use top_host_api::{
    TdoPortfolioCompletion, TdoPortfolioDevice, TdoPortfolioFolio, TdoPortfolioIoBuffer,
    TdoPortfolioIoReq, TdoPortfolioMessage, TdoPortfolioPort, TdoPortfolioRegisters,
    TdoPortfolioSection, TdoPortfolioStack, TdoPortfolioTask, TdoPortfolioUserFrame,
};
use top_probe::tdo_portfolio::{
    FOLIO, LinkRegion, MAX_LIST_NODES, Node, TASK, Warning, handler, user_handler,
};

use super::{Inspector, check_length, item, signed, warn};

const MESSAGE: u8 = 9;
const PORT: u8 = 10;
const IOREQ: u8 = 14;
const DEVICE: u8 = 15;

impl Inspector<'_> {
    pub(super) fn tasks(
        &mut self,
        system: &System<Tdo>,
        current: Option<u32>,
        section: &mut TdoPortfolioSection<TdoPortfolioTask>,
    ) {
        let ready = positions(self.kernel_list(0x8c, section));
        let waiting = positions(self.kernel_list(0x88, section));
        let late_layout = self.kernel.version.version == 24;
        let master = late_layout
            .then(|| self.node.word(0x114))
            .flatten()
            .filter(|&address| address != 0);
        let mut ordered = current.into_iter().collect::<Vec<_>>();
        let mut ready_order = ready.iter().collect::<Vec<_>>();
        let mut wait_order = waiting.iter().collect::<Vec<_>>();
        ready_order.sort_unstable_by_key(|&(_, position)| position);
        wait_order.sort_unstable_by_key(|&(_, position)| position);
        ordered.extend(
            ready_order
                .into_iter()
                .chain(wait_order)
                .map(|(&address, _)| address),
        );
        let before = section.warnings.len();
        let links = self.list(
            master,
            MAX_LIST_NODES,
            LinkRegion::ItemHook {
                offset: 0xd4,
                kind: TASK,
            },
            section,
        );
        ordered.extend(links.into_iter().map(|link| link - 0xd4));
        if self.kernel.version.version < 24 {
            warn(section, Warning::PreV24Fallback(self.node.address()));
        } else if master.is_none() || section.warnings.len() != before {
            warn(
                section,
                Warning::Truncated(master.unwrap_or(self.node.address())),
            );
        }
        let mut visited = BTreeSet::new();
        for address in ordered
            .into_iter()
            .filter(|address| visited.insert(*address))
        {
            let Some(task) = self.typed(address, TASK, true, section) else {
                continue;
            };
            let Some(item) = item(task, section) else {
                continue;
            };
            if late_layout {
                check_length(task, 0xdc, section);
            }
            let user_stack = late_layout
                .then(|| self.stack(task, 0x3c, 0x40, 0x80, section))
                .flatten();
            let supervisor_stack = late_layout
                .then(|| self.stack(task, 0xa0, 0x9c, 0x200, section))
                .flatten();
            let registers = if current == Some(address) {
                let regs = system.tdo_registers();
                Some(TdoPortfolioRegisters::Live {
                    regs: regs.r,
                    cpsr: regs.cpsr,
                })
            } else if late_layout {
                self.saved(task, supervisor_stack)
            } else {
                None
            };
            section.rows.push(TdoPortfolioTask {
                item,
                ready_position: ready.get(&address).copied(),
                wait_position: waiting.get(&address).copied(),
                parent_task: late_layout.then(|| task.word(0x24)).flatten(),
                user_stack,
                supervisor_stack,
                registers,
                memory_list: late_layout.then(|| task.word(0xa8)).flatten(),
            });
        }
    }

    fn stack(
        &self,
        task: Node<'_>,
        base_offset: u32,
        size_offset: u32,
        reserved: u32,
        section: &mut TdoPortfolioSection<TdoPortfolioTask>,
    ) -> Option<TdoPortfolioStack> {
        let base = task.word(base_offset)?;
        let size = task.word(size_offset)?;
        if base == 0 && size == 0 {
            return None;
        }
        if base < 0x400 || base & 3 != 0 || !self.memory.dram(base, size) {
            warn(section, Warning::InvalidPointer(base));
            return None;
        }
        let top = base.checked_add(size)?;
        let limit = base.checked_add(reserved).filter(|&address| address <= top);
        Some(TdoPortfolioStack { base, top, limit })
    }

    fn saved(
        &self,
        task: Node<'_>,
        stack: Option<TdoPortfolioStack>,
    ) -> Option<TdoPortfolioRegisters> {
        let psr = task.word(0x84)?;
        let mut regs = [0; 16];
        for (reg, offset) in regs.iter_mut().zip((0x44..=0x80).step_by(4)) {
            *reg = task.word(offset)?;
        }
        let user = if psr % 16 == 0 {
            None
        } else {
            Some(TdoPortfolioUserFrame {
                sp: task.word(0x90)?,
                lr: task.word(0x94)?,
                psr: task.word(0x88)?,
                return_pc: stack
                    .and_then(|stack| {
                        stack
                            .top
                            .checked_sub(8)
                            .filter(|&address| address >= stack.base && address % 4 == 0)
                    })
                    .map(|address| self.memory.word(address)),
            })
        };
        Some(TdoPortfolioRegisters::Saved {
            regs,
            psr,
            supervisor_sp: task.word(0x8c),
            user,
        })
    }

    pub(super) fn folios(
        &mut self,
        items: &BTreeMap<u32, Node<'_>>,
        section: &mut TdoPortfolioSection<TdoPortfolioFolio>,
    ) {
        for address in self.objects(items, FOLIO, self.node.word(0x7c), section) {
            let Some(node) = self.typed(address, FOLIO, true, section) else {
                continue;
            };
            let Some(item) = item(node, section) else {
                continue;
            };
            check_length(node, 0x2b, section);
            let max_swi_functions = node.byte(0x29);
            let max_user_functions = node.byte(0x2a);
            let mut read_vector = |result| match result {
                Ok(target) => target,
                Err(warning) => {
                    warn(section, warning);
                    None
                }
            };
            let handlers = (0..max_swi_functions.unwrap_or(0))
                .map(|index| read_vector(handler(self.memory, node, index)))
                .collect();
            let user_handlers = (1..=max_user_functions.unwrap_or(0))
                .map(|number| read_vector(user_handler(self.memory, node, number)))
                .collect();
            section.rows.push(TdoPortfolioFolio {
                number: item.index,
                item,
                max_swi_functions,
                max_user_functions,
                user_handlers,
                handlers,
            });
        }
        section.rows.sort_by_key(|folio| folio.number);
    }

    pub(super) fn messages(
        &mut self,
        items: &BTreeMap<u32, Node<'_>>,
        ports: &mut TdoPortfolioSection<TdoPortfolioPort>,
        messages: &mut TdoPortfolioSection<TdoPortfolioMessage>,
    ) {
        let mut addresses = self.objects(items, MESSAGE, None, messages);
        for address in self.objects(items, PORT, self.node.word(0x90), ports) {
            let Some(node) = self.typed(address, PORT, true, ports) else {
                continue;
            };
            let Some(item) = item(node, ports) else {
                continue;
            };
            check_length(node, 0x50, ports);
            let list = (node.size() >= 0x48).then_some(address + 0x28);
            let mut queue = Vec::new();
            for link in self.list(list, MAX_LIST_NODES, LinkRegion::Dram, ports) {
                if let Some(message) = self.typed(link, MESSAGE, true, ports) {
                    addresses.insert(link);
                    queue.extend(message.word(0x18));
                }
            }
            ports.rows.push(TdoPortfolioPort {
                item,
                signal: node.word(0x24),
                queue,
            });
        }
        for address in addresses {
            let Some(node) = self.typed(address, MESSAGE, true, messages) else {
                continue;
            };
            let Some(item) = item(node, messages) else {
                continue;
            };
            check_length(node, 0x44, messages);
            messages.rows.push(TdoPortfolioMessage {
                item,
                reply_port: node.word(0x24),
                result: node.word(0x28).map(signed),
                data: node.word(0x2c),
                data_size: node.word(0x30).map(signed),
                port_or_holder: node.word(0x34),
                buffer_capacity: node.word(0x38),
            });
        }
    }

    pub(super) fn io(
        &mut self,
        items: &BTreeMap<u32, Node<'_>>,
        devices: &mut TdoPortfolioSection<TdoPortfolioDevice>,
        requests: &mut TdoPortfolioSection<TdoPortfolioIoReq>,
    ) {
        let mut addresses = self.objects(items, IOREQ, None, requests);
        for address in self.objects(items, DEVICE, self.node.word(0x84), devices) {
            let Some(node) = self.typed(address, DEVICE, true, devices) else {
                continue;
            };
            let Some(item) = item(node, devices) else {
                continue;
            };
            check_length(node, 0x60, devices);
            let list = (node.size() >= 0x60).then_some(address + 0x40);
            let mut queue = Vec::new();
            let region = LinkRegion::ItemHook {
                offset: 0x24,
                kind: IOREQ,
            };
            for link in self.list(list, MAX_LIST_NODES, region, devices) {
                let Some(request) = self.typed(link - 0x24, IOREQ, true, devices) else {
                    continue;
                };
                addresses.insert(request.address());
                queue.extend(request.word(0x18));
            }
            devices.rows.push(TdoPortfolioDevice {
                item,
                requests: queue,
            });
        }
        for address in addresses {
            let Some(node) = self.typed(address, IOREQ, true, requests) else {
                continue;
            };
            let Some(item) = item(node, requests) else {
                continue;
            };
            let v24 = self.kernel.version.version == 24;
            check_length(node, if v24 { 0x70 } else { 0x6c }, requests);
            let device = node
                .word(0x2c)
                .filter(|&ptr| ptr != 0)
                .and_then(|ptr| self.typed(ptr, DEVICE, true, requests))
                .and_then(|dev| dev.word(0x18));
            let completion = match node.word(0x30) {
                Some(callback) if callback != 0 => Some(TdoPortfolioCompletion::Callback(callback)),
                Some(_) => node
                    .word(0x68)
                    .filter(|&target| target != 0)
                    .and_then(|target| {
                        let message = items
                            .get(&target)
                            .filter(|node| node.is_kernel_type(MESSAGE));
                        if let Some(message) = message {
                            Some(TdoPortfolioCompletion::Message {
                                item: target,
                                reply_port: message.word(0x24),
                            })
                        } else if target == item.owner {
                            Some(TdoPortfolioCompletion::Signal {
                                task: target,
                                mask: 8,
                            })
                        } else {
                            warn(requests, Warning::InvalidItem(node.address()));
                            None
                        }
                    }),
                None => None,
            };
            requests.rows.push(TdoPortfolioIoReq {
                item,
                device,
                completion,
                link: node
                    .word(0x24)
                    .zip(node.word(0x28))
                    .map(|(next, prev)| [next, prev]),
                command: node.byte(0x34),
                command_flags: node.byte(0x35),
                unit: node.byte(0x36),
                send: buffer(node, 0x44),
                receive: buffer(node, 0x4c),
                flags: node.word(0x58),
                error: node.word(0x5c).map(signed),
                actual: node.word(0x54).map(signed),
                signal_item: v24.then(|| node.word(0x6c)).flatten(),
            });
        }
    }
}

fn positions(links: Vec<u32>) -> BTreeMap<u32, usize> {
    links
        .into_iter()
        .enumerate()
        .map(|(index, address)| (address, index))
        .collect()
}

fn buffer(node: Node<'_>, offset: u32) -> Option<TdoPortfolioIoBuffer> {
    Some(TdoPortfolioIoBuffer {
        address: node.word(offset)?,
        length: signed(node.word(offset + 4)?),
    })
}
