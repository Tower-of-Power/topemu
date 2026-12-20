// SPDX-License-Identifier: MPL-2.0
//! Read-only Mega Drive debugger panels for DMA/FIFO, bus/IRQ, raster and audio.
//! All values come from the owned host views at their respective capture cuts.

use crate::{
    ListFocus,
    design::{focus_ring, text},
};
use egui::{Button, ComboBox, Grid, ScrollArea, TextEdit, TextStyle, Ui};
use top_host_api::{
    BusIrqView, BusWaitEvent, DmaDestSpace, DmaFifoView, DmaKind, DmaTransferRecord,
    IrqLatencyRecord, IrqSource, MasterWaitBreakdown, MdAudioDebug, MdFmChannel, MdFmEnvelopeStage,
    MdFmPitch, MdOpn2Debug, MdPsgDebug, MdRasterEvent, MdRasterEventKind as RasterEvent, SourceId,
    SpriteScanDecision, SpriteScanEnd, SpriteTileResult, Time, VdpRasterField, VdpRasterView,
    WaitCategory, observe,
};

#[derive(Default)]
pub(super) struct Hardware {
    dma_kind: Option<DmaKind>,
    dma_transfers: RecordList,
    fifo_cpu: Option<SourceId>,
    fifo_waits: RecordList,
    wait_cpu: Option<SourceId>,
    wait_reason: Option<WaitCategory>,
    bus_waits: RecordList,
    irq_source: Option<IrqSource>,
    irqs: RecordList,
    raster_field: Option<u64>,
    raster_filter: RasterFilter,
    raster_line: String,
    raster_target: bool,
    raster_events: RecordList,
    fm_channel: usize,
}

#[derive(Default)]
pub(super) struct RecordList {
    scope: Option<(u64, u64)>,
    focus: ListFocus<u64>,
    selected: Option<u64>,
}

impl RecordList {
    pub(super) fn show<T>(
        &mut self,
        ui: &mut Ui,
        id: &'static str,
        scope: (u64, u64),
        rows: impl Iterator<Item = (u64, T)>,
        summary: impl Fn(&T) -> String,
        detail: impl FnOnce(&mut Ui, &T),
    ) {
        if self.scope != Some(scope) {
            *self = Self {
                scope: Some(scope),
                ..Self::default()
            };
        }
        let (keys, rows): (Vec<_>, Vec<_>) = rows.unzip();
        if self.selected.is_some_and(|key| !keys.contains(&key)) {
            self.selected = None;
        }
        if keys.is_empty() {
            ui.weak("No matching records.");
            return;
        }
        let height = (ui.text_style_height(&TextStyle::Monospace)
            + 2. * ui.spacing().button_padding.y)
            .max(ui.spacing().interact_size.y);
        let area = ScrollArea::vertical().id_salt((id, scope)).max_height(190.);
        self.focus
            .show_rows(ui, area, &keys, height, true, |ui, &key, index, _| {
                let label = summary(&rows[index]);
                let button = ui.add(
                    Button::selectable(self.selected == Some(key), super::mono(ui, &label))
                        .truncate()
                        .min_size(egui::vec2(ui.available_width(), height)),
                );
                ui.ctx()
                    .accesskit_node_builder(button.id, |node| node.set_label(label.as_str()));
                if button.clicked() {
                    self.selected = Some(key);
                }
                focus_ring(ui, &button);
                button.on_hover_text(label)
            });
        if let Some(index) = self
            .selected
            .and_then(|key| keys.iter().position(|&candidate| candidate == key))
        {
            detail(ui, &rows[index]);
        }
    }
}

fn choose<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    choices: impl IntoIterator<Item = T>,
    name: impl Fn(T) -> &'static str,
) {
    // The label doubles as the id salt: callers pass a fixed English key.
    // A translated label must keep its message id here (UX-B0, ADR-0023).
    ComboBox::new(("hardware choice", label), label)
        .selected_text(name(*value))
        .show_ui(ui, |ui| {
            for choice in choices {
                ui.selectable_value(value, choice, name(choice));
            }
        });
}

pub(crate) fn table_header(ui: &mut Ui, labels: &[&str]) {
    for label in labels {
        ui.label(text::label(*label));
    }
    ui.end_row();
}

fn warn(ui: &mut Ui, message: impl Into<egui::WidgetText>) {
    ui.label(message.into().color(ui.visuals().warn_fg_color));
}

fn tracking(ui: &mut Ui, enabled: bool, epoch: u64) {
    let status = if enabled {
        "Recording"
    } else {
        "Recording off"
    };
    ui.weak(format!("{status} · Epoch {epoch} · MD reference ticks"));
}

fn cpu_name(source: SourceId) -> &'static str {
    match u16::try_from(source.0).ok() {
        Some(observe::SOURCE_M68000) => "68000",
        Some(observe::SOURCE_Z80) => "Z80",
        _ => "Unknown CPU",
    }
}

fn edge(at: Option<Time>) -> String {
    at.map_or_else(|| "—".into(), |at| at.edge.to_string())
}

fn address(value: Option<u32>) -> String {
    value.map_or_else(|| "—".into(), |value| format!("${value:06X}"))
}

const M68K: SourceId = SourceId(observe::SOURCE_M68000 as u32);
const Z80: SourceId = SourceId(observe::SOURCE_Z80 as u32);
const CPUS: [Option<SourceId>; 3] = [None, Some(M68K), Some(Z80)];

impl Hardware {
    pub(super) fn dma(&mut self, ui: &mut Ui, view: &DmaFifoView) {
        tracking(ui, view.enabled, view.epoch);
        let snapshot = view.snapshot;
        ui.horizontal_wrapped(|ui| {
            ui.label(text::label("VDP FIFO"));
            ui.monospace(format!("{}/4 entries", snapshot.occupancy));
            if let Some(kind) = snapshot.active_kind {
                let remaining = snapshot
                    .active_remaining
                    .map_or_else(|| "unknown".into(), |beats| beats.to_string());
                ui.monospace(format!(
                    "{} active · {remaining} beats left · {} → {}",
                    dma_name(kind),
                    address(snapshot.active_source),
                    address(snapshot.active_dest),
                ));
            } else {
                ui.label("DMA idle");
            }
        });
        if view.dropped_transfers != 0 || view.dropped_waits != 0 {
            warn(
                ui,
                format!(
                    "History evicted {} transfers and {} FIFO waits.",
                    view.dropped_transfers, view.dropped_waits
                ),
            );
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(text::label("DMA transfers"));
            choose(
                ui,
                "Transfer kind",
                &mut self.dma_kind,
                [
                    None,
                    Some(DmaKind::Bus),
                    Some(DmaKind::Fill),
                    Some(DmaKind::Copy),
                ],
                |kind| kind.map_or("All kinds", dma_name),
            );
        });
        ui.weak("Start tick · Newest first");
        let transfers = view
            .transfers
            .iter()
            .rev()
            .filter(|record| self.dma_kind.is_none_or(|kind| record.kind == kind))
            .map(|record| (record.seq, record));
        self.dma_transfers.show(
            ui,
            "DMA transfers",
            (view.epoch, 0),
            transfers,
            |&record| dma_summary(record),
            |ui, &record| dma_detail(ui, record),
        );

