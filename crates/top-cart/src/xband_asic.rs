// SPDX-License-Identifier: MPL-2.0
//! Family-neutral Catapult XBAND ASIC control state, 64 KiB SRAM ownership
//! and disconnected Rockwell data-pump status.
//!
//! # Used in
//!
//! Mega Drive / Genesis via `crate::xband`, and reusable by the future SNES
//! XBAND adapter described in `crates/top-core/src/snes/xband.rs`.
//!
//! # Overview
//!
//! Catapult describes one ASIC architecture for both consoles (`official`
//! design \[1]). This module extracts only the family-neutral behavior
//! currently established and exercised by the Mega Drive model (the
//! extraction boundary in `crates/top-core/src/snes/xband.rs`, behaviour 1
//! \[3]):
//!
//! - Mapping-control D2 (`high_rom`) and three-state pass-through slot
//!   selection (`Initial`, `Game`, `Xband`).
//! - Ownership of the 64 KiB battery-backed XBAND SRAM block, independent of
//!   any fitted game cartridge's battery storage.
//! - Settled disconnected-line Rockwell data-pump status bits (HACK-0022
//!   \[4]) keyed by Rockwell register index (`$0B` and `$1E`).
//!
//! Each console adapter owns its own bus address decode, byte lane strobes,
//! cycle timing, reset-only header forwarding, vector qualification, child
//! cartridge mapper and image identity. Comparator slots, exception windows,
//! the serial bridge and DMA range registers are outside this extraction
//! boundary pending hardware evidence.
//!
//! # Register / port map
//!
//! Shared register indices across families (`single-source` cross-family
//! correspondence \[2]\[3]; Rockwell bit definitions `official` \[5]):
//!
//! ```text
//! Shared role                        MD byte    SNES byte   Modelled bits
//! Mapping control                    $3BFE03    $FB:FE02    D2 (`MAP_HIGH_ROM`)
//! Rockwell pump index i ($00–$1F)    $3BC181+2i $FB:C180+2i Byte-wide pump registers
//! Pump index $0B (call progress)     $3BC197    $FB:C196    D7 driven low (0x00 / 0x80)
//! Pump index $1E (TX status)         $3BC1BD    $FB:C1BC    D3 driven high (0x08 / 0x08)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Selector and direct-map exchange.** `State` tracks the D2 high-ROM
//!    exchange latch and the three-state pass-through slot selector
//!    (`SlotSelect::Initial`, `SlotSelect::Game`, `SlotSelect::Xband`).
//!    When D2 is clear, `DirectWindow::Low` maps to XBAND ROM and
//!    `DirectWindow::High` maps to XBAND SRAM; when D2 is set, the two
//!    targets exchange (`consensus` \[1]\[2]). Mega Drive's all-zero
//!    selector write rule (`select_game_on_zero`) is exposed separately from
//!    `set_slot` so SNES adapters are not forced onto MD's selector
//!    semantics (\[3], behaviour 2).
//! 2. **64 KiB XBAND SRAM ownership.** Both Mega Drive and SNES retail
//!    XBAND boards provide 64 KiB (`SRAM_BYTES`) of battery-backed SRAM
//!    separate from any fitted pass-through game's battery storage
//!    (`official` \[1], \[2]\[3]). `Sram` owns that durable `MemBlock` and
//!    enforces its geometry and checkpoint write barrier.
//! 3. **Disconnected data-pump status (HACK-0022).** When `offline` is
//!    enabled and XBAND owns the bus (`!state.is_game_selected()`), reading
//!    Rockwell index `$1E` drives D3 high (`0x08/0x08`, TX buffer empty)
//!    and reading Rockwell index `$0B` drives D7 low (`0x00/0x80`, no
//!    call-progress energy). Unspecified bits stay clear in `DrivenByte::mask`
//!    so the console bus supplies its own residue (`official` bit meanings
//!    \[5], `single-source` offline policy \[2]\[3]\[4]).
//! 4. **Unmodelled ASIC subsystems.** Patch comparators, transition
//!    comparators, exception vector overlays, serial bridge FIFOs and LED
//!    registers are intentionally absent until retail evidence establishes
//!    their exact decode and timing.
//!
//! # Known unknowns
//!
//! - `[U-0600]` / `[U-0601]` — MD reset/TMSS header wiring, retail ASIC
//!   decode and modem status timing (`crates/top-cart/src/xband.rs`).
//! - `[U-3060]`–`[U-3064]`, `[U-3069]` — SNES cartridge decode, exception
//!   qualification, patch matching, DSP pass-through, offline reset timing
//!   and SRAM retention (`crates/top-core/src/snes/xband.rs`).
//!
//! # References
//!
//! 1. Catapult, [patent US5624316A](https://patents.google.com/patent/US5624316A/en),
//!    Figs. 2–5, 12–15 (`official` design).
//! 2. Tower of Power, MD XBAND adapter,
//!    `crates/top-cart/src/xband.rs:47-196,290-308,675-800` and
//!    `crates/top-cart/src/mapper.rs:904-929,1083-1085`.
//! 3. Tower of Power, SNES XBAND specification,
//!    `crates/top-core/src/snes/xband.rs:50-124,148-167,351-358`.
//! 4. Tower of Power, `docs/hacks/HACK-0022-xband-offline-modem.md`.
//! 5. Rockwell, [RC2324DPL data pump interface](https://fresh-eggs.github.io/assets/RC2324DPL.pdf#page=26),
//!    Tables 3-1 and 3-2 (`official`).

