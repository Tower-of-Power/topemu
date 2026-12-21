// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color 456 × 154 event viewer and per-line PPU Mode-3
//! timeline panel (`#828`).
//!
//! Displays every I/O write, blocked VRAM/OAM access, `STAT` / `VBlank` source,
//! OAM DMA span, and CGB HDMA/GDMA block on the 456-dot × 154-line frame grid,
//! with register filtering, click-to-PC/source-line navigation, and a per-line
//! Mode 0–3 band breakdown explaining Mode-3 growth (`SCX`, window, sprites).

use std::collections::HashMap;
use std::fmt::Write as _;

use egui::{
    Color32, ComboBox, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextStyle,
    Ui, pos2, vec2,
};
use top_host_api::{
    GB_BASE_MODE3_DOTS, GB_FRAME_DOTS, GB_FRAME_LINES, GbEventCategory, GbEventFrame, GbEventKind,
    GbEventsView, GbFrameEvent, GbLineTimeline, Probe, SourceView, gb_io_register_address,
    gb_stat_source_names,
};

use super::super::hardware::RecordList;
use crate::design::{DARK, text};

/// Horizontal and vertical points per PPU dot / scanline on the 456 × 154 grid.
const CELL_X: f32 = 2.;
const CELL_Y: f32 = 3.;

/// Palette for the five event categories, indexed by [`GbEventCategory::index`].
const CATEGORY_COLORS: [Color32; 5] = [
    Color32::from_rgb(89, 205, 244),  // I/O write
    Color32::from_rgb(255, 110, 93),  // Blocked VRAM/OAM
    Color32::from_rgb(245, 184, 61),  // STAT / VBlank
    Color32::from_rgb(232, 120, 166), // OAM DMA
    Color32::from_rgb(125, 193, 149), // HDMA / GDMA
];

/// Background band fills for PPU modes 0–3 and Mode-3 growth.
const MODE0_FILL: Color32 = DARK.sunken;
const MODE1_FILL: Color32 = Color32::from_rgb(28, 22, 42);
const MODE2_FILL: Color32 = Color32::from_rgb(27, 45, 72);
const MODE3_BASE_FILL: Color32 = Color32::from_rgb(22, 54, 48);
const MODE3_SCX_FILL: Color32 = Color32::from_rgb(196, 145, 52);
const MODE3_WIN_FILL: Color32 = Color32::from_rgb(168, 92, 184);
const MODE3_SPR_FILL: Color32 = Color32::from_rgb(209, 98, 72);
const MODE3_GROWTH_GRID_FILL: Color32 = Color32::from_rgb(84, 54, 24);

/// Source and symbol context captured on the core thread for the selected event PC.
pub(in crate::debugger) struct SelectedSource {
    pub bank: u16,
    pub pc: u16,
    pub symbol: Option<(String, u32)>,
    pub instruction: Option<String>,
    pub source_line: Option<(String, u32, Option<String>)>,
}

/// Capture symbol, disassembly, and source-line context for `(bank, pc)` from `probe`.
#[must_use]
pub(super) fn capture_selected(probe: &dyn Probe, bank: u16, pc: u16) -> Option<SelectedSource> {
    let cpu = probe.cpus().first()?;
    let pc32 = u32::from(pc);
    let symbol = probe.symbol_at(cpu.source, pc32, Some(bank));
    let instruction = probe
        .listing(cpu.source, pc32, 1)
        .ok()
        .and_then(|rows| rows.into_iter().next())
        .map(|row| row.text);
    let source_line = match probe.source_view(cpu.source, Some(pc32), false) {
        Some(SourceView::Excerpt {
            file,
            current_line,
            lines,
            ..
        }) => {
            let line_text = lines
                .into_iter()
                .find(|row| row.line == current_line)
                .map(|row| row.text);
            Some((file, current_line, line_text))
        }
        _ => None,
    };
    Some(SelectedSource {
        bank,
        pc,
        symbol,
        instruction,
        source_line,
    })
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum ViewMode {
    #[default]
    Grid,
    List,
    Timeline,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum FramePick {
    #[default]
    Latest,
    Finished(u64),
    Open,
}

struct Filter {
    enabled: [bool; 5],
    register: String,
    only_mode3_growth: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            enabled: [true; 5],
            register: String::new(),
            only_mode3_growth: false,
        }
    }
}

