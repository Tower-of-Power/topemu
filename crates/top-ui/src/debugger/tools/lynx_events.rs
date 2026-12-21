// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx line × time event viewer and 16 MHz frame budget panel (`#424`).
//!
//! Displays bus ownership (`CPU`, `Suzy`, `LCD DMA`, `DRAM refresh`), `CPUSLEEP`,
//! per-timer and `ComLynx` UART IRQs, and `Mikey` / `Suzy` / `MAPCTL` register
//! accesses on a filterable line × time grid with click-to-PC/source-line
//! navigation and exact 16 MHz master-tick frame budget accounting.

use std::fmt::Write as _;

use egui::{
    Color32, ComboBox, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextStyle,
    Ui, pos2, vec2,
};
use top_host_api::{
    LynxBusOwner, LynxEventCategory, LynxEventFrame, LynxEventKind, LynxEventsView,
    LynxFrameBudget, LynxFrameEvent, LynxLineTimeline, Probe, SourceView, lynx_io_register_address,
    lynx_irq_source_names, share_basis_points,
};

use super::super::hardware::RecordList;
use crate::design::{DARK, text};

/// Grid width in points (636 px maps 2,544 ticks at 4 ticks/px) and row height.
const GRID_W_PX: u16 = 636;
const CELL_Y: f32 = 4.;
const BUDGET_BAR_W_PX: u16 = 320;
const LINE_BAR_W_PX: u16 = 220;

/// Palette for the five bus owners, indexed by [`LynxBusOwner::index`].
const OWNER_COLORS: [Color32; 5] = [
    Color32::from_rgb(41, 88, 138),  // CPU (65SC02)
    Color32::from_rgb(46, 152, 102), // Suzy
    Color32::from_rgb(206, 148, 48), // LCD DMA
    Color32::from_rgb(138, 86, 178), // DRAM refresh
    DARK.sunken,                     // Idle
];

/// Palette for the five event categories, indexed by [`LynxEventCategory::index`].
const CATEGORY_COLORS: [Color32; 5] = [
    Color32::from_rgb(125, 206, 149), // Bus / Suzy / DMA
    Color32::from_rgb(232, 120, 166), // CPU sleep
    Color32::from_rgb(245, 184, 61),  // Timer / UART IRQ
    Color32::from_rgb(89, 205, 244),  // Mikey / MAPCTL
    Color32::from_rgb(255, 138, 93),  // Suzy reg
];

/// Subtle stripe colour highlighting `CPUSLEEP` spans on the grid.
const SLEEP_STRIPE: Color32 = Color32::from_rgb(232, 120, 166);

/// Source and symbol context captured on the core thread for the selected event PC.
pub(in crate::debugger) struct SelectedSource {
    pub pc: u16,
    pub symbol: Option<(String, u32)>,
    pub instruction: Option<String>,
    pub source_line: Option<(String, u32, Option<String>)>,
}

/// Capture symbol, disassembly, and source-line context for `pc` from `probe`.
#[must_use]
pub(super) fn capture_selected(probe: &dyn Probe, pc: u16) -> Option<SelectedSource> {
    let cpu = probe.cpus().first()?;
    let pc32 = u32::from(pc);
    let symbol = probe.symbol_at(cpu.source, pc32, None);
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
    Budget,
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
    only_suzy_lines: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            enabled: [true; 5],
            register: String::new(),
            only_suzy_lines: false,
        }
    }
}

impl Filter {
    fn matches(&self, event: &LynxFrameEvent, needle: &RegisterNeedle) -> bool {
        self.enabled[event.kind.category().index()] && needle.matches(event)
    }
}

