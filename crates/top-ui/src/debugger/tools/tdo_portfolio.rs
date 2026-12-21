// SPDX-License-Identifier: MPL-2.0
//! Reusable Portfolio OS debugger panel.

use egui::{Grid, ScrollArea, Ui};
use top_host_api::{
    LayoutConfidence, TdoPortfolioCompletion, TdoPortfolioDevice, TdoPortfolioDiscovery,
    TdoPortfolioFolio, TdoPortfolioIoReq, TdoPortfolioItem, TdoPortfolioMemHeader,
    TdoPortfolioMemList, TdoPortfolioMessage, TdoPortfolioPort, TdoPortfolioRegisters,
    TdoPortfolioSection, TdoPortfolioSwi, TdoPortfolioTask, TdoPortfolioTrace, TdoPortfolioView,
    TdoPortfolioWarning,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Tab {
    #[default]
    Tasks,
    Items,
    Folios,
    Ports,
    Messages,
    Devices,
    Io,
    MemoryPools,
    Allocations,
    Swi,
}

/// Present snapshots supplied by the session and request trace configuration changes.
#[derive(Default)]
pub struct TdoPortfolioPanel {
    tab: Tab,
    selected: Option<u32>,
}

impl TdoPortfolioPanel {
    /// Returns the new recording setting when the user changes it.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &TdoPortfolioView,
        trace: &TdoPortfolioTrace,
        mut recording: bool,
    ) -> Option<bool> {
        if let Some(kernel) = view.kernel {
            let path = match kernel.discovery {
                TdoPortfolioDiscovery::LowMem => "Low-memory handoff",
                TdoPortfolioDiscovery::SwiVector => "SWI vector",
                TdoPortfolioDiscovery::Both => "Low-memory handoff and SWI vector",
            };
            let confidence = match kernel.confidence {
                LayoutConfidence::ExactV24 => "V24 layout",
                LayoutConfidence::PreV24Partial => "Partial pre-V24 layout",
                LayoutConfidence::UnknownVersion => "Unknown layout",
            };
            ui.label(format!(
                "Portfolio {}.{} · {confidence}",
                kernel.version.version, kernel.version.revision
            ));
            ui.monospace(format!("KernelBase {:08X} · {path}", kernel.address));
            ui.monospace(format!(
                "CPU flags {:08X} · MADAM {} · CLIO {}",
                kernel.cpu_flags,
                hex(kernel.madam_revision.map(u32::from)),
                hex(kernel.clio_revision.map(u32::from))
            ));
        } else {
            ui.label("Portfolio OS not detected");
        }
        warnings(ui, &view.warnings);
        let changed = ui.checkbox(&mut recording, "Record SWIs").changed();
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Tasks, "Tasks"),
                (Tab::Items, "Items"),
                (Tab::Folios, "Folios"),
                (Tab::Ports, "MsgPorts"),
                (Tab::Messages, "Messages"),
                (Tab::Devices, "Devices"),
                (Tab::Io, "IOReqs"),
                (Tab::MemoryPools, "Memory pools"),
                (Tab::Allocations, "Allocations"),
                (Tab::Swi, "SWI trace"),
            ] {
                if ui.selectable_label(self.tab == tab, label).clicked() && self.tab != tab {
                    self.tab = tab;
                    self.selected = None;
                }
            }
        });
        self.show_tab(ui, view, trace);
        changed.then_some(recording)
    }

    fn show_tab(&mut self, ui: &mut Ui, view: &TdoPortfolioView, trace: &TdoPortfolioTrace) {
        let selection = &mut self.selected;
        ui.push_id(self.tab, |ui| match self.tab {
            Tab::Tasks => browse_tasks(ui, view, selection),
            Tab::Items => browse(
                ui,
                &view.items,
                selection,
                |item| {
                    (
                        item.address,
                        item_line(item),
                        format!("{}:{}", item.subsystem, item.node_type),
                    )
                },
                item_detail,
            ),
            Tab::Folios => browse_folios(ui, &view.folios, selection),
            Tab::Ports => browse(
                ui,
                &view.ports,
                selection,
                |port| {
                    (
                        port.item.address,
                        item_line(&port.item),
                        format!("{} queued", port.queue.len()),
                    )
                },
                port_detail,
            ),
            Tab::Messages => browse(
                ui,
                &view.messages,
                selection,
                |message| {
                    (
                        message.item.address,
                        item_line(&message.item),
                        format!("Flags {:02X}", message.item.node_flags & 15),
                    )
                },
                message_detail,
            ),
            Tab::Devices => browse(
                ui,
                &view.devices,
                selection,
                |dev| {
                    (
                        dev.item.address,
                        item_line(&dev.item),
                        format!("{} requests", dev.requests.len()),
                    )
                },
                device_detail,
            ),
            Tab::Io => browse(
                ui,
                &view.io_requests,
                selection,
                |request| {
                    (
                        request.item.address,
                        item_line(&request.item),
                        format!("Command {}", decimal(request.command)),
                    )
                },
                request_detail,
            ),
            Tab::MemoryPools => browse(
                ui,
                &view.mem_headers,
                selection,
                |pool| {
                    (
                        pool.address,
                        pool.name.clone().unwrap_or_else(|| hex(Some(pool.address))),
                        format!("{} B free", pool.system_free),
                    )
                },
                pool_detail,
            ),
            Tab::Allocations => browse(
                ui,
                &view.mem_lists,
                selection,
                |list| {
                    (
                        list.address,
                        format!("{:08X} · owner {:08X}", list.address, list.owner),
                        format!("{} B allocated", list.allocated),
                    )
                },
                allocations_detail,
            ),
            Tab::Swi => show_trace(ui, trace),
        });
    }
}

