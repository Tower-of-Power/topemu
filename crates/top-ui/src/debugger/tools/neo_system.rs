// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge system debugger panel: hard DIPs by class, backup RAM
//! (soft DIPs & bookkeeping), uPD4990A RTC, JEIDA memory-card inspector (saves
//! per NGH), banks / active slot / generic protection state, and
//! debugger-only Debug DIPs (T-NEO-DBG6, #944).

use crate::{
    debugger::{
        Command,
        hardware::{bit, on_off, table_header},
    },
    design::text,
};
use egui::{Button, Grid, TextEdit, Ui};
use top_host_api::{
    NeoBackupDebug, NeoCabinetDebug, NeoCardDebug, NeoDebugDipsDebug, NeoDipClass, NeoDipsDebug,
    NeoLatchIrqDebug, NeoProtectionDebug, NeoRtcDebug, NeoRtcPolicy, NeoSystemDebug,
    WorkspaceCommand as Action,
};

const LIVE_DIP_MASK: u8 = 0xc0;

/// Stateful UI controller for the Neo Geo cartridge system debugger panel.
pub struct NeoSystemPanel {
    debug_dip_hex: [String; 2],
}

impl Default for NeoSystemPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl NeoSystemPanel {
    #[must_use]
    pub fn new() -> Self {
        Self {
            debug_dip_hex: [String::from("00"), String::from("00")],
        }
    }

    /// Draw the Neo Geo cartridge system panel and return any workspace command.
    #[allow(clippy::too_many_lines)] // One panel presenting DIPs, backup RAM, RTC, card, banks, protection and Debug DIPs.
    pub fn show(&mut self, ui: &mut Ui, view: &NeoSystemDebug) -> Option<Command> {
        let mut action: Option<Action> = None;

        ui.label(text::title("Neo Geo system"));
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!(
                "{} · tick {} · Slot {}/{} · {} Hz",
                view.board_name,
                view.cut.edge,
                view.banks.active_slot + 1,
                view.banks.slot_count,
                view.tick_hz,
            ));
        });

        ui.separator();
        latch_irq_section(ui, &view.latch_irq);

        ui.separator();
        if let Some(next_dips) = dips_section(ui, view.dips.as_ref()) {
            action = Some(Action::NeoSystemLiveDips(next_dips));
        }

        ui.separator();
        if let Some(values) = self.debug_dips_section(ui, &view.debug_dips) {
            action = Some(Action::NeoSystemDebugDips(values));
        }

        ui.separator();
        cabinet_and_backup_section(ui, view.cabinet.as_ref(), view.backup.as_ref());

        ui.separator();
        rtc_section(ui, view.rtc.as_ref());

        ui.separator();
        card_section(ui, &view.card);

        ui.separator();
        banks_and_protection_section(ui, &view.banks, &view.protection);

        action.map(Command::Workspace)
    }

    fn debug_dips_section(
        &mut self,
        ui: &mut Ui,
        debug_dips: &NeoDebugDipsDebug,
    ) -> Option<[u8; 2]> {
        let mut write = None;
        ui.label(text::title("Debug DIPs ($00010E)"));
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "Debugger-only guest-RAM write. Goes through the session gate and invalidates integrity claims.",
        );
        let Some(ptr) = debug_dips.pointer else {
            ui.weak("No valid work-RAM pointer at cartridge header $00010E.");
            return None;
        };
        let current = debug_dips.values.map_or_else(
            || String::from("unavailable"),
            |[b0, b1]| format!("${b0:02X} ${b1:02X}"),
        );
        ui.monospace(format!(
            "Pointer: ${ptr:06X} · Current: {current} · Gate: {}",
            if debug_dips.session_gated {
                "session-gated"
            } else {
                "ungated"
            }
        ));
        ui.horizontal_wrapped(|ui| {
            ui.label("Byte 0");
            ui.add(
                TextEdit::singleline(&mut self.debug_dip_hex[0])
                    .hint_text("00")
                    .desired_width(40.0),
            );
            ui.label("Byte 1");
            ui.add(
                TextEdit::singleline(&mut self.debug_dip_hex[1])
                    .hint_text("00")
                    .desired_width(40.0),
            );
            let parsed = (
                parse_hex_byte(&self.debug_dip_hex[0]),
                parse_hex_byte(&self.debug_dip_hex[1]),
            );
            let ready = parsed.0.is_some() && parsed.1.is_some();
            if ui
                .add_enabled(ready, Button::new("Write debug DIPs"))
                .clicked()
                && let (Some(b0), Some(b1)) = parsed
            {
                write = Some([b0, b1]);
            }
        });
        write
    }
}

