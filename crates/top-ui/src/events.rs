// SPDX-License-Identifier: MPL-2.0
//! MD journal viewer. Positions are elapsed master ticks from observed line anchors.
use egui::{Color32, Pos2, Rect, RichText, Ui};
use std::sync::Arc;
use top_host_api::{
    Probe, Rule, RuleAction, RuleOptions, RuleSelector, RuleTrigger, SourceId,
    observe::{
        Anchor, ByteTag, Detail, EventId, KIND_HANDLER_ENTRY, KIND_IRQ_ACCEPT, KIND_IRQ_ACK,
        KIND_IRQ_LINE, KIND_IRQ_PENDING, KIND_LINE_START, KIND_PBC_VDP_SLOT, KIND_PSG_PORT,
        KIND_VBLANK_START, KIND_VDP_CONTROL, KIND_VDP_DATA, KIND_YM_PORT, KIND_Z80_BUS_GRANT,
        KIND_Z80_BUS_REQUEST, ObservationFact, ObservationPacket, ObservationRecord, PacketHeader,
        SOURCE_HOST, SOURCE_IO_HL, SOURCE_M68000, SOURCE_PSG, SOURCE_VDP, SOURCE_YM2612,
        SOURCE_Z80, SOURCE_Z80_OWNERSHIP,
    },
};
use top_probe::{
    expression::{Context as Eval, EventOperands, Expression, Selector},
    symbols::Symbols,
};

const PAGE: usize = 32;
const CATEGORIES: [(&str, Color32); 7] = [
    ("VDP data", Color32::from_rgb(89, 205, 244)),
    ("VDP control", Color32::from_rgb(178, 149, 255)),
    ("YM", Color32::from_rgb(244, 171, 90)),
    ("PSG", Color32::from_rgb(232, 120, 166)),
    ("IRQ", Color32::from_rgb(255, 110, 93)),
    ("Raster", Color32::from_rgb(125, 193, 149)),
    ("Z80 bus", Color32::from_rgb(223, 208, 98)),
];

pub(super) fn source_name(source: SourceId) -> &'static str {
    match u16::try_from(source.0).ok() {
        Some(SOURCE_M68000) => "68000",
        Some(SOURCE_Z80) => "Z80",
        Some(SOURCE_VDP) => "VDP",
        Some(SOURCE_IO_HL) => "I/O HL",
        Some(SOURCE_Z80_OWNERSHIP) => "Z80 bus",
        Some(SOURCE_YM2612) => "YM2612",
        Some(SOURCE_PSG) => "PSG",
        Some(SOURCE_HOST) => "Host",
        _ if source == top_host_api::ANY_EVENT_SOURCE => "Any source",
        _ => "Unknown source",
    }
}

fn category(kind: u16) -> usize {
    match kind {
        KIND_VDP_DATA | KIND_PBC_VDP_SLOT => 0,
        KIND_VDP_CONTROL => 1,
        KIND_YM_PORT => 2,
        KIND_PSG_PORT => 3,
        KIND_LINE_START | KIND_VBLANK_START => 5,
        KIND_Z80_BUS_REQUEST | KIND_Z80_BUS_GRANT => 6,
        _ => 4,
    }
}

pub(super) fn kind_name(kind: u16) -> &'static str {
    match kind {
        KIND_VDP_DATA => "VDP data write",
        KIND_VDP_CONTROL => "VDP control write",
        KIND_PBC_VDP_SLOT => "PBC VDP slot",
        KIND_YM_PORT => "YM port write",
        KIND_PSG_PORT => "PSG port write",
        KIND_IRQ_PENDING => "IRQ pending",
        KIND_IRQ_LINE => "IRQ line",
        KIND_IRQ_ACK => "IRQ acknowledge",
        KIND_IRQ_ACCEPT => "IRQ acceptance",
        KIND_HANDLER_ENTRY => "Handler entry",
        KIND_LINE_START => "Line start",
        KIND_VBLANK_START => "VBlank start",
        KIND_Z80_BUS_REQUEST => "Z80 bus request",
        KIND_Z80_BUS_GRANT => "Z80 bus grant",
        _ => "Unknown event",
    }
}