fn browse_tasks(ui: &mut Ui, view: &TdoPortfolioView, selection: &mut Option<u32>) {
    browse(
        ui,
        &view.tasks,
        selection,
        |task| {
            let state = match (
                view.current_task == Some(task.item.address),
                task.ready_position,
                task.wait_position,
            ) {
                (true, _, _) => "Running".to_owned(),
                (_, Some(index), _) => format!("Ready #{}", index + 1),
                (_, _, Some(index)) => format!("Waiting #{}", index + 1),
                _ => "Descheduled".to_owned(),
            };
            (task.item.address, item_line(&task.item), state)
        },
        task_detail,
    );
}

fn browse_folios(
    ui: &mut Ui,
    section: &TdoPortfolioSection<TdoPortfolioFolio>,
    selection: &mut Option<u32>,
) {
    browse(
        ui,
        section,
        selection,
        |folio| {
            (
                folio.item.address,
                format!("#{:02X} {}", folio.number, item_line(&folio.item)),
                format!("{} SWIs", decimal(folio.max_swi_functions)),
            )
        },
        |ui, folio| {
            item_detail(ui, &folio.item);
            ui.collapsing(
                format!("User vectors ({})", decimal(folio.max_user_functions)),
                |ui| {
                    for (index, handler) in folio.user_handlers.iter().enumerate() {
                        ui.monospace(format!("-{}  {}", index + 1, hex(*handler)));
                    }
                },
            );
            for (index, handler) in folio.handlers.iter().enumerate() {
                ui.monospace(format!("SWI {index:02X}  {}", hex(*handler)));
            }
        },
    );
}