impl Filter {
    fn matches(&self, event: &GbFrameEvent, needle: &RegisterNeedle) -> bool {
        self.enabled[event.kind.category().index()] && needle.matches(event)
    }
}

/// Parsed register/address filter expression.
#[derive(Debug, Eq, PartialEq)]
enum RegisterNeedle {
    Any,
    Address(u16),
    Text(String),
}

impl RegisterNeedle {
    fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Self::Any;
        }
        if let Some(addr) = gb_io_register_address(trimmed) {
            return Self::Address(addr);
        }
        let hex = trimmed
            .strip_prefix('$')
            .or_else(|| trimmed.strip_prefix("0x"))
            .or_else(|| trimmed.strip_prefix("0X"));
        if let Some(digits) = hex
            && let Ok(parsed) = u16::from_str_radix(digits, 16)
        {
            let address = if digits.len() <= 2 {
                0xff00 | (parsed & 0x00ff)
            } else {
                parsed
            };
            return Self::Address(address);
        }
        Self::Text(trimmed.to_ascii_uppercase())
    }

    fn matches(&self, event: &GbFrameEvent) -> bool {
        match self {
            Self::Any => true,
            Self::Address(wanted) => {
                event.register_address() == Some(*wanted)
                    || matches!(
                        event.kind,
                        GbEventKind::BlockedAccess { address, .. } if address == *wanted
                    )
            }
            Self::Text(needle) => {
                if event
                    .register()
                    .is_some_and(|name| name.contains(needle.as_str()))
                {
                    return true;
                }
                match event.kind {
                    GbEventKind::BlockedAccess { target, .. } => {
                        target.label().contains(needle.as_str())
                    }
                    GbEventKind::OamDma { .. } => "OAM DMA".contains(needle.as_str()),
                    GbEventKind::HdmaBlock { .. } => "HDMA".contains(needle.as_str()),
                    GbEventKind::Gdma { .. } => "GDMA".contains(needle.as_str()),
                    GbEventKind::StatSource { .. } => {
                        "STAT".contains(needle.as_str()) || "VBLANK".contains(needle.as_str())
                    }
                    GbEventKind::IoWrite { address, .. } => {
                        format!("{address:04X}").contains(needle.as_str())
                    }
                }
            }
        }
    }
}

/// Interactive Game Boy / Game Boy Color event viewer panel state.
#[derive(Default)]
pub(super) struct GbEvents {
    mode: ViewMode,
    pick: FramePick,
    filter: Filter,
    list: RecordList,
    /// Selected event on the grid, by `(epoch, seq)`.
    grid_selected: Option<(u64, u64)>,
    /// Selected event's `(bank, pc)` for core-thread source/symbol lookup.
    selected_pc: Option<(u16, u16)>,
    /// Program counter requested for CPU listing jump.
    jump: Option<u32>,
}

impl GbEvents {
    #[must_use]
    pub(super) const fn selected_pc(&self) -> Option<(u16, u16)> {
        self.selected_pc
    }