fn latch_irq_section(ui: &mut Ui, state: &NeoLatchIrqDebug) {
    ui.label(text::title("System latch, IRQ & watchdog"));
    ui.monospace(format!(
        "Latch ${:02X} · Shadow {} · Vectors {} · Fix/Z80 {} · SRAM W {} · Palette bank {}",
        state.latch_bits,
        on_off(state.shadow),
        if state.cartridge_vectors {
            "Cartridge"
        } else {
            "BIOS"
        },
        if state.cartridge_source {
            "Cartridge"
        } else {
            "Board"
        },
        on_off(state.sram_writable),
        u8::from(state.palette_bank),
    ));
    ui.monospace(format!(
        "IRQ flops ${:02X} · IPL {} · Watchdog due {}",
        state.irq_flops, state.irq_level, state.watchdog_due,
    ));
}

fn dips_section(ui: &mut Ui, dips: Option<&NeoDipsDebug>) -> Option<u8> {
    ui.label(text::title("Hard DIP switches"));
    let Some(dips) = dips else {
        ui.weak("AES has no hard DIP switches.");
        return None;
    };
    let mut updated = None;
    ui.monospace(format!(
        "Live byte: ${:02X} · Boot byte: ${:02X} (active low: 0 = ON)",
        dips.raw, dips.boot_raw,
    ));
    ui.weak("Only Free play (SW7) and Freeze (SW8) are live inputs; SW1–SW6 require a restart.");
    Grid::new("neogeo_hard_dips").striped(true).show(ui, |ui| {
        table_header(ui, &["SW", "Bit", "Switch", "Class", "State", "Boot"]);
        for sw in dips.switches {
            ui.monospace(format!("{}", sw.switch_num));
            ui.monospace(format!("{}", sw.bit));
            ui.label(sw.name);
            ui.label(match sw.class {
                NeoDipClass::Live => "Live",
                NeoDipClass::Boot => "Boot",
            });
            match sw.class {
                NeoDipClass::Live => {
                    let mut on = sw.on;
                    let label = format!("SW{} {}", sw.switch_num, if sw.on { "ON" } else { "OFF" });
                    if ui.checkbox(&mut on, label).changed() {
                        let mask = 1u8 << sw.bit;
                        let next = if on {
                            dips.raw & !mask
                        } else {
                            dips.raw | mask
                        };
                        updated = Some((dips.boot_raw & !LIVE_DIP_MASK) | (next & LIVE_DIP_MASK));
                    }
                }
                NeoDipClass::Boot => {
                    ui.monospace(if sw.on { "ON" } else { "OFF" });
                }
            }
            ui.monospace(if sw.boot_on { "ON" } else { "OFF" });
            ui.end_row();
        }
    });
    updated
}