fn browse<T>(
    ui: &mut Ui,
    section: &TdoPortfolioSection<T>,
    selection: &mut Option<u32>,
    row: impl Fn(&T) -> (u32, String, String),
    detail: impl Fn(&mut Ui, &T),
) {
    warnings(ui, &section.warnings);
    if section.rows.is_empty() {
        ui.weak("No entries");
        return;
    }
    let height = ui.spacing().interact_size.y;
    ScrollArea::vertical()
        .id_salt("entries")
        .max_height(240.0)
        .show_rows(ui, height, section.rows.len(), |ui, visible| {
            Grid::new("portfolio_rows").striped(true).show(ui, |ui| {
                for entry in section.rows.get(visible).into_iter().flatten() {
                    let (key, title, summary) = row(entry);
                    if ui
                        .selectable_label(*selection == Some(key), title)
                        .clicked()
                    {
                        *selection = Some(key);
                    }
                    ui.monospace(summary);
                    ui.end_row();
                }
            });
        });
    if let Some(entry) =
        selection.and_then(|selected| section.rows.iter().find(|entry| row(entry).0 == selected))
    {
        ui.separator();
        ScrollArea::both()
            .id_salt("detail")
            .show(ui, |ui| detail(ui, entry));
    }
}

fn warnings(ui: &mut Ui, entries: &[TdoPortfolioWarning]) {
    if entries.is_empty() {
        return;
    }
    ui.collapsing(format!("Warnings ({})", entries.len()), |ui| {
        ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
            for &entry in entries {
                use TdoPortfolioWarning as W;
                let label = match entry {
                    W::Truncated(0) => "Further warnings omitted".to_owned(),
                    W::Truncated(at) => format!("Truncated at {at:08X}"),
                    W::CycleDetected(at) => format!("Cycle at {at:08X}"),
                    W::InvalidPointer(at) => format!("Invalid pointer {at:08X}"),
                    W::BrokenBacklink(at) => format!("Broken backlink at {at:08X}"),
                    W::PreV24Fallback(at) => format!("Pre-V24 fallback at {at:08X}"),
                    W::InvalidItem(at) => format!("Invalid item at {at:08X}"),
                    W::DiscoveryConflict { low_mem, swi_vector } => {
                        format!("KernelBase mismatch · handoff {low_mem:08X} · SWI vector {swi_vector:08X}")
                    }
                };
                ui.label(label);
            }
        });
    });
}

fn hex(value: Option<u32>) -> String {
    value.map_or_else(|| "—".to_owned(), |value| format!("{value:08X}"))
}

fn decimal(value: Option<impl core::fmt::Display>) -> String {
    value.map_or_else(|| "—".to_owned(), |value| value.to_string())
}

fn item_line(item: &TdoPortfolioItem) -> String {
    format!(
        "{:08X}  {}",
        item.item,
        item.name.as_deref().unwrap_or("Unnamed")
    )
}

fn item_detail(ui: &mut Ui, item: &TdoPortfolioItem) {
    ui.monospace(format!(
        "{} @ {:08X} · owner {:08X}",
        item_line(item),
        item.address,
        item.owner
    ));
    ui.monospace(format!(
        "Slot {} · generation {} · type {}:{} · v{}.{}",
        item.index,
        item.generation,
        item.subsystem,
        item.node_type,
        item.version.version,
        item.version.revision
    ));
    ui.monospace(format!(
        "Flags · handle {:X} · item {:02X} · node {:02X}",
        item.handle_flags, item.item_flags, item.node_flags
    ));
}

fn task_detail(ui: &mut Ui, task: &TdoPortfolioTask) {
    item_detail(ui, &task.item);
    let kind = match task.parent_task {
        Some(0) => "Process".to_owned(),
        Some(parent) => format!("Thread of task at {parent:08X}"),
        None => "Task".to_owned(),
    };
    ui.label(format!("{kind} · priority {}", task.item.priority));
    for (name, stack) in [
        ("User", task.user_stack),
        ("Supervisor", task.supervisor_stack),
    ] {
        if let Some(stack) = stack {
            ui.monospace(format!(
                "{name} stack {:08X}..{:08X} · limit {}",
                stack.base,
                stack.top,
                hex(stack.limit)
            ));
        }
    }
    match task.registers {
        Some(TdoPortfolioRegisters::Live { regs, cpsr }) => {
            register_frame(ui, "Live ARM registers", regs, cpsr);
        }
        Some(TdoPortfolioRegisters::Saved {
            regs,
            psr,
            supervisor_sp,
            user,
        }) => {
            register_frame(ui, "Saved registers", regs, psr);
            ui.monospace(format!("Supervisor SP {}", hex(supervisor_sp)));
            if let Some(user) = user {
                ui.monospace(format!(
                    "User return · SP {:08X} · LR {:08X} · PSR {:08X} · PC {}",
                    user.sp,
                    user.lr,
                    user.psr,
                    hex(user.return_pc)
                ));
            }
        }
        None => {
            ui.weak("Register frame unavailable");
        }
    }
}