    pub(super) fn take_jump(&mut self) -> Option<u32> {
        self.jump.take()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        view: &GbEventsView,
        selected_source: Option<&SelectedSource>,
    ) {
        ui.weak(format!(
            "Epoch {} · Cut {} · 456 dots × 154 lines",
            view.epoch, view.cut.edge
        ));
        if view.gaps != 0 || view.evicted_frames != 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{} capture gap(s) · {} older frame(s) evicted",
                    view.gaps, view.evicted_frames
                ),
            );
        }
        let Some(index) = self.choose_frame(ui, view) else {
            ui.label("Run or step the Game Boy to collect frame events and PPU timings.");
            return;
        };
        let frame = &view.frames[index];
        let max_m3 = frame.max_mode3_dots();
        let max_growth = max_m3.saturating_sub(GB_BASE_MODE3_DOTS);
        let mut summary = format!(
            "{} lines · {} events · max Mode 3: {} dots (+{})",
            frame.lines.len(),
            frame.events.len(),
            max_m3,
            max_growth
        );
        if !frame.complete {
            summary.push_str(" · partial frame");
        }
        ui.label(summary);
        if frame.lost != 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{} event(s) lost to the per-frame limit", frame.lost),
            );
        }

        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.mode, ViewMode::Grid, "Frame grid (456 × 154)");
            ui.selectable_value(&mut self.mode, ViewMode::List, "Event list");
            ui.selectable_value(&mut self.mode, ViewMode::Timeline, "Mode 3 timeline");
        });

        if self.mode == ViewMode::Timeline {
            self.timeline(ui, frame);
            return;
        }

        self.filters(ui);
        let needle = RegisterNeedle::parse(&self.filter.register);
        let filtered: Vec<&GbFrameEvent> = frame
            .events
            .iter()
            .filter(|ev| self.filter.matches(ev, &needle))
            .collect();
        ui.weak(format!(
            "{} of {} events shown",
            filtered.len(),
            frame.events.len()
        ));

        match self.mode {
            ViewMode::Grid => self.grid(ui, view.epoch, frame, &filtered, selected_source),
            ViewMode::List => self.event_list(ui, view.epoch, frame, &filtered, selected_source),
            ViewMode::Timeline => {}
        }
    }

    fn choose_frame(&mut self, ui: &mut Ui, view: &GbEventsView) -> Option<usize> {
        let finished = view
            .frames
            .iter()
            .rposition(|frame| frame.frame_index.is_some());
        let open = view
            .frames
            .iter()
            .rposition(|frame| frame.frame_index.is_none());
        let newest = view.frames.len().checked_sub(1)?;
        let index = match self.pick {
            FramePick::Latest => finished.unwrap_or(newest),
            FramePick::Finished(wanted) => view
                .frames
                .iter()
                .position(|frame| frame.frame_index == Some(wanted))
                .unwrap_or_else(|| finished.unwrap_or(newest)),
            FramePick::Open => open.unwrap_or_else(|| finished.unwrap_or(newest)),
        };
        ComboBox::new("gb event frame", "Frame")
            .selected_text(frame_label(&view.frames[index]))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.pick, FramePick::Latest, "Latest finished frame");
                for frame in &view.frames {
                    let pick = frame
                        .frame_index
                        .map_or(FramePick::Open, FramePick::Finished);
                    ui.selectable_value(&mut self.pick, pick, frame_label(frame));
                }
            });
        Some(index)
    }

    fn filters(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for category in GbEventCategory::ALL {
                let idx = category.index();
                ui.checkbox(
                    &mut self.filter.enabled[idx],
                    RichText::new(category.label()).color(CATEGORY_COLORS[idx]),
                );
            }
            ui.add(
                TextEdit::singleline(&mut self.filter.register)
                    .hint_text("Filter register (SCX, $FF40, HDMA…)")
                    .desired_width(200.),
            );
        });
    }

    fn grid(
        &mut self,
        ui: &mut Ui,
        epoch: u64,
        frame: &GbEventFrame,
        events: &[&GbFrameEvent],
        selected_source: Option<&SelectedSource>,
    ) {
        let size = vec2(
            f32::from(GB_FRAME_DOTS) * CELL_X,
            f32::from(GB_FRAME_LINES) * CELL_Y,
        );
        let mut cells: HashMap<(u8, u16), Vec<&GbFrameEvent>> = HashMap::new();
        for &ev in events {
            cells.entry((ev.line, ev.dot)).or_default().push(ev);
        }

        ScrollArea::both()
            .id_salt("gb event grid")
            .max_height(380.)
            .show(ui, |ui| {
                let (response, painter) = ui.allocate_painter(size, Sense::click());
                let origin = response.rect.min;
                let selected = self
                    .grid_selected
                    .filter(|&(sel_epoch, _)| sel_epoch == epoch)
                    .and_then(|(_, seq)| events.iter().find(|ev| ev.seq == seq).copied());
                paint_grid(&painter, response.rect, frame, events, selected);

                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let under = |pos: egui::Pos2| -> Option<(u8, u16)> {
                    let rel = pos - origin;
                    if rel.x < 0. || rel.y < 0. {
                        return None;
                    }
                    let line = (rel.y / CELL_Y) as u16;
                    let dot = (rel.x / CELL_X) as u16;
                    (line < GB_FRAME_LINES && dot < GB_FRAME_DOTS)
                        .then(|| u8::try_from(line).ok().map(|l| (l, dot)))
                        .flatten()
                };

                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_label(format!(
                        "Game Boy 456 by 154 event grid, {} events over {} lines.",
                        events.len(),
                        frame.lines.len()
                    ));
                });

                if response.clicked()
                    && let Some((line, dot)) = response.interact_pointer_pos().and_then(under)
                    && let Some(hit) = hit_at(&cells, events, line, dot)
                {
                    self.grid_selected = Some((epoch, hit.seq));
                    self.selected_pc = Some((hit.bank, hit.pc));
                }

                if let Some((line, dot)) = response.hover_pos().and_then(under) {
                    response.on_hover_ui_at_pointer(|ui| {
                        hover_tooltip(ui, frame, &cells, events, line, dot);
                    });
                }
            });

        grid_legend(ui);
        let selected = self
            .grid_selected
            .filter(|&(sel_epoch, _)| sel_epoch == epoch)
            .and_then(|(_, seq)| events.iter().find(|ev| ev.seq == seq).copied());
        if let Some(ev) = selected {
            self.selected_pc = Some((ev.bank, ev.pc));
            event_detail(ui, ev, selected_source, &mut self.jump);
        } else {
            ui.weak(
                "Click a mark or DMA bar to inspect its register, issuing PC, and source line.",
            );
        }
    }

    fn event_list(
        &mut self,
        ui: &mut Ui,
        epoch: u64,
        frame: &GbEventFrame,
        events: &[&GbFrameEvent],
        selected_source: Option<&SelectedSource>,
    ) {
        let jump = &mut self.jump;
        let selected_pc = &mut self.selected_pc;
        self.list.show(
            ui,
            "gb frame events",
            (epoch, frame.start.edge),
            events.iter().map(|ev| (ev.seq, **ev)),
            event_summary,
            |ui, ev| {
                *selected_pc = Some((ev.bank, ev.pc));
                event_detail(ui, ev, selected_source, jump);
            },
        );
    }

    fn timeline(&mut self, ui: &mut Ui, frame: &GbEventFrame) {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut self.filter.only_mode3_growth,
                "Show only lines where Mode 3 grew (> 172 dots)",
            );
            for (label, color) in [
                ("Mode 2 (OAM)", MODE2_FILL),
                ("Mode 3 base (172)", MODE3_BASE_FILL),
                ("+SCX", MODE3_SCX_FILL),
                ("+Window", MODE3_WIN_FILL),
                ("+Sprites", MODE3_SPR_FILL),
                ("Mode 0 (HBlank)", DARK.raised),
                ("Mode 1 (VBlank)", MODE1_FILL),
            ] {
                ui.colored_label(color, format!("■ {label}"));
            }
        });

        let rows: Vec<&GbLineTimeline> = frame
            .lines
            .iter()
            .filter(|row| !self.filter.only_mode3_growth || row.mode3_growth() > 0)
            .collect();
        if rows.is_empty() {
            ui.label("No matching scanlines in this frame.");
            return;
        }
        let row_height =
            ui.text_style_height(&TextStyle::Monospace) + 2. * ui.spacing().button_padding.y;
        ScrollArea::vertical()
            .id_salt("gb mode3 timeline")
            .max_height(380.)
            .show_rows(ui, row_height, rows.len(), |ui, range| {
                for row in &rows[range] {
                    timeline_row(ui, row, row_height);
                }
            });
    }
}

