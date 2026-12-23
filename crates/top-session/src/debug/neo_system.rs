// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge system panel projection (`System<NeoGeo>`) and additive
//! protection-chip view builder (T-NEO-DBG6, #944).
//!
//! Matches the extension pattern of [`crate::cartridge_lspc_view`] and
//! [`crate::cartridge_ym2610_view`] while `System<NeoGeo>` awaits its full
//! session wrapper (`F-NG-SESSION`, #897). When `NeoGeoSession` lands, its
//! `Probe` methods return [`cartridge_system_view`], gate
//! `neogeo_write_debug_dips` through `admit_debug()`, set
//! `cold_boot_invalidated = true`, and delegate to
//! `System::neogeo_debug_write_debug_dips`.

use alloc::{format, string::String, vec, vec::Vec};

use top_core::neogeo::prelude::*;
use top_core::neogeo::{
    Board, FixBank, Kof98OverlayState, NeoGeo, NeoGeoFixSource, NeoGeoProtectionView, RtcPolicy,
    SmaDevice, inspect,
    rtc::{Mode as RtcMode, PulseKind, RTC_DATA_OUT, RTC_TP},
};
use top_core::{DebugWriteMemoryError, System};
use top_host_api::{
    DebugError, NeoBackupDebug, NeoBackupSlotDebug, NeoBanksDebug, NeoCabinetDebug, NeoCardDebug,
    NeoCardNghGroup, NeoCardSaveEntry, NeoDebugDipsDebug, NeoDipClass, NeoDipSwitch, NeoDipsDebug,
    NeoLatchIrqDebug, NeoProtectionDebug, NeoProtectionField, NeoProtectionFieldKind, NeoRtcDebug,
    NeoRtcPolicy, NeoSystemDebug,
};

