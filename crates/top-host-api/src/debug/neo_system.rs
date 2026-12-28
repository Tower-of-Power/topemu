// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge system debugger panel snapshot and additive protection
//! view types (T-NEO-DBG6, #944).
//!
//! Protection chips render through [`NeoProtectionDebug`]: a generic, additive
//! chip name + optional summary + key/value rows so new devices (SMA, PVC,
//! PRO-CT0, KOF98 overlay, Metal Slug X serial, etc.) feed the panel without
//! breaking host API or UI consumers.

use alloc::{string::String, vec::Vec};

use crate::Time;

/// Plan D8 class of an MVS hard DIP switch (S-NG-MVS quirk 2, U-2450).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoDipClass {
    /// Fixed at boot; changing requires a restart.
    Boot,
    /// May change live during a session through a timestamped input event.
    Live,
}

/// One MVS hard DIP switch at `$300001` (active low).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoDipSwitch {
    /// Bit index in the DIP byte (`0..=7`).
    pub bit: u8,
    /// Physical switch number (`1..=8`).
    pub switch_num: u8,
    /// Human-readable switch name.
    pub name: &'static str,
    /// Live vs boot-only class.
    pub class: NeoDipClass,
    /// Active-low state right now (`true` = switch ON / bit 0).
    pub on: bool,
    /// Active-low state sealed at boot (`true` = switch ON / bit 0).
    pub boot_on: bool,
}

/// Hard DIP switch block snapshot (MVS only).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoDipsDebug {
    /// Live DIP byte at `$300001` (active low).
    pub raw: u8,
    /// Boot-sealed DIP byte (active low).
    pub boot_raw: u8,
    /// All eight switches in bit order (`0..=7`).
    pub switches: [NeoDipSwitch; 8],
}

/// MVS cabinet output and coin/service/test input snapshot.
#[allow(clippy::struct_excessive_bools)] // Independent connector and button flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoCabinetDebug {
    pub fit_lockouts: bool,
    pub fit_extra_coins: bool,
    pub coil: [bool; 2],
    pub counts: [u32; 2],
    pub lockout: [bool; 2],
    /// Coins 1..=4 in bits 0..=3 (`1` = active).
    pub coins: u8,
    pub service: bool,
    pub test: bool,
}

/// One BIOS-defined slot record parsed from MVS backup RAM (S-NG-MVS quirk 8).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoBackupSlotDebug {
    pub slot: u8,
    pub ngh: u16,
    pub block: u16,
    pub start_date: [u8; 4],
    pub soft_dips: [u8; 16],
    pub game_name: String,
}

/// Informational BIOS-defined MVS backup RAM snapshot (S-NG-MVS quirk 8).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoBackupDebug {
    pub signature_present: bool,
    pub signature: [u8; 16],
    pub credits_bcd: [u8; 2],
    pub cabinet_settings: [u8; 13],
    pub date_bytes: [u8; 4],
    pub selected_slot: u8,
    pub marquee_state: u8,
    pub slots: Vec<NeoBackupSlotDebug>,
    pub bookkeeping_nonzero: bool,
    pub bookkeeping_prefix: [u8; 32],
}

/// Read-only snapshot of the MVS uPD4990A calendar chip at the current cut.
#[allow(clippy::struct_excessive_bools)] // Independent pin and latch flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoRtcDebug {
    pub year: u8,
    pub month: u8,
    pub day: u8,
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub command: u8,
    pub shift_register: u64,
    pub mode: &'static str,
    pub pulse_kind: &'static str,
    pub interval: u8,
    pub held: bool,
    pub test_mode: bool,
    pub pins: u8,
    pub tp_high: bool,
    pub data_out_high: bool,
    pub synced: u64,
}

/// One occupied directory entry on a 2 KiB JEIDA memory card.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoCardSaveEntry {
    pub save_number: u8,
    pub ngh: u16,
    pub first_block: u8,
}

/// Memory-card saves grouped by NGH identifier.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoCardNghGroup {
    pub ngh: u16,
    pub saves: Vec<NeoCardSaveEntry>,
}