fn frame_label(frame: &GbEventFrame) -> String {
    match frame.frame_index {
        Some(index) if frame.complete => format!("Frame {index}"),
        Some(index) => format!("Frame {index} (partial)"),
        None => "Current frame (open)".into(),
    }
}

fn hit_at<'a>(
    cells: &HashMap<(u8, u16), Vec<&'a GbFrameEvent>>,
    events: &[&'a GbFrameEvent],
    line: u8,
    dot: u16,
) -> Option<&'a GbFrameEvent> {
    if let Some(list) = cells.get(&(line, dot))
        && let Some(&first) = list.first()
    {
        return Some(first);
    }
    events
        .iter()
        .copied()
        .find(|ev| ev.kind.span_dots() > 1 && span_covers(ev, line, dot))
}

fn span_covers(ev: &GbFrameEvent, line: u8, dot: u16) -> bool {
    let start = u32::from(ev.line) * u32::from(GB_FRAME_DOTS) + u32::from(ev.dot);
    let end = start + u32::from(ev.kind.span_dots());
    let target = u32::from(line) * u32::from(GB_FRAME_DOTS) + u32::from(dot);
    target >= start && target < end
}

fn hover_tooltip(
    ui: &mut Ui,
    frame: &GbEventFrame,
    cells: &HashMap<(u8, u16), Vec<&GbFrameEvent>>,
    events: &[&GbFrameEvent],
    line: u8,
    dot: u16,
) {
    ui.strong(format!("Line {line} · Dot {dot}"));
    if let Some(row) = frame.line_timeline(line) {
        if row.is_vblank() {
            ui.monospace(format!("Mode 1 (VBlank) · {} dots", row.mode1_dots));
        } else {
            let p = row.penalties;
            ui.monospace(format!(
                "M2:{}  M3:{}(+{})  M0:{}  [SCX:+{} Win:+{} Spr:+{}]",
                row.mode2_dots,
                row.mode3_dots,
                row.mode3_growth(),
                row.mode0_dots,
                p.scx_dots,
                p.window_dots,
                p.sprite_dots,
            ));
        }
    }
    let mut shown = 0usize;
    if let Some(list) = cells.get(&(line, dot)) {
        for ev in list.iter().take(6) {
            ui.monospace(event_summary(ev));
            shown += 1;
        }
        if list.len() > 6 {
            ui.weak(format!("{} more at this dot", list.len() - 6));
        }
    }
    for &ev in events {
        if shown >= 8 {
            break;
        }
        if ev.kind.span_dots() > 1
            && span_covers(ev, line, dot)
            && (ev.line != line || ev.dot != dot)
        {
            ui.monospace(event_summary(ev));
            shown += 1;
        }
    }
}