        ui.separator();
        self.fifo_history(ui, view);
    }

    fn fifo_history(&mut self, ui: &mut Ui, view: &DmaFifoView) {
        ui.horizontal_wrapped(|ui| {
            ui.label(text::label("FIFO-full waits"));
            choose(ui, "Writing CPU", &mut self.fifo_cpu, CPUS, |cpu| {
                cpu.map_or("Both CPUs", cpu_name)
            });
        });
        ui.weak("Timestamp at write-ready edge · Newest first");
        self.fifo_waits.show(
            ui,
            "FIFO waits",
            (view.epoch, 0),
            view.waits
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, record)| self.fifo_cpu.is_none_or(|cpu| cpu == record.source))
                .map(|(index, record)| (view.dropped_waits.saturating_add(index as u64), record)),
            |record| {
                format!(
                    "{:>12}   {:<5}   +{} ticks",
                    record.at.edge,
                    cpu_name(record.source),
                    record.wait_ticks
                )
            },
            |ui, record| {
                ui.monospace(format!(
                    "{} write ready at tick {} after a {} tick FIFO-full wait.",
                    cpu_name(record.source),
                    record.at.edge,
                    record.wait_ticks
                ));
            },
        );
    }

    pub(super) fn bus(&mut self, ui: &mut Ui, view: &BusIrqView) {
        tracking(ui, view.enabled, view.epoch);
        bus_totals(ui, view);
        if view.dropped_waits != 0 || view.dropped_irqs != 0 {
            warn(
                ui,
                format!(
                    "History evicted {} waits and {} IRQ records. Epoch totals include evicted records.",
                    view.dropped_waits, view.dropped_irqs
                ),
            );
        }
        ui.separator();
        self.bus_wait_history(ui, view);
        ui.separator();
        self.irq_history(ui, view);
    }

    fn bus_wait_history(&mut self, ui: &mut Ui, view: &BusIrqView) {
        ui.horizontal_wrapped(|ui| {
            ui.label(text::label("Bus waits"));
            choose(ui, "Waiting CPU", &mut self.wait_cpu, CPUS, |cpu| {
                cpu.map_or("Both CPUs", cpu_name)
            });
            choose(
                ui,
                "Wait cause",
                &mut self.wait_reason,
                std::iter::once(None).chain(WAIT_CATEGORIES.map(Some)),
                |cause| cause.map_or("All causes", wait_name),
            );
        });
        ui.weak("Timestamp at attribution edge · Newest first");
        let waits = view
            .waits
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(index, record)| {
                (self.wait_cpu.is_none_or(|cpu| cpu == record.source)
                    && self
                        .wait_reason
                        .is_none_or(|cause| cause == record.category))
                .then_some((view.dropped_waits.saturating_add(index as u64), record))
            });
        self.bus_waits.show(
            ui,
            "Attributed bus waits",
            (view.epoch, 0),
            waits,
            |record| {
                format!(
                    "{:>12}   {:<5}   +{} ticks   {}",
                    record.at.edge,
                    cpu_name(record.source),
                    record.wait_ticks,
                    wait_name(record.category)
                )
            },
            |ui, &record| bus_wait_detail(ui, record),
        );
    }

    fn irq_history(&mut self, ui: &mut Ui, view: &BusIrqView) {
        ui.horizontal_wrapped(|ui| {
            ui.label(text::label("Interrupt latency"));
            choose(
                ui,
                "IRQ source",
                &mut self.irq_source,
                std::iter::once(None).chain(IRQ_SOURCES.map(Some)),
                |source| source.map_or("All sources", irq_name),
            );
        });
        irq_totals(ui, view);
        ui.weak("Mask sampled at assertion · Finalized records, newest first");
        let irqs = view
            .irqs
            .iter()
            .rev()
            .filter(|record| self.irq_source.is_none_or(|source| source == record.source))
            .map(|record| (record.seq, record));
        self.irqs.show(
            ui,
            "Finalized interrupts",
            (view.epoch, 0),
            irqs,
            |&record| irq_summary(record),
            |ui, &record| irq_detail(ui, record),
        );
    }
}

fn dma_name(kind: DmaKind) -> &'static str {
    match kind {
        DmaKind::Bus => "Bus DMA",
        DmaKind::Fill => "VRAM fill",
        DmaKind::Copy => "VRAM copy",
    }
}

fn dma_destination(record: &DmaTransferRecord) -> String {
    let space = match record.dest_space {
        Some(DmaDestSpace::Vram) => "VRAM",
        Some(DmaDestSpace::Cram) => "CRAM",
        Some(DmaDestSpace::Vsram) => "VSRAM",
        None => "Unknown space",
    };
    format!("{space} ${:04X}", record.dest_address)
}

fn dma_summary(record: &DmaTransferRecord) -> String {
    let state = match (record.seq == u64::MAX, record.completed) {
        (true, _) => "active",
        (false, true) => "complete",
        (false, false) => "aborted",
    };
    format!(
        "{:>12}   {:<9}   {}   {}   {}/{} beats",
        record.started_at.edge,
        dma_name(record.kind),
        dma_destination(record),
        state,
        record.beats_done,
        record.length_beats,
    )
}