use top_state::{MemBlock, MemClass, MemId, pod_struct};

use crate::CartError;

/// Size in bytes of the Catapult XBAND battery-backed SRAM (64 KiB).
pub const SRAM_BYTES: usize = 0x1_0000;

/// Mapping-control register bit D2 (`$3BFE03` on MD, `$FB:FE02` on SNES):
/// selects high ROM and exchanges the direct ROM and SRAM windows.
pub const MAP_HIGH_ROM: u8 = 0x04;

/// Number of byte-wide Rockwell data-pump registers (`$00`..=`$1F`).
pub const PUMP_REGISTER_COUNT: u8 = 0x20;

/// Rockwell data-pump register `$0B`: call-progress filter energy (D7).
pub const PUMP_REG_CALL_PROGRESS: u8 = 0x0b;

/// Rockwell data-pump register `$1E`: transmit buffer empty (D3).
pub const PUMP_REG_TX_STATUS: u8 = 0x1e;

/// Settled disconnected-line bits for Rockwell `$0B` (HACK-0022): D7 driven
/// low so dial-tone detection expires cleanly.
pub const OFFLINE_CALL_PROGRESS: DrivenByte = DrivenByte {
    data: 0x00,
    mask: 0x80,
};

/// Settled disconnected-line bits for Rockwell `$1E` (HACK-0022): D3 driven
/// high so transmitter-empty initialization polls complete.
pub const OFFLINE_TX_EMPTY: DrivenByte = DrivenByte {
    data: 0x08,
    mask: 0x08,
};

/// Pass-through slot ownership state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SlotSelect {
    /// Power-on / reset state before an explicit selector write.
    /// XBAND owns the map; a console adapter may still expose a
    /// reset-only game header window.
    #[default]
    Initial = 0,
    /// An explicit selector write gave the bus to the fitted game.
    Game = 1,
    /// An explicit selector write returned the bus to XBAND.
    Xband = 2,
}

impl SlotSelect {
    /// Decode the canonical raw slot selector (`0`..=`2`).
    #[must_use]
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Initial),
            1 => Some(Self::Game),
            2 => Some(Self::Xband),
            _ => None,
        }
    }

    /// Encode the slot selector to its canonical raw byte (`0`..=`2`).
    #[must_use]
    pub const fn to_raw(self) -> u8 {
        match self {
            Self::Initial => 0,
            Self::Game => 1,
            Self::Xband => 2,
        }
    }

    /// Whether the cartridge is still in its initial reset map.
    #[must_use]
    pub const fn is_initial(self) -> bool {
        matches!(self, Self::Initial)
    }

    /// Whether the fitted pass-through game owns the bus.
    #[must_use]
    pub const fn is_game(self) -> bool {
        matches!(self, Self::Game)
    }

    /// Whether XBAND was explicitly re-selected after a selector write.
    #[must_use]
    pub const fn is_xband(self) -> bool {
        matches!(self, Self::Xband)
    }
}

