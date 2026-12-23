// SPDX-License-Identifier: MPL-2.0
//! Per-CPU emulated time, independent of host performance counters.
use super::ProfileSymbols;
use egui::{ScrollArea, TextStyle, Ui};
use top_host_api::{
    A2600ProfilerView, DebugCpu, GbaWaitCost, MAX_PROFILE_CALL_NODES, MdProfilerView,
    NgpProfileCpu, NgpProfilerView, Probe, ProfileAddress, ProfileCallTree, ProfileCpu,
    ProfileLoss, ProfilerView, SourceId,
};

fn location(address: ProfileAddress, digits: usize) -> String {
    match address.bank {
        Some(bank) => format!("bank ${bank:03X} · ${:0digits$X}", address.pc),
        None => format!("${:0digits$X}", address.pc),
    }
}

fn coverage(ui: &mut Ui, loss: &ProfileLoss) {
    if *loss == ProfileLoss::default() {
        return;
    }
    ui.colored_label(ui.visuals().warn_fg_color, "Partial profile");
    ui.label(format!("{} events dropped · {} unpaired boundaries · {} abandoned starts · {} stack gaps · {} stack overflows",loss.dropped_events,loss.unpaired_boundaries,loss.abandoned_starts,loss.stack_discontinuities,loss.stack_overflows));
    ui.label(format!(
        "Omitted sites · {} PC ticks · {} entries · {} self ticks · {} inclusive ticks",
        loss.omitted_pcs.ticks,
        loss.omitted_function_entries,
        loss.omitted_function_self.ticks,
        loss.omitted_function_inclusive.ticks
    ));
}

pub(super) fn show(ui: &mut Ui, cpu: &DebugCpu, view: &MdProfilerView, hot: &mut bool) {
    let data = if cpu.source == SourceId(1) {
        &view.m68k
    } else {
        &view.z80
    };
    ui.heading(format!("{} profile", cpu.name));
    ui.label(format!(
        "{} instructions · {} MD ticks · {} resets · {} gaps",
        data.total.executions, data.total.ticks, data.resets, view.gaps
    ));
    ui.weak("Ticks include instruction waits. The two CPUs can overlap.");
    table(ui, cpu, data, hot, &|_| None, &[]);
}

/// The Atari 2600's one CPU. A row with a bank is a cartridge ROM bank, and a name
/// from the program's sidecars is shown after its address.
pub(super) fn show_a2600(
    ui: &mut Ui,
    probe: &dyn Probe,
    cpu: &DebugCpu,
    view: &A2600ProfilerView,
    hot: &mut bool,
) {
    let data = &view.m6507;
    ui.heading(format!("{} profile", cpu.name));
    ui.label(format!(
        "{} instructions · {} master ticks · {} gaps",
        data.total.executions, data.total.ticks, view.gaps
    ));
    ui.weak(
        "135 ticks are one CPU cycle. Ticks include WSYNC holds, which charge the instruction that strobed it.",
    );
    let name = |address: ProfileAddress| {
        probe
            .symbol_at(cpu.source, address.pc, address.bank)
            .map(|(name, offset)| {
                if offset == 0 {
                    name
                } else {
                    format!("{name}+${offset:X}")
                }
            })
    };
    table(ui, cpu, data, hot, &name, &[]);
}

/// The Pocket's two CPUs. The workspace's CPU tab chooses which rows are shown.
pub(super) fn show_ngp(
    ui: &mut Ui,
    probe: &dyn Probe,
    cpu: &DebugCpu,
    view: &NgpProfilerView,
    hot: &mut bool,
) {
    let data = view.cpu(if cpu.source.0 == 2 {
        NgpProfileCpu::Z80
    } else {
        NgpProfileCpu::Tlcs900h
    });
    ui.heading(format!("{} profile", cpu.name));
    ui.label(format!(
        "{} instructions · {} ticks · {} gaps",
        data.total.executions, data.total.ticks, view.gaps
    ));
    ui.weak(
        "Ticks run to the next instruction of the same CPU, so waits and halted time charge the instruction before them. The two CPUs overlap.",
    );
    let source = cpu.source;
    let name = move |address: ProfileAddress| {
        probe
            .symbol_at(source, address.pc, None)
            .map(|(name, offset)| {
                if offset == 0 {
                    name
                } else {
                    format!("{name}+${offset:X}")
                }
            })
    };
    table(ui, cpu, data, hot, &name, &[]);
}

