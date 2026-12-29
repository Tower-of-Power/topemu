// SPDX-License-Identifier: MPL-2.0
//! Atomiswave mutable boot flash (`IC23` / `IC48` 4-slice view) and 128 KiB
//! battery-backed SRAM (`BS62LV1023TC`).
//!
//! Models exact SH-4 physical boundary decoding (`0x0000_0000..=0x0001_FFFF`
//! boot flash vs. `0x0020_0000..=0x0021_FFFF` direct SRAM), the JEDEC
//! `0x555`/`0x2AA` flash command and busy state machine, optional provisional
//! lower-half write protection (`U-5902`), `IC48` four-slice indexing, and
//! strictly side-effect-free debugger peek (`README.md` §§2–3, `U-5902`,
//! `U-5903`).

use alloc::vec;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

/// Physical base address of the 128 KiB boot flash aperture.
pub const BOOT_FLASH_BASE: u32 = 0x0000_0000;
/// Size of the visible boot flash aperture (`128 KiB`).
pub const BOOT_FLASH_WINDOW: usize = 0x0002_0000;
/// Inclusive physical end address of the boot flash aperture.
pub const BOOT_FLASH_END: u32 = 0x0001_FFFF;

/// Physical base address of the 128 KiB battery-backed SRAM (`BS62LV1023TC`).
pub const SRAM_BASE: u32 = 0x0020_0000;
/// Size of the motherboard battery-backed SRAM (`128 KiB`).
pub const SRAM_BYTES: usize = 0x0002_0000;
/// Inclusive physical end address of the motherboard SRAM.
pub const SRAM_END: u32 = 0x0021_FFFF;

/// Capacity of Sammy `IC23` (Macronix `29L001MC`, 1 Mbit = 128 KiB).
pub const IC23_BYTES: usize = 0x0002_0000;
/// Capacity of Sega `IC48` (`A29L004A`, 4 Mbit = 512 KiB = 4 × 128 KiB slices).
pub const IC48_BYTES: usize = 0x0008_0000;
/// Number of 128 KiB slices in `IC48`.
pub const IC48_SLICES: u8 = 4;

/// Uniform sector size used for `IC23` sector erase (`16 KiB`, 8 sectors).
pub const IC23_SECTOR_BYTES: usize = 0x4000;
/// Uniform sector size used for `IC48` sector erase (`64 KiB`, 8 sectors).
pub const IC48_SECTOR_BYTES: usize = 0x1_0000;

/// Erased flash byte value.
pub const FLASH_ERASED: u8 = 0xFF;
/// Starting byte value of fresh battery SRAM (`README.md` §3).
pub const SRAM_INITIAL: u8 = 0x00;

/// Provisional JEDEC manufacturer/device IDs (`U-5902`).
pub const IC23_MANUFACTURER_ID: u8 = 0xC2;
pub const IC23_DEVICE_ID: u8 = 0x18;
pub const IC48_MANUFACTURER_ID: u8 = 0x37;
pub const IC48_DEVICE_ID: u8 = 0x34;

/// Canonical `top-state` memory block IDs for path 6 (`plan.md` §4).
pub const FLASH_MEM_ID: MemId = MemId {
    path: [6, 0, 0, 0],
    key: 1,
};
pub const SRAM_MEM_ID: MemId = MemId {
    path: [6, 0, 0, 0],
    key: 2,
};

/// Fitted motherboard boot flash device (`README.md` §§1, 3).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum BootFlashKind {
    /// Early Sammy `AM3AGA-04`: 128 KiB Macronix `29L001MC` (1 slice).
    Ic23 = 0,
    /// Later Sega `837-14624R`: 512 KiB `A29L004A` (4 × 128 KiB slices).
    Ic48 = 1,
}

impl BootFlashKind {
    #[must_use]
    pub const fn total_bytes(self) -> usize {
        match self {
            Self::Ic23 => IC23_BYTES,
            Self::Ic48 => IC48_BYTES,
        }
    }

    #[must_use]
    pub const fn slice_count(self) -> u8 {
        match self {
            Self::Ic23 => 1,
            Self::Ic48 => IC48_SLICES,
        }
    }

