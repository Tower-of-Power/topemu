// SPDX-License-Identifier: MPL-2.0
//! Per-CPU emulated time, independent of host performance counters.
use super::ProfileSymbols;
use egui::{ScrollArea, TextStyle, Ui};
use top_host_api::{
    A2600ProfilerView, DebugCpu, GbaWaitCost, MdProfilerView, NgpProfileCpu, NgpProfilerView,
    Probe, ProfileAddress, ProfileCpu, ProfileLoss, ProfilerView, SourceId,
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
}