/// Any family using the generic per-CPU [`ProfilerView`] keyed by [`SourceId`].
pub(super) fn show_generic(
    ui: &mut Ui,
    probe: &dyn Probe,
    cpu: &DebugCpu,
    view: &ProfilerView,
    symbols: &ProfileSymbols,
    hot: &mut bool,
    waits: &[(u32, GbaWaitCost)],
) {
    ui.heading(format!("{} profile", cpu.name));
    let Some(data) = view.cpu(cpu.source) else {
        ui.label("No profile data for the selected CPU.");
        return;
    };
    let unit = if view.tick_label.is_empty() {
        "ticks"
    } else {
        view.tick_label
    };
    ui.label(format!(
        "{} instructions · {} {unit} · {} resets · {} gaps",
        data.total.executions, data.total.ticks, data.resets, view.gaps
    ));
    let source = cpu.source;
    let name = move |address: ProfileAddress| {
        symbols
            .get(&(source.0, address))
            .cloned()
            .or_else(|| probe.symbol_at(source, address.pc, address.bank))
            .map(|(name, offset)| {
                if offset == 0 {
                    name
                } else {
                    format!("{name}+${offset:X}")
                }
            })
    };
    table(ui, cpu, data, hot, &name, waits);
}

/// `name` gives the label of a hot address, where the system has names.
fn table(
    ui: &mut Ui,
    cpu: &DebugCpu,
    data: &ProfileCpu,
    hot: &mut bool,
    name: &dyn Fn(ProfileAddress) -> Option<String>,
    waits: &[(u32, GbaWaitCost)],
) {
    coverage(ui, &data.loss);
    ui.horizontal(|ui| {
        ui.selectable_value(hot, false, "Functions");
        ui.selectable_value(hot, true, "Hot PCs");
    });
    let count = if *hot {
        data.pcs.len()
    } else {
        data.functions.len()
    };
    if count == 0 {
        ui.label("Run or step the selected CPU to collect samples.");
        call_tree(ui, cpu, &data.calls, name);
        return;
    }
    if *hot {
        ui.monospace("       Ticks   Executions   Address");
    } else {
        ui.weak(
            "Self excludes callees. Inclusive counts each recursive frame. ~ marks inferred costs.",
        );
        ui.monospace("        Self    Inclusive    Entries   Function");
    }
    let digits = cpu.address_digits;
    let height = ui.text_style_height(&TextStyle::Monospace);
    ScrollArea::both()
        .id_salt(("profile", cpu.source, *hot))
        .max_height(480.)
        .show_rows(ui, height, count, |ui, range| {
            for i in range {
                if *hot {
                    let row = &data.pcs[i];
                    // A system with names puts the name after the address.
                    let label = name(row.address).map_or_else(String::new, |n| format!("  {n}"));
                    ui.monospace(format!(
                        "{:>12} {:>12}   {}{label}",
                        row.cost.ticks,
                        row.cost.executions,
                        location(row.address, digits),
                    ));
                } else {
                    let row = &data.functions[i];
                    let approx = if row.approximate_inclusive.executions > 0 {
                        "~"
                    } else {
                        " "
                    };
                    let response = ui.monospace(format!(
                        "{:>12} {:>12} {:>10}   {approx}{}  {}",
                        row.self_cost.ticks,
                        row.inclusive_cost.ticks,
                        row.entries,
                        location(row.entry, digits),
                        row.symbol.as_deref().unwrap_or("")
                    ));
                    if let Ok(index) =
                        waits.binary_search_by_key(&row.entry.pc, |&(entry, _)| entry)
                    {
                        let (_, cost) = waits[index];
                        response.on_hover_text(format!(
                            "Extra bus cycles   IWRAM {}   EWRAM {}   ROM {}\nPrefetch hits {}",
                            cost.iwram_cycles,
                            cost.ewram_cycles,
                            cost.rom_cycles,
                            cost.prefetch_hits
                        ));
                    }
                }
            }
        });
    call_tree(ui, cpu, &data.calls, name);
}