/// Convert a core [`NeoGeoProtectionView`] into the generic, additive
/// [`NeoProtectionDebug`] consumed by the debugger panel.
///
/// New runtime protection devices (such as SMA and PVC) add one arm here and
/// keep UI and `top-host-api` contracts unchanged.
#[allow(clippy::too_many_lines)] // Projects all current protection devices additively.
#[must_use]
pub fn cartridge_protection_view(protection: NeoGeoProtectionView) -> NeoProtectionDebug {
    match protection {
        NeoGeoProtectionView::None => NeoProtectionDebug {
            chip: String::from("None"),
            summary: None,
            fields: Vec::new(),
        },
        NeoGeoProtectionView::ProCt0 {
            shift_register,
            load,
            even,
            h,
        } => NeoProtectionDebug {
            chip: String::from("PRO-CT0"),
            summary: Some(String::from("ALPHA-8921 / SNK-9201")),
            fields: vec![
                field(
                    "Shift register",
                    format!("${shift_register:08X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                bool_field("LOAD (A1)", load),
                bool_field("EVEN (A2)", even),
                bool_field("H (A3)", h),
            ],
        },
        NeoGeoProtectionView::Kof98Overlay { state } => {
            let mode = match state {
                Kof98OverlayState::Default => "Default (P ROM)",
                Kof98OverlayState::Challenge => "Challenge ($00C2, $00FD)",
                Kof98OverlayState::Header => "Header (NEO-)",
            };
            NeoProtectionDebug {
                chip: String::from("KOF98 overlay"),
                summary: Some(String::from(mode)),
                fields: vec![field("Overlay mode", mode, NeoProtectionFieldKind::Text)],
            }
        }
        NeoGeoProtectionView::MslugxSerial {
            command,
            counter,
            workram_hack_enabled,
            workram_hack_fired,
        } => NeoProtectionDebug {
            chip: String::from("Metal Slug X serial"),
            summary: Some(String::from(if workram_hack_enabled {
                "HACK-0028 enabled"
            } else {
                "HACK-0028 disabled"
            })),
            fields: vec![
                field(
                    "Command",
                    format!("${command:04X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                field(
                    "Counter",
                    format!("{counter}"),
                    NeoProtectionFieldKind::Decimal,
                ),
                bool_field("HACK-0028 enabled", workram_hack_enabled),
                bool_field("HACK-0028 fired", workram_hack_fired),
            ],
        },
        NeoGeoProtectionView::CartRam8K {
            bytes,
            nonzero_bytes,
        } => NeoProtectionDebug {
            chip: String::from("BrezzaSoft 8K RAM"),
            summary: Some(format!("{bytes} bytes battery-backed ($200000-$201FFF)")),
            fields: vec![
                field(
                    "RAM size",
                    format!("{bytes}"),
                    NeoProtectionFieldKind::Decimal,
                ),
                field(
                    "Non-zero bytes",
                    format!("{nonzero_bytes}"),
                    NeoProtectionFieldKind::Decimal,
                ),
            ],
        },
        NeoGeoProtectionView::VlinerIo {
            cart_ram_bytes,
            nonzero_bytes,
            panel,
            aux,
        } => NeoProtectionDebug {
            chip: String::from("BrezzaSoft 8K RAM + V-Liner I/O"),
            summary: Some(String::from(
                "Battery RAM ($200000-$201FFF) + ports ($280000, $2C0000)",
            )),
            fields: vec![
                field(
                    "RAM size",
                    format!("{cart_ram_bytes}"),
                    NeoProtectionFieldKind::Decimal,
                ),
                field(
                    "Non-zero bytes",
                    format!("{nonzero_bytes}"),
                    NeoProtectionFieldKind::Decimal,
                ),
                field(
                    "Panel ($280000)",
                    format!("${panel:04X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                field(
                    "Aux ($2C0000)",
                    format!("${aux:04X}"),
                    NeoProtectionFieldKind::Hex,
                ),
            ],
        },
        NeoGeoProtectionView::Sma {
            variant,
            rng,
            bank_index,
            bank_base,
            plain_latch_active,
        } => NeoProtectionDebug {
            chip: String::from("NEO-SMA"),
            summary: Some(String::from(variant.device_token())),
            fields: vec![
                field(
                    "ID",
                    format!("${:04X}", SmaDevice::ID_VALUE),
                    NeoProtectionFieldKind::Hex,
                ),
                field(
                    "RNG LFSR",
                    format!("${rng:04X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                field(
                    "Bank index",
                    format!("{bank_index}"),
                    NeoProtectionFieldKind::Decimal,
                ),
                field(
                    "Bank base",
                    format!("${bank_base:06X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                bool_field("Plain latch active", plain_latch_active),
            ],
        },
        NeoGeoProtectionView::Pvc {
            bank_base,
            unpack_input,
            unpack_gb,
            unpack_dr,
            pack_gb,
            pack_dr,
            pack_output,
            bank_regs,
        } => NeoProtectionDebug {
            chip: String::from("NEO-PVC"),
            summary: Some(format!("bank_base ${bank_base:06X}")),
            fields: vec![
                field(
                    "Bank base",
                    format!("${bank_base:06X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                field(
                    "Unpack in ($2FFFE0)",
                    format!("${unpack_input:04X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                field(
                    "Unpack G/B ($2FFFE2)",
                    format!("${unpack_gb:04X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                field(
                    "Unpack dark/R ($2FFFE4)",
                    format!("${unpack_dr:04X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                field(
                    "Pack G/B ($2FFFE8)",
                    format!("${pack_gb:04X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                field(
                    "Pack dark/R ($2FFFEA)",
                    format!("${pack_dr:04X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                field(
                    "Pack out ($2FFFEC)",
                    format!("${pack_output:04X}"),
                    NeoProtectionFieldKind::Hex,
                ),
                field(
                    "Bank regs ($2FFFF0..3)",
                    format!(
                        "${:02X} ${:02X} ${:02X} ${:02X}",
                        bank_regs[0], bank_regs[1], bank_regs[2], bank_regs[3]
                    ),
                    NeoProtectionFieldKind::Hex,
                ),
            ],
        },
    }
}

/// Map a core write error from `System::neogeo_debug_write_debug_dips` to the
/// host-facing [`DebugError`].
#[must_use]
pub const fn debug_dips_write_error(error: DebugWriteMemoryError) -> DebugError {
    match error {
        DebugWriteMemoryError::Provisional | DebugWriteMemoryError::Unavailable => {
            DebugError::Unavailable
        }
        DebugWriteMemoryError::Refused => DebugError::Refused,
        DebugWriteMemoryError::InvalidTarget => DebugError::InvalidTarget,
    }
}

/// Build the read-only [`NeoSystemDebug`] snapshot for a cartridge
/// `System<NeoGeo>` at the current cut.
#[allow(clippy::too_many_lines)] // Projects all system panel sections from one snapshot.
#[must_use]
pub fn cartridge_system_view(system: &System<NeoGeo>) -> NeoSystemDebug {
    let snap = system.neogeo_debug_system();
    let is_mvs = snap.board == Board::Mvs;
    let board_name = match snap.board {
        Board::Mvs => "Neo Geo MVS",
        Board::Aes => "Neo Geo AES",
    };

    let dips = is_mvs.then(|| {
        let switches = core::array::from_fn(|i| {
            let d = inspect::DIP_SWITCHES[i];
            let mask = 1u8 << d.bit;
            NeoDipSwitch {
                bit: d.bit,
                switch_num: d.switch_num,
                name: d.name,
                class: match d.class {
                    inspect::DipClass::Boot => NeoDipClass::Boot,
                    inspect::DipClass::Live => NeoDipClass::Live,
                },
                on: snap.dips & mask == 0,
                boot_on: snap.boot_dips & mask == 0,
            }
        });
        NeoDipsDebug {
            raw: snap.dips,
            boot_raw: snap.boot_dips,
            switches,
        }
    });

    let cabinet = snap.cabinet.map(|cab| NeoCabinetDebug {
        fit_lockouts: snap.fit.lockouts,
        fit_extra_coins: snap.fit.extra_coins,
        coil: [cab.coil(0), cab.coil(1)],
        counts: [cab.count(0), cab.count(1)],
        lockout: [cab.locked_out(0), cab.locked_out(1)],
        coins: snap.coins,
        service: snap.service,
        test: snap.test,
    });

    let backup = snap.backup_view.map(|b| NeoBackupDebug {
        signature_present: b.signature_present,
        signature: b.signature,
        credits_bcd: b.credits_bcd,
        cabinet_settings: b.cabinet_settings,
        date_bytes: b.date_bytes,
        selected_slot: b.selected_slot,
        marquee_state: b.marquee_state,
        slots: b
            .slots
            .into_iter()
            .map(|s| NeoBackupSlotDebug {
                slot: s.slot,
                ngh: s.ngh,
                block: s.block,
                start_date: s.start_date,
                soft_dips: s.soft_dips,
                game_name: s.game_name,
            })
            .collect(),
        bookkeeping_nonzero: b.bookkeeping_nonzero,
        bookkeeping_prefix: b.bookkeeping_prefix,
    });

    let rtc = snap.rtc.map(|chip| {
        let cal = chip.calendar();
        let mode = match chip.mode() {
            RtcMode::Hold => "Hold",
            RtcMode::Shift => "Shift",
            RtcMode::TimeSet => "Time set",
            RtcMode::TimeRead => "Time read",
        };
        let pulse_kind = match chip.pulse_kind() {
            PulseKind::Idle => "Idle",
            PulseKind::Wave => "Wave",
            PulseKind::Frozen => "Frozen",
        };
        NeoRtcDebug {
            policy: match snap.rtc_policy {
                RtcPolicy::Fixed => NeoRtcPolicy::Fixed,
                RtcPolicy::Virgin => NeoRtcPolicy::Virgin,
                RtcPolicy::Retained => NeoRtcPolicy::Retained,
            },
            year: cal.year,
            month: cal.month,
            day: cal.day,
            weekday: cal.weekday,
            hour: cal.hour,
            minute: cal.minute,
            second: cal.second,
            command: chip.command(),
            shift_register: chip.shift_register(),
            mode,
            pulse_kind,
            interval: chip.interval(),
            held: chip.held(),
            test_mode: chip.test_mode(),
            pins: chip.pins(),
            tp_high: snap.rtc_bits & RTC_TP != 0,
            data_out_high: snap.rtc_bits & RTC_DATA_OUT != 0,
            synced: chip.synced(),
        }
    });

    let card = NeoCardDebug {
        inserted: snap.card.inserted(),
        write_protected: snap.card.write_protected(),
        bank: snap.card.bank(),
        lock1_q2: snap.card_lock1_q2,
        lock2_q3: snap.card_lock2_q3,
        writable: snap.card_writable,
        normal_space_q4: snap.card_normal_space,
        size_word: snap.card_view.size_word,
        fat_checksums: snap.card_view.fat_checksums,
        user_name_flag: snap.card_view.user_name_flag,
        user_name: snap.card_view.user_name,
        magic: snap.card_view.magic,
        region: snap.card_view.region,
        saves_by_ngh: snap
            .card_view
            .saves_by_ngh
            .into_iter()
            .map(|g| NeoCardNghGroup {
                ngh: g.ngh,
                saves: g
                    .saves
                    .into_iter()
                    .map(|e| NeoCardSaveEntry {
                        save_number: e.save_number,
                        ngh: e.ngh,
                        first_block: e.first_block,
                    })
                    .collect(),
            })
            .collect(),
        free_entries: snap.card_view.free_entries,
    };

    let bp = snap.banks_protection;
    let banks = NeoBanksDebug {
        cartridge_present: bp.cartridge_present,
        active_slot: snap.active_slot,
        slot_count: snap.slot_count,
        p_bank: bp.p_bank,
        p_bank_base: u32::try_from(bp.p_bank_base).unwrap_or(u32::MAX),
        z80_banks: bp.z80_banks,
        fix_source_cartridge: matches!(snap.fix_source, NeoGeoFixSource::Cartridge),
        fix_bank: match bp.fix_bank {
            FixBank::None => "None",
            FixBank::PerLine => "Per line",
            FixBank::PerTile => "Per tile",
        },
        link_status: snap.cart_link_status,
    };

    let protection = cartridge_protection_view(bp.protection);

    NeoSystemDebug {
        cut: snap.cut,
        board_name,
        is_mvs,
        tick_hz: snap.tick_hz,
        latch_irq: NeoLatchIrqDebug {
            latch_bits: snap.latch_bits,
            shadow: snap.shadow,
            cartridge_vectors: snap.cartridge_vectors,
            cartridge_source: snap.cartridge_source,
            sram_writable: snap.sram_writable,
            palette_bank: snap.palette_bank,
            irq_flops: snap.irq_flops,
            irq_level: snap.irq_level,
            watchdog_due: snap.watchdog_due,
        },
        dips,
        cabinet,
        backup,
        rtc,
        card,
        banks,
        protection,
        debug_dips: NeoDebugDipsDebug {
            pointer: snap.debug_dip_ptr,
            values: snap.debug_dips,
            session_gated: true,
        },
    }
}

fn field(
    label: &'static str,
    value: impl Into<String>,
    kind: NeoProtectionFieldKind,
) -> NeoProtectionField {
    NeoProtectionField {
        label: String::from(label),
        value: value.into(),
        kind,
    }
}

fn bool_field(label: &'static str, value: bool) -> NeoProtectionField {
    field(
        label,
        if value { "High / Yes" } else { "Low / No" },
        NeoProtectionFieldKind::Bool,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protection_view_formats_all_current_devices_additively() {
        let none = cartridge_protection_view(NeoGeoProtectionView::None);
        assert_eq!(none.chip, "None");
        assert!(none.fields.is_empty());

        let ct0 = cartridge_protection_view(NeoGeoProtectionView::ProCt0 {
            shift_register: 0xdead_beef,
            load: true,
            even: false,
            h: true,
        });
        assert_eq!(ct0.chip, "PRO-CT0");
        assert_eq!(ct0.fields.len(), 4);
        assert_eq!(ct0.fields[0].value, "$DEADBEEF");

        let kof = cartridge_protection_view(NeoGeoProtectionView::Kof98Overlay {
            state: Kof98OverlayState::Header,
        });
        assert_eq!(kof.chip, "KOF98 overlay");
        assert_eq!(kof.fields.len(), 1);
        assert_eq!(kof.fields[0].value, "Header (NEO-)");

        let mslugx = cartridge_protection_view(NeoGeoProtectionView::MslugxSerial {
            command: 0x0fff,
            counter: 42,
            workram_hack_enabled: true,
            workram_hack_fired: true,
        });
        assert_eq!(mslugx.chip, "Metal Slug X serial");
        assert_eq!(mslugx.fields.len(), 4);
        assert_eq!(mslugx.fields[0].value, "$0FFF");
        assert_eq!(mslugx.fields[1].value, "42");

        let jockey = cartridge_protection_view(NeoGeoProtectionView::CartRam8K {
            bytes: 8192,
            nonzero_bytes: 17,
        });
        assert_eq!(jockey.chip, "BrezzaSoft 8K RAM");
        assert_eq!(jockey.fields.len(), 2);
        assert_eq!(jockey.fields[0].value, "8192");
        assert_eq!(jockey.fields[1].value, "17");

        let vliner = cartridge_protection_view(NeoGeoProtectionView::VlinerIo {
            cart_ram_bytes: 8192,
            nonzero_bytes: 3,
            panel: 0xfffe,
            aux: 0x0003,
        });
        assert_eq!(vliner.chip, "BrezzaSoft 8K RAM + V-Liner I/O");
        assert_eq!(vliner.fields.len(), 4);
        assert_eq!(vliner.fields[2].value, "$FFFE");
        assert_eq!(vliner.fields[3].value, "$0003");

        let sma = cartridge_protection_view(NeoGeoProtectionView::Sma {
            variant: top_core::neogeo::SmaVariant::Kof99,
            rng: 0x2345,
            bank_index: 32,
            bank_base: 0x69_8000,
            plain_latch_active: false,
        });
        assert_eq!(sma.chip, "NEO-SMA");
        assert_eq!(sma.summary.as_deref(), Some("sma-kof99"));
        assert_eq!(sma.fields.len(), 5);
        assert_eq!(sma.fields[0].value, "$9A37");
        assert_eq!(sma.fields[1].value, "$2345");
        assert_eq!(sma.fields[2].value, "32");
        assert_eq!(sma.fields[3].value, "$698000");

        let pvc = cartridge_protection_view(NeoGeoProtectionView::Pvc {
            bank_base: 0x12_3454,
            unpack_input: 0xfabc,
            unpack_gb: 0x1719,
            unpack_dr: 0x0115,
            pack_gb: 0x1719,
            pack_dr: 0x0115,
            pack_output: 0xfabc,
            bank_regs: [0x54, 0xa0, 0x02, 0x34],
        });
        assert_eq!(pvc.chip, "NEO-PVC");
        assert_eq!(pvc.summary.as_deref(), Some("bank_base $123454"));
        assert_eq!(pvc.fields.len(), 8);
        assert_eq!(pvc.fields[0].value, "$123454");
        assert_eq!(pvc.fields[6].value, "$FABC");
        assert_eq!(pvc.fields[7].value, "$54 $A0 $02 $34");
    }
}