    #[must_use]
    pub const fn sector_bytes(self) -> usize {
        match self {
            Self::Ic23 => IC23_SECTOR_BYTES,
            Self::Ic48 => IC48_SECTOR_BYTES,
        }
    }

    #[must_use]
    pub const fn manufacturer_id(self) -> u8 {
        match self {
            Self::Ic23 => IC23_MANUFACTURER_ID,
            Self::Ic48 => IC48_MANUFACTURER_ID,
        }
    }

    #[must_use]
    pub const fn device_id(self) -> u8 {
        match self {
            Self::Ic23 => IC23_DEVICE_ID,
            Self::Ic48 => IC48_DEVICE_ID,
        }
    }
}

/// Decoded physical target inside the boot-memory region.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryTarget {
    /// Byte offset `0..0x2_0000` inside the visible boot flash window.
    BootFlash { offset: u32 },
    /// Byte offset `0..0x2_0000` inside the 128 KiB battery SRAM.
    BatterySram { offset: u32 },
    /// Physical address outside both apertures (`0x0002_0000..=0x001F_FFFF` or
    /// `>= 0x0022_0000`).
    Unmapped,
}

/// Decode a physical SH-4 address against the exact boot flash and SRAM bounds.
#[must_use]
pub const fn decode_address(addr: u32) -> MemoryTarget {
    match addr {
        BOOT_FLASH_BASE..=BOOT_FLASH_END => MemoryTarget::BootFlash { offset: addr },
        SRAM_BASE..=SRAM_END => MemoryTarget::BatterySram {
            offset: addr - SRAM_BASE,
        },
        _ => MemoryTarget::Unmapped,
    }
}

/// Errors configuring or loading boot memory images.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryError {
    /// Image size did not match the selected boot flash or SRAM capacity.
    WrongLength,
    /// Slice index out of range for the selected boot flash device.
    InvalidSlice,
    /// Flash operation duration must be non-zero.
    InvalidTiming,
}

/// Flash timing and provisional protection configuration (`U-5902`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootFlashConfig {
    pub kind: BootFlashKind,
    /// Arcade ticks to complete one byte program (`> 0`).
    pub program_ticks: u64,
    /// Arcade ticks to complete one sector erase (`> 0`).
    pub sector_erase_ticks: u64,
    /// Arcade ticks to complete a chip erase (`> 0`).
    pub chip_erase_ticks: u64,
    /// Provisional split from Flycast (`README.md` §3, U-5902): protect the
    /// lower 64 KiB of the visible 128 KiB window from program/erase.
    pub lower_half_protected: bool,
}

impl BootFlashConfig {
    /// Nominal configuration for `IC23` (128 KiB) using Arcade grid ticks
    /// (`529,200` ticks = 1 µs; 7 µs program, 50 ms sector erase, 200 ms chip
    /// erase — provisional pending U-5902).
    #[must_use]
    pub const fn ic23_default() -> Self {
        Self {
            kind: BootFlashKind::Ic23,
            program_ticks: 7 * 529_200,
            sector_erase_ticks: 50_000 * 529_200,
            chip_erase_ticks: 200_000 * 529_200,
            lower_half_protected: false,
        }
    }

    /// Nominal configuration for `IC48` (512 KiB, 4 × 128 KiB slices).
    #[must_use]
    pub const fn ic48_default() -> Self {
        Self {
            kind: BootFlashKind::Ic48,
            ..Self::ic23_default()
        }
    }

    const fn validate(&self) -> Result<(), MemoryError> {
        if self.program_ticks == 0 || self.sector_erase_ticks == 0 || self.chip_erase_ticks == 0 {
            return Err(MemoryError::InvalidTiming);
        }
        Ok(())
    }
}

/// Progress through the JEDEC `0x555`/`0x2AA` command sequence.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
enum FlashStep {
    Idle = 0,
    Unlock1 = 1,
    Unlock2 = 2,
    ProgramData = 3,
    EraseSetup = 4,
    EraseUnlock1 = 5,
    EraseUnlock2 = 6,
}