/// Which of the two exchangeable direct-map windows an access targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectWindow {
    /// Low direct window (ROM when D2 is clear, SRAM when D2 is set).
    Low,
    /// High direct window (SRAM when D2 is clear, ROM when D2 is set).
    High,
}

/// Memory device selected in the direct map after applying D2 (`high_rom`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectTarget {
    /// XBAND program ROM.
    Rom,
    /// XBAND battery-backed SRAM.
    Sram,
}

/// Byte value and driven-bit mask for an 8-bit ASIC or data-pump register
/// read.
///
/// Bits set in `mask` are actively driven to the matching bit in `data`;
/// clear bits in `mask` remain undriven so the console bus supplies its own
/// residue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrivenByte {
    pub data: u8,
    pub mask: u8,
}

impl DrivenByte {
    /// An undriven byte (open bus).
    pub const OPEN: Self = Self { data: 0, mask: 0 };

    /// Merge the driven bits onto existing bus residue.
    #[must_use]
    pub const fn merge(self, residue: u8) -> u8 {
        (self.data & self.mask) | (residue & !self.mask)
    }

    /// Whether any bit in the byte is actively driven.
    #[must_use]
    pub const fn is_driven(self) -> bool {
        self.mask != 0
    }
}

/// Settled disconnected-line bits (HACK-0022) for Rockwell data-pump register
/// `index`, independent of bus ownership.
///
/// Returns `None` for all indices other than `$0B` and `$1E`.
#[must_use]
pub const fn offline_pump_register(index: u8) -> Option<DrivenByte> {
    match index {
        PUMP_REG_TX_STATUS => Some(OFFLINE_TX_EMPTY),
        PUMP_REG_CALL_PROGRESS => Some(OFFLINE_CALL_PROGRESS),
        _ => None,
    }
}

/// Family-neutral Catapult XBAND ASIC control state.
///
/// Owns the D2 direct-map exchange latch (`high_rom`) and the three-state
/// pass-through slot selector (`Initial`, `Game`, `Xband`). Console adapters
/// keep bus address decode, lane strobes, cycle timing, reset-window
/// forwarding and child cartridge routing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    high_rom: bool,
    slot: u8,
}

pod_struct!(State { 1 => high_rom: bool, 2 => slot: u8 });