fn dma_detail(ui: &mut Ui, record: &DmaTransferRecord) {
    ui.horizontal_wrapped(|ui| {
        if record.seq == u64::MAX {
            ui.label(text::label("In flight"));
        } else {
            ui.label(text::label(format!("Transfer #{}", record.seq)));
        }
        let source = if record.kind == DmaKind::Bus {
            "68000 source"
        } else {
            "Programmed source bits"
        };
        ui.monospace(format!(
            "{source} ${:06X} → {}",
            record.source,
            dma_destination(record)
        ));
    });
    let duration = record
        .ended_at
        .and_then(|end| end.edge.checked_sub(record.started_at.edge))
        .map_or_else(|| "—".into(), |ticks| ticks.to_string());
    ui.monospace(format!(
        "Start {} · End {} · Duration {duration} ticks",
        record.started_at.edge,
        edge(record.ended_at)
    ));
    if record.kind == DmaKind::Bus {
        ui.monospace(format!("68000 bus held {} ticks", record.bus_hold_ticks));
    }
    if record.seq == u64::MAX {
        ui.weak("After a capture gap, the active record can start at the snapshot cut and count only observed progress.");
    }
}

const WAIT_CATEGORIES: [WaitCategory; 6] = [
    WaitCategory::DmaHold,
    WaitCategory::Z80Bank,
    WaitCategory::BusReq,
    WaitCategory::VdpFifo,
    WaitCategory::Refresh,
    WaitCategory::Arbitration,
];

fn wait_name(cause: WaitCategory) -> &'static str {
    match cause {
        WaitCategory::DmaHold => "DMA hold",
        WaitCategory::Z80Bank => "Z80 bank window",
        WaitCategory::BusReq => "BUSREQ",
        WaitCategory::VdpFifo => "VDP FIFO full",
        WaitCategory::Refresh => "Refresh",
        WaitCategory::Arbitration => "Arbitration",
    }
}

fn wait_count(totals: MasterWaitBreakdown, cause: WaitCategory) -> u64 {
    match cause {
        WaitCategory::DmaHold => totals.dma_hold_count,
        WaitCategory::Z80Bank => totals.z80_bank_count,
        WaitCategory::BusReq => totals.busreq_count,
        WaitCategory::VdpFifo => totals.vdp_fifo_count,
        WaitCategory::Refresh => totals.refresh_count,
        WaitCategory::Arbitration => totals.arbitration_count,
    }
}

fn bus_totals(ui: &mut Ui, view: &BusIrqView) {
    let totals = view.totals;
    let live = &view.snapshot;
    ui.label(text::label("Attributed waits this epoch"));
    Grid::new("wait totals").striped(true).show(ui, |ui| {
        table_header(ui, &["Cause", "68000 ticks", "Waits", "Z80 ticks", "Waits"]);
        for cause in WAIT_CATEGORIES {
            ui.label(wait_name(cause));
            for cpu in [totals.m68k, totals.z80] {
                ui.monospace(cpu.ticks_for(cause).to_string());
                ui.monospace(wait_count(cpu, cause).to_string());
            }
            ui.end_row();
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Completed holds");
        ui.monospace(format!(
            "DMA {} ticks / {}",
            totals.dma_hold_ticks, totals.dma_hold_count
        ));
        ui.monospace(format!(
            "BUSREQ {} ticks / {}",
            totals.busreq_hold_ticks, totals.busreq_hold_count
        ));
        ui.monospace(format!(
            "Bank stolen {} ticks / {} drains",
            totals.bank_stolen_ticks, totals.bank_stolen_count
        ));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Observed open holds");
        if live.dma_held {
            ui.monospace(format!("DMA since {}", edge(live.dma_hold_since)));
        }
        if live.busreq_asserted {
            ui.monospace(format!("BUSREQ since {}", edge(live.busreq_since)));
        }
        if !live.dma_held && !live.busreq_asserted {
            ui.weak("None captured");
        }
    });
}

fn bus_wait_detail(ui: &mut Ui, record: &BusWaitEvent) {
    ui.monospace(format!(
        "{} · {} · {} ticks attributed",
        cpu_name(record.source),
        wait_name(record.category),
        record.wait_ticks
    ));
    ui.monospace(format!(
        "Request {} → Grant {} · Attributed at {}",
        record.request_edge, record.grant_edge, record.at.edge,
    ));
}

const IRQ_SOURCES: [IrqSource; 4] = [
    IrqSource::M68kVint,
    IrqSource::M68kHint,
    IrqSource::M68kExt,
    IrqSource::Z80Int,
];

fn irq_name(source: IrqSource) -> &'static str {
    match source {
        IrqSource::M68kVint => "68000 VINT",
        IrqSource::M68kHint => "68000 HINT",
        IrqSource::M68kExt => "68000 EXT",
        IrqSource::Z80Int => "Z80 INT",
    }
}

fn mask_name(masked: bool) -> &'static str {
    if masked { "Masked" } else { "Unmasked" }
}

fn irq_totals(ui: &mut Ui, view: &BusIrqView) {
    let totals = view.totals;
    ui.horizontal_wrapped(|ui| {
        ui.label("Epoch totals");
        ui.monospace(format!(
            "{} asserted · {} masked · {} acknowledged · {} missed",
            totals.irqs_asserted, totals.irqs_masked, totals.irqs_acknowledged, totals.irqs_missed
        ));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Observed pending");
        if view.snapshot.pending_irqs.is_empty() {
            ui.weak("None captured");
        }
        for pending in &view.snapshot.pending_irqs {
            ui.monospace(format!(
                "{} L{} @ {} · {} at assertion",
                irq_name(pending.source),
                pending.level,
                pending.asserted_at.edge,
                mask_name(pending.masked),
            ));
        }
    });
    ui.weak("Holds or assertions crossed by an unobserved gap can be missing.");
    ui.label(text::label("Retained IRQ outcomes by source"));
    Grid::new("irq totals").striped(true).show(ui, |ui| {
        table_header(
            ui,
            &[
                "Source",
                "Acked",
                "Missed",
                "Masked",
                "No assert edge",
                "Peak ack ticks",
            ],
        );
        for source in IRQ_SOURCES {
            let metrics = irq_metrics(view.irqs.iter().filter(|record| record.source == source));
            ui.label(irq_name(source));
            ui.monospace(metrics.acked.to_string());
            ui.monospace(metrics.missed.to_string());
            ui.monospace(metrics.masked.to_string());
            ui.monospace(metrics.no_assertion.to_string());
            ui.monospace(
                metrics
                    .peak
                    .map_or_else(|| "—".into(), |ticks| ticks.to_string()),
            );
            ui.end_row();
        }
    });
}