/// Active embedded operation inside the boot flash.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum FlashBusy {
    Idle = 0,
    Program = 1,
    SectorErase = 2,
    ChipErase = 3,
}

/// Serializable POD state of the boot flash command and busy FSM (path 6 in
/// `plan.md` §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BootFlashState {
    #[id(1)]
    step: FlashStep,
    #[id(2)]
    busy: FlashBusy,
    #[id(3)]
    identify: bool,
    #[id(4)]
    active_slice: u8,
    #[id(5)]
    op_addr: u32,
    #[id(6)]
    op_value: u8,
    #[id(7)]
    busy_until: u64,
    #[id(8)]
    toggle: bool,
}

impl BootFlashState {
    #[must_use]
    pub const fn reset_state(active_slice: u8) -> Self {
        Self {
            step: FlashStep::Idle,
            busy: FlashBusy::Idle,
            identify: false,
            active_slice,
            op_addr: 0,
            op_value: 0,
            busy_until: 0,
            toggle: false,
        }
    }

    #[must_use]
    pub const fn busy(&self) -> FlashBusy {
        self.busy
    }

    #[must_use]
    pub const fn active_slice(&self) -> u8 {
        self.active_slice
    }

    #[must_use]
    pub const fn is_identifying(&self) -> bool {
        self.identify
    }

    #[must_use]
    pub const fn next_deadline(&self) -> Option<u64> {
        if matches!(self.busy, FlashBusy::Idle) {
            None
        } else {
            Some(self.busy_until)
        }
    }

    /// Validate state invariants against `config` and `now`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on out-of-range slice, address,
    /// or inconsistent busy fields.
    pub const fn validate(&self, config: &BootFlashConfig, now: u64) -> Result<(), StateError> {
        if self.active_slice >= config.kind.slice_count() {
            return Err(StateError::InvalidScalar);
        }
        if (self.op_addr as usize) >= config.kind.total_bytes() {
            return Err(StateError::InvalidScalar);
        }
        match self.busy {
            FlashBusy::Idle => {
                if self.busy_until != 0 {
                    return Err(StateError::InvalidScalar);
                }
            }
            FlashBusy::Program | FlashBusy::SectorErase | FlashBusy::ChipErase => {
                if !matches!(self.step, FlashStep::Idle) || self.identify {
                    return Err(StateError::InvalidScalar);
                }
                let max_span = match self.busy {
                    FlashBusy::Program => config.program_ticks,
                    FlashBusy::SectorErase => config.sector_erase_ticks,
                    FlashBusy::ChipErase => config.chip_erase_ticks,
                    FlashBusy::Idle => 0,
                };
                if self.busy_until < now || self.busy_until - now > max_span {
                    return Err(StateError::InvalidScalar);
                }
            }
        }
        Ok(())
    }
}

/// Atomiswave boot flash (`IC23`/`IC48`) and 128 KiB battery SRAM subsystem.
pub struct BootMemory {
    config: BootFlashConfig,
    state: BootFlashState,
    flash: MemBlock,
    sram: MemBlock,
}

impl BootMemory {
    /// Construct boot memory initialized from a verified firmware image and
    /// zero-filled battery SRAM (`README.md` §3).
    ///
    /// For `IC48` (512 KiB), `active_slice` selects which 128 KiB slice
    /// (`0..4`) appears in `0x0000_0000..=0x0001_FFFF`.
    ///
    /// # Errors
    /// Returns [`MemoryError::InvalidTiming`], [`MemoryError::InvalidSlice`],
    /// or [`MemoryError::WrongLength`].
    pub fn new(
        config: BootFlashConfig,
        flash_image: &[u8],
        active_slice: u8,
    ) -> Result<Self, MemoryError> {
        config.validate()?;
        if active_slice >= config.kind.slice_count() {
            return Err(MemoryError::InvalidSlice);
        }
        if flash_image.len() != config.kind.total_bytes() {
            return Err(MemoryError::WrongLength);
        }
        let flash = MemBlock::media_backed(FLASH_MEM_ID, flash_image.to_vec().into_boxed_slice());
        let mut sram = MemBlock::new(SRAM_MEM_ID, MemClass::Durable, SRAM_BYTES);
        let filled = sram.fill(0, SRAM_BYTES, SRAM_INITIAL);
        debug_assert!(filled, "SRAM fill matches block size");
        Ok(Self {
            config,
            state: BootFlashState::reset_state(active_slice),
            flash,
            sram,
        })
    }