fn cabinet_and_backup_section(
    ui: &mut Ui,
    cabinet: Option<&NeoCabinetDebug>,
    backup: Option<&NeoBackupDebug>,
) {
    ui.label(text::title("Cabinet & backup RAM"));
    let (Some(cab), Some(bak)) = (cabinet, backup) else {
        ui.weak("AES has no cabinet outputs or backup RAM.");
        return;
    };
    ui.monospace(format!(
        "Coins ${:02X} · Service {} · Test {} · Fit lockouts {} / extra coins {}",
        cab.coins,
        bit(cab.service),
        bit(cab.test),
        on_off(cab.fit_lockouts),
        on_off(cab.fit_extra_coins),
    ));
    ui.monospace(format!(
        "Counter 1: {} (coil {}) · Lockout 1: {} · Counter 2: {} (coil {}) · Lockout 2: {}",
        cab.counts[0],
        bit(cab.coil[0]),
        on_off(cab.lockout[0]),
        cab.counts[1],
        bit(cab.coil[1]),
        on_off(cab.lockout[1]),
    ));
    ui.weak("BIOS-defined backup RAM layout (single-source wiki, U-2452).");
    ui.monospace(format!(
        "Signature: {} · Credits BCD P1 ${:02X} P2 ${:02X} · Date {:02X}-{:02X}-{:02X} (wd {:02X}) · Slot {} · Marquee ${:02X}",
        if bak.signature_present { "present" } else { "empty" },
        bak.credits_bcd[0],
        bak.credits_bcd[1],
        bak.date_bytes[0],
        bak.date_bytes[1],
        bak.date_bytes[2],
        bak.date_bytes[3],
        bak.selected_slot,
        bak.marquee_state,
    ));
    ui.monospace(format!(
        "Bookkeeping ($D08320..$D0A49F): {} · Prefix: {}",
        if bak.bookkeeping_nonzero {
            "populated"
        } else {
            "empty"
        },
        hex_bytes(&bak.bookkeeping_prefix[..8]),
    ));
    Grid::new("neogeo_backup_slots")
        .striped(true)
        .show(ui, |ui| {
            table_header(
                ui,
                &["Slot", "NGH", "Block", "Start date", "Name", "Soft DIPs"],
            );
            for slot in &bak.slots {
                ui.monospace(format!("{}", slot.slot));
                ui.monospace(format!("${:04X}", slot.ngh));
                ui.monospace(format!("${:04X}", slot.block));
                ui.monospace(format!(
                    "{:02X}-{:02X}-{:02X}/{:02X}",
                    slot.start_date[0], slot.start_date[1], slot.start_date[2], slot.start_date[3]
                ));
                ui.label(if slot.game_name.is_empty() {
                    "—"
                } else {
                    slot.game_name.as_str()
                });
                ui.monospace(hex_bytes(&slot.soft_dips[..8]));
                ui.end_row();
            }
        });
}

fn rtc_section(ui: &mut Ui, rtc: Option<&NeoRtcDebug>) {
    ui.label(text::title("RTC (uPD4990A)"));
    let Some(rtc) = rtc else {
        ui.weak("AES has no uPD4990A calendar chip.");
        return;
    };
    let policy = match rtc.policy {
        NeoRtcPolicy::Fixed => "Fixed",
        NeoRtcPolicy::Virgin => "Virgin",
        NeoRtcPolicy::Retained => "Retained",
    };
    let weekday = match rtc.weekday {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        6 => "Sat",
        _ => "?",
    };
    ui.monospace(format!(
        "Date {:02}-{:02}-{:02} ({weekday}) {:02}:{:02}:{:02} · Policy {policy} · Synced {}",
        rtc.year, rtc.month, rtc.day, rtc.hour, rtc.minute, rtc.second, rtc.synced,
    ));
    ui.monospace(format!(
        "Cmd ${:X} · Mode {} · Pulse {} (interval {}) · Shift ${:012X}",
        rtc.command, rtc.mode, rtc.pulse_kind, rtc.interval, rtc.shift_register,
    ));
    ui.monospace(format!(
        "Held {} · Test {} · TP {} · DATA OUT {} · Pins ${:X}",
        on_off(rtc.held),
        on_off(rtc.test_mode),
        bit(rtc.tp_high),
        bit(rtc.data_out_high),
        rtc.pins,
    ));
}

