// SPDX-License-Identifier: MPL-2.0
//! PC-FX bus waits, cache occupancy, and interrupt latency.

use egui::{Grid, Ui};
use top_host_api::pcfx_timing::{PcfxBusRegion, PcfxElapsed, PcfxTimingView};

use crate::debugger::hardware::table_header;

pub(super) fn show(ui: &mut Ui, view: &PcfxTimingView) {
    ui.label(format!(
        "I-cache {} · {}/128 entries · {}/256 sub-blocks",
        if view.cache_enabled {
            "enabled"
        } else {
            "disabled"
        },
        view.cache_valid_entries,
        view.cache_valid_subblocks,
    ));
    ui.label(format!(
        "{} evictions · {} valid sub-blocks displaced",
        view.cache_evictions, view.cache_evicted_subblocks,
    ));
    if let Some(receipt) = view.receipt {
        ui.monospace(format!(
            "${:08X} · Grant {} · {} {}",
            receipt.address,
            receipt.grant.edge,
            if receipt.applied {
                "Applied"
            } else {
                "Scheduled effect"
            },
            receipt.effect.edge,
        ));
    }
    ui.weak(format!(
        "Unpaired bus effects {} · Unpaired IRQs {} · Timeline gaps {}",
        view.bus_gaps, view.irq_gaps, view.timeline_gaps,
    ));

    ui.separator();
    ui.strong("Bus waits");
    ui.weak("Grant to application, in reference ticks");
    Grid::new("pcfx_bus_waits").striped(true).show(ui, |ui| {
        table_header(ui, &["Region", "Beats", "Total ticks", "Max ticks"]);
        for &(region, timing) in &view.waits {
            ui.label(region_name(region));
            counts(ui, timing);
        }
    });

    ui.separator();
    ui.strong("IRQ latency");
    ui.weak("CPU pin assertion to first acceptance, in reference ticks");
    Grid::new("pcfx_irq_latency").striped(true).show(ui, |ui| {
        table_header(ui, &["Level", "Accepts", "Total ticks", "Max ticks"]);
        for &(level, timing) in &view.irq_latency {
            ui.monospace(level.to_string());
            counts(ui, timing);
        }
    });
}

fn counts(ui: &mut Ui, timing: PcfxElapsed) {
    ui.monospace(timing.count.to_string());
    ui.monospace(timing.total_ticks.to_string());
    ui.monospace(timing.max_ticks.to_string());
    ui.end_row();
}

const fn region_name(region: PcfxBusRegion) -> &'static str {
    match region {
        PcfxBusRegion::Dram => "Main RAM",
        PcfxBusRegion::DramHole => "Main RAM hole",
        PcfxBusRegion::Bios => "BIOS",
        PcfxBusRegion::InternalBackup => "Internal backup RAM",
        PcfxBusRegion::FxBmp => "FX-BMP",
        PcfxBusRegion::ChipIo => "Chip device ports",
        PcfxBusRegion::ControlIo => "Board control ports",
        PcfxBusRegion::UnmappedIo => "Unmapped I/O",
        PcfxBusRegion::ApertureRead => "Data aperture reads",
        PcfxBusRegion::ApertureWrite => "Data aperture writes",
        PcfxBusRegion::Expansion => "Expansion",
        PcfxBusRegion::Open => "Unmapped",
    }
}