fn grid_legend(ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        for category in GbEventCategory::ALL {
            ui.colored_label(
                CATEGORY_COLORS[category.index()],
                format!("■ {}", category.label()),
            );
        }
        ui.weak("Background: Mode 2 (blue) · Mode 3 base 172 (teal) · Mode 3 growth (amber) · Mode 0 (dark) · Mode 1 (violet).");
    });
}

fn event_summary(ev: &GbFrameEvent) -> String {
    let detail = match ev.kind {
        GbEventKind::IoWrite { address, value } => {
            let reg = ev.register().unwrap_or("IO");
            format!("{reg} (${address:04X}) <- ${value:02X}")
        }
        GbEventKind::BlockedAccess {
            target,
            address,
            write,
            value,
            reason,
            ppu_mode,
        } => format!(
            "BLOCKED {} {} ${address:04X} (${value:02X}) [{} M{ppu_mode}]",
            target.label(),
            if write { "W" } else { "R" },
            reason.label(),
        ),
        GbEventKind::StatSource {
            sources,
            irq_fired,
            blocked_by_wire,
            ly,
            lyc,
            ..
        } => {
            let names = gb_stat_source_names(sources).join("+");
            let state = if irq_fired {
                "IRQ"
            } else if blocked_by_wire {
                "BLOCKED"
            } else {
                "MATCH"
            };
            format!("STAT {state} [{names}] LY={ly} LYC={lyc}")
        }
        GbEventKind::OamDma {
            source_page,
            bytes,
            duration_dots,
            completed,
            restarted,
        } => format!(
            "OAM DMA ${source_page:02X}00 ({bytes}B, {duration_dots}d{}{})",
            if restarted { ", restart" } else { "" },
            if completed { "" } else { ", open" },
        ),
        GbEventKind::HdmaBlock {
            src,
            dst,
            vbk,
            bytes,
            duration_dots,
            completed,
        } => format!(
            "HDMA ${src:04X}->VBK{vbk}:${dst:04X} ({bytes}B, {duration_dots}d{})",
            if completed { "" } else { ", open" },
        ),
        GbEventKind::Gdma {
            src,
            dst,
            vbk,
            blocks,
            bytes,
            duration_dots,
            completed,
        } => format!(
            "GDMA ${src:04X}->VBK{vbk}:${dst:04X} ({blocks}blk/{bytes}B, {duration_dots}d{})",
            if completed { "" } else { ", open" },
        ),
    };
    format!(
        "L{:>3} D{:>3}  {:02X}:{:04X}  {detail}",
        ev.line, ev.dot, ev.bank, ev.pc
    )
}