#[derive(Default)]
struct IrqMetrics {
    acked: usize,
    missed: usize,
    masked: usize,
    no_assertion: usize,
    peak: Option<u64>,
}

fn irq_metrics<'a>(rows: impl Iterator<Item = &'a IrqLatencyRecord>) -> IrqMetrics {
    let mut metrics = IrqMetrics::default();
    for row in rows {
        metrics.acked += usize::from(row.acknowledged);
        metrics.missed += usize::from(!row.acknowledged);
        if let Some(ticks) = row.latency_ticks {
            metrics.masked += usize::from(row.masked);
            if row.acknowledged {
                metrics.peak = metrics.peak.max(Some(ticks));
            }
        } else {
            metrics.no_assertion += 1;
        }
    }
    metrics
}

fn irq_summary(record: &IrqLatencyRecord) -> String {
    let outcome = if record.acknowledged {
        "Acknowledged"
    } else {
        "Missed"
    };
    let (at, latency) = record.latency_ticks.map_or_else(
        || (edge(record.ended_at), "Assertion unobserved".into()),
        |ticks| {
            (
                record.asserted_at.edge.to_string(),
                format!("{ticks} ticks · {}", mask_name(record.masked)),
            )
        },
    );
    format!(
        "{at:>12}   {:<10}   {outcome:<12}   {latency}",
        irq_name(record.source)
    )
}

fn irq_detail(ui: &mut Ui, record: &IrqLatencyRecord) {
    let end = if record.acknowledged {
        "Ack"
    } else {
        "Deasserted"
    };
    ui.label(text::label(format!(
        "IRQ #{} · {} L{}",
        record.seq,
        irq_name(record.source),
        record.level
    )));
    if let Some(ticks) = record.latency_ticks {
        ui.monospace(format!(
            "Assert {} → {end} {} · {ticks} ticks · {} at assertion",
            record.asserted_at.edge,
            edge(record.ended_at),
            mask_name(record.masked)
        ));
    } else {
        ui.monospace(format!(
            "{end} {} · Assertion edge and mask unknown",
            edge(record.ended_at)
        ));
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum RasterFilter {
    #[default]
    All,
    Latches,
    Registers,
    Sprites,
    SpriteIssues,
    Coverage,
}

impl RasterFilter {
    const CHOICES: [Self; 6] = [
        Self::All,
        Self::Latches,
        Self::Registers,
        Self::Sprites,
        Self::SpriteIssues,
        Self::Coverage,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::All => "All events",
            Self::Latches => "Scroll & window latches",
            Self::Registers => "Register changes",
            Self::Sprites => "Sprite pipeline",
            Self::SpriteIssues => "Sprite drops & limits",
            Self::Coverage => "Coverage gaps by mode",
        }
    }

    fn matches(self, event: RasterEvent) -> bool {
        match self {
            Self::All => true,
            Self::Latches => matches!(
                event,
                RasterEvent::LineStart { .. }
                    | RasterEvent::HScrollLatch { .. }
                    | RasterEvent::WindowLatch { .. }
                    | RasterEvent::PlaneScroll { .. }
            ),
            Self::Registers => matches!(event, RasterEvent::RegisterChange { .. }),
            Self::Sprites => {
                sprite_target(event).is_some()
                    || matches!(
                        event,
                        RasterEvent::SpriteScanFrozen { .. } | RasterEvent::SpriteScanCheckpoint
                    )
            }
            Self::SpriteIssues => sprite_issue(event),
            Self::Coverage => matches!(event, RasterEvent::UnsupportedMode { .. }),
        }
    }
}

impl Hardware {
    pub(super) fn raster(&mut self, ui: &mut Ui, view: &VdpRasterView) {
        ui.weak(format!(
            "Epoch {} · Cut {} · Observed cut {} (exclusive) · MD reference ticks",
            view.epoch,
            view.cut.edge,
            edge(view.observed_until),
        ));
        if let Some(observed) = view.observed_until
            && observed.edge < view.cut.edge
        {
            warn(
                ui,
                format!(
                    "{} ticks after the observed cut are outside capture.",
                    view.cut.edge - observed.edge,
                ),
            );
        }
        if view.gaps != 0 || view.evicted_fields != 0 {
            warn(
                ui,
                format!(
                    "{} forward gaps discarded open intervals · {} finalized intervals evicted",
                    view.gaps, view.evicted_fields,
                ),
            );
        }
        let Some(latest) = view.fields.last() else {
            ui.weak("No raster interval captured.");
            return;
        };
        if self
            .raster_field
            .is_some_and(|start| !view.fields.iter().any(|field| field.start.edge == start))
        {
            self.raster_field = None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.raster_field, None, "Follow latest");
            for field in view.fields.iter().rev() {
                ui.selectable_value(
                    &mut self.raster_field,
                    Some(field.start.edge),
                    field_name(field),
                );
            }
        });
        let field = view
            .fields
            .iter()
            .find(|field| self.raster_field == Some(field.start.edge))
            .unwrap_or(latest);
        raster_coverage(ui, field);
        self.raster_history(ui, view.epoch, field);
    }

    fn raster_history(&mut self, ui: &mut Ui, epoch: u64, field: &VdpRasterField) {
        ui.horizontal_wrapped(|ui| {
            choose(
                ui,
                "Event type",
                &mut self.raster_filter,
                RasterFilter::CHOICES,
                RasterFilter::name,
            );
            let line = ui.add(
                TextEdit::singleline(&mut self.raster_line)
                    .hint_text("Any line")
                    .desired_width(68.),
            );
            ui.ctx()
                .accesskit_node_builder(line.id, |node| node.set_label("Line number (decimal)"));
            ui.checkbox(&mut self.raster_target, "Match sprite target");
        });
        let Ok(line) = parse_line(&self.raster_line) else {
            warn(ui, "Enter a decimal line number or leave the filter blank.");
            return;
        };
        ui.weak("Tick · renderer line · V/H counters (hex) · Event");
        let records = field
            .records
            .iter()
            .enumerate()
            .filter_map(|(index, event)| {
                let event_line = if self.raster_target {
                    sprite_target(event.kind)
                } else {
                    Some(event.beam.line)
                };
                (line.is_none_or(|line| event_line == Some(line))
                    && self.raster_filter.matches(event.kind))
                .then_some((index as u64, event))
            });
        self.raster_events.show(
            ui,
            "Raster observations",
            (epoch, field.start.edge),
            records,
            |&event| raster_summary(event),
            |ui, &event| raster_detail(ui, event),
        );
    }
}

