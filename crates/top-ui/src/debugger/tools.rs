// SPDX-License-Identifier: MPL-2.0
//! Sample just the selected debugger tool, on the core thread.
mod beam;
mod inspection;
mod profile;
mod search;
use super::{Command, Debugger, View, hardware::Hardware};
use egui::Ui;
use top_host_api::{
    A2600EventsView, AddressSpace, BusIrqView, CdlFlags, CdlSummary, DebugCpu, DmaFifoView,
    FreezeEntry, MdAudioDebug, Probe, TraceLogView, TranscriptView, VdpRasterView,
    WorkspaceCommand as Action,
};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Panel {
    #[default]
    Cpu,
    Search,
    Edits,
    Trace,
    Cdl,
    Dma,
    Bus,
    Raster,
    Events,
    Profile,
    Audio,
    Gdb,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Request {
    panel: Panel,
    offset: usize,
    cdl: Option<(AddressSpace, u64)>,
}

pub(super) enum Data {
    Cpu,
    Search(usize, Option<top_host_api::MemorySearchPage>),
    Edits(TranscriptView, Vec<FreezeEntry>),
    Trace(TraceLogView),
    Cdl(CdlSummary, Option<(AddressSpace, u64, Vec<CdlFlags>)>),
    Dma(Option<DmaFifoView>),
    Bus(Option<Box<BusIrqView>>),
    Raster(Option<VdpRasterView>),
    A2600 {
        tracking: bool,
        view: Option<Box<A2600EventsView>>,
    },
    Profile(Option<Box<top_host_api::MdProfilerView>>),
    Audio(Option<Box<MdAudioDebug>>),
    Gdb,
}

impl Request {
    pub(super) fn capture(self, probe: &dyn Probe) -> Option<Data> {
        if let Some(tracking) = probe.a2600_events_tracking() {
            // The history is copied only while its panel is open.
            let view = (tracking && self.panel == Panel::Events)
                .then(|| probe.a2600_events_view().ok().map(Box::new))
                .flatten();
            return Some(Data::A2600 { tracking, view });
        }
        probe.dma_fifo_tracking()?;
        Some(match self.panel {
            Panel::Cpu | Panel::Events => Data::Cpu,
            Panel::Search => Data::Search(
                self.offset,
                probe.memory_search_page(self.offset, search::PAGE).ok(),
            ),
            Panel::Edits => Data::Edits(probe.mutation_transcript()?, probe.freezes()),
            Panel::Trace => Data::Trace(probe.trace_log().ok()?),
            Panel::Cdl => {
                let summary = probe.cdl_summary().ok()?;
                let page = self.cdl.and_then(|(space, address)| {
                    let len = probe.memory_len(space)?.checked_sub(address)?.min(64);
                    let flags = probe
                        .cdl_read(space, address, usize::try_from(len).ok()?)
                        .ok()?;
                    Some((space, address, flags))
                });
                Data::Cdl(summary, page)
            }
            Panel::Dma => Data::Dma(probe.dma_fifo_view().ok()),
            Panel::Bus => Data::Bus(probe.bus_irq_view().ok().map(Box::new)),
            Panel::Raster => Data::Raster(probe.vdp_raster_view().ok()),
            Panel::Profile => Data::Profile(probe.md_profiler_view().ok().map(Box::new)),
            Panel::Audio => Data::Audio(probe.md_audio_view().ok().map(Box::new)),
            Panel::Gdb => Data::Gdb,
        })
    }
}

#[derive(Default)]
pub(super) struct Tools {
    panel: Panel,
    data: Option<Data>,
    hardware: Hardware,
    beam: beam::Beam,
    hot_pcs: bool,
    search: search::Search,
    inspection: inspection::Inspection,
    gdb: Option<std::net::SocketAddr>,
    port: Option<u16>,
    allow_writes: bool,
}

impl Debugger {
    /// Move the requested data out of the incoming view without cloning histories.
    pub fn accept_tools(&mut self, view: &mut View) {
        self.tools.data = view.tools.take();
    }

    pub fn clear_tools(&mut self) {
        self.tools = Tools::default();
    }

    pub fn set_gdb_address(&mut self, addr: Option<std::net::SocketAddr>) {
        self.tools.gdb = addr;
    }
}

impl Tools {
    pub(super) fn request(&self) -> Request {
        Request {
            panel: self.panel,
            offset: self.search.offset,
            cdl: (self.panel == Panel::Cdl)
                .then(|| self.inspection.cdl_request())
                .flatten(),
        }
    }

    pub(super) fn select(&mut self, ui: &mut Ui) -> bool {
        let Some(data) = &self.data else {
            return false;
        };
        let a2600 = matches!(data, Data::A2600 { .. });
        // A panel of the other machine family has nothing to show here.
        if a2600 != matches!(self.panel, Panel::Events) && self.panel != Panel::Cpu {
            self.panel = Panel::Cpu;
        }
        let panels: &[(Panel, &str)] = if a2600 {
            &[(Panel::Cpu, "CPU"), (Panel::Events, "Events")]
        } else {
            &[
                (Panel::Cpu, "CPU"),
                (Panel::Edits, "Edit & freeze"),
                (Panel::Search, "Search"),
                (Panel::Trace, "Trace"),
                (Panel::Cdl, "Code / data"),
                (Panel::Dma, "DMA / FIFO"),
                (Panel::Bus, "Bus / IRQ"),
                (Panel::Raster, "Raster"),
                (Panel::Audio, "Audio"),
                (Panel::Profile, "Profiler"),
                (Panel::Gdb, "GDB"),
            ]
        };
        ui.horizontal_wrapped(|ui| {
            for &(panel, name) in panels {
                ui.selectable_value(&mut self.panel, panel, name);
            }
        });
        self.panel != Panel::Cpu
    }

    /// The instruction the event viewer asked to open in the listing. Leaves the
    /// tool panel so that the listing shows.
    pub(super) fn take_jump(&mut self) -> Option<u32> {
        let pc = self.beam.take_jump()?;
        self.panel = Panel::Cpu;
        Some(pc)
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        probe: &dyn Probe,
        cpu: &DebugCpu,
        running: bool,
    ) -> Option<Command> {
        let action = match (self.panel, self.data.as_ref()?) {
            (Panel::Dma, Data::Dma(view)) => {
                let cmd = tracking(ui, view.is_some(), Action::Dma, Action::ClearDma);
                if let Some(view) = view {
                    self.hardware.dma(ui, view);
                }
                cmd
            }
            (Panel::Bus, Data::Bus(view)) => {
                let cmd = tracking(ui, view.is_some(), Action::Bus, Action::ClearBus);
                if let Some(view) = view {
                    self.hardware.bus(ui, view);
                }
                cmd
            }
            (Panel::Raster, Data::Raster(view)) => {
                let cmd = tracking(ui, view.is_some(), Action::Raster, Action::ClearRaster);
                if let Some(view) = view {
                    self.hardware.raster(ui, view);
                }
                cmd
            }
            (Panel::Events, Data::A2600 { tracking: on, view }) => {
                let cmd = tracking(ui, *on, Action::A2600Events, Action::ClearA2600Events);
                if let Some(view) = view {
                    self.beam.show(ui, view);
                } else if *on {
                    ui.label("Reading session…");
                }
                cmd
            }
            (Panel::Profile, Data::Profile(view)) => {
                let cmd = tracking(ui, view.is_some(), Action::Profiler, Action::ClearProfile);
                if let Some(view) = view {
                    profile::show(ui, cpu, view, &mut self.hot_pcs);
                }
                cmd
            }
            (Panel::Audio, Data::Audio(view)) => {
                if let Some(view) = view {
                    self.hardware.audio(ui, view);
                } else {
                    ui.label("Audio is unavailable at this cut.");
                }
                None
            }
            (Panel::Search, Data::Search(offset, page)) => {
                self.search.show(ui, probe, running, *offset, page.as_ref())
            }
            (Panel::Edits, Data::Edits(log, freezes)) => {
                self.inspection.edits(ui, probe, cpu, running, log, freezes)
            }
            (Panel::Trace, Data::Trace(log)) => self.inspection.trace(ui, probe, log),
            (Panel::Cdl, Data::Cdl(summary, page)) => {
                self.inspection.cdl(ui, probe, summary, page.as_ref())
            }
            (Panel::Gdb, Data::Gdb) => return self.gdb_panel(ui),
            _ => {
                ui.label("Reading session…");
                None
            }
        };
        action.map(Command::Workspace)
    }

    fn gdb_panel(&mut self, ui: &mut Ui) -> Option<Command> {
        ui.heading("Remote debugger");
        if let Some(addr) = self.gdb {
            ui.label("Connect with m68k-elf-gdb on this computer.");
            ui.monospace(format!("target remote {addr}"));
            return ui
                .button("Stop GDB server")
                .clicked()
                .then_some(Command::StopGdb);
        }
        ui.label(
            "Only local connections are accepted. Start the server before connecting with GDB.",
        );
        let port = self.port.get_or_insert(2345);
        ui.horizontal(|ui| {
            ui.label("127.0.0.1");
            ui.add(
                egui::DragValue::new(port)
                    .range(1..=u16::MAX)
                    .prefix("Port "),
            );
        });
        ui.checkbox(
            &mut self.allow_writes,
            "Allow GDB to write memory and registers",
        );
        ui.button("Start GDB server")
            .clicked()
            .then_some(Command::StartGdb {
                port: *port,
                allow_writes: self.allow_writes,
            })
    }
}

fn tracking(ui: &mut Ui, on: bool, toggle: fn(bool) -> Action, clear: Action) -> Option<Action> {
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(if on { "Stop capture" } else { "Start capture" })
            .clicked()
        {
            return Some(toggle(!on));
        }
        if on {
            if ui.button("Clear history").clicked() {
                return Some(clear);
            }
            ui.weak("Stopping discards the captured history.");
        } else {
            ui.weak("Run or step after starting capture to collect events.");
        }
        None
    })
    .inner
}