    /// Construct erased (`0xFF`) boot flash and zero-filled SRAM.
    ///
    /// # Errors
    /// Returns [`MemoryError::InvalidTiming`] or [`MemoryError::InvalidSlice`].
    pub fn erased(config: BootFlashConfig, active_slice: u8) -> Result<Self, MemoryError> {
        let image = vec![FLASH_ERASED; config.kind.total_bytes()];
        Self::new(config, &image, active_slice)
    }

    #[must_use]
    pub const fn config(&self) -> &BootFlashConfig {
        &self.config
    }

    #[must_use]
    pub const fn state(&self) -> &BootFlashState {
        &self.state
    }

    #[must_use]
    pub const fn save_state(&self) -> BootFlashState {
        self.state
    }

    /// Validate and restore the boot flash FSM state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if invariants fail at `now`.
    pub const fn load_state(&mut self, state: BootFlashState, now: u64) -> Result<(), StateError> {
        if let Err(err) = state.validate(&self.config, now) {
            return Err(err);
        }
        self.state = state;
        Ok(())
    }

    /// Select which 128 KiB slice of `IC48` is visible in `0x0000_0000..=0x0001_FFFF`.
    ///
    /// # Errors
    /// Returns [`MemoryError::InvalidSlice`] if `slice >= slice_count()`.
    pub const fn set_active_slice(&mut self, slice: u8) -> Result<(), MemoryError> {
        if slice >= self.config.kind.slice_count() {
            return Err(MemoryError::InvalidSlice);
        }
        self.state.active_slice = slice;
        Ok(())
    }

    /// Load a persisted 128 KiB battery SRAM image.
    ///
    /// # Errors
    /// Returns [`MemoryError::WrongLength`] if `bytes.len() != SRAM_BYTES`.
    pub fn load_sram(&mut self, bytes: &[u8]) -> Result<(), MemoryError> {
        if bytes.len() != SRAM_BYTES || !self.sram.write(0, bytes) {
            return Err(MemoryError::WrongLength);
        }
        Ok(())
    }

    #[must_use]
    pub fn sram_bytes(&self) -> &[u8] {
        self.sram.bytes()
    }

    #[must_use]
    pub fn flash_bytes(&self) -> &[u8] {
        self.flash.bytes()
    }

    #[must_use]
    pub const fn flash_block(&self) -> &MemBlock {
        &self.flash
    }

    #[must_use]
    pub const fn flash_block_mut(&mut self) -> &mut MemBlock {
        &mut self.flash
    }

    #[must_use]
    pub const fn sram_block(&self) -> &MemBlock {
        &self.sram
    }

    #[must_use]
    pub const fn sram_block_mut(&mut self) -> &mut MemBlock {
        &mut self.sram
    }

    /// Next scheduled flash completion tick, if busy.
    #[must_use]
    pub const fn next_deadline(&self) -> Option<u64> {
        self.state.next_deadline()
    }

    /// Complete any embedded flash operation whose deadline is `<= now`.
    pub fn settle(&mut self, now: u64) {
        if matches!(self.state.busy, FlashBusy::Idle) || now < self.state.busy_until {
            return;
        }
        match self.state.busy {
            FlashBusy::Idle => {}
            FlashBusy::Program => {
                let idx = self.state.op_addr as usize;
                let old = self.flash.get(idx).unwrap_or(FLASH_ERASED);
                let ok = self.flash.set(idx, old & self.state.op_value);
                debug_assert!(ok, "op_addr validated within flash block");
            }
            FlashBusy::SectorErase => {
                let sector_len = self.config.kind.sector_bytes();
                let sector_start = (self.state.op_addr as usize) & !(sector_len - 1);
                let ok = self.flash.fill(sector_start, sector_len, FLASH_ERASED);
                debug_assert!(ok, "sector range validated within flash block");
            }
            FlashBusy::ChipErase => {
                let sector_len = self.config.kind.sector_bytes();
                let total = self.config.kind.total_bytes();
                let mut start = 0;
                while start < total {
                    if !self.is_raw_offset_protected(start) {
                        let ok = self.flash.fill(start, sector_len, FLASH_ERASED);
                        debug_assert!(ok, "chip erase sector within flash block");
                    }
                    start += sector_len;
                }
            }
        }
        self.state.busy = FlashBusy::Idle;
        self.state.busy_until = 0;
        self.state.toggle = false;
    }