fn parse_line(input: &str) -> Result<Option<u16>, std::num::ParseIntError> {
    let line = input.trim();
    (!line.is_empty()).then(|| line.parse()).transpose()
}

fn field_name(field: &VdpRasterField) -> String {
    field
        .field_index
        .map_or_else(|| "Open interval".into(), |index| format!("Field {index}"))
}

fn raster_coverage(ui: &mut Ui, field: &VdpRasterField) {
    let coverage = if field.complete {
        "Whole field interval"
    } else if field.field_index.is_some() {
        "Partial finalized interval"
    } else {
        "Open interval"
    };
    ui.monospace(format!(
        "{} · [{}, {}) · {} retained events",
        coverage,
        field.start.edge,
        field.end.edge,
        field.records.len(),
    ));
    if field.lost != 0 {
        let first = field
            .first_lost_tick
            .map_or_else(|| "unknown".into(), |tick| tick.to_string());
        warn(
            ui,
            format!(
                "{} events lost to the record cap · First lost tick {first}",
                field.lost
            ),
        );
    }
    let unsupported = field
        .records
        .iter()
        .filter(|event| matches!(event.kind, RasterEvent::UnsupportedMode { .. }))
        .count();
    if unsupported != 0 {
        warn(
            ui,
            format!("{unsupported} unsupported-mode markers in this interval."),
        );
    }
}

fn sprite_target(event: RasterEvent) -> Option<u16> {
    match event {
        RasterEvent::SpriteScanStart { target, .. }
        | RasterEvent::SpriteScan { target, .. }
        | RasterEvent::SpriteScanEnd { target, .. }
        | RasterEvent::SpriteAttribute { target, .. }
        | RasterEvent::SpriteFetchStart { target, .. }
        | RasterEvent::SpriteTile { target, .. }
        | RasterEvent::SpriteFetchEnd { target, .. } => Some(target),
        RasterEvent::SpriteScanFrozen { reset_target } => reset_target,
        _ => None,
    }
}

fn sprite_issue(event: RasterEvent) -> bool {
    match event {
        RasterEvent::SpriteScan { decision, .. } => matches!(
            decision,
            SpriteScanDecision::LineLimit | SpriteScanDecision::SelectionFull
        ),
        RasterEvent::SpriteScanFrozen { .. } | RasterEvent::SpriteScanCheckpoint => true,
        RasterEvent::SpriteScanEnd { reason, .. } => reason != SpriteScanEnd::EndOfList,
        RasterEvent::SpriteFetchStart {
            selected,
            attributes,
            ..
        } => attributes < selected,
        RasterEvent::SpriteFetchEnd {
            attributes,
            completed,
            partial_tiles,
            ..
        } => completed < attributes || partial_tiles > 0,
        RasterEvent::SpriteTile { result, .. } => matches!(
            result,
            SpriteTileResult::Masked | SpriteTileResult::DebugInhibited
        ),
        _ => false,
    }
}

fn scan_result(decision: SpriteScanDecision) -> String {
    match decision {
        SpriteScanDecision::OutsideLine => "Outside target line".into(),
        SpriteScanDecision::Selected { order } => format!("Selected at order {order}"),
        SpriteScanDecision::LineLimit => "Dropped at line limit".into(),
        SpriteScanDecision::SelectionFull => "Selection latch exceeds width limit".into(),
    }
}

fn scan_end(reason: SpriteScanEnd) -> &'static str {
    match reason {
        SpriteScanEnd::EndOfList => "End of linked list",
        SpriteScanEnd::WalkLimit => "Walk limit reached",
        SpriteScanEnd::SlotsEnded => "Scan slots ended",
        SpriteScanEnd::Frozen => "Scan opportunities frozen",
    }
}

fn tile_result(result: SpriteTileResult) -> String {
    match result {
        SpriteTileResult::Masked => "Masked".into(),
        SpriteTileResult::DebugInhibited => "Debug inhibited".into(),
        SpriteTileResult::Composited {
            opaque,
            written,
            collisions,
        } => {
            format!("{written} written · {opaque} opaque · {collisions} collisions")
        }
    }
}

fn raster_summary(event: &MdRasterEvent) -> String {
    let counters = event.beam.counters;
    let summary = match event.kind {
        RasterEvent::LineStart { .. } => "Line start".into(),
        RasterEvent::UnsupportedMode { .. } => "Unsupported mode".into(),
        RasterEvent::HScrollLatch { address, .. } => format!("H-scroll latch from ${address:04X}"),
        RasterEvent::WindowLatch { .. } => "Window latch".into(),
        RasterEvent::PlaneScroll {
            plane,
            group,
            window,
            ..
        } => {
            let plane = if window {
                "Window"
            } else if plane == 0 {
                "Plane A"
            } else {
                "Plane B"
            };
            format!("{plane} scroll · Group {group}")
        }
        RasterEvent::SpriteScanStart { target, limit } => {
            format!("Target {target} · Scan limit {limit}")
        }
        RasterEvent::SpriteScan {
            target,
            index,
            decision,
            ..
        } => {
            format!("Target {target} · SAT {index} · {}", scan_result(decision))
        }
        RasterEvent::SpriteScanFrozen { .. } => "Sprite scan frozen".into(),
        RasterEvent::SpriteScanCheckpoint => "Sprite scan checkpoint · Opening edge missing".into(),
        RasterEvent::SpriteScanEnd { target, reason, .. } => {
            format!("Target {target} · {}", scan_end(reason))
        }
        RasterEvent::SpriteAttribute { target, index, .. } => {
            format!("Target {target} · SAT {index} attribute fetch")
        }
        RasterEvent::SpriteFetchStart {
            target,
            selected,
            attributes,
        } => {
            format!("Target {target} · Fetch start · {attributes}/{selected} attributes")
        }
        RasterEvent::SpriteTile {
            target,
            index,
            result,
            ..
        } => {
            format!(
                "Target {target} · SAT {index} tile · {}",
                tile_result(result)
            )
        }
        RasterEvent::SpriteFetchEnd {
            target,
            attributes,
            completed,
            ..
        } => {
            format!("Target {target} · Fetch end · {completed}/{attributes} sprites")
        }
        RasterEvent::RegisterChange {
            register,
            before,
            after,
            ..
        } => {
            format!("R${register:02X} · ${before:02X} → ${after:02X}")
        }
    };
    format!(
        "{:>12}   {:>3}   {:03X}/{:03X}   {summary}",
        event.tick, event.beam.line, counters.v, counters.h
    )
}