/// The call tree of the selected CPU, heaviest path first, with the export of
/// its folded stacks. Nothing is shown where the profiler keeps no call tree.
/// `name` labels an entry the profiler left without a symbol.
fn call_tree(
    ui: &mut Ui,
    cpu: &DebugCpu,
    calls: &ProfileCallTree,
    name: &dyn Fn(ProfileAddress) -> Option<String>,
) {
    if calls.is_empty() {
        return;
    }
    let digits = cpu.address_digits;
    egui::CollapsingHeader::new("Call tree")
        .id_salt(("profile-call-tree", cpu.source))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button("Copy folded stacks")
                    .on_hover_text(
                        "One line per call path with its self ticks: the text format flame graph tools read.",
                    )
                    .clicked()
                {
                    let mut named = calls.clone();
                    for node in &mut named.nodes {
                        if node.symbol.is_none() {
                            node.symbol = name(node.entry);
                        }
                    }
                    ui.ctx().copy_text(named.folded(digits));
                }
                ui.weak(format!("{} call paths", calls.nodes.len()));
            });
            if calls.omitted.ticks != 0 {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!(
                        "{} ticks ran on call paths beyond the {MAX_PROFILE_CALL_NODES} kept",
                        calls.omitted.ticks
                    ),
                );
            }
            let frame_label = |index: usize| {
                let node = &calls.nodes[index];
                node.symbol
                    .is_none()
                    .then(|| name(node.entry))
                    .flatten()
                    .unwrap_or_else(|| calls.frame(index, digits))
            };
            flame(ui, calls, &frame_label);
            ui.weak(
                "A path starts at the function running when its calls were first seen. Inclusive adds the callees on that path.",
            );
            ui.monospace("   Inclusive         Self    Entries   Path");
            let inclusive = calls.inclusive();
            let depths = calls.depths();
            let rows = calls.depth_first();
            let height = ui.text_style_height(&TextStyle::Monospace);
            ScrollArea::both()
                .id_salt(("profile-call-rows", cpu.source))
                .max_height(360.)
                .show_rows(ui, height, rows.len(), |ui, range| {
                    for row in range {
                        let index = rows[row];
                        let node = &calls.nodes[index];
                        let label = frame_label(index);
                        // Zero is a path start, or a profiler that does not count calls per path.
                        let entries = if node.entries == 0 {
                            String::new()
                        } else {
                            node.entries.to_string()
                        };
                        ui.monospace(format!(
                            "{:>12} {:>12} {entries:>10}   {:indent$}{label}",
                            inclusive[index].ticks,
                            node.self_cost.ticks,
                            "",
                            indent = depths[index] * 2,
                        ));
                    }
                });
        });
}

/// Height of one row of the flame graph.
const FLAME_ROW: f32 = 16.;

/// The call tree as a flame graph: one bar per call path under its caller, as
/// wide as its ticks with callees. The bars use one hue. The stronger fill
/// marks a path whose own instructions are at least half of its cost, which is
/// where the time is spent. Names are drawn in the text colours and the full
/// figures are on hover.
#[allow(
    clippy::cast_precision_loss,
    reason = "tick counts and row numbers become screen positions"
)]
fn flame(ui: &mut Ui, calls: &ProfileCallTree, label: &dyn Fn(usize) -> String) {
    let bars = calls.flame();
    let total = bars
        .iter()
        .filter(|bar| bar.depth == 0)
        .fold(0_u64, |sum, bar| sum.saturating_add(bar.ticks));
    let rows = bars.iter().map(|bar| bar.depth + 1).max().unwrap_or(0);
    if total == 0 || rows == 0 {
        return;
    }
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), FLAME_ROW * rows as f32),
        egui::Sense::hover(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Image, true, "Flame graph of the call tree")
    });
    let visuals = ui.visuals();
    let (quiet, hot) = (visuals.widgets.inactive.bg_fill, visuals.selection.bg_fill);
    let (ink, hot_ink) = (visuals.text_color(), visuals.selection.stroke.color);
    let surface = visuals.extreme_bg_color;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2., surface);
    let scale = rect.width() / total as f32;
    let font = egui::FontId::monospace(10.);
    let pointer = response.hover_pos();
    let mut hovered = None;
    for bar in &bars {
        let wide = bar.ticks as f32 * scale;
        if wide < 1. {
            continue;
        }
        let corner = egui::pos2(
            rect.left() + bar.start as f32 * scale,
            rect.top() + FLAME_ROW * bar.depth as f32,
        );
        // Two pixels of the surface separate a bar from its neighbours.
        let cell =
            egui::Rect::from_min_size(corner, egui::vec2((wide - 2.).max(1.), FLAME_ROW - 2.));
        let own = calls.nodes[bar.node].self_cost.ticks;
        let is_hot = own >= bar.ticks.saturating_sub(own);
        painter.rect_filled(cell, 2., if is_hot { hot } else { quiet });
        if wide > 48. {
            painter.with_clip_rect(cell).text(
                cell.left_center() + egui::vec2(3., 0.),
                egui::Align2::LEFT_CENTER,
                label(bar.node),
                font.clone(),
                if is_hot { hot_ink } else { ink },
            );
        }
        if pointer.is_some_and(|position| cell.contains(position)) {
            hovered = Some(*bar);
        }
    }
    if let Some(bar) = hovered {
        let own = calls.nodes[bar.node].self_cost.ticks;
        response.on_hover_text(format!(
            "{}\n{} ticks with callees, {:.1}% of the capture\n{own} ticks of its own",
            label(bar.node),
            bar.ticks,
            bar.ticks as f32 * 100. / total as f32
        ));
    }
}