/// Parsed register, timer, or address filter expression.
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
        if let Some(addr) = lynx_io_register_address(trimmed) {
            return Self::Address(addr);
        }
        let hex = trimmed
            .strip_prefix('$')
            .or_else(|| trimmed.strip_prefix("0x"))
            .or_else(|| trimmed.strip_prefix("0X"));
        if let Some(digits) = hex
            && let Ok(parsed) = u16::from_str_radix(digits, 16)
        {
            return Self::Address(parsed);
        }
        Self::Text(trimmed.to_ascii_uppercase())
    }

    fn matches(&self, event: &LynxFrameEvent) -> bool {
        match self {
            Self::Any => true,
            Self::Address(wanted) => event.register_address() == Some(*wanted),
            Self::Text(needle) => {
                if event
                    .register()
                    .is_some_and(|name| name.contains(needle.as_str()))
                {
                    return true;
                }
                match event.kind {
                    LynxEventKind::RegisterAccess { address, .. } => {
                        format!("{address:04X}").contains(needle.as_str())
                    }
                    LynxEventKind::LcdDma { .. } => {
                        "LCD".contains(needle.as_str()) || "DMA".contains(needle.as_str())
                    }
                    LynxEventKind::DramRefresh { .. } => {
                        "REFRESH".contains(needle.as_str()) || "DRAM".contains(needle.as_str())
                    }
                    LynxEventKind::SuzyRun { .. } => {
                        "SUZY".contains(needle.as_str()) || "SPRGO".contains(needle.as_str())
                    }
                    LynxEventKind::CpuSleep { .. } => {
                        "SLEEP".contains(needle.as_str()) || "CPUSLEEP".contains(needle.as_str())
                    }
                    LynxEventKind::TimerIrq { sources, .. } => {
                        if "IRQ".contains(needle.as_str()) || "TIMER".contains(needle.as_str()) {
                            return true;
                        }
                        lynx_irq_source_names(sources)
                            .into_iter()
                            .any(|name| name.to_ascii_uppercase().contains(needle.as_str()))
                    }
                }
            }
        }
    }
}

/// Interactive Atari Lynx event viewer and frame budget panel state.
#[derive(Default)]
pub(super) struct LynxEvents {
    mode: ViewMode,
    pick: FramePick,
    filter: Filter,
    list: RecordList,
    /// Selected event on the grid, by `(epoch, seq)`.
    grid_selected: Option<(u64, u64)>,
    /// Selected event PC for core-thread symbol/source lookup.
    selected_pc: Option<u16>,
    /// Program counter requested for CPU listing jump.
    jump: Option<u32>,
}

impl LynxEvents {
    #[must_use]
    pub(super) const fn selected_pc(&self) -> Option<u16> {
        self.selected_pc
    }

