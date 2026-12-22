// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 write-shadow labels and the bank/interrupt rows of the shared profiler.

use std::collections::BTreeMap;

use egui::Ui;
use top_host_api::{A5200Interrupt, A5200InterruptProfile, ProfileCost, ProfileCpu};
use top_i18n::t;

pub(crate) fn shadow_label(name: &str) -> Option<String> {
    Some(match name {
        "GTIA write shadow" => t!("debug-a5200-gtia-shadow"),
        "ANTIC write shadow" => t!("debug-a5200-antic-shadow"),
        "POKEY write shadow" => t!("debug-a5200-pokey-shadow"),
        _ => return None,
    })
}

pub(in crate::debugger::tools) fn profile(
    ui: &mut Ui,
    cpu: &ProfileCpu,
    handlers: &[A5200InterruptProfile],
) {
    let mut banks: BTreeMap<Option<u16>, ProfileCost> = BTreeMap::new();
    for row in &cpu.pcs {
        let cost = banks.entry(row.address.bank).or_default();
        cost.ticks = cost.ticks.saturating_add(row.cost.ticks);
        cost.executions = cost.executions.saturating_add(row.cost.executions);
    }
    ui.collapsing(t!("debug-a5200-profile-banks"), |ui| {
        for (bank, cost) in banks {
            let name =
                bank.map_or_else(|| t!("debug-a5200-unbanked"), |bank| format!("${bank:02X}"));
            ui.label(t!(
                "debug-a5200-bank-cost",
                name = name,
                instructions = cost.executions,
                ticks = cost.ticks
            ));
        }
    });
    ui.collapsing(t!("debug-a5200-profile-interrupts"), |ui| {
        for row in handlers {
            let region = row
                .entry
                .bank
                .map_or_else(String::new, |bank| format!("${bank:02X}:"));
            let address = format!("{region}${:04X}", row.entry.pc);
            // These are hardware signal and chip names.
            let name = match row.source {
                A5200Interrupt::Dli => "DLI NMI",
                A5200Interrupt::Vbi => "VBI NMI",
                A5200Interrupt::Pokey => "POKEY IRQ",
                A5200Interrupt::Nmi => "NMI",
            };
            ui.label(t!(
                "debug-a5200-handler-cost",
                source = name,
                address = address,
                entries = row.entries,
                ticks = row.inclusive.ticks
            ));
        }
    });
}