fn value(event: &ObservationRecord) -> Option<u16> {
    match event.context.detail {
        Detail::Data { word, .. } | Detail::Control { word, .. } => Some(word),
        Detail::Ym { byte, .. } | Detail::Psg { byte, .. } => Some(byte.into()),
        _ => None,
    }
}

fn target(event: &ObservationRecord) -> String {
    match event.context.detail {
        Detail::Data {
            command,
            destination,
            word,
        } => format!("{destination:?} ${:05X} ← ${word:04X}", command.address),
        Detail::Control { word, result, .. } => format!("{result:?} · ${word:04X}"),
        Detail::PbcSlot {
            line,
            dot,
            slot,
            transfer,
        } => match transfer {
            Some(transfer) => format!("V {line} · dot {dot} · slot {slot} · {transfer:?}"),
            None => format!("V {line} · dot {dot} · slot {slot}"),
        },
        Detail::Ym { port, byte } => format!("Port {port} ← ${byte:02X}"),
        Detail::Psg { latch, byte } => format!("Latch {latch} ← ${byte:02X}"),
        Detail::Raster { after, .. } => format!("V {}  H ${:03X}", after.v, after.h),
        Detail::Interrupt { from, to, .. } => format!("{from} → {to}"),
        Detail::Ipl { before, after, .. } => format!("IPL {} → {}", before.ipl, after.ipl),
        Detail::Acknowledge { level, .. } => format!("Level {level}"),
        Detail::Handler { pc, .. } => format!("PC ${pc:X}"),
        Detail::Ownership { asserted, .. } => if asserted { "Asserted" } else { "Released" }.into(),
        Detail::Accepted | Detail::Unavailable => event
            .receiver
            .map_or("—", |s| source_name(SourceId(s.into())))
            .into(),
    }
}

fn position(event: &ObservationRecord) -> Option<(u64, u64)> {
    let a = event.context.anchor?;
    Some((a.sequence, event.at.edge.checked_sub(a.at.edge)?))
}

fn coordinates(event: &ObservationRecord) -> String {
    event.context.anchor.zip(position(event)).map_or_else(
        || format!("Tick {} · line unavailable", event.at.edge),
        |(a, (_, offset))| format!("Line {} +{offset} · tick {}", a.position.v, event.at.edge),
    )
}

fn description(ui: &mut Ui, event: &ObservationRecord) {
    ui.strong(kind_name(event.kind));
    ui.label(coordinates(event));
    ui.monospace(target(event));
    let source = source_name(SourceId(event.source.into()));
    let receiver = event
        .receiver
        .map_or("—", |s| source_name(SourceId(s.into())));
    ui.small(format!(
        "{source} → {receiver} · {:?} · {}",
        event.phase, event.claim
    ));
}

fn evaluate(
    expr: &Expression,
    e: &ObservationRecord,
) -> Result<bool, top_probe::expression::Diagnostic<top_probe::expression::Unavailable>> {
    let fact = ObservationFact {
        claim: e.claim,
        kind: e.kind,
        phase: e.phase,
        source: e.source,
        initiator: e.initiator,
        receiver: e.receiver,
        at: e.at,
        stage: e.key.stage,
        application_order: e.key.application_order,
        slot: e.key.slot,
        subevent: e.key.subevent,
        instruction: e.instruction,
        context: e.context,
        peek: e.peek,
    };
    expr.evaluate(&Eval::Event {
        fact: &fact,
        field: Some(e.field_id),
        operands: EventOperands::default(),
    })
    .map(|n| n != 0)
}

fn rule(event: &ObservationRecord, action: RuleAction) -> Rule {
    let condition = value(event)
        .map(|v| format!("value == ${v:X}"))
        .or_else(|| {
            event
                .context
                .anchor
                .map(|a| format!("line == {}", a.position.v))
        });
    Rule {
        source: SourceId(event.source.into()),
        selector: RuleSelector::Conditional {
            trigger: RuleTrigger::Event {
                kind: event.kind,
                claim: Some(event.claim),
            },
            options: RuleOptions {
                condition,
                action,
                ..Default::default()
            },
        },
    }
}