    pub(super) fn take_jump(&mut self) -> Option<u32> {
        self.jump.take()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        view: &LynxEventsView,
        selected_source: Option<&SelectedSource>,
    ) {
        ui.weak(format!(
            "Epoch {} · Cut {} · 16 MHz master ticks",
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
            ui.label(
                "Run or step the Atari Lynx to collect bus ownership, events, and frame budget.",
            );
            return;
        };
        let frame = &view.frames[index];
        let b = &frame.budget;
        let mut summary = format!(
            "{} lines · {} ticks · CPU {} · Suzy {} · DMA {} · Ref {} · Sleep {}",
            frame.lines.len(),
            b.total_ticks,
            format_pct(b.basis_points(b.cpu_ticks)),
            format_pct(b.basis_points(b.suzy_ticks)),
            format_pct(b.basis_points(b.lcd_dma_ticks)),
            format_pct(b.basis_points(b.refresh_ticks)),
            format_pct(b.basis_points(b.cpu_sleep_ticks)),
        );
        if !frame.complete {
            summary.push_str(" · partial frame");
        }
        ui.label(summary);
        paint_budget_bar(ui, b, BUDGET_BAR_W_PX, 12.);
        if frame.lost != 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{} event(s) lost to the per-frame limit", frame.lost),
            );
        }

        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.mode, ViewMode::Grid, "Line × time grid");
            ui.selectable_value(&mut self.mode, ViewMode::List, "Event list");
            ui.selectable_value(&mut self.mode, ViewMode::Budget, "Frame budget");
        });

        if self.mode == ViewMode::Budget {
            self.budget_view(ui, frame);
            return;
        }

        self.filters(ui);
        let needle = RegisterNeedle::parse(&self.filter.register);
        let filtered: Vec<&LynxFrameEvent> = frame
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
            ViewMode::Budget => {}
        }
    }

    fn choose_frame(&mut self, ui: &mut Ui, view: &LynxEventsView) -> Option<usize> {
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
        ComboBox::new("lynx event frame", "Frame")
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
            for category in LynxEventCategory::ALL {
                let idx = category.index();
                ui.checkbox(
                    &mut self.filter.enabled[idx],
                    RichText::new(category.label()).color(CATEGORY_COLORS[idx]),
                );
            }
            ui.add(
                TextEdit::singleline(&mut self.filter.register)
                    .hint_text("Filter reg/IRQ (SPRGO, CPUSLEEP, T2, $FD92…)")
                    .desired_width(220.),
            );
        });
    }

    fn grid(
        &mut self,
        ui: &mut Ui,
        epoch: u64,
        frame: &LynxEventFrame,
        events: &[&LynxFrameEvent],
        selected_source: Option<&SelectedSource>,
    ) {
        let max_line_ticks = frame.max_line_ticks();
        let line_count = u16::try_from(frame.lines.len().max(1)).unwrap_or(u16::MAX);
        let size = vec2(f32::from(GRID_W_PX), f32::from(line_count) * CELL_Y);

        ScrollArea::both()
            .id_salt("lynx event grid")
            .max_height(380.)
            .show(ui, |ui| {
                let (response, painter) = ui.allocate_painter(size, Sense::click());
                let origin = response.rect.min;
                let selected = self
                    .grid_selected
                    .filter(|&(sel_epoch, _)| sel_epoch == epoch)
                    .and_then(|(_, seq)| events.iter().find(|ev| ev.seq == seq).copied());
                paint_grid(
                    &painter,
                    response.rect,
                    frame,
                    max_line_ticks,
                    events,
                    selected,
                );

                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let under = |pos: egui::Pos2| -> Option<(u16, u32)> {
                    let rel = pos - origin;
                    if rel.x < 0. || rel.y < 0. {
                        return None;
                    }
                    let line = (rel.y / CELL_Y) as u16;
                    let px = rel.x as u32;
                    if usize::from(line) >= frame.lines.len() || px >= u32::from(GRID_W_PX) {
                        return None;
                    }
                    let tick = u32::try_from(
                        u64::from(px) * u64::from(max_line_ticks) / u64::from(GRID_W_PX),
                    )
                    .unwrap_or(max_line_ticks);
                    Some((line, tick))
                };

                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_label(format!(
                        "Atari Lynx line by time grid, {} events over {} lines.",
                        events.len(),
                        frame.lines.len()
                    ));
                });

                let hit_tolerance = (max_line_ticks / u32::from(GRID_W_PX)).max(8);
                if response.clicked()
                    && let Some((line, tick)) = response.interact_pointer_pos().and_then(under)
                    && let Some(hit) = hit_at(events, line, tick, hit_tolerance)
                {
                    self.grid_selected = Some((epoch, hit.seq));
                    self.selected_pc = Some(hit.pc);
                }

                if let Some((line, tick)) = response.hover_pos().and_then(under) {
                    response.on_hover_ui_at_pointer(|ui| {
                        hover_tooltip(ui, frame, events, line, tick, hit_tolerance);
                    });
                }
            });

        grid_legend(ui);
        let selected = self
            .grid_selected
            .filter(|&(sel_epoch, _)| sel_epoch == epoch)
            .and_then(|(_, seq)| events.iter().find(|ev| ev.seq == seq).copied());
        if let Some(ev) = selected {
            self.selected_pc = Some(ev.pc);
            event_detail(ui, ev, selected_source, &mut self.jump);
        } else {
            ui.weak(
                "Click a mark or span to inspect its register/IRQ, issuing PC, and source line.",
            );
        }
    }

    fn event_list(
        &mut self,
        ui: &mut Ui,
        epoch: u64,
        frame: &LynxEventFrame,
        events: &[&LynxFrameEvent],
        selected_source: Option<&SelectedSource>,
    ) {
        let jump = &mut self.jump;
        let selected_pc = &mut self.selected_pc;
        self.list.show(
            ui,
            "lynx frame events",
            (epoch, frame.start.edge),
            events.iter().map(|ev| (ev.seq, **ev)),
            event_summary,
            |ui, ev| {
                *selected_pc = Some(ev.pc);
                event_detail(ui, ev, selected_source, jump);
            },
        );
    }

    fn budget_view(&mut self, ui: &mut Ui, frame: &LynxEventFrame) {
        let b = &frame.budget;
        ui.strong("Frame bus-ownership & CPU sleep budget (16 MHz master ticks)");
        for (label, ticks, color) in [
            ("CPU (65SC02)", b.cpu_ticks, OWNER_COLORS[0]),
            ("Suzy (total)", b.suzy_ticks, OWNER_COLORS[1]),
            ("  Suzy sprite work", b.suzy_work_ticks(), OWNER_COLORS[1]),
            (
                "  Suzy DMA handshake",
                b.suzy_dma_handshake_ticks,
                OWNER_COLORS[2],
            ),
            ("LCD DMA", b.lcd_dma_ticks, OWNER_COLORS[2]),
            ("DRAM refresh", b.refresh_ticks, OWNER_COLORS[3]),
            ("Idle", b.idle_ticks, DARK.muted),
            ("CPU asleep (CPUSLEEP)", b.cpu_sleep_ticks, SLEEP_STRIPE),
            (
                "  Asleep during LCD DMA",
                b.suzy_lcd_dma_ticks,
                OWNER_COLORS[2],
            ),
            ("CPU awake stalled", b.cpu_stalled_ticks, OWNER_COLORS[3]),
        ] {
            ui.horizontal(|ui| {
                ui.colored_label(color, "■");
                ui.monospace(format!(
                    "{label:<24} {:>9} ticks  ({:>6} us)  {}",
                    ticks,
                    ticks / 16,
                    format_pct(b.basis_points(ticks)),
                ));
            });
        }

        ui.separator();
        ui.monospace(format!(
            "Bursts: {} LCD DMA · {} DRAM refresh · {} sleep interval(s)",
            b.lcd_dma_bursts, b.refresh_count, b.sleep_intervals
        ));
        ui.monospace(format!(
            "IRQs: T0={}  T1={}  T2={}  T3={}  UART={}  T5={}  T6={}  T7={}",
            b.irq_counts[0],
            b.irq_counts[1],
            b.irq_counts[2],
            b.irq_counts[3],
            b.irq_counts[4],
            b.irq_counts[5],
            b.irq_counts[6],
            b.irq_counts[7],
        ));

        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut self.filter.only_suzy_lines,
                "Show only lines with Suzy or CPU sleep",
            );
            for owner in LynxBusOwner::ALL {
                ui.colored_label(OWNER_COLORS[owner.index()], format!("■ {}", owner.label()));
            }
        });

        let rows: Vec<&LynxLineTimeline> = frame
            .lines
            .iter()
            .filter(|row| {
                !self.filter.only_suzy_lines || row.suzy_ticks > 0 || row.cpu_sleep_ticks > 0
            })
            .collect();
        if rows.is_empty() {
            ui.label("No matching scanlines in this frame.");
            return;
        }
        let max_line_ticks = frame.max_line_ticks();
        let row_height =
            ui.text_style_height(&TextStyle::Monospace) + 2. * ui.spacing().button_padding.y;
        ScrollArea::vertical()
            .id_salt("lynx budget lines")
            .max_height(260.)
            .show_rows(ui, row_height, rows.len(), |ui, range| {
                for row in &rows[range] {
                    line_budget_row(ui, row, max_line_ticks, row_height);
                }
            });
    }
}