fn event_detail(
    ui: &mut Ui,
    ev: &GbFrameEvent,
    selected_source: Option<&SelectedSource>,
    jump: &mut Option<u32>,
) {
    ui.separator();
    ui.label(text::label(format!(
        "{} · Line {} · Dot {} · Tick {}{}",
        ev.kind.category().label(),
        ev.line,
        ev.dot,
        ev.tick,
        if ev.lcd_enabled { "" } else { " · LCD off" }
    )));
    ui.monospace(event_summary(ev));
    if let GbEventKind::StatSource {
        enabled_mask,
        blocked_by_wire,
        ..
    } = ev.kind
    {
        ui.weak(format!(
            "STAT enables mask: ${:02X}{}",
            enabled_mask << 3,
            if blocked_by_wire {
                " · blocked by active STAT OR-gate wire"
            } else {
                ""
            }
        ));
    }

    let matched_source = selected_source.filter(|src| src.bank == ev.bank && src.pc == ev.pc);
    ui.horizontal_wrapped(|ui| {
        let mut pc_text = format!("PC {:02X}:{:04X}", ev.bank, ev.pc);
        if let Some(src) = matched_source {
            if let Some((ref name, offset)) = src.symbol {
                if offset == 0 {
                    let _ = write!(pc_text, " ({name})");
                } else {
                    let _ = write!(pc_text, " ({name}+${offset:X})");
                }
            }
            if let Some(ref insn) = src.instruction {
                let _ = write!(pc_text, "  {insn}");
            }
        }
        ui.monospace(pc_text);
        if ui
            .button("Show in listing")
            .on_hover_text("Jump to the issuing instruction in the CPU disassembly and source pane")
            .clicked()
        {
            *jump = Some(u32::from(ev.pc));
        }
    });

    if let Some(src) = matched_source
        && let Some((ref file, line, ref text_line)) = src.source_line
    {
        ui.monospace(format!(
            "Source {file}:{line}{}",
            text_line
                .as_deref()
                .map_or_else(String::new, |t| format!("  |  {}", t.trim()))
        ));
    }
}