impl State {
    /// Power-on / reset ASIC state: D2 clear (low ROM / high SRAM) and
    /// [`SlotSelect::Initial`].
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            high_rom: false,
            slot: 0,
        }
    }

    /// Whether this state holds a valid slot encoding (used after savestate
    /// deserialization).
    #[must_use]
    pub const fn valid(self) -> bool {
        SlotSelect::from_raw(self.slot).is_some()
    }

    /// Whether a `(control, select)` latch pair represents a valid XBAND ASIC
    /// state (`control` has only D2 settable and `select <= 2`).
    #[must_use]
    pub const fn valid_raw(control: u8, select: u8) -> bool {
        Self::from_raw(control, select).is_some()
    }

    /// Construct from a `(control, select)` latch pair, rejecting undocumented
    /// control bits or out-of-range slot encodings.
    #[must_use]
    pub const fn from_raw(control: u8, select: u8) -> Option<Self> {
        if control & !MAP_HIGH_ROM != 0 || SlotSelect::from_raw(select).is_none() {
            return None;
        }
        Some(Self {
            high_rom: control & MAP_HIGH_ROM != 0,
            slot: select,
        })
    }

    /// Construct from a `(control, select)` latch pair without rejecting
    /// unexpected bits. Valid MD states round-trip identically through
    /// [`Self::from_raw`] and [`Self::to_raw`].
    #[must_use]
    pub(crate) const fn from_raw_lossy(control: u8, select: u8) -> Self {
        let slot = match SlotSelect::from_raw(select) {
            Some(slot) => slot.to_raw(),
            None => 0,
        };
        Self {
            high_rom: control & MAP_HIGH_ROM != 0,
            slot,
        }
    }

    /// Export as the canonical `(control, select)` latch pair used by Mega
    /// Drive `CART` savestates.
    #[must_use]
    pub const fn to_raw(self) -> (u8, u8) {
        (self.map_control_bits(), self.slot)
    }

    /// Whether D2 (`MAP_HIGH_ROM`) is set, exchanging the direct ROM and SRAM
    /// windows.
    #[must_use]
    pub const fn high_rom(self) -> bool {
        self.high_rom
    }

    /// Directly set the D2 (`MAP_HIGH_ROM`) latch.
    pub fn set_high_rom(&mut self, high_rom: bool) {
        self.high_rom = high_rom;
    }

    /// Modeled mapping-control register value (`0x00` or `MAP_HIGH_ROM`).
    #[must_use]
    pub const fn map_control_bits(self) -> u8 {
        if self.high_rom { MAP_HIGH_ROM } else { 0 }
    }

    /// Latch D2 (`MAP_HIGH_ROM`) from a mapping-control register write.
    pub fn write_map_control(&mut self, value: u8) {
        self.high_rom = value & MAP_HIGH_ROM != 0;
    }

    /// Current pass-through slot ownership.
    #[must_use]
    pub const fn slot(self) -> SlotSelect {
        match SlotSelect::from_raw(self.slot) {
            Some(slot) => slot,
            None => SlotSelect::Initial,
        }
    }

    /// Explicitly set the pass-through slot ownership.
    pub fn set_slot(&mut self, slot: SlotSelect) {
        self.slot = slot.to_raw();
    }

    /// Apply the Mega Drive selector transition: an all-zero write selects the
    /// fitted game; any nonzero write selects XBAND.
    pub fn select_game_on_zero(&mut self, value: u8) {
        self.slot = if value == 0 {
            SlotSelect::Game.to_raw()
        } else {
            SlotSelect::Xband.to_raw()
        };
    }

    /// Whether the cartridge is still in its initial power-on / reset map.
    #[must_use]
    pub const fn is_reset_map(self) -> bool {
        self.slot().is_initial()
    }

    /// Whether an explicit selector write currently routes the bus to the
    /// fitted game cartridge.
    #[must_use]
    pub const fn is_game_selected(self) -> bool {
        self.slot().is_game()
    }

    /// Whether an explicit selector write has returned the bus to XBAND.
    #[must_use]
    pub const fn is_xband_selected(self) -> bool {
        self.slot().is_xband()
    }

    /// Whether XBAND currently owns the cartridge bus (`Initial` or `Xband`).
    #[must_use]
    pub const fn xband_owns_bus(self) -> bool {
        !self.is_game_selected()
    }

    /// Resolve whether a direct-map window addresses XBAND ROM or XBAND SRAM.
    #[must_use]
    pub const fn direct_target(self, window: DirectWindow) -> DirectTarget {
        match (window, self.high_rom) {
            (DirectWindow::Low, false) | (DirectWindow::High, true) => DirectTarget::Rom,
            (DirectWindow::High, false) | (DirectWindow::Low, true) => DirectTarget::Sram,
        }
    }

    /// Disconnected data-pump status bits (HACK-0022) for Rockwell register
    /// `index`.
    ///
    /// Drives bits only when `offline` is enabled and XBAND owns the bus
    /// (`!self.is_game_selected()`).
    #[must_use]
    pub const fn offline_pump_status(self, offline: bool, index: u8) -> Option<DrivenByte> {
        if !offline || self.is_game_selected() {
            return None;
        }
        offline_pump_register(index)
    }
}

/// Battery-backed 64 KiB SRAM owned by the Catapult XBAND cartridge.
///
/// Both Mega Drive and SNES XBAND hardware carry 64 KiB of durable SRAM
/// separate from any fitted pass-through game's battery storage.
pub struct Sram {
    mem: MemBlock,
}