/// Memory-card slot state plus BIOS-defined header and directory summary.
#[allow(clippy::struct_excessive_bools)] // Independent slot and latch bits.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoCardDebug {
    pub inserted: bool,
    pub write_protected: bool,
    pub bank: u8,
    pub lock1_q2: bool,
    pub lock2_q3: bool,
    pub writable: bool,
    pub normal_space_q4: bool,
    pub size_word: u16,
    pub fat_checksums: [u8; 2],
    pub user_name_flag: u8,
    pub user_name: String,
    pub magic: [u8; 16],
    pub region: u8,
    pub saves_by_ngh: Vec<NeoCardNghGroup>,
    pub free_entries: u8,
}

/// A protection register or status value, before panel formatting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoProtectionValue {
    /// Unsigned register and its display width in hexadecimal digits.
    Hex(u32, usize),
    Bytes([u8; 4]),
    Decimal(usize),
    Bool(bool),
    Text(&'static str),
}

impl core::fmt::Display for NeoProtectionValue {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Self::Hex(value, width) => write!(f, "${value:0width$X}"),
            Self::Bytes([b0, b1, b2, b3]) => write!(f, "${b0:02X} ${b1:02X} ${b2:02X} ${b3:02X}"),
            Self::Decimal(value) => write!(f, "{value}"),
            Self::Bool(value) => f.write_str(if value { "High / Yes" } else { "Low / No" }),
            Self::Text(value) => f.write_str(value),
        }
    }
}

/// One named state row emitted by any cartridge runtime protection device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoProtectionField {
    /// Stable machine-readable name within this chip.
    pub key: &'static str,
    pub label: &'static str,
    pub value: NeoProtectionValue,
}

/// Generic, additive runtime protection-chip view.
///
/// SMA, PVC, PRO-CT0, KOF98 overlay, Metal Slug X serial and future devices
/// populate `chip`, `summary` and `fields` without changing UI consumers.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NeoProtectionDebug {
    pub chip: String,
    pub summary: Option<String>,
    pub fields: Vec<NeoProtectionField>,
}

/// Active cartridge slot, bank latches and fix/link routing state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoBanksDebug {
    pub cartridge_present: bool,
    pub active_slot: u8,
    pub slot_count: u8,
    pub p_bank: u8,
    pub p_bank_base: u32,
    pub z80_banks: [u8; 4],
    /// Fixed window selects cartridge M1 when true, board SM1 otherwise.
    pub z80_source_cartridge: bool,
    pub fix_source_cartridge: bool,
    pub fix_bank: &'static str,
    pub link_status: Option<u8>,
}

/// System latch, interrupt flops and watchdog deadline.
#[allow(clippy::struct_excessive_bools)] // Independent latch bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoLatchIrqDebug {
    pub latch_bits: u8,
    pub shadow: bool,
    pub cartridge_vectors: bool,
    pub cartridge_source: bool,
    pub sram_writable: bool,
    pub palette_bank: bool,
    pub irq_flops: u8,
    pub irq_level: u8,
    pub watchdog_due: u64,
}

/// Debug DIPs at the 68000 work-RAM pointer stored in cartridge header
/// `$00010E` (S-NG-SYS, U-2412).
///
/// Writing these two bytes is a debugger-only guest-RAM mutation that goes
/// through the `top-session` gate and invalidates integrity claims.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoDebugDipsDebug {
    pub pointer: Option<u32>,
    pub values: Option<[u8; 2]>,
    pub session_gated: bool,
}

/// Complete snapshot for the Neo Geo cartridge system debugger panel
/// (T-NEO-DBG6, #944).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NeoSystemDebug {
    pub cut: Time,
    pub board_name: &'static str,
    pub is_mvs: bool,
    pub tick_hz: u64,
    pub latch_irq: NeoLatchIrqDebug,
    /// `Some` on MVS, `None` on AES.
    pub dips: Option<NeoDipsDebug>,
    /// `Some` on MVS, `None` on AES.
    pub cabinet: Option<NeoCabinetDebug>,
    /// `Some` on MVS, `None` on AES.
    pub backup: Option<NeoBackupDebug>,
    /// `Some` on MVS, `None` on AES.
    pub rtc: Option<NeoRtcDebug>,
    pub card: NeoCardDebug,
    pub banks: NeoBanksDebug,
    pub protection: NeoProtectionDebug,
    pub debug_dips: NeoDebugDipsDebug,
}