fn raster_detail(ui: &mut Ui, event: &MdRasterEvent) {
    let beam = event.beam;
    let counters = beam.counters;
    let [r0, r1, r12] = counters.mode;
    ui.monospace(format!(
        "Tick {} · Renderer line {} · V/H ${:03X}/${:03X} · {} · {} · {}",
        event.tick,
        beam.line,
        counters.v,
        counters.h,
        if beam.h40 { "H40" } else { "H32" },
        if counters.odd {
            "Odd field"
        } else {
            "Even field"
        },
        if counters.blank {
            "Blanked"
        } else {
            "Unblanked"
        },
    ));
    ui.monospace(format!(
        "Beam registers R$00 ${r0:02X} · R$01 ${r1:02X} · R$0C ${r12:02X}"
    ));
    ui.monospace(raster_event_detail(event.kind));
}

fn window_regs([h, v]: [u8; 2]) -> String {
    format!("Window H/V ${h:02X}/${v:02X}")
}

#[allow(clippy::too_many_lines)] // Keep the descriptions for the event variants together.
fn raster_event_detail(event: RasterEvent) -> String {
    match event {
        RasterEvent::LineStart {
            scroll: [a, b],
            window,
            display_active,
            sprite_debug,
        } => format!(
            "Line start · H-scroll A/B ${a:04X}/${b:04X} · {} · Display {} · Sprite debug ${sprite_debug:04X}",
            window_regs(window),
            if display_active { "active" } else { "inactive" }
        ),
        RasterEvent::UnsupportedMode { native_mode4 } => {
            let mode = if native_mode4 {
                "Native Mode 4"
            } else {
                "Legacy boot"
            };
            format!("{mode} falls outside Mode 5 raster coverage.")
        }
        RasterEvent::HScrollLatch {
            address,
            mode,
            scroll: [a, b],
        } => format!(
            "H-scroll latched from ${address:04X} · Mode ${mode:02X} · A/B ${a:04X}/${b:04X}"
        ),
        RasterEvent::WindowLatch { window } => {
            format!("{} sampled for the next line", window_regs(window))
        }
        RasterEvent::PlaneScroll {
            plane,
            group,
            hscroll,
            vscroll,
            vsram_word,
            window,
        } => {
            let index = vsram_word.map_or_else(
                || "implicit zero".into(),
                |word| format!("word ${word:02X}"),
            );
            format!(
                "Plane {plane} · Group {group} · Window {} · H/V ${hscroll:04X}/${vscroll:04X} · VSRAM {index}",
                on_off(window)
            )
        }
        RasterEvent::SpriteScanStart { target, limit } => {
            format!("Target {target} · Selection limit {limit} sprites")
        }
        RasterEvent::SpriteScan {
            target,
            index,
            link,
            y,
            size,
            row,
            decision,
        } => format!(
            "Target {target} · SAT {index} → {link} · Cached Y ${y:03X} · Size ${size:X} · Row {row} · {}",
            scan_result(decision),
        ),
        RasterEvent::SpriteScanFrozen { reset_target } => reset_target.map_or_else(
            || "A sprite scan opportunity was skipped.".into(),
            |target| format!("Scan reset skipped for target {target}"),
        ),
        RasterEvent::SpriteScanCheckpoint => {
            "Attribute phase began with the scan opening outside capture.".into()
        }
        RasterEvent::SpriteScanEnd {
            target,
            scanned,
            selected,
            reason,
        } => format!(
            "Target {target} · {scanned} visited · {selected} selected · {}",
            scan_end(reason),
        ),
        RasterEvent::SpriteAttribute {
            target,
            order,
            index,
            address,
            y,
            x,
            row,
            width,
            height,
            attribute,
        } => format!(
            "Target {target} · Order {order} · SAT {index} @ ${address:04X}\nAttribute ${attribute:04X} · X/Y ${x:03X}/${y:03X} · Row {row} · Size {width}×{height}",
        ),
        RasterEvent::SpriteFetchStart {
            target,
            selected,
            attributes,
        } => format!(
            "Target {target} · {selected} selected · {attributes} attribute latches · {} shortfall",
            selected.saturating_sub(attributes)
        ),
        RasterEvent::SpriteTile {
            target,
            order,
            index,
            column,
            x,
            tile,
            row,
            result,
        } => format!(
            "Target {target} · Order {order} · SAT {index} · Column {column} · X {x}\nTile ${tile:03X} · Row {row} · {}",
            tile_result(result)
        ),
        RasterEvent::SpriteFetchEnd {
            target,
            attributes,
            completed,
            partial_tiles,
        } => {
            let budget = if completed < attributes {
                "\nUnserviced columns and later sprites missed the pattern budget."
            } else {
                ""
            };
            format!(
                "Target {target} · {completed} completed / {attributes} attributes · {partial_tiles} tiles serviced in next sprite{budget}\nInactive lines can show earlier latches."
            )
        }
        RasterEvent::RegisterChange {
            master,
            register,
            before,
            after,
        } => {
            let cpu = match master {
                0 => "68000",
                1 => "Z80",
                _ => "Unknown master",
            };
            format!(
                "{cpu} wrote R${register:02X} · ${before:02X} → ${after:02X} · Beam sampled before the write"
            )
        }
    }
}

impl Hardware {
    pub(super) fn audio(&mut self, ui: &mut Ui, view: &MdAudioDebug) {
        ui.weak(format!(
            "MD tick {} · Live chip state before board mixing · Outputs and latches reflect their pipeline stages",
            view.cut.edge
        ));
        let fm = &view.opn2;
        ui.label(text::title("YM2612"));
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!(
                "Next slot {}/23 · Busy {} · IRQ pin {} · CSM pulse {}",
                fm.next_slot,
                on_off(fm.busy),
                bit(fm.irq),
                on_off(fm.csm_pulse),
            ));
        });
        self.fm_channels(ui, fm);
        fm_operators(ui, fm, self.fm_channel);
        ui.separator();
        fm_dac_timers(ui, fm);
        ui.separator();
        psg(ui, &view.psg);
    }

    fn fm_channels(&mut self, ui: &mut Ui, fm: &MdOpn2Debug) {
        Grid::new("FM channels").striped(true).show(ui, |ui| {
            table_header(
                ui,
                &[
                    "Channel",
                    "F-number",
                    "Block",
                    "ALG / FB",
                    "Pan",
                    "AMS / PMS",
                    "FM out",
                ],
            );
            for (index, channel) in fm.channels.iter().enumerate() {
                ui.selectable_value(&mut self.fm_channel, index, format!("CH{}", index + 1));
                ui.monospace(format!("${:03X}", channel.pitch.f_number));
                ui.monospace(channel.pitch.block.to_string());
                ui.monospace(format!("{} / {}", channel.algorithm, channel.feedback));
                ui.monospace(pan_label(channel.pan));
                ui.monospace(format!(
                    "{} / {}",
                    channel.am_sensitivity, channel.pm_sensitivity
                ));
                ui.monospace(format!("{:+}", channel.output));
                ui.end_row();
            }
        });
    }
}