fn register_frame(ui: &mut Ui, label: &str, regs: [u32; 16], psr: u32) {
    ui.label(label);
    for (group, row) in regs.as_chunks::<4>().0.iter().enumerate() {
        ui.horizontal(|ui| {
            for (column, value) in row.iter().enumerate() {
                ui.monospace(format!("r{:02} {value:08X}", group * 4 + column));
            }
        });
    }
    ui.monospace(format!("PSR {psr:08X}"));
}

fn port_detail(ui: &mut Ui, port: &TdoPortfolioPort) {
    item_detail(ui, &port.item);
    ui.monospace(format!("Signal mask {}", hex(port.signal)));
    for item in &port.queue {
        ui.monospace(format!("Queued message {item:08X}"));
    }
}

fn message_detail(ui: &mut Ui, message: &TdoPortfolioMessage) {
    item_detail(ui, &message.item);
    let kind = if message.item.node_flags & 4 != 0 {
        "Small message"
    } else if message.item.node_flags & 8 != 0 {
        "Buffered message"
    } else {
        "Message"
    };
    ui.monospace(format!("{kind} · reply port {}", hex(message.reply_port)));
    ui.monospace(format!(
        "Data {} · size {} · capacity {}",
        hex(message.data),
        decimal(message.data_size),
        decimal(message.buffer_capacity)
    ));
    let holder = if message.item.node_flags & 3 != 0 {
        "Queued on port"
    } else {
        "Held by task"
    };
    ui.monospace(format!(
        "{holder} {} · result {}",
        hex(message.port_or_holder),
        decimal(message.result)
    ));
}

fn device_detail(ui: &mut Ui, device: &TdoPortfolioDevice) {
    item_detail(ui, &device.item);
    for item in &device.requests {
        ui.monospace(format!("IOReq {item:08X}"));
    }
}

fn request_detail(ui: &mut Ui, request: &TdoPortfolioIoReq) {
    item_detail(ui, &request.item);
    ui.monospace(format!(
        "Device {} · unit {} · error {} · actual {} B",
        hex(request.device),
        decimal(request.unit),
        decimal(request.error),
        decimal(request.actual)
    ));
    ui.monospace(format!(
        "Flags {} · command flags {}",
        hex(request.flags),
        hex(request.command_flags.map(u32::from))
    ));
    for (label, buf) in [("Send", request.send), ("Receive", request.receive)] {
        if let Some(buf) = buf {
            ui.monospace(format!("{label} {:08X} · {} B", buf.address, buf.length));
        }
    }
    let completion = match request.completion {
        Some(TdoPortfolioCompletion::Callback(addr)) => format!("Callback {addr:08X}"),
        Some(TdoPortfolioCompletion::Message { item, reply_port }) => {
            format!("Message {item:08X} · reply port {}", hex(reply_port))
        }
        Some(TdoPortfolioCompletion::Signal { task, mask }) => {
            format!("Signal {mask:08X} to task {task:08X}")
        }
        None => "Completion unavailable".to_owned(),
    };
    ui.monospace(completion);
    ui.monospace(format!("Waiter {}", hex(request.signal_item)));
}