    /// Guest byte read at physical SH-4 address `addr` and tick `now`.
    ///
    /// Returns `None` for unmapped addresses (`0x0002_0000..=0x001F_FFFF` or
    /// `>= 0x0022_0000`). Reading a busy flash toggles `DQ6` as on real JEDEC
    /// flash.
    pub fn read_byte(&mut self, now: u64, addr: u32) -> Option<u8> {
        self.settle(now);
        match decode_address(addr) {
            MemoryTarget::BootFlash { offset } => Some(self.read_flash(offset)),
            MemoryTarget::BatterySram { offset } => self.sram.get(offset as usize),
            MemoryTarget::Unmapped => None,
        }
    }

    /// Guest byte write at physical SH-4 address `addr` and tick `now`.
    ///
    /// Returns `true` if `addr` decoded to boot flash or SRAM, `false` if
    /// unmapped. SRAM writes store directly with no unlock sequence; boot
    /// flash writes feed the JEDEC command state machine.
    pub fn write_byte(&mut self, now: u64, addr: u32, value: u8) -> bool {
        self.settle(now);
        match decode_address(addr) {
            MemoryTarget::BootFlash { offset } => {
                self.write_flash(now, offset, value);
                true
            }
            MemoryTarget::BatterySram { offset } => {
                let ok = self.sram.set(offset as usize, value);
                debug_assert!(ok, "SRAM offset bounded by SRAM_BYTES");
                true
            }
            MemoryTarget::Unmapped => false,
        }
    }

    /// Side-effect-free debugger peek at physical SH-4 address `addr`.
    ///
    /// Never toggles `DQ6`, never settles or mutates flash FSM state, and
    /// reads the underlying active flash slice or SRAM array directly.
    #[must_use]
    pub fn peek_byte(&self, addr: u32) -> Option<u8> {
        match decode_address(addr) {
            MemoryTarget::BootFlash { offset } => self.peek_flash_byte(offset),
            MemoryTarget::BatterySram { offset } => self.peek_sram_byte(offset),
            MemoryTarget::Unmapped => None,
        }
    }

    /// Side-effect-free debugger peek inside the currently visible 128 KiB
    /// boot flash slice.
    #[must_use]
    pub fn peek_flash_byte(&self, window_offset: u32) -> Option<u8> {
        self.peek_flash_slice(self.state.active_slice, window_offset)
    }

    /// Side-effect-free debugger peek of any 128 KiB slice (`0..4` on `IC48`,
    /// `0` on `IC23`) without changing `active_slice`.
    #[must_use]
    pub fn peek_flash_slice(&self, slice: u8, window_offset: u32) -> Option<u8> {
        if slice >= self.config.kind.slice_count() || (window_offset as usize) >= BOOT_FLASH_WINDOW
        {
            return None;
        }
        let raw = usize::from(slice) * BOOT_FLASH_WINDOW + window_offset as usize;
        self.flash.get(raw)
    }

    /// Side-effect-free debugger peek inside the 128 KiB battery SRAM.
    #[must_use]
    pub fn peek_sram_byte(&self, offset: u32) -> Option<u8> {
        self.sram.get(offset as usize)
    }

    fn raw_flash_offset(&self, window_offset: u32) -> usize {
        usize::from(self.state.active_slice) * BOOT_FLASH_WINDOW + window_offset as usize
    }