fn format_pct(basis_points: u16) -> String {
    format!("{:>3}.{:02}%", basis_points / 100, basis_points % 100)
}

fn frame_label(frame: &LynxEventFrame) -> String {
    match frame.frame_index {
        Some(index) if frame.complete => format!("Frame {index}"),
        Some(index) => format!("Frame {index} (partial)"),
        None => "Current frame (open)".into(),
    }
}

fn scale_x(tick: u32, max_ticks: u32, width_px: u16) -> f32 {
    let denom = u64::from(max_ticks.max(1));
    let px = u16::try_from((u64::from(tick) * u64::from(width_px)) / denom).unwrap_or(width_px);
    f32::from(px.min(width_px))
}

fn scale_w(ticks: u32, max_ticks: u32, width_px: u16) -> f32 {
    let denom = u64::from(max_ticks.max(1));
    let px =
        u16::try_from((u64::from(ticks) * u64::from(width_px)).div_ceil(denom)).unwrap_or(width_px);
    f32::from(px.max(1).min(width_px))
}

fn hit_at<'a>(
    events: &[&'a LynxFrameEvent],
    line: u16,
    tick: u32,
    tolerance: u32,
) -> Option<&'a LynxFrameEvent> {
    if let Some(&point) = events.iter().find(|ev| {
        ev.line == line && ev.kind.span_ticks() == 1 && ev.line_tick.abs_diff(tick) <= tolerance
    }) {
        return Some(point);
    }
    events.iter().copied().find(|ev| {
        ev.line == line
            && ev.kind.span_ticks() > 1
            && tick >= ev.line_tick
            && tick < ev.line_tick.saturating_add(ev.kind.span_ticks())
    })
}