impl Sram {
    /// Allocate a zero-initialized 64 KiB durable XBAND SRAM block under `id`.
    #[must_use]
    pub fn new(id: MemId) -> Self {
        Self {
            mem: MemBlock::new(id, MemClass::Durable, SRAM_BYTES),
        }
    }

    /// Whether `mem` satisfies the XBAND SRAM geometry (`SRAM_BYTES`, durable).
    #[must_use]
    pub fn valid_block(mem: &MemBlock) -> bool {
        mem.len() == SRAM_BYTES && mem.class() == MemClass::Durable
    }

    /// Take ownership of an existing [`MemBlock`] if it matches the XBAND SRAM
    /// geometry (`SRAM_BYTES`, durable).
    ///
    /// # Errors
    /// Returns the original `MemBlock` unchanged if its byte length is not
    /// `SRAM_BYTES` or its memory class is not [`MemClass::Durable`].
    pub fn from_block(mem: MemBlock) -> Result<Self, MemBlock> {
        if Self::valid_block(&mem) {
            Ok(Self { mem })
        } else {
            Err(mem)
        }
    }

    /// Unwrap the underlying [`MemBlock`].
    #[must_use]
    pub fn into_block(self) -> MemBlock {
        self.mem
    }

    /// Read one byte from XBAND SRAM, or `None` if `offset >= SRAM_BYTES`.
    #[must_use]
    pub fn read(&self, offset: usize) -> Option<u8> {
        self.mem.get(offset)
    }

    /// Write one byte to XBAND SRAM through the checkpoint write barrier.
    /// Returns `true` when `offset < SRAM_BYTES`.
    pub fn write(&mut self, offset: usize, value: u8) -> bool {
        self.mem.set(offset, value)
    }

    /// Export the complete 64 KiB battery image.
    #[must_use]
    pub fn export(&self) -> &[u8] {
        self.mem.bytes()
    }

    /// Import a complete 64 KiB battery image through the checkpoint write
    /// barrier.
    ///
    /// # Errors
    /// Returns [`CartError::SaveLength`] if `bytes.len() != SRAM_BYTES`.
    pub fn import(&mut self, bytes: &[u8]) -> Result<(), CartError> {
        if bytes.len() != self.mem.len() {
            return Err(CartError::SaveLength);
        }
        let _ = self.mem.write(0, bytes);
        Ok(())
    }

    /// Borrow the underlying [`MemBlock`] for savestate block iteration.
    #[must_use]
    pub const fn block(&self) -> &MemBlock {
        &self.mem
    }

    /// Mutably borrow the underlying [`MemBlock`] for savestate restoration.
    pub fn block_mut(&mut self) -> &mut MemBlock {
        &mut self.mem
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};
    use top_state::Pod;

    use super::{
        DirectTarget, DirectWindow, DrivenByte, MAP_HIGH_ROM, OFFLINE_CALL_PROGRESS,
        OFFLINE_TX_EMPTY, PUMP_REG_CALL_PROGRESS, PUMP_REG_TX_STATUS, SRAM_BYTES, SlotSelect, Sram,
        State, offline_pump_register,
    };
    use crate::CartError;
    use top_state::{MemBlock, MemClass, MemId};

    struct Bytes(Vec<u8>);

    impl top_state::Put for Bytes {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }

    #[test]
    fn reset_state_selects_initial_low_rom_high_sram() {
        let state = State::reset();
        assert_eq!(state, State::default());
        assert!(state.valid());
        assert!(!state.high_rom());
        assert_eq!(state.map_control_bits(), 0);
        assert_eq!(state.slot(), SlotSelect::Initial);
        assert!(state.is_reset_map());
        assert!(!state.is_game_selected());
        assert!(!state.is_xband_selected());
        assert!(state.xband_owns_bus());
        assert_eq!(state.to_raw(), (0, 0));
        assert_eq!(state.direct_target(DirectWindow::Low), DirectTarget::Rom);
        assert_eq!(state.direct_target(DirectWindow::High), DirectTarget::Sram);
    }

