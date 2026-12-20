// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color cartridge mapper debugger panel (`#832`).
//!
//! Displays active ROM/RAM/VRAM/WRAM banks, RAM enable, and capability-gated
//! hardware sections (live & latched RTC, serial EEPROM, accelerometer/camera/IR
//! sensor, MBC6 split-bank flash, rumble) — each rendered only when the mounted
//! cartridge reports that capability via `CartInspect`.

use crate::{
    debugger::hardware::{bit, on_off, table_header},
    design::text,
};
use egui::{Grid, Ui};
use top_host_api::{
    GbMapperDebug, GbMapperEepromDebug, GbMapperMbc6Debug, GbMapperRtcDebug, GbMapperSensorDebug,
};

/// Render the read-only Game Boy cartridge mapper panel.
pub(super) fn show(ui: &mut Ui, view: &GbMapperDebug) {
    ui.label(text::title("Game Boy mapper & cartridge"));
    ui.monospace(format!(
        "{} · tick {} · {} × 16 KiB ROM banks{}",
        view.mapper_name,
        view.cut.edge,
        view.rom_bank_count,
        if view.features.battery {
            " · Battery"
        } else {
            ""
        },
    ));

    ui.separator();
    banks_section(ui, view);

    if let Some(mbc6) = view.mbc6 {
        ui.separator();
        mbc6_section(ui, mbc6);
    }

    if let Some(active) = view.rumble_active {
        ui.separator();
        ui.label(text::title("Rumble"));
        ui.monospace(format!("Motor: {}", if active { "Active" } else { "Off" }));
    }

    if let Some(rtc) = view.rtc {
        ui.separator();
        rtc_section(ui, rtc);
    }

    if let Some(eeprom) = &view.eeprom {
        ui.separator();
        eeprom_section(ui, eeprom);
    }

    if let Some(sensor) = view.sensor {
        ui.separator();
        sensor_section(ui, sensor);
    }
}

fn banks_section(ui: &mut Ui, view: &GbMapperDebug) {
    ui.label(text::title("Active banks & RAM enable"));
    Grid::new("gb_mapper_banks").striped(true).show(ui, |ui| {
        table_header(ui, &["Region", "Window", "Active bank", "Status"]);

        ui.label("ROM0");
        ui.monospace("$0000–$3FFF");
        ui.monospace(format_bank(view.active_rom_banks[0]));
        ui.monospace(format!("of {}", view.rom_bank_count));
        ui.end_row();

        ui.label("ROMX");
        ui.monospace("$4000–$7FFF");
        ui.monospace(format_bank(view.active_rom_banks[1]));
        ui.monospace(format!("of {}", view.rom_bank_count));
        ui.end_row();

        ui.label("VRAM");
        ui.monospace("$8000–$9FFF");
        ui.monospace(format!("${:02X}", view.vram_bank));
        ui.monospace(format!("of {}", view.vram_bank_count));
        ui.end_row();

        ui.label("WRAMX");
        ui.monospace("$D000–$DFFF");
        ui.monospace(format!("${:02X}", view.wram_bank));
        ui.monospace(format!("of {}", view.wram_bank_count));
        ui.end_row();

        ui.label("Cart RAM");
        ui.monospace("$A000–$BFFF");
        ui.monospace(
            view.active_ram_bank
                .map_or_else(|| String::from("—"), |bank| format!("${bank:02X}")),
        );
        ui.monospace(format!(
            "{} · {} B",
            if view.ram_enabled {
                "Enabled"
            } else {
                "Disabled"
            },
            view.sram_bytes,
        ));
        ui.end_row();
    });
}

fn mbc6_section(ui: &mut Ui, mbc6: GbMapperMbc6Debug) {
    ui.label(text::title("MBC6 split banks & NOR flash"));
    ui.monospace(format!(
        "ROM/Flash A ($4000–$5FFF): ${:02X} · B ($6000–$7FFF): ${:02X}",
        mbc6.rom_banks[0], mbc6.rom_banks[1],
    ));
    ui.monospace(format!(
        "SRAM A ($A000–$AFFF): ${:02X} · B ($B000–$BFFF): ${:02X}",
        mbc6.ram_banks[0], mbc6.ram_banks[1],
    ));
    ui.monospace(format!(
        "Flash: {} KiB · Sector 0 protected: {}",
        mbc6.flash_bytes / 1024,
        on_off(mbc6.sector_zero_protected),
    ));
}

fn rtc_section(ui: &mut Ui, rtc: GbMapperRtcDebug) {
    ui.label(text::title("Real-time clock (RTC)"));
    match rtc {
        GbMapperRtcDebug::Mbc3 {
            live,
            latched,
            phase,
        } => {
            ui.monospace(format!("Sub-second phase: {phase} / 16777216 ticks"));
            Grid::new("gb_mapper_rtc_mbc3")
                .striped(true)
                .show(ui, |ui| {
                    table_header(ui, &["Shadow", "Clock", "Days", "HALT", "Carry", "Raw"]);
                    show_mbc3_row(ui, "Live", live);
                    show_mbc3_row(ui, "Latched", latched);
                });
        }
        GbMapperRtcDebug::Huc3 {
            live_minutes,
            live_days,
            latched_minutes,
            latched_days,
            mode,
        } => {
            ui.monospace(format!("HuC3 mode: ${mode:X}"));
            Grid::new("gb_mapper_rtc_huc3")
                .striped(true)
                .show(ui, |ui| {
                    table_header(ui, &["Shadow", "Time", "Minutes", "Days"]);
                    ui.label("Live");
                    ui.monospace(format_huc3_clock(live_minutes));
                    ui.monospace(format!("{live_minutes}"));
                    ui.monospace(format!("{live_days}"));
                    ui.end_row();

                    ui.label("Latched");
                    ui.monospace(format_huc3_clock(latched_minutes));
                    ui.monospace(format!("{latched_minutes}"));
                    ui.monospace(format!("{latched_days}"));
                    ui.end_row();
                });
        }
        GbMapperRtcDebug::Tama5 {
            second,
            minute,
            hour,
            day,
            month,
            year,
            weekday,
            timer_enabled,
            hour_24,
        } => {
            let wd = match weekday {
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
                "TC8521AM: {year:02}-{month:02}-{day:02} ({wd}) {hour:02}:{minute:02}:{second:02}"
            ));
            ui.monospace(format!(
                "Timer: {} · Mode: {}",
                on_off(timer_enabled),
                if hour_24 { "24h" } else { "12h" },
            ));
        }
    }
}