fn hover_tooltip(
    ui: &mut Ui,
    frame: &LynxEventFrame,
    events: &[&LynxFrameEvent],
    line: u16,
    tick: u32,
    tolerance: u32,
) {
    if let Some(row) = frame.line_timeline(line) {
        let kind = if row.visible {
            format!("Visible R{}", row.raster)
        } else {
            "VBlank".into()
        };
        ui.strong(format!("Line {line} ({kind}) · Tick {tick}"));
        if let Some((owner, sleeping)) = row.state_at(tick) {
            ui.monospace(format!(
                "Owner: {}{}",
                owner.label(),
                if sleeping { " (CPU asleep)" } else { "" }
            ));
        }
        ui.monospace(format!(
            "CPU:{}  Suzy:{}  DMA:{}  Ref:{}  Sleep:{}",
            row.cpu_ticks,
            row.suzy_ticks,
            row.lcd_dma_ticks,
            row.refresh_ticks,
            row.cpu_sleep_ticks
        ));
    } else {
        ui.strong(format!("Line {line} · Tick {tick}"));
    }
    let mut shown = 0usize;
    for &ev in events {
        if shown >= 8 {
            break;
        }
        let covers = ev.line == line
            && (ev.line_tick.abs_diff(tick) <= tolerance
                || (ev.kind.span_ticks() > 1
                    && tick >= ev.line_tick
                    && tick < ev.line_tick.saturating_add(ev.kind.span_ticks())));
        if covers {
            ui.monospace(event_summary(ev));
            shown += 1;
        }
    }
}

fn grid_legend(ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        for owner in LynxBusOwner::ALL {
            ui.colored_label(OWNER_COLORS[owner.index()], format!("■ {}", owner.label()));
        }
        ui.colored_label(SLEEP_STRIPE, "▬ CPUSLEEP");
    });
    ui.horizontal_wrapped(|ui| {
        for category in LynxEventCategory::ALL {
            ui.colored_label(
                CATEGORY_COLORS[category.index()],
                format!("• {}", category.label()),
            );
        }
    });
}

fn event_summary(ev: &LynxFrameEvent) -> String {
    let detail = match ev.kind {
        LynxEventKind::RegisterAccess {
            address,
            value,
            write,
            wait_ticks,
            duration_ticks,
        } => {
            let reg = ev.register().unwrap_or("REG");
            let rw = if write { "<-" } else { "->" };
            if wait_ticks > 0 {
                format!(
                    "{reg} (${address:04X}) {rw} ${value:02X} ({duration_ticks}t, +{wait_ticks}w)"
                )
            } else {
                format!("{reg} (${address:04X}) {rw} ${value:02X} ({duration_ticks}t)")
            }
        }
        LynxEventKind::LcdDma {
            dma_addr,
            duration_ticks,
            during_sleep,
        } => format!(
            "LCD DMA ${dma_addr:04X} ({duration_ticks}t{})",
            if during_sleep { ", sleep" } else { "" }
        ),
        LynxEventKind::DramRefresh {
            duration_ticks,
            during_sleep,
        } => format!(
            "DRAM refresh ({duration_ticks}t{})",
            if during_sleep { ", sleep" } else { "" }
        ),
        LynxEventKind::SuzyRun {
            scb,
            duration_ticks,
            lcd_dma_ticks,
            completed,
            ..
        } => format!(
            "Suzy SCB ${scb:04X} ({duration_ticks}t, DMA {lcd_dma_ticks}t{})",
            if completed { "" } else { ", open/paused" }
        ),
        LynxEventKind::CpuSleep {
            scb,
            duration_ticks,
            wake,
        } => format!(
            "CPUSLEEP SCB ${scb:04X} ({duration_ticks}t, {})",
            wake.label()
        ),
        LynxEventKind::TimerIrq {
            sources,
            software,
            woke_cpu,
            ..
        } => {
            let names = lynx_irq_source_names(sources).join("+");
            format!(
                "IRQ [{names}]{}{}",
                if software { " (sw)" } else { "" },
                if woke_cpu { " WAKE" } else { "" }
            )
        }
    };
    let line_tag = if ev.visible {
        format!("R{:>3}", ev.raster)
    } else {
        "VBL ".into()
    };
    format!(
        "L{:>3}({line_tag}) T{:>4}  ${:04X}  {detail}",
        ev.line, ev.line_tick, ev.pc
    )
}