    #[test]
    fn mapping_control_d2_exchanges_direct_windows_and_masks_other_bits() {
        let mut state = State::reset();
        state.write_map_control(0x10);
        assert!(!state.high_rom());
        assert_eq!(state.map_control_bits(), 0);
        assert_eq!(state.direct_target(DirectWindow::Low), DirectTarget::Rom);
        assert_eq!(state.direct_target(DirectWindow::High), DirectTarget::Sram);

        state.write_map_control(0xf4);
        assert!(state.high_rom());
        assert_eq!(state.map_control_bits(), MAP_HIGH_ROM);
        assert_eq!(state.direct_target(DirectWindow::Low), DirectTarget::Sram);
        assert_eq!(state.direct_target(DirectWindow::High), DirectTarget::Rom);

        state.write_map_control(0xfb);
        assert!(!state.high_rom());
        assert_eq!(state.map_control_bits(), 0);

        state.set_high_rom(true);
        assert!(state.high_rom());
        assert_eq!(state.direct_target(DirectWindow::High), DirectTarget::Rom);
    }

    #[test]
    fn slot_selection_distinguishes_initial_game_and_xband_states() {
        let mut state = State::reset();
        assert!(state.is_reset_map());

        state.select_game_on_zero(0x04);
        assert_eq!(state.slot(), SlotSelect::Xband);
        assert!(!state.is_reset_map());
        assert!(!state.is_game_selected());
        assert!(state.is_xband_selected());
        assert!(state.xband_owns_bus());

        state.select_game_on_zero(0x00);
        assert_eq!(state.slot(), SlotSelect::Game);
        assert!(state.is_game_selected());
        assert!(!state.xband_owns_bus());

        state.select_game_on_zero(0x10);
        assert_eq!(state.slot(), SlotSelect::Xband);
        assert!(state.xband_owns_bus());

        state.set_high_rom(true);
        state.set_slot(SlotSelect::Initial);
        assert!(state.is_reset_map());
        assert!(state.high_rom());
    }

    #[test]
    fn raw_and_pod_round_trip_covers_all_valid_and_invalid_states() {
        for raw in 0..=u8::MAX {
            let decoded = SlotSelect::from_raw(raw);
            if raw <= 2 {
                assert_eq!(decoded.map(SlotSelect::to_raw), Some(raw));
            } else {
                assert_eq!(decoded, None);
            }
        }

        let mut encoded = Vec::new();
        for control in [0x00_u8, MAP_HIGH_ROM] {
            for select in 0..=2_u8 {
                assert!(State::valid_raw(control, select));
                let state = State::from_raw(control, select).expect("valid raw state");
                assert!(state.valid());
                assert_eq!(state.to_raw(), (control, select));
                let mut bytes = Bytes(Vec::new());
                state.put_file(&mut bytes);
                assert!(!bytes.0.is_empty());
                assert!(!encoded.contains(&bytes.0));
                encoded.push(bytes.0);
            }
        }

        for bad_control in [0x01_u8, 0x02, 0x05, 0x08, 0x10, 0x40, 0x80, 0xff] {
            assert!(!State::valid_raw(bad_control, 0));
            assert_eq!(State::from_raw(bad_control, 0), None);
        }
        for bad_select in 3..=u8::MAX {
            assert!(!State::valid_raw(0, bad_select));
            assert_eq!(State::from_raw(0, bad_select), None);
        }
    }