fn show_mbc3_row(ui: &mut Ui, label: &str, regs: [u8; 5]) {
    ui.label(label);
    ui.monospace(format_mbc3_clock(regs));
    ui.monospace(format!("{}", GbMapperRtcDebug::mbc3_days(regs)));
    ui.monospace(on_off(GbMapperRtcDebug::mbc3_halted(regs)));
    ui.monospace(on_off(GbMapperRtcDebug::mbc3_carry(regs)));
    ui.monospace(format_hex_bytes(&regs));
    ui.end_row();
}

fn eeprom_section(ui: &mut Ui, eeprom: &GbMapperEepromDebug) {
    ui.label(text::title("Serial EEPROM"));
    ui.monospace(format!(
        "Chip: {} ({} B) · Dual gate: {}",
        eeprom_model_name(eeprom.capacity_bytes),
        eeprom.capacity_bytes,
        if eeprom.enabled {
            "Enabled"
        } else {
            "Disabled"
        },
    ));
    if let Some(pins) = eeprom.pins_raw {
        ui.monospace(format!(
            "Pins ($Ax8x = ${pins:02X}): CS={} CLK={} DI={} DO={}",
            bit(pins & 0x80 != 0),
            bit(pins & 0x40 != 0),
            bit(pins & 0x02 != 0),
            bit(pins & 0x01 != 0),
        ));
    } else {
        ui.weak("Enable both MBC7 RAM gates ($0A / $40) to inspect live serial pins.");
    }
    if !eeprom.preview.is_empty() {
        let len = eeprom.preview.len().min(16);
        ui.monospace(format!(
            "Bytes $00..${:02X}: {}",
            len - 1,
            format_hex_bytes(&eeprom.preview[..len]),
        ));
    }
}

fn sensor_section(ui: &mut Ui, sensor: GbMapperSensorDebug) {
    ui.label(text::title("Cartridge sensor"));
    match sensor {
        GbMapperSensorDebug::Accelerometer {
            tilt_x,
            tilt_y,
            latched_x,
            latched_y,
        } => {
            ui.monospace(format!(
                "ADXL202E input (1/8192 g): X={tilt_x} · Y={tilt_y}"
            ));
            let latched = match (latched_x, latched_y) {
                (Some(x), Some(y)) => format!("X=${x:04X} · Y=${y:04X}"),
                _ => String::from("unavailable (RAM gate disabled)"),
            };
            ui.monospace(format!("Latched ADC: {latched}"));
        }
        GbMapperSensorDebug::Camera {
            regs_mapped,
            capturing,
            capture_m_cycles,
            has_host_frame,
            capture_reg,
            gain_edge,
            exposure,
            edge_inv,
            zero_cal,
        } => {
            ui.monospace(format!(
                "M64282FP · Window: {} · State: {} · Host frame: {}",
                if regs_mapped { "CAM regs" } else { "SRAM" },
                if capturing {
                    format!("Capturing ({capture_m_cycles} M-cycles left)")
                } else {
                    String::from("Idle")
                },
                if has_host_frame {
                    "supplied"
                } else {
                    "fallback"
                },
            ));
            ui.monospace(format!(
                "CAPTURE=${capture_reg:02X} · GAIN_EDGE=${gain_edge:02X} · EXP=${exposure:04X} · EDGE_INV=${edge_inv:02X} · ZERO_CAL=${zero_cal:02X}"
            ));
        }
        GbMapperSensorDebug::Infrared {
            mode,
            ir_out,
            ir_in,
            speaker_capable,
        } => {
            ui.monospace(format!(
                "Infrared · Mode ${mode:X} · LED={} · RX={}{}",
                on_off(ir_out),
                if ir_in { "Light" } else { "Dark" },
                if speaker_capable {
                    " · Piezo speaker fitted"
                } else {
                    ""
                },
            ));
        }
    }
}

fn format_bank(bank: u16) -> String {
    if bank > 0xff {
        format!("${bank:03X}")
    } else {
        format!("${bank:02X}")
    }
}

fn format_mbc3_clock(regs: [u8; 5]) -> String {
    format!("{:02}:{:02}:{:02}", regs[2], regs[1], regs[0])
}

fn format_huc3_clock(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

const fn eeprom_model_name(capacity_bytes: usize) -> &'static str {
    match capacity_bytes {
        256 => "93LC56",
        512 => "93LC66",
        _ => "Microwire EEPROM",
    }
}

fn format_hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bank_clock_and_eeprom_labels() {
        assert_eq!(format_bank(0x01), "$01");
        assert_eq!(format_bank(0x1ff), "$1FF");
        assert_eq!(format_mbc3_clock([5, 9, 14, 0, 0]), "14:09:05");
        assert_eq!(format_huc3_clock(135), "02:15");
        assert_eq!(eeprom_model_name(256), "93LC56");
        assert_eq!(eeprom_model_name(512), "93LC66");
        assert_eq!(format_hex_bytes(&[0x0a, 0xff]), "0A FF");
    }
}