struct Map {
    first: u64,
    last: u64,
    ticks: u64,
}
impl Map {
    fn new(rows: &[ObservationRecord]) -> Option<Self> {
        let mut points = rows.iter().filter_map(position);
        let (first, tick) = points.next()?;
        let mut map = Self {
            first,
            last: first,
            ticks: tick.max(1),
        };
        for (line, tick) in points {
            map.first = map.first.min(line);
            map.last = map.last.max(line);
            map.ticks = map.ticks.max(tick);
        }
        // Measured anchor intervals keep a field of line-starts at x=0 on the tick axis.
        let mut previous: Option<Anchor> = None;
        for anchor in rows.iter().filter_map(|r| r.context.anchor) {
            if let Some(old) = previous
                && anchor.sequence.checked_sub(old.sequence) == Some(1)
            {
                map.ticks = map.ticks.max(anchor.at.edge.saturating_sub(old.at.edge));
            }
            previous = Some(anchor);
        }
        Some(map)
    }
    #[allow(clippy::cast_precision_loss)]
    fn point(&self, rect: Rect, row: &ObservationRecord) -> Option<Pos2> {
        let (line, tick) = position(row)?;
        Some(egui::pos2(
            rect.left() + rect.width() * (tick as f32 / self.ticks as f32),
            rect.top()
                + rect.height() * ((line - self.first) as f32 + 0.5)
                    / ((self.last - self.first) as f32 + 1.),
        ))
    }
    fn hit(
        &self,
        rect: Rect,
        pointer: Pos2,
        rows: &[ObservationRecord],
        matches: &[usize],
    ) -> Option<usize> {
        matches
            .iter()
            .filter_map(|&i| {
                let d = self.point(rect, &rows[i])?.distance_sq(pointer);
                (d <= 25.).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

#[derive(Default)]
pub struct Viewer {
    pub open: bool,
    pub rule_result: Option<String>,
    pub symbols: Option<Arc<Symbols>>,
    hidden: [bool; 7],
    filter: String,
    page: usize,
    field: Option<u64>,
    selected: Option<(EventId, ObservationRecord)>,
    instruction_line: Option<String>,
    action: RuleAction,
    condition: String,
    revision: u64,
    skipped: u64,
    focus: crate::ListFocus<(u64, u64, u16)>,
    generation: Option<(u64, u64, u64)>,
}

impl Viewer {
    pub fn show(
        &mut self,
        root: &mut Ui,
        packet: Option<&ObservationPacket>,
        unavailable: Option<&str>,
    ) -> Option<Rule> {
        if !self.open {
            return None;
        }
        let mut open = true;
        let mut added = None;
        egui::Window::new("Event viewer")
            .open(&mut open)
            .default_pos([54., 66.])
            .default_size([670., 640.])
            .vscroll(true)
            .fade_in(false)
            .fade_out(false)
            .show(root.ctx(), |ui| {
                if let Some(reason) = unavailable {
                    ui.label(reason);
                    return;
                }
                let Some(p) = packet else {
                    ui.label("Waiting for a retained field.");
                    return;
                };
                added = self.contents(ui, p);
            });
        self.open = open;
        added
    }

    fn contents(&mut self, ui: &mut Ui, p: &ObservationPacket) -> Option<Rule> {
        let h = &p.header;
        let identity = (h.session, h.epoch, h.generation);
        if self.generation.replace(identity) != Some(identity) {
            self.field = None;
            self.page = 0;
            self.focus = crate::ListFocus::default();
            self.revision = 0;
            self.skipped = 0;
        }
        if self.revision != h.revision {
            self.skipped = p.skipped_revisions(self.revision);
            self.revision = h.revision;
        }
        let rows = self.field_rows(ui, p);
        ui.horizontal_wrapped(|ui| {
            for (i, (name, color)) in CATEGORIES.iter().enumerate() {
                let mut shown = !self.hidden[i];
                if ui
                    .checkbox(&mut shown, RichText::new(*name).color(*color))
                    .changed()
                {
                    self.hidden[i] = !shown;
                    self.page = 0;
                }
            }
        });
        if self.field.is_some() && rows.is_empty() {
            ui.weak("Field outside retained coverage");
        }
        if let Some(i) = self.list(ui, p, rows) {
            self.select(p, &rows[i]);
        }
        self.detail(ui, h)
    }

    fn field_rows<'a>(&mut self, ui: &mut Ui, p: &'a ObservationPacket) -> &'a [ObservationRecord] {
        let h = &p.header;
        let mut fields = Vec::new();
        for r in &p.records {
            if fields.last() != Some(&r.field_id) {
                fields.push(r.field_id);
            }
        }
        let field = self.field.or_else(|| fields.last().copied());
        ui.horizontal_wrapped(|ui| {
            let cancel = egui::ComboBox::is_open(
                ui.ctx(),
                ui.make_persistent_id(egui::IdSalt::new("event-field")),
            ) && ui.input(|i| i.key_pressed(egui::Key::Escape));
            let mut picked = false;
            let response = egui::ComboBox::from_id_salt("event-field")
                .selected_text(self.field.map_or_else(
                    || field.map_or("Latest field".into(), |f| format!("Latest · field {f}")),
                    |f| format!("Field {f}"),
                ))
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(&mut self.field, None, "Latest field")
                        .changed()
                    {
                        self.page = 0;
                        picked = true;
                    }
                    for &f in fields.iter().rev() {
                        if ui
                            .selectable_value(&mut self.field, Some(f), format!("Field {f}"))
                            .changed()
                        {
                            self.page = 0;
                            picked = true;
                        }
                    }
                })
                .response;
            if picked || cancel {
                response.request_focus();
            }
            ui.label(format!(
                "Coverage [{}..{})",
                h.coverage_start.edge, h.coverage_end.edge
            ));
            if field == Some(0) {
                ui.strong("Partial first field");
            } else if h.partial && field == fields.last().copied() {
                ui.strong("Partial field at cut");
            }
            if self.skipped > 0 {
                ui.small(format!("{} updates skipped", self.skipped));
            }
        });
        if h.unknown_before || h.evicted {
            ui.colored_label(
                Color32::GOLD,
                format!(
                    "{} · coverage starts at tick {}",
                    if h.evicted {
                        "Older fields evicted"
                    } else {
                        "Earlier activity unknown"
                    },
                    h.coverage_start.edge
                ),
            );
        }
        if h.gap.dropped > 0 || h.gap.inexact {
            ui.colored_label(
                Color32::GOLD,
                format!(
                    "Loss gap · ticks {}–{} · {}{} dropped{}",
                    h.gap.first_tick.map_or("?".into(), |t| t.to_string()),
                    h.gap.last_tick.map_or("?".into(), |t| t.to_string()),
                    if h.gap.inexact { "at least " } else { "" },
                    h.gap.dropped,
                    if h.gap.inexact { " · inexact" } else { "" }
                ),
            );
        }
        let field = self.field.or_else(|| fields.last().copied());
        field.map_or(&[][..], |f| {
            let start = p.records.partition_point(|r| r.field_id < f);
            let end = p.records.partition_point(|r| r.field_id <= f);
            &p.records[start..end]
        })
    }