    const fn is_raw_offset_protected(&self, raw_offset: usize) -> bool {
        self.config.lower_half_protected && (raw_offset % BOOT_FLASH_WINDOW) < BOOT_FLASH_WINDOW / 2
    }

    fn read_flash(&mut self, window_offset: u32) -> u8 {
        if !matches!(self.state.busy, FlashBusy::Idle) {
            self.state.toggle = !self.state.toggle;
            let dq7 = match self.state.busy {
                FlashBusy::Program => !self.state.op_value & 0x80,
                FlashBusy::SectorErase | FlashBusy::ChipErase | FlashBusy::Idle => 0,
            };
            let dq6 = u8::from(self.state.toggle) << 6;
            let dq2 = match self.state.busy {
                FlashBusy::SectorErase | FlashBusy::ChipErase => u8::from(self.state.toggle) << 2,
                FlashBusy::Program | FlashBusy::Idle => 0,
            };
            return dq7 | dq6 | dq2;
        }
        if self.state.identify {
            return match window_offset & 0xFF {
                0 => self.config.kind.manufacturer_id(),
                1 => self.config.kind.device_id(),
                2 => u8::from(self.is_raw_offset_protected(self.raw_flash_offset(window_offset))),
                _ => 0,
            };
        }
        self.flash
            .get(self.raw_flash_offset(window_offset))
            .unwrap_or(FLASH_ERASED)
    }

    fn write_flash(&mut self, now: u64, window_offset: u32, value: u8) {
        if !matches!(self.state.busy, FlashBusy::Idle) {
            return;
        }
        let step = core::mem::replace(&mut self.state.step, FlashStep::Idle);
        let cmd_addr = window_offset & 0x7FF;

        if matches!(step, FlashStep::ProgramData) {
            self.state.identify = false;
            let raw = self.raw_flash_offset(window_offset);
            if !self.is_raw_offset_protected(raw) {
                self.state.busy = FlashBusy::Program;
                self.state.op_addr = u32::try_from(raw).unwrap_or(0);
                self.state.op_value = value;
                self.state.busy_until = now.saturating_add(self.config.program_ticks);
                self.state.toggle = false;
            }
            return;
        }

        if value == 0xF0 {
            self.state.identify = false;
            return;
        }

        match (step, cmd_addr, value) {
            (FlashStep::Idle, 0x555, 0xAA) => {
                self.state.step = FlashStep::Unlock1;
            }
            (FlashStep::Unlock1, 0x2AA, 0x55) => {
                self.state.step = FlashStep::Unlock2;
            }
            (FlashStep::Unlock2, 0x555, 0x90) => {
                self.state.identify = true;
            }
            (FlashStep::Unlock2, 0x555, 0xA0) => {
                self.state.step = FlashStep::ProgramData;
            }
            (FlashStep::Unlock2, 0x555, 0x80) => {
                self.state.step = FlashStep::EraseSetup;
            }
            (FlashStep::EraseSetup, 0x555, 0xAA) => {
                self.state.step = FlashStep::EraseUnlock1;
            }
            (FlashStep::EraseUnlock1, 0x2AA, 0x55) => {
                self.state.step = FlashStep::EraseUnlock2;
            }
            (FlashStep::EraseUnlock2, _, 0x30) => {
                self.state.identify = false;
                let raw = self.raw_flash_offset(window_offset);
                if !self.is_raw_offset_protected(raw) {
                    self.state.busy = FlashBusy::SectorErase;
                    self.state.op_addr = u32::try_from(raw).unwrap_or(0);
                    self.state.op_value = FLASH_ERASED;
                    self.state.busy_until = now.saturating_add(self.config.sector_erase_ticks);
                    self.state.toggle = false;
                }
            }
            (FlashStep::EraseUnlock2, 0x555, 0x10) => {
                self.state.identify = false;
                self.state.busy = FlashBusy::ChipErase;
                self.state.op_addr = 0;
                self.state.op_value = FLASH_ERASED;
                self.state.busy_until = now.saturating_add(self.config.chip_erase_ticks);
                self.state.toggle = false;
            }
            _ => {
                self.state.identify = false;
            }
        }
    }
}