pub(crate) fn on_off(enabled: bool) -> &'static str {
    if enabled { "on" } else { "off" }
}

pub(crate) fn bit(value: bool) -> u8 {
    u8::from(value)
}

pub(crate) fn pan_label(pan: [bool; 2]) -> &'static str {
    match pan {
        [false, false] => "Off",
        [true, false] => "L",
        [false, true] => "R",
        [true, true] => "L+R",
    }
}

fn stage_name(stage: MdFmEnvelopeStage) -> &'static str {
    match stage {
        MdFmEnvelopeStage::Attack => "Attack",
        MdFmEnvelopeStage::Decay => "Decay",
        MdFmEnvelopeStage::Sustain => "Sustain",
        MdFmEnvelopeStage::Release => "Release",
    }
}

fn pitch_text(pitch: MdFmPitch) -> String {
    format!("${:03X} / {}", pitch.f_number, pitch.block)
}

fn fm_operators(ui: &mut Ui, fm: &MdOpn2Debug, selected: usize) {
    let channel = &fm.channels[selected];
    let split = (selected == 2 && fm.timer_control >> 6 != 0).then_some(fm.ch3_split_pitches);
    fm_operators_table(ui, channel, &format!("CH{}", selected + 1), split);
}

/// Shared FM operator and committed-register table used by both YM2612 and YM2610 panels.
pub(crate) fn fm_operators_table(
    ui: &mut Ui,
    channel: &MdFmChannel,
    channel_name: &str,
    split_pitches: Option<[MdFmPitch; 3]>,
) {
    ui.label(text::label(format!("{channel_name} operators")));
    Grid::new(("FM operators", channel_name))
        .striped(true)
        .show(ui, |ui| {
            table_header(ui, &["", "OP1", "OP2", "OP3", "OP4"]);
            if let Some(split) = split_pitches {
                ui.label("F-number / block");
                for pitch in split.into_iter().chain([channel.pitch]) {
                    ui.monospace(pitch_text(pitch));
                }
                ui.end_row();
            }
            operator_row(ui, channel, "Key request / effective", |op| {
                format!("{} / {}", on_off(op.manual_key), on_off(op.key))
            });
            operator_row(ui, channel, "Envelope stage", |op| {
                stage_name(op.envelope_stage).into()
            });
            operator_row(ui, channel, "Raw attenuation", |op| {
                op.envelope_level.to_string()
            });
            operator_row(ui, channel, "Effective attenuation", |op| {
                op.effective_attenuation.to_string()
            });
            operator_row(ui, channel, "Phase", |op| format!("${:05X}", op.phase));
            operator_row(ui, channel, "Phase increment", |op| {
                format!("${:05X}", op.phase_increment)
            });
            operator_row(ui, channel, "Output", |op| format!("{:+}", op.output));
        });
    ui.weak("Raw envelope attenuation runs from 0 (loudest) to 1023.");
    egui::CollapsingHeader::new("Committed operator registers")
        .id_salt(("FM operator registers", channel_name))
        .show(ui, |ui| {
            Grid::new(("FM operator registers grid", channel_name))
                .striped(true)
                .show(ui, |ui| {
                    table_header(ui, &["Register row", "OP1", "OP2", "OP3", "OP4"]);
                    for (row, label) in [
                        "$30 DT/MUL",
                        "$40 TL",
                        "$50 KS/AR",
                        "$60 AM/DR",
                        "$70 SR",
                        "$80 SL/RR",
                        "$90 SSG-EG",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        operator_row(ui, channel, label, |op| {
                            format!("${:02X}", op.registers[row])
                        });
                    }
                });
        });
}

fn operator_row(
    ui: &mut Ui,
    channel: &MdFmChannel,
    label: &str,
    cell: impl Fn(&top_host_api::MdFmOperator) -> String,
) {
    ui.label(label);
    for op in &channel.operators {
        ui.monospace(cell(op));
    }
    ui.end_row();
}

fn fm_dac_timers(ui: &mut Ui, fm: &MdOpn2Debug) {
    ui.horizontal_wrapped(|ui| {
        ui.label(text::label("DAC"));
        ui.monospace(format!(
            "CH6 substitute {} · Test override {} · PCM code {:+}",
            on_off(fm.dac.enabled),
            on_off(fm.dac.test_override),
            fm.dac.sample,
        ));
    });
    if fm.dac.enabled || fm.dac.test_override {
        ui.weak("FM out shows the internal FM result before DAC substitution.");
    }
    fm_timers_table(ui, fm.timer_control, fm.timer_a, fm.timer_b, "CH3");
}

/// Shared FM timer table used by both YM2612 (CH3 split) and YM2610 (CH2 split).
pub(crate) fn fm_timers_table(
    ui: &mut Ui,
    control: u8,
    timer_a: top_host_api::MdFmTimer,
    timer_b: top_host_api::MdFmTimer,
    split_channel_name: &str,
) {
    ui.label(text::label("Timers"));
    ui.monospace(format!(
        "$27 = ${control:02X} · {split_channel_name} mode bits {}{} · Split pitch {}",
        bit(control & 0x80 != 0),
        bit(control & 0x40 != 0),
        on_off(control >> 6 != 0),
    ));
    Grid::new(("FM timers", split_channel_name))
        .striped(true)
        .show(ui, |ui| {
            table_header(
                ui,
                &[
                    "Timer",
                    "Preload",
                    "Counter",
                    "Load bit",
                    "Running",
                    "Flag enable",
                    "Overflow",
                ],
            );
            for (name, timer, bits) in [("A", timer_a, control), ("B", timer_b, control >> 1)] {
                ui.label(name);
                ui.monospace(format!("${:03X}", timer.preload));
                ui.monospace(format!("${:03X}", timer.counter));
                ui.monospace(on_off(bits & 1 != 0));
                ui.monospace(on_off(timer.running));
                ui.monospace(on_off(bits & 4 != 0));
                ui.monospace(if timer.overflow { "Set" } else { "Clear" });
                ui.end_row();
            }
        });
}