fn timeline_row(ui: &mut Ui, row: &GbLineTimeline, height: f32) {
    ui.horizontal(|ui| {
        if row.is_vblank() {
            ui.monospace(format!(
                "L{:>3}  VBlank  {:>3}d{}",
                row.line,
                row.mode1_dots,
                if row.complete { "" } else { " (open)" }
            ));
        } else {
            let p = row.penalties;
            ui.monospace(format!(
                "L{:>3}  M2:{:>2}  M3:{:>3}(+{:>2})  M0:{:>3}  SCX:+{:<2} Win:+{:<2}({}x) Spr:+{:<2}({}/{})",
                row.line,
                row.mode2_dots,
                row.mode3_dots,
                row.mode3_growth(),
                row.mode0_dots,
                p.scx_dots,
                p.window_dots,
                p.window_triggers,
                p.sprite_dots,
                p.sprites_fetched,
                p.sprites_selected,
            ));
        }
        let bar_w = 228.;
        let (rect, _) = ui.allocate_exact_size(vec2(bar_w, (height - 4.).max(8.)), Sense::hover());
        paint_line_bar(ui.painter(), rect, row);
    });
}

fn paint_line_bar(painter: &egui::Painter, rect: Rect, row: &GbLineTimeline) {
    let scale = rect.width() / f32::from(GB_FRAME_DOTS);
    painter.rect_filled(rect, 0, MODE0_FILL);
    if row.is_vblank() {
        let w = f32::from(row.mode1_dots.min(GB_FRAME_DOTS)) * scale;
        painter.rect_filled(
            Rect::from_min_size(rect.min, vec2(w, rect.height())),
            0,
            MODE1_FILL,
        );
        return;
    }
    let mut x = rect.min.x + f32::from(row.mode2_start) * scale;
    let m2_w = f32::from(row.mode2_dots) * scale;
    if m2_w > 0. {
        painter.rect_filled(
            Rect::from_min_size(pos2(x, rect.min.y), vec2(m2_w, rect.height())),
            0,
            MODE2_FILL,
        );
    }
    x = rect.min.x + f32::from(row.mode3_start) * scale;
    let base = row.mode3_dots.min(GB_BASE_MODE3_DOTS);
    let p = row.penalties;
    for (dots, color) in [
        (base, MODE3_BASE_FILL),
        (p.scx_dots, MODE3_SCX_FILL),
        (p.window_dots, MODE3_WIN_FILL),
        (p.sprite_dots, MODE3_SPR_FILL),
        (p.other_dots, DARK.warning_text),
    ] {
        let seg_w = f32::from(dots) * scale;
        if seg_w > 0. {
            painter.rect_filled(
                Rect::from_min_size(pos2(x, rect.min.y), vec2(seg_w, rect.height())),
                0,
                color,
            );
            x += seg_w;
        }
    }
}

fn paint_grid(
    painter: &egui::Painter,
    area: Rect,
    frame: &GbEventFrame,
    events: &[&GbFrameEvent],
    selected: Option<&GbFrameEvent>,
) {
    let origin = area.min;
    painter.rect_filled(area, 0, MODE0_FILL);

    // Per-line PPU mode bands across 0..154.
    for row in &frame.lines {
        if u16::from(row.line) >= GB_FRAME_LINES {
            continue;
        }
        let y = origin.y + f32::from(row.line) * CELL_Y;
        if row.is_vblank() {
            let w = f32::from(row.mode1_dots.min(GB_FRAME_DOTS)) * CELL_X;
            painter.rect_filled(
                Rect::from_min_size(pos2(origin.x, y), vec2(w, CELL_Y)),
                0,
                MODE1_FILL,
            );
            continue;
        }
        if row.mode2_dots > 0 {
            painter.rect_filled(
                Rect::from_min_size(
                    pos2(origin.x + f32::from(row.mode2_start) * CELL_X, y),
                    vec2(f32::from(row.mode2_dots) * CELL_X, CELL_Y),
                ),
                0,
                MODE2_FILL,
            );
        }
        if row.mode3_dots > 0 {
            let base = row.mode3_dots.min(GB_BASE_MODE3_DOTS);
            let m3_x = origin.x + f32::from(row.mode3_start) * CELL_X;
            painter.rect_filled(
                Rect::from_min_size(pos2(m3_x, y), vec2(f32::from(base) * CELL_X, CELL_Y)),
                0,
                MODE3_BASE_FILL,
            );
            let growth = row.mode3_growth();
            if growth > 0 {
                painter.rect_filled(
                    Rect::from_min_size(
                        pos2(m3_x + f32::from(base) * CELL_X, y),
                        vec2(f32::from(growth) * CELL_X, CELL_Y),
                    ),
                    0,
                    MODE3_GROWTH_GRID_FILL,
                );
            }
        }
    }

    // Draw DMA spans first, then point marks on top.
    for &ev in events {
        let color = CATEGORY_COLORS[ev.kind.category().index()];
        let span = ev.kind.span_dots();
        if span > 1 {
            paint_span(painter, origin, ev.line, ev.dot, span, color);
        }
    }
    for &ev in events {
        if ev.kind.span_dots() == 1 {
            let color = CATEGORY_COLORS[ev.kind.category().index()];
            painter.rect_filled(dot_rect(origin, ev.line, ev.dot), 0, color);
        }
    }
    if let Some(ev) = selected {
        painter.rect_stroke(
            dot_rect(origin, ev.line, ev.dot).expand(2.),
            0,
            Stroke::new(2., DARK.focus),
            StrokeKind::Outside,
        );
    }
}