fn event_detail(
    ui: &mut Ui,
    ev: &LynxFrameEvent,
    selected_source: Option<&SelectedSource>,
    jump: &mut Option<u32>,
) {
    ui.separator();
    ui.label(text::label(format!(
        "{} · Line {} ({}) · Line tick {} · Tick {}",
        ev.kind.category().label(),
        ev.line,
        if ev.visible {
            format!("visible raster {}", ev.raster)
        } else {
            "VBlank".into()
        },
        ev.line_tick,
        ev.tick,
    )));
    ui.monospace(event_summary(ev));
    if let LynxEventKind::TimerIrq {
        enabled_mask,
        pending,
        newly_latched,
        ..
    } = ev.kind
    {
        ui.weak(format!(
            "INTSET=${pending:02X} · enabled=${enabled_mask:02X} · newly latched=${newly_latched:02X}"
        ));
    }

    let matched_source = selected_source.filter(|src| src.pc == ev.pc);
    ui.horizontal_wrapped(|ui| {
        let mut pc_text = format!("PC ${:04X}", ev.pc);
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
            .on_hover_text(
                "Jump to the issuing instruction in the 65SC02 disassembly and source pane",
            )
            .clicked()
        {
            *jump = Some(ev.pc_address());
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

fn paint_budget_bar(ui: &mut Ui, b: &LynxFrameBudget, width_px: u16, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(f32::from(width_px), height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 2, DARK.sunken);
    if b.total_ticks == 0 {
        return;
    }
    let mut x = rect.min.x;
    for (ticks, color) in [
        (b.cpu_ticks, OWNER_COLORS[0]),
        (b.suzy_ticks, OWNER_COLORS[1]),
        (b.lcd_dma_ticks, OWNER_COLORS[2]),
        (b.refresh_ticks, OWNER_COLORS[3]),
        (b.idle_ticks, OWNER_COLORS[4]),
    ] {
        if ticks == 0 {
            continue;
        }
        let bp = share_basis_points(ticks, b.total_ticks);
        let seg_px = u16::try_from((u32::from(bp) * u32::from(width_px)) / 10_000).unwrap_or(0);
        let seg_w = f32::from(seg_px).min(rect.max.x - x);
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

fn line_budget_row(ui: &mut Ui, row: &LynxLineTimeline, max_line_ticks: u32, height: f32) {
    ui.horizontal(|ui| {
        let tag = if row.visible {
            format!("R{:>3}", row.raster)
        } else {
            "VBL ".into()
        };
        ui.monospace(format!(
            "L{:>3}({tag})  CPU:{:>4}  Suzy:{:>4}  DMA:{:>3}  Ref:{:>2}  Slp:{:>4}",
            row.line,
            row.cpu_ticks,
            row.suzy_ticks,
            row.lcd_dma_ticks,
            row.refresh_ticks,
            row.cpu_sleep_ticks,
        ));
        let (rect, _) = ui.allocate_exact_size(
            vec2(f32::from(LINE_BAR_W_PX), (height - 4.).max(8.)),
            Sense::hover(),
        );
        paint_line_spans(ui.painter(), rect, row, max_line_ticks, LINE_BAR_W_PX);
    });
}

fn paint_line_spans(
    painter: &egui::Painter,
    rect: Rect,
    row: &LynxLineTimeline,
    max_line_ticks: u32,
    width_px: u16,
) {
    painter.rect_filled(rect, 0, DARK.sunken);
    for span in &row.spans {
        let sx = rect.min.x + scale_x(span.start_tick, max_line_ticks, width_px);
        let sw =
            scale_w(span.duration_ticks, max_line_ticks, width_px).min((rect.max.x - sx).max(0.));
        if sw <= 0. {
            continue;
        }
        let color = OWNER_COLORS[span.owner.index()];
        painter.rect_filled(
            Rect::from_min_size(pos2(sx, rect.min.y), vec2(sw, rect.height())),
            0,
            color,
        );
        if span.cpu_sleeping {
            painter.rect_filled(
                Rect::from_min_size(pos2(sx, rect.min.y), vec2(sw, 1.5)),
                0,
                SLEEP_STRIPE,
            );
        }
    }
}

fn paint_grid(
    painter: &egui::Painter,
    area: Rect,
    frame: &LynxEventFrame,
    max_line_ticks: u32,
    events: &[&LynxFrameEvent],
    selected: Option<&LynxFrameEvent>,
) {
    let origin = area.min;
    painter.rect_filled(area, 0, DARK.sunken);

    // Per-line bus-ownership spans.
    for row in &frame.lines {
        let y = origin.y + f32::from(row.line) * CELL_Y;
        let line_rect = Rect::from_min_size(pos2(origin.x, y), vec2(f32::from(GRID_W_PX), CELL_Y));
        paint_line_spans(painter, line_rect, row, max_line_ticks, GRID_W_PX);
    }

    // Point event marks on top of bus-ownership spans.
    for &ev in events {
        if ev.kind.span_ticks() > 1 {
            continue;
        }
        let color = CATEGORY_COLORS[ev.kind.category().index()];
        let x = origin.x + scale_x(ev.line_tick, max_line_ticks, GRID_W_PX);
        let y = origin.y + f32::from(ev.line) * CELL_Y;
        painter.rect_filled(Rect::from_min_size(pos2(x, y), vec2(2., CELL_Y)), 0, color);
    }

    if let Some(ev) = selected {
        let x = origin.x + scale_x(ev.line_tick, max_line_ticks, GRID_W_PX);
        let y = origin.y + f32::from(ev.line) * CELL_Y;
        let w = if ev.kind.span_ticks() > 1 {
            scale_w(ev.kind.span_ticks(), max_line_ticks, GRID_W_PX)
        } else {
            2.
        };
        painter.rect_stroke(
            Rect::from_min_size(pos2(x, y), vec2(w, CELL_Y)).expand(2.),
            0,
            Stroke::new(2., DARK.focus),
            StrokeKind::Outside,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_needle_parses_lynx_names_aliases_and_hex() {
        assert_eq!(RegisterNeedle::parse(""), RegisterNeedle::Any);
        assert_eq!(
            RegisterNeedle::parse("SPRGO"),
            RegisterNeedle::Address(0xfc91)
        );
        assert_eq!(
            RegisterNeedle::parse("cpusleep"),
            RegisterNeedle::Address(0xfd91)
        );
        assert_eq!(
            RegisterNeedle::parse("dispadr"),
            RegisterNeedle::Address(0xfd94)
        );
        assert_eq!(
            RegisterNeedle::parse("mapctl"),
            RegisterNeedle::Address(0xfff9)
        );
        assert_eq!(
            RegisterNeedle::parse("$FD92"),
            RegisterNeedle::Address(0xfd92)
        );
        assert_eq!(
            RegisterNeedle::parse("0xFC90"),
            RegisterNeedle::Address(0xfc90)
        );
        assert_eq!(
            RegisterNeedle::parse("DMA"),
            RegisterNeedle::Text("DMA".into())
        );
    }

    #[test]
    fn register_needle_filters_lynx_events() {
        let reg_ev = LynxFrameEvent {
            seq: 1,
            tick: 120,
            line: 3,
            line_tick: 120,
            raster: 0,
            visible: true,
            pc: 0x0210,
            kind: LynxEventKind::RegisterAccess {
                address: 0xfc91,
                value: 1,
                write: true,
                wait_ticks: 0,
                duration_ticks: 5,
            },
        };
        assert!(RegisterNeedle::parse("SPRGO").matches(&reg_ev));
        assert!(RegisterNeedle::parse("$FC91").matches(&reg_ev));
        assert!(!RegisterNeedle::parse("DISPCTL").matches(&reg_ev));

        let irq_ev = LynxFrameEvent {
            seq: 2,
            tick: 2544,
            line: 1,
            line_tick: 0,
            raster: 0,
            visible: false,
            pc: 0x0220,
            kind: LynxEventKind::TimerIrq {
                sources: top_host_api::lynx_irq_source::TIMER2,
                enabled_mask: 0x04,
                newly_latched: 0x04,
                pending: 0x04,
                software: false,
                woke_cpu: false,
            },
        };
        assert!(RegisterNeedle::parse("T2").matches(&irq_ev));
        assert!(RegisterNeedle::parse("VBLANK").matches(&irq_ev));
        assert!(!RegisterNeedle::parse("T6").matches(&irq_ev));
    }
}