fn psg(ui: &mut Ui, psg: &MdPsgDebug) {
    ui.label(text::title("PSG"));
    ui.monospace(format!(
        "Latched register {} · {}",
        psg.latched_register,
        psg_latch(psg.latched_register),
    ));
    Grid::new("PSG tone").striped(true).show(ui, |ui| {
        table_header(
            ui,
            &[
                "Channel",
                "Period",
                "Counter",
                "Attenuation",
                "Polarity",
                "Gate",
            ],
        );
        for (index, tone) in psg.tones.iter().enumerate() {
            ui.label(format!("Tone {index}"));
            ui.monospace(format!("${:03X}", tone.period));
            ui.monospace(tone.counter.to_string());
            ui.monospace(format!("{}/15", tone.attenuation));
            ui.monospace(bit(tone.polarity).to_string());
            ui.monospace(on_off(tone.gated));
            ui.end_row();
        }
    });
    let noise = psg.noise;
    let mode = if noise.control & 4 != 0 {
        "White"
    } else {
        "Periodic"
    };
    ui.label(text::label("Noise"));
    ui.monospace(format!(
        "R6 ${:02X} · {mode} · {} · Fixed counter {} · LFSR ${:04X}",
        noise.control,
        noise_rate(noise.control),
        noise.counter,
        noise.lfsr,
    ));
    ui.monospace(format!(
        "Attenuation {}/15 · Clock {} · Output {} · Gate {}",
        noise.attenuation,
        bit(noise.clock),
        bit(noise.output),
        on_off(noise.gated),
    ));
    ui.weak("PSG attenuation 0 is loudest, 15 is silent.");
}

fn noise_rate(control: u8) -> &'static str {
    match control & 3 {
        0 => "Fixed /512",
        1 => "Fixed /1024",
        2 => "Fixed /2048",
        _ => "Clocked by Tone 2",
    }
}

fn psg_latch(register: u8) -> &'static str {
    match register {
        0 => "Tone 0 period",
        1 => "Tone 0 attenuation",
        2 => "Tone 1 period",
        3 => "Tone 1 attenuation",
        4 => "Tone 2 period",
        5 => "Tone 2 attenuation",
        6 => "Noise control",
        7 => "Noise attenuation",
        _ => "Unknown register",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn history_virtualizes_rows_and_expires_selection_on_epoch_change() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut history = RecordList {
            scope: Some((0, 0)),
            selected: Some(999),
            ..RecordList::default()
        };
        let painted = Cell::new(0);
        let detail = Cell::new(None);
        let mut draw = |epoch| {
            painted.set(0);
            detail.set(None);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 600.),
                    )),
                    ..egui::RawInput::default()
                },
                |ui| {
                    history.show(
                        ui,
                        "Test history",
                        (epoch, 0),
                        (0..1_000).map(|key| (key, key)),
                        |key| {
                            painted.set(painted.get() + 1);
                            key.to_string()
                        },
                        |_, key| detail.set(Some(*key)),
                    );
                },
            );
            output.textures_delta.clear();
        };
        draw(0);
        assert!((1..40).contains(&painted.get()));
        assert_eq!(detail.get(), Some(999));
        draw(1);
        assert_eq!(detail.get(), None);
        assert_eq!(history.selected, None);
    }

    #[test]
    fn irq_metrics_keep_unobserved_assertions_out_of_mask_and_latency() {
        let record = IrqLatencyRecord {
            seq: 0,
            source: IrqSource::M68kHint,
            level: 4,
            asserted_at: Time::md(10),
            ended_at: Some(Time::md(17)),
            latency_ticks: Some(7),
            acknowledged: true,
            masked: true,
        };
        let missed = IrqLatencyRecord {
            seq: 1,
            ended_at: Some(Time::md(25)),
            latency_ticks: Some(15),
            acknowledged: false,
            masked: false,
            ..record
        };
        let unknown = IrqLatencyRecord {
            seq: 2,
            asserted_at: Time::md(17),
            latency_ticks: None,
            ..record
        };
        let records = [record, missed, unknown];
        let metrics = irq_metrics(records.iter());
        assert_eq!((metrics.acked, metrics.missed, metrics.masked), (2, 1, 1));
        assert_eq!(metrics.no_assertion, 1);
        assert_eq!(metrics.peak, Some(7));
        assert!(irq_summary(&unknown).contains("Assertion unobserved"));
        assert!(!irq_summary(&unknown).contains("Masked"));
    }

    #[test]
    fn sprite_filters_distinguish_budget_shortfalls_from_normal_visits() {
        let scan = RasterEvent::SpriteScan {
            target: 0,
            index: 4,
            link: 1,
            y: 0,
            size: 0,
            row: 0,
            decision: SpriteScanDecision::OutsideLine,
        };
        assert_eq!(sprite_target(scan), Some(0));
        assert!(RasterFilter::Sprites.matches(scan));
        assert!(!RasterFilter::SpriteIssues.matches(scan));
        assert!(
            RasterFilter::SpriteIssues.matches(RasterEvent::SpriteFetchStart {
                target: 0,
                selected: 5,
                attributes: 3,
            })
        );
        assert!(
            RasterFilter::SpriteIssues.matches(RasterEvent::SpriteFetchEnd {
                target: 0,
                attributes: 3,
                completed: 2,
                partial_tiles: 1,
            })
        );
        assert!(
            !RasterFilter::SpriteIssues.matches(RasterEvent::SpriteFetchEnd {
                target: 0,
                attributes: 3,
                completed: 3,
                partial_tiles: 0,
            })
        );
    }

    #[test]
    fn blank_raster_filter_includes_every_line_and_zero_is_a_valid_target() {
        assert_eq!(parse_line(" ").unwrap(), None);
        assert_eq!(parse_line(" 0 ").unwrap(), Some(0));
        assert!(parse_line("-1").is_err());
    }
}