fn paint_span(
    painter: &egui::Painter,
    origin: egui::Pos2,
    start_line: u8,
    start_dot: u16,
    mut remaining: u16,
    color: Color32,
) {
    let mut line = u16::from(start_line);
    let mut dot = start_dot;
    while remaining > 0 && line < GB_FRAME_LINES {
        let avail = GB_FRAME_DOTS.saturating_sub(dot);
        let take = remaining.min(avail);
        if take == 0 {
            break;
        }
        let rect = Rect::from_min_size(
            pos2(
                origin.x + f32::from(dot) * CELL_X,
                origin.y + f32::from(line) * CELL_Y,
            ),
            vec2(f32::from(take) * CELL_X, CELL_Y),
        );
        painter.rect_filled(rect, 0, color);
        remaining -= take;
        line += 1;
        dot = 0;
    }
}

fn dot_rect(origin: egui::Pos2, line: u8, dot: u16) -> Rect {
    Rect::from_min_size(
        pos2(
            origin.x + f32::from(dot) * CELL_X,
            origin.y + f32::from(line) * CELL_Y,
        ),
        vec2(CELL_X, CELL_Y),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_needle_parses_names_aliases_and_hex() {
        assert_eq!(RegisterNeedle::parse(""), RegisterNeedle::Any);
        assert_eq!(
            RegisterNeedle::parse("SCX"),
            RegisterNeedle::Address(0xff43)
        );
        assert_eq!(
            RegisterNeedle::parse("joyp"),
            RegisterNeedle::Address(0xff00)
        );
        assert_eq!(
            RegisterNeedle::parse("$40"),
            RegisterNeedle::Address(0xff40)
        );
        assert_eq!(
            RegisterNeedle::parse("$FF55"),
            RegisterNeedle::Address(0xff55)
        );
        assert_eq!(
            RegisterNeedle::parse("0xFF41"),
            RegisterNeedle::Address(0xff41)
        );
        assert_eq!(
            RegisterNeedle::parse("HDMA"),
            RegisterNeedle::Text("HDMA".into())
        );
    }

    #[test]
    fn register_needle_filters_events() {
        let ev = GbFrameEvent {
            seq: 1,
            tick: 100,
            line: 10,
            dot: 90,
            lcd_enabled: true,
            pc: 0x0150,
            bank: 0,
            kind: GbEventKind::IoWrite {
                address: 0xff43,
                value: 5,
            },
        };
        assert!(RegisterNeedle::parse("SCX").matches(&ev));
        assert!(RegisterNeedle::parse("$43").matches(&ev));
        assert!(!RegisterNeedle::parse("LCDC").matches(&ev));
    }
}