    fn detail(&mut self, ui: &mut Ui, h: &PacketHeader) -> Option<Rule> {
        let (id, sel) = self.selected.as_ref()?;
        ui.separator();
        description(ui, sel);
        if (id.session, id.epoch) != (h.session, h.epoch) {
            ui.colored_label(
                Color32::GOLD,
                "Historical selection · stale capture generation",
            );
        } else if sel.at.edge < h.coverage_start.edge {
            ui.weak("Historical selection · field evicted");
        }
        if let Some(start) = sel.context.start {
            if let Some(line) = &self.instruction_line {
                ui.monospace(line);
            }
            if sel.instruction.tag != ByteTag::Complete {
                ui.weak(format!("Captured bytes: {:?}", sel.instruction.tag));
            }
            if sel.source == SOURCE_Z80 {
                ui.small(format!(
                    "Instruction bank {} · route bank {}",
                    bank(start.bank),
                    bank(sel.context.beat.and_then(|b| b.bank))
                ));
            }
        } else {
            ui.weak("Issuing instruction unavailable");
        }
        let mut add = None;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.action, RuleAction::Stop, "Stop");
            ui.selectable_value(&mut self.action, RuleAction::Mark, "Mark");
            let label = ui.label("Condition");
            ui.add(egui::TextEdit::singleline(&mut self.condition).desired_width(170.))
                .labelled_by(label.id);
            if ui.button("Create rule").clicked() {
                let mut new = rule(sel, self.action);
                if let RuleSelector::Conditional { options, .. } = &mut new.selector {
                    options.condition =
                        (!self.condition.trim().is_empty()).then(|| self.condition.trim().into());
                }
                add = Some(new);
            }
        });
        if let Some(result) = &self.rule_result {
            ui.small(result);
        }
        add
    }

    fn select(&mut self, p: &ObservationPacket, r: &ObservationRecord) {
        if let RuleSelector::Conditional { options, .. } = rule(r, self.action).selector {
            self.condition = options.condition.unwrap_or_default();
        }
        self.rule_result = None;
        let id = r.event_id(p.header.session, p.header.epoch);
        if self.selected.as_ref().is_none_or(|(old, _)| *old != id) {
            self.instruction_line = r.context.start.map(|start| {
                let listing = crate::debugger::View::from_event(r);
                let row = listing
                    .listing(SourceId(r.source.into()), start.pc, 1)
                    .ok()
                    .and_then(|v| v.into_iter().next());
                let bytes = r
                    .instruction
                    .view()
                    .iter()
                    .map(|b| format!("{b:02X}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!(
                    "${:X}  {bytes}  {}",
                    start.pc,
                    row.map_or("Instruction unavailable".into(), |r| r.text)
                )
            });
        }
        self.selected = Some((id, r.clone()));
    }

    fn map(
        &self,
        ui: &mut Ui,
        map: &Map,
        rows: &[ObservationRecord],
        matches: &[usize],
    ) -> Option<usize> {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 166.), egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Field map"));
        let painter = ui.painter();
        painter.rect_filled(rect, 4., Color32::from_rgb(21, 27, 34));
        let plot = Rect::from_min_max(
            rect.min + egui::vec2(46., 9.),
            rect.max - egui::vec2(22., 22.),
        );
        let ink = Color32::from_gray(174);
        let font = egui::FontId::monospace(10.);
        for (fraction, label) in [(0., 0), (0.5, map.ticks / 2), (1., map.ticks)] {
            let at = egui::pos2(egui::lerp(plot.x_range(), fraction), plot.bottom() + 4.);
            painter.text(
                at,
                egui::Align2::CENTER_TOP,
                label.to_string(),
                font.clone(),
                ink,
            );
        }
        for r in [
            rows.iter().find(|r| position(r).is_some()),
            rows.iter().rev().find(|r| position(r).is_some()),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(point) = map.point(plot, r)
                && let Some(anchor) = r.context.anchor
            {
                painter.text(
                    egui::pos2(plot.left() - 6., point.y),
                    egui::Align2::RIGHT_CENTER,
                    anchor.position.v.to_string(),
                    font.clone(),
                    ink,
                );
            }
        }
        for fraction in [0.25, 0.5, 0.75] {
            let x = egui::lerp(plot.x_range(), fraction);
            painter.vline(x, plot.y_range(), (1., Color32::from_gray(52)));
        }
        let mut selected_point = None;
        for &i in matches {
            let r = &rows[i];
            if let Some(pt) = map.point(plot, r) {
                painter.circle_filled(pt, 1.8, CATEGORIES[category(r.kind)].1);
                if self.selected.as_ref().is_some_and(|(id, _)| {
                    self.generation
                        .is_some_and(|(session, epoch, _)| *id == r.event_id(session, epoch))
                }) {
                    selected_point = Some(pt);
                }
            }
        }
        if let Some(pt) = selected_point {
            painter.circle_stroke(pt, 5.5, (2., ui.visuals().strong_text_color()));
        }
        let hit = response
            .hover_pos()
            .and_then(|pt| map.hit(plot, pt, rows, matches));
        let clicked = response.clicked();
        if let Some(i) = hit {
            response.on_hover_ui(|ui| description(ui, &rows[i]));
        }
        let fast = rows.iter().any(|r| {
            r.context
                .anchor
                .is_some_and(|a| a.position.mode[2] & 0x81 == 0x80)
        });
        ui.small(format!(
            "Line ↓   ·   Master ticks →   ·   Anchors {}–{}{}",
            map.first,
            map.last,
            if fast {
                "   ·   Fast H32 unprojected"
            } else {
                ""
            }
        ));
        hit.filter(|_| clicked)
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        p: &ObservationPacket,
        rows: &[ObservationRecord],
    ) -> Option<usize> {
        ui.horizontal(|ui| {
            let label = ui.label("Filter");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text("line == 112 && value == $8F02")
                        .desired_width(340.),
                )
                .labelled_by(label.id)
                .changed()
            {
                self.page = 0;
            }
        });
        let expr = if self.filter.trim().is_empty() {
            None
        } else {
            match Expression::compile_for(&self.filter, Selector::Any, self.symbols.as_deref()) {
                Ok(x) => Some(x),
                Err(e) => {
                    ui.colored_label(
                        Color32::GOLD,
                        format!("{:?} at byte {}", e.reason, e.offset),
                    );
                    return None;
                }
            }
        };
        let mut unavailable = 0;
        let mut diagnostic = None;
        let matches: Vec<_> = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| !self.hidden[category(r.kind)])
            .filter_map(
                |(i, r)| match expr.as_ref().map_or(Ok(true), |x| evaluate(x, r)) {
                    Ok(true) => Some(i),
                    Ok(false) => None,
                    Err(e) => {
                        unavailable += 1;
                        diagnostic.get_or_insert(e);
                        None
                    }
                },
            )
            .collect();
        if let Some(map) = Map::new(rows) {
            if let Some(i) = self.map(ui, &map, rows, &matches) {
                let r = &rows[i];
                self.select(p, r);
                self.page = matches.binary_search(&i).expect("hit a visible event") / PAGE;
                self.focus
                    .request((r.at.edge, r.event_id(0, 0).occurrence, r.source));
            }
        } else {
            ui.weak("No retained line anchors for this field.");
        }
        ui.separator();
        let pages = matches.len().div_ceil(PAGE).max(1);
        self.page = self.page.min(pages - 1);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.page > 0, egui::Button::new("Previous"))
                .clicked()
            {
                self.page -= 1;
            }
            ui.label(format!("{} / {pages}", self.page + 1));
            if ui
                .add_enabled(self.page + 1 < pages, egui::Button::new("Next"))
                .clicked()
            {
                self.page += 1;
            }
            ui.label(format!("{} events", matches.len()));
            if let Some(e) = diagnostic {
                ui.weak(format!(
                    "{unavailable} unavailable · {:?} at byte {}",
                    e.reason, e.offset
                ));
            }
        });
        let page = &matches[self.page * PAGE..matches.len().min((self.page + 1) * PAGE)];
        self.page_rows(ui, rows, page)
    }

    fn page_rows(
        &mut self,
        ui: &mut Ui,
        rows: &[ObservationRecord],
        page: &[usize],
    ) -> Option<usize> {
        let keys: Vec<_> = page
            .iter()
            .map(|&i| {
                let r = &rows[i];
                (r.at.edge, r.event_id(0, 0).occurrence, r.source)
            })
            .collect();
        let mut clicked = None;
        let height = ui.spacing().interact_size.y.max(
            ui.text_style_height(&egui::TextStyle::Button) + 2. * ui.spacing().button_padding.y,
        );
        self.focus.show_rows(
            ui,
            egui::ScrollArea::vertical()
                .id_salt("event-list")
                .max_height(122.),
            &keys,
            height,
            true,
            |ui, _key, n, _| {
                let i = page[n];
                let r = &rows[i];
                let selected = self.selected.as_ref().is_some_and(|(id, _)| {
                    self.generation
                        .is_some_and(|(session, epoch, _)| *id == r.event_id(session, epoch))
                });
                let label = format!(
                    "{}   {}   {}   ·   {}",
                    coordinates(r),
                    kind_name(r.kind),
                    source_name(SourceId(r.source.into())),
                    target(r)
                );
                let response = ui.add(
                    egui::Button::selectable(selected, label)
                        .truncate()
                        .min_size(egui::vec2(ui.available_width(), height)),
                );
                if response.clicked() {
                    clicked = Some(i);
                }
                response
            },
        );
        clicked
    }
}

fn bank(value: Option<u16>) -> String {
    value.map_or("unavailable".into(), |v| format!("${v:03X}"))
}

#[cfg(test)]
mod tests;