fn card_section(ui: &mut Ui, card: &NeoCardDebug) {
    ui.label(text::title("Memory card (2 KiB JEIDA)"));
    let region = match card.region {
        0 => "Japan (0)",
        1 => "USA (1)",
        2 => "Europe (2)",
        _ => "Other",
    };
    ui.monospace(format!(
        "Inserted {} · WP {} · Bank {} · Q2 lock1 {} · Q3 lock2 {} · Writable {} · Space {}",
        on_off(card.inserted),
        on_off(card.write_protected),
        card.bank,
        bit(card.lock1_q2),
        bit(card.lock2_q3),
        on_off(card.writable),
        if card.normal_space_q4 {
            "Normal (Q4=1)"
        } else {
            "Attribute (Q4=0)"
        },
    ));
    ui.monospace(format!(
        "Size word ${:04X} · FAT csum ${:02X}/${:02X} · User {} ({}) · Region {region} · Free entries {}",
        card.size_word,
        card.fat_checksums[0],
        card.fat_checksums[1],
        if card.user_name.is_empty() {
            "—"
        } else {
            card.user_name.as_str()
        },
        card.user_name_flag,
        card.free_entries,
    ));
    ui.weak("BIOS-defined header/directory (single-source wiki). FAT offsets are not decoded.");
    if card.saves_by_ngh.is_empty() {
        ui.weak("No saves present in card directory.");
        return;
    }
    Grid::new("neogeo_card_saves").striped(true).show(ui, |ui| {
        table_header(ui, &["NGH", "Save numbers", "First blocks"]);
        for group in &card.saves_by_ngh {
            ui.monospace(format!("${:04X}", group.ngh));
            let nums: Vec<String> = group
                .saves
                .iter()
                .map(|s| format!("{}", s.save_number))
                .collect();
            let blocks: Vec<String> = group
                .saves
                .iter()
                .map(|s| format!("${:02X}", s.first_block))
                .collect();
            ui.monospace(nums.join(", "));
            ui.monospace(blocks.join(", "));
            ui.end_row();
        }
    });
}

fn banks_and_protection_section(
    ui: &mut Ui,
    banks: &top_host_api::NeoBanksDebug,
    protection: &NeoProtectionDebug,
) {
    ui.label(text::title("Banks, active slot & protection"));
    ui.monospace(format!(
        "Cartridge {} · Slot {}/{} · P bank {} (base ${:06X}) · Fix {} (banking: {})",
        if banks.cartridge_present {
            "fitted"
        } else {
            "empty"
        },
        banks.active_slot + 1,
        banks.slot_count,
        banks.p_bank,
        banks.p_bank_base,
        if banks.fix_source_cartridge {
            "Cartridge S"
        } else {
            "Board SFIX"
        },
        banks.fix_bank,
    ));
    ui.monospace(format!(
        "Z80 banks: $F000={} · $E000={} · $C000={} · $8000={}",
        banks.z80_banks[0], banks.z80_banks[1], banks.z80_banks[2], banks.z80_banks[3],
    ));
    if let Some(status) = banks.link_status {
        ui.monospace(format!("Multi-play link window status: ${status:02X}"));
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(text::label("Protection:"));
        ui.monospace(&protection.chip);
        if let Some(summary) = &protection.summary {
            ui.weak(summary);
        }
    });
    if protection.fields.is_empty() {
        ui.weak("No active runtime protection device.");
        return;
    }
    Grid::new("neogeo_protection_fields")
        .striped(true)
        .show(ui, |ui| {
            table_header(ui, &["Field", "Value"]);
            for f in &protection.fields {
                ui.label(&f.label);
                ui.monospace(&f.value);
                ui.end_row();
            }
        });
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_hex_byte(text: &str) -> Option<u8> {
    let trimmed = text.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .or_else(|| trimmed.strip_prefix('$'))
        .unwrap_or(trimmed);
    if hex.is_empty() || hex.len() > 2 {
        return None;
    }
    u8::from_str_radix(hex, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_bytes_with_optional_prefix() {
        assert_eq!(parse_hex_byte("00"), Some(0x00));
        assert_eq!(parse_hex_byte("ff"), Some(0xff));
        assert_eq!(parse_hex_byte("$5A"), Some(0x5a));
        assert_eq!(parse_hex_byte("0x0f"), Some(0x0f));
        assert_eq!(parse_hex_byte(""), None);
        assert_eq!(parse_hex_byte("100"), None);
        assert_eq!(parse_hex_byte("zz"), None);
    }
}