fn pool_detail(ui: &mut Ui, pool: &TdoPortfolioMemHeader) {
    ui.monospace(format!(
        "{:08X}..{:08X} · {} B total · {} B pages",
        pool.base,
        pool.top,
        pool.top - pool.base,
        pool.page_size
    ));
    ui.monospace(format!(
        "System free {} B · largest contiguous region {} B",
        pool.system_free, pool.system_largest
    ));
    ui.monospace(format!("Free page bitmap {:08X?}", pool.free_pages));
}

fn allocations_detail(ui: &mut Ui, pool: &TdoPortfolioMemList) {
    ui.monospace(format!(
        "Pool header {:08X} · {} B owned · {} B free · {} B largest chunk",
        pool.header, pool.owned, pool.free, pool.largest_chunk
    ));
    ui.monospace(format!(
        "Owned pages {:08X?} · writable pages {:08X?}",
        pool.owned_bits, pool.write_bits
    ));
    ui.collapsing(format!("Free chunks ({})", pool.free_chunks.len()), |ui| {
        for chunk in &pool.free_chunks {
            ui.monospace(format!("{:08X} · {} B", chunk.address, chunk.size));
        }
    });
    if let Some(allocations) = &pool.aligned_allocations {
        ui.collapsing(
            format!("Tracked allocations ({})", allocations.len()),
            |ui| {
                for chunk in allocations {
                    ui.monospace(format!("{:08X} · {} B", chunk.address, chunk.size));
                }
            },
        );
    }
}

fn show_trace(ui: &mut Ui, trace: &TdoPortfolioTrace) {
    if trace.dropped != 0 {
        ui.weak(format!("{} older SWIs dropped", trace.dropped));
    }
    if trace.entries.is_empty() {
        ui.weak("No SWIs captured");
    }
    let height = ui.text_style_height(&egui::TextStyle::Monospace);
    ScrollArea::both().stick_to_bottom(true).show_rows(
        ui,
        height,
        trace.entries.len(),
        |ui, rows| {
            Grid::new("portfolio_swi_rows")
                .striped(true)
                .show(ui, |ui| {
                    for row in trace.entries.get(rows).into_iter().flatten() {
                        trace_row(ui, row);
                    }
                });
        },
    );
}

fn trace_row(ui: &mut Ui, row: &TdoPortfolioSwi) {
    ui.monospace(format!(
        "{} / {}:{}",
        row.stamp.tick, row.stamp.field, row.stamp.line
    ));
    ui.monospace(format!("{:08X}", row.pc));
    let folio = row
        .folio_name
        .clone()
        .unwrap_or_else(|| format!("Folio {:02X}", row.folio));
    ui.monospace(row.function_name.map_or_else(
        || format!("{folio}#{}", row.index),
        |function| format!("{folio} · {function}"),
    ))
    .on_hover_text(format!(
        "SWI {:06X} · effective {:06X} · handler {}",
        row.imm24,
        row.code,
        hex(row.handler)
    ));
    ui.monospace(format!("r0–r3 {:08X?}", row.args));
    if let Some((item, name)) = &row.task {
        ui.monospace(format!("{item:08X} {}", name.as_deref().unwrap_or("")));
    } else {
        ui.label("—");
    }
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::{Tab, TdoPortfolioPanel};
    use top_host_api::{TdoPortfolioTrace, TdoPortfolioView, Time};

    #[test]
    fn portfolio_panel_handles_an_undetected_kernel_in_every_tab() {
        let ctx = egui::Context::default();
        let view = TdoPortfolioView::empty(Time::tdo(0));
        let trace = TdoPortfolioTrace::default();
        let mut panel = TdoPortfolioPanel::default();
        for tab in [
            Tab::Tasks,
            Tab::Items,
            Tab::Folios,
            Tab::Ports,
            Tab::Messages,
            Tab::Devices,
            Tab::Io,
            Tab::MemoryPools,
            Tab::Allocations,
            Tab::Swi,
        ] {
            panel.tab = tab;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert_eq!(panel.show(ui, &view, &trace, false), None);
            });
            output.textures_delta.clear();
        }
    }
}