    #[test]
    fn offline_pump_status_drives_only_expected_registers_when_xband_owns_bus() {
        for index in 0..=u8::MAX {
            let expected = match index {
                PUMP_REG_CALL_PROGRESS => Some(OFFLINE_CALL_PROGRESS),
                PUMP_REG_TX_STATUS => Some(OFFLINE_TX_EMPTY),
                _ => None,
            };
            assert_eq!(offline_pump_register(index), expected);
        }

        let initial = State::reset();
        assert_eq!(
            initial.offline_pump_status(true, PUMP_REG_TX_STATUS),
            Some(OFFLINE_TX_EMPTY)
        );
        assert_eq!(
            initial.offline_pump_status(true, PUMP_REG_CALL_PROGRESS),
            Some(OFFLINE_CALL_PROGRESS)
        );
        assert_eq!(initial.offline_pump_status(false, PUMP_REG_TX_STATUS), None);
        assert_eq!(
            initial.offline_pump_status(false, PUMP_REG_CALL_PROGRESS),
            None
        );

        let mut xband = State::reset();
        xband.set_slot(SlotSelect::Xband);
        xband.set_high_rom(true);
        assert_eq!(
            xband.offline_pump_status(true, PUMP_REG_TX_STATUS),
            Some(OFFLINE_TX_EMPTY)
        );
        assert_eq!(
            xband.offline_pump_status(true, PUMP_REG_CALL_PROGRESS),
            Some(OFFLINE_CALL_PROGRESS)
        );

        let mut game = State::reset();
        game.set_slot(SlotSelect::Game);
        assert_eq!(game.offline_pump_status(true, PUMP_REG_TX_STATUS), None);
        assert_eq!(game.offline_pump_status(true, PUMP_REG_CALL_PROGRESS), None);
    }

    #[test]
    fn driven_byte_merges_only_masked_bits_onto_bus_residue() {
        assert!(!DrivenByte::OPEN.is_driven());
        assert!(OFFLINE_TX_EMPTY.is_driven());
        assert!(OFFLINE_CALL_PROGRESS.is_driven());

        assert_eq!(OFFLINE_TX_EMPTY.merge(0x40), 0x48);
        assert_eq!(OFFLINE_TX_EMPTY.merge(0x00), 0x08);
        assert_eq!(OFFLINE_TX_EMPTY.merge(0xff), 0xff);

        assert_eq!(OFFLINE_CALL_PROGRESS.merge(0xff), 0x7f);
        assert_eq!(OFFLINE_CALL_PROGRESS.merge(0xc0), 0x40);
        assert_eq!(OFFLINE_CALL_PROGRESS.merge(0x00), 0x00);

        for residue in [0x00_u8, 0x40, 0x55, 0xaa, 0xff] {
            assert_eq!(DrivenByte::OPEN.merge(residue), residue);
        }
    }

    #[test]
    fn sram_enforces_64k_durable_geometry_and_round_trips_bytes() {
        let id = MemId {
            path: *b"CART",
            key: 2,
        };
        let mut sram = Sram::new(id);
        assert!(Sram::valid_block(sram.block()));
        assert_eq!(sram.export().len(), SRAM_BYTES);
        assert_eq!(sram.read(0), Some(0));
        assert_eq!(sram.read(SRAM_BYTES - 1), Some(0));
        assert_eq!(sram.read(SRAM_BYTES), None);

        assert!(sram.write(0, 0x5a));
        assert!(sram.write(0x1234, 0xa5));
        assert!(sram.write(SRAM_BYTES - 1, 0x3c));
        assert!(!sram.write(SRAM_BYTES, 0xff));
        assert_eq!(sram.read(0), Some(0x5a));
        assert_eq!(sram.read(0x1234), Some(0xa5));
        assert_eq!(sram.read(SRAM_BYTES - 1), Some(0x3c));

        assert_eq!(sram.import(&[0_u8; 16]), Err(CartError::SaveLength));
        let mut image = vec![0_u8; SRAM_BYTES];
        image[0x0010] = 0xde;
        image[0xfffe] = 0xad;
        assert_eq!(sram.import(&image), Ok(()));
        assert_eq!(sram.read(0x0010), Some(0xde));
        assert_eq!(sram.read(0xfffe), Some(0xad));
        assert_eq!(sram.export(), image.as_slice());

        let block = sram.into_block();
        let Ok(restored) = Sram::from_block(block) else {
            panic!("64 KiB durable block");
        };
        assert_eq!(restored.read(0x0010), Some(0xde));

        let wrong_class = MemBlock::new(id, MemClass::Volatile, SRAM_BYTES);
        assert!(!Sram::valid_block(&wrong_class));
        assert!(Sram::from_block(wrong_class).is_err());

        let wrong_size = MemBlock::new(id, MemClass::Durable, SRAM_BYTES / 2);
        assert!(!Sram::valid_block(&wrong_size));
        assert!(Sram::from_block(wrong_size).is_err());
    }
}
