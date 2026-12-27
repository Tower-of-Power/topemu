// SPDX-License-Identifier: MPL-2.0
//! # Protocol-level Visual Memory Unit (VMU)
//!
//! **Used in:** Sega Dreamcast controller expansion sockets (`MPL-06`,
//! `MPL-07`, plan decision D14 step 1, `ADR-0078` step 2).
//!
//! ## Overview
//!
//! A docked Visual Memory Unit plugs into a controller expansion socket and
//! answers three Maple function types (`0x0000_000E`):
//!
//! | Function | Bit | Definition word | Responsibilities |
//! |---|---|---|---|
//! | `FT1` Storage | 1 | `0x000F_4100` | 128 KiB flash (256 blocks × 512 bytes), media info, 4-phase write + command 13 completion |
//! | `FT2` `LCD` | 2 | `0x0005_1000` | 48 × 32 monochrome 1bpp display (192 bytes) and 4 annunciator icons |
//! | `FT3` Timer | 3 | `0x7E7E_3F40` | Emulated calendar clock, 6 buttons (`Up..B`) and Timer 1 `PWM` piezo buzzer |
//!
//! This module implements the protocol-level unit (`Vmu`), its serialisable
//! scalar state ([`State`]), and [`AuxPart`] for `ADR-0078` canonical screen
//! snapshots (`AUX1`) and mono 48 kHz piezo audio (`AXA1`). Its 128 KiB flash
//! lives outside [`State`] behind [`FlashStorage`] so the machine stores it in
//! a durable `MemBlock` on path `[5, port, socket, 0]` (`ADR-0060` §3).
//!
//! ## Command table
//!
//! | Command | Function | Payload (words) | Reply |
//! |---|---|---|---|
//! | `01` Device request | — | 0 | `05` device status (28 words) |
//! | `02` All status | — | 0 | `06` status + 80-byte extension (48 words) |
//! | `03` Device reset | — | 0 | `07` ack, returns to waiting mode |
//! | `04` Device kill | — | 0 | `07` ack, silent until port reset |
//! | `0A` Get media info | `FT1` | `2` (`F`, partition) | `08` (7 words) or `FB` file error |
//! | `0B` Block read | `FT1` | `2` (`F`, `L`) | `08` (130 words) or `FB` file error |
//! | `0C` Block write | `FT1` | `34` (`F`, `L`, 128 B) | `07` ack; errors deferred to `0D` |
//! | `0D` Get last error | `FT1` | `2` (`F`, `L` phase 4) | `07` ack (commits block) or `FB` file error |
//! | `0A` Get media info | `FT2` | `2` (`F`, `0`) | `08` (2 words: `2F 1F 10 02`) or `FA` `LCD` error |
//! | `0B` Block read | `FT2` | — | `FE` unsupported (`single-source` \[7]) |
//! | `0C` Block write | `FT2` | `50` (`F`, `L`, 192 B) | `07` ack or `FA` `LCD` error |
//! | `09` Get condition | `FT3` | `1` (`F`) | `08` (2 words: active-low buttons) |
//! | `0B` Block read | `FT3` | `2` (`F`, `0`) | `08` (3 words: 8-byte calendar) or `FC` resend |
//! | `0C` Block write | `FT3` | `4` (`F`, `0`, 8 B) | `07` ack or `FC` resend |
//! | `0E` Set condition | `FT3` | `2` (`F`, sound) | `07` ack (updates `PWM` buzzer) or `FC` resend |
//!
//! ## Behaviour and quirks
//!
//! 1. **Lifecycle.** After power-on, port reset or device reset the unit stays
//!    silent until `DeviceRequest` (`01`). After `DeviceKill` (`04`) it stays
//!    silent until a port reset (`Pattern::Reset`). A port reset also clears
//!    the `LCD`, icons, write staging and buzzer (`consensus` \[2]\[7]).
//! 2. **Deferred `FT1` write completion (`U-5270`).** Each `BlockWrite` phase
//!    (`0..=3`, 128 bytes each) acknowledges with `07` before reporting errors.
//!    Errors accumulate across the sequence and are reported by `GetLastError`
//!    (`0D`, expecting phase `4`) as a one-word `FB` payload whose final RAM
//!    byte holds bits for partition (0), phase (1), invalid or changed block
//!    (2), verify failure (3) and length (4). The 512-byte staged block commits
//!    to flash only when `GetLastError` succeeds with zero errors, preserving
//!    the firmware distinction between acknowledgement and persistence. Status,
//!    media-info and block-read requests reset the expected phase to zero
//!    (`single-source` \[7]).
//! 3. **Media info from formatted root block.** When block 255 begins with
//!    sixteen `0x55` bytes, bytes `6..=23` of the `FT1` media-info record are
//!    copied from root block offsets `0x46..=0x57`; otherwise the US v1.05
//!    defaults are returned (`single-source` \[7]).
//! 4. **`LCD` orientation (`ADR-0078` §3).** `FT2` `BlockWrite` stores 32 rows
//!    of 6 bytes (MSB first, set bit = dark dot) in raw Maple / `KOS` panel
//!    order, where byte 0 bit 7 is bottom-right when mounted upside-down in a
//!    controller. [`SCREEN_DESC`] sets `AuxRotation::R180` so host presenters
//!    rotate it upright without altering the canonical `AUX1` digest
//!    (`consensus` \[4]\[7]).
//! 5. **Calendar and buttons.** The calendar advances strictly from emulated
//!    [`DcTimebase`] ticks (never host wall-clock time). `FT3` reads emit zero
//!    for the trailing weekday byte and writes ignore it (`single-source` \[7]).
//!    `FT3` `GetCondition` returns active-low bits `0..=5` (`Up`, `Down`,
//!    `Left`, `Right`, `A`, `B`) with `Mode` and `Sleep` forced high (`1`,
//!    released) and the trailing three bytes zero (`consensus` \[4]\[7]).
//! 6. **Piezo `PWM` buzzer (`ADR-0078` §4).** Docked mode runs the `LC86K87`
//!    6 MHz ceramic clock with `OCR` divider 1/6 (`1 MHz` `T1L` tick) and
//!    `T1LR = 255 - period`, `T1LC = T1LR + compare` from the first two LE
//!    bytes of the `FT3` `SetCondition` sound word (`consensus` \[4]\[7]). One
//!    48 kHz host audio sample spans exactly `125` ceramic clock cycles
//!    (`6_000_000 / 48_000 = 125`, `125 * 67_032 = DcTimebase::HOST_SAMPLE`).
//!    Each active sample integrates the exact `high_cycles / 125` duty over
//!    those 125 cycles in integer arithmetic, emitting mono PCM on the host
//!    48 kHz grid via [`AuxSink::aux_audio`] without touching console `AUD1`.
//!    Silence (`period == 0`, `compare == 0`, or `compare > period`) emits no
//!    audio batches.
//! 7. **Flash access icon.** Annunciator bit 3 ([`ICON_FLASH`]) asserts while
//!    an `FT1` block write sequence is open and clears on `GetLastError` or
//!    write-state reset (`single-source` \[7]).
//! 8. **Wire retransmit (`FC`).** Because `top-maple` delivers whole frames
//!    without wire bit errors, host `RequestResend` (`FC`) is answered with
//!    `UnknownCommand` (`FD`).
//!
//! ## Known unknowns
//!
//! - `U-5270`: protocol-level vs real docked `LC86K87` firmware behaviour.
//! - `U-5275`: flash-programming busy interval after a write phase ack.
//!
//! References are those of the crate header.

use top_bus::DevicePath;
use top_bus::av::{
    AuxAspect, AuxAudioBatch, AuxPart, AuxPixelFormat, AuxRotation, AuxScreenDesc, AuxScreenRef,
    AuxSink,
};
use top_state::{MemBlock, StateError, pod_enum, pod_struct};
use top_time::DcTimebase;
use top_time::civil::{Civil, CivilTime};

use crate::device::Reply;
use crate::frame::{Command, MAX_PAYLOAD_WORDS};
use crate::function::{DEVICE_INFO_WORDS, DeviceInfo, FunctionSet, padded};

/// Total flash capacity of a Visual Memory Unit in bytes (128 KiB).
pub const FLASH_LEN: usize = BLOCKS * BLOCK_BYTES;
/// Number of 512-byte storage blocks in flash.
pub const BLOCKS: usize = 256;
/// Size of one storage block in bytes.
pub const BLOCK_BYTES: usize = 512;
/// Number of sequential write phases per 512-byte storage block.
pub const WRITE_PHASES: u8 = 4;
/// Size of one write phase payload in bytes.
pub const PHASE_BYTES: usize = 128;

/// Native `LCD` width in dots.
pub const LCD_WIDTH: u16 = 48;
/// Native `LCD` height in dots.
pub const LCD_HEIGHT: u16 = 32;
/// Packed 1bpp `LCD` bitmap length in bytes (`32 * 6`).
pub const LCD_BYTES: usize = 192;
/// Unpacked canonical monochrome `LCD` pixel count (`48 * 32`).
pub const LCD_PIXELS: usize = (LCD_WIDTH as usize) * (LCD_HEIGHT as usize);
/// Number of hardware annunciator icons below the `LCD`.
pub const ICON_COUNT: u8 = 4;

/// Annunciator icon bit 0: File.
pub const ICON_FILE: u8 = 1 << 0;
/// Annunciator icon bit 1: Game.
pub const ICON_GAME: u8 = 1 << 1;
/// Annunciator icon bit 2: Clock.
pub const ICON_CLOCK: u8 = 1 << 2;
/// Annunciator icon bit 3: Flash access.
pub const ICON_FLASH: u8 = 1 << 3;

/// Auxiliary speaker PCM sample rate in Hz (host audio grid).
pub const AUDIO_RATE: u32 = 48_000;

/// Function definition word for `FT3` (timer / clock / keys / buzzer).
/// Consensus \[4]\[7].
pub const TIMER_DEFINITION: u32 = 0x7E7E_3F40;
/// Function definition word for `FT2` (`LCD`). Consensus \[4]\[7].
pub const LCD_DEFINITION: u32 = 0x0005_1000;
/// Function definition word for `FT1` (storage: 1 partition, 512 B blocks,
/// 4 write phases, 1 read phase). Consensus \[4]\[7].
pub const STORAGE_DEFINITION: u32 = 0x000F_4100;

/// `FT1` / `FT2` error bit 0: invalid partition.
pub const ERR_PARTITION: u8 = 1 << 0;
/// `FT1` / `FT2` error bit 1: invalid or mismatched phase.
pub const ERR_PHASE: u8 = 1 << 1;
/// `FT1` / `FT2` error bit 2: out-of-range or changed block number.
pub const ERR_BLOCK: u8 = 1 << 2;
/// `FT1` error bit 3: flash write or verify failure.
pub const ERR_VERIFY: u8 = 1 << 3;
/// `FT1` / `FT2` error bit 4: invalid payload length.
pub const ERR_LENGTH: u8 = 1 << 4;

/// Static `ADR-0078` screen descriptor of a docked Visual Memory Unit.
pub const SCREEN_DESC: AuxScreenDesc = AuxScreenDesc {
    width: LCD_WIDTH,
    height: LCD_HEIGHT,
    format: AuxPixelFormat::Mono,
    aspect: AuxAspect::SQUARE,
    mounting: AuxRotation::R180,
    icon_count: ICON_COUNT,
};

/// Exclusive upper bound for valid `CivilTime` seconds.
const CALENDAR_END: u64 = CivilTime::MAX.seconds() + 1;
/// Exclusive upper bound for sub-second calendar ticks.
const SUBTICKS_END: u64 = DcTimebase::TICKS_PER_SECOND;
/// Exclusive upper bound for the 4-bit icon mask.
const ICONS_END: u8 = 1 << ICON_COUNT;
/// Exclusive upper bound for the 1/6 `LC86K87` docked `T1L` prescaler phase.
const BUZZER_DIV_END: u8 = 6;
/// Exclusive upper bound for `expected_phase` (`0..=4`).
const PHASE_END: u8 = WRITE_PHASES + 1;

/// Bytes in the `AllStatusRequest` free-status extension (20 words).
const FREE_STATUS_BYTES: usize = 80;
/// Ceramic clock cycles (6 MHz) in one 48 kHz host audio sample.
const CERAMIC_CYCLES_PER_SAMPLE: u32 = 125;
/// Peak signed mono PCM amplitude of the piezo buzzer.
const BUZZER_AMPLITUDE: i32 = 4_096;
/// Root block index in standard 128 KiB VMU flash.
const ROOT_BLOCK: usize = 255;
/// File allocation table (FAT) block index in standard 128 KiB VMU flash.
const FAT_BLOCK: usize = 254;
/// Highest directory block index in standard 128 KiB VMU flash.
const DIR_START_BLOCK: usize = 253;
/// Directory length in blocks in standard 128 KiB VMU flash.
const DIR_BLOCKS: usize = 13;
/// FAT entry marker for an unallocated block.
const FAT_FREE: u16 = 0xFFFC;
/// FAT entry marker for the final block of an allocated chain.
const FAT_END: u16 = 0xFFFA;

/// US v1.05 default `FT1` media-info halfwords (`docs/research/dc/maple.md`).
const DEFAULT_MEDIA_INFO: [u16; 12] = [255, 0, 255, 254, 1, 253, 13, 0, 200, 31, 0, 128];

/// Active-low button mask for `FT3` `GetCondition` (bits `0..=5`: `Up`,
/// `Down`, `Left`, `Right`, `A`, `B`; bits `6..=7` forced high / released).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Buttons(pub u8);

impl Buttons {
    /// D-pad up (bit 0).
    pub const UP: u8 = 1 << 0;
    /// D-pad down (bit 1).
    pub const DOWN: u8 = 1 << 1;
    /// D-pad left (bit 2).
    pub const LEFT: u8 = 1 << 2;
    /// D-pad right (bit 3).
    pub const RIGHT: u8 = 1 << 3;
    /// A button (bit 4).
    pub const A: u8 = 1 << 4;
    /// B button (bit 5).
    pub const B: u8 = 1 << 5;
    /// Mask of the non-reported `Mode` and `Sleep` bits forced released (`1`).
    pub const FORCED_RELEASED: u8 = 0xC0;

    /// No buttons pressed (all bits high).
    pub const IDLE: Self = Self(0xFF);

    /// Returns the wire-ready active-low byte with `Mode` and `Sleep` high.
    #[must_use]
    pub const fn wire_byte(self) -> u8 {
        self.0 | Self::FORCED_RELEASED
    }
}

impl Default for Buttons {
    fn default() -> Self {
        Self::IDLE
    }
}

/// Backing 128 KiB flash storage for a Visual Memory Unit.
///
/// Implemented for plain byte slices (for unit tests) and [`MemBlock`] (so
/// dirty-page tracking for savestates and rewind stays intact without lending
/// mutable storage).
pub trait FlashStorage {
    /// Read-only view of the flash bytes.
    fn bytes(&self) -> &[u8];

    /// Overwrite `data.len()` bytes starting at byte `offset`. Returns `false`
    /// without mutating storage if the range is out of bounds.
    fn write_bytes(&mut self, offset: usize, data: &[u8]) -> bool;

    /// Zero the entire 128 KiB flash region. Returns `false` if storage is
    /// smaller than [`FLASH_LEN`].
    fn clear_all(&mut self) -> bool;
}

impl FlashStorage for [u8] {
    fn bytes(&self) -> &[u8] {
        self
    }

    fn write_bytes(&mut self, offset: usize, data: &[u8]) -> bool {
        let Some(end) = offset.checked_add(data.len()) else {
            return false;
        };
        let Some(dst) = self.get_mut(offset..end) else {
            return false;
        };
        dst.copy_from_slice(data);
        true
    }

    fn clear_all(&mut self) -> bool {
        let Some(dst) = self.get_mut(..FLASH_LEN) else {
            return false;
        };
        dst.fill(0);
        true
    }
}

impl FlashStorage for [u8; FLASH_LEN] {
    fn bytes(&self) -> &[u8] {
        self
    }

    fn write_bytes(&mut self, offset: usize, data: &[u8]) -> bool {
        self.as_mut_slice().write_bytes(offset, data)
    }

    fn clear_all(&mut self) -> bool {
        self.fill(0);
        true
    }
}

impl FlashStorage for MemBlock {
    fn bytes(&self) -> &[u8] {
        self.bytes()
    }

    fn write_bytes(&mut self, offset: usize, data: &[u8]) -> bool {
        self.write(offset, data)
    }

    fn clear_all(&mut self) -> bool {
        self.fill(0, FLASH_LEN, 0)
    }
}

/// Formats a 128 KiB flash image with a standard empty VMU filesystem
/// (root block 255 with sixteen `0x55` magic bytes and FAT block 254).
///
/// Only touches the FAT and root blocks after clearing so zero-backed
/// [`MemBlock`] pages `0..31` stay unstamped. Returns `false` if `flash` is
/// shorter than [`FLASH_LEN`].
#[must_use]
pub fn format_default_flash<F: FlashStorage + ?Sized>(flash: &mut F) -> bool {
    if !flash.clear_all() {
        return false;
    }
    let mut fat = [0u8; BLOCK_BYTES];
    let dir_first = DIR_START_BLOCK + 1 - DIR_BLOCKS;
    for block in 0..BLOCKS {
        let entry: u16 = if block == ROOT_BLOCK || block == FAT_BLOCK || block == dir_first {
            FAT_END
        } else if block > dir_first && block <= DIR_START_BLOCK {
            u16::try_from(block - 1).unwrap_or(FAT_END)
        } else {
            FAT_FREE
        };
        let at = block * 2;
        fat[at..at + 2].copy_from_slice(&entry.to_le_bytes());
    }
    let mut root = [0u8; BLOCK_BYTES];
    root[..16].fill(0x55);
    root[0x44..0x46].copy_from_slice(&u16::try_from(ROOT_BLOCK).unwrap_or(255).to_le_bytes());
    for (index, &halfword) in DEFAULT_MEDIA_INFO[3..].iter().enumerate() {
        let at = 0x46 + index * 2;
        root[at..at + 2].copy_from_slice(&halfword.to_le_bytes());
    }
    flash.write_bytes(FAT_BLOCK * BLOCK_BYTES, &fat)
        && flash.write_bytes(ROOT_BLOCK * BLOCK_BYTES, &root)
}

/// Maple command lifecycle mode of a docked VMU (quirk 1).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
enum Mode {
    /// Waiting for `DeviceRequest` (`01`).
    #[default]
    Waiting = 0,
    /// Initialised and accepting commands.
    Running = 1,
    /// Shut down by `DeviceKill` (`04`) until port reset.
    Killed = 2,
}

pod_enum!(Mode: u8 { Waiting = 0, Running = 1, Killed = 2 });

/// Serialisable scalar state of a protocol-level Visual Memory Unit
/// (savestate chunk `DCVM`, path `[5, port, socket, 0]`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    mode: Mode,
    /// Last host tick to which calendar and buzzer have been caught up.
    at: u64,
    /// Next 48 kHz host audio grid sample index.
    next_sample: u64,
    /// Emulated civil calendar in whole seconds since `1970-01-01 00:00:00`.
    calendar_seconds: u64,
    /// Sub-second remainder ticks in `0..DcTimebase::TICKS_PER_SECOND`.
    calendar_subticks: u64,
    /// Active-low button mask (`Buttons::wire_byte`).
    buttons: u8,
    /// Whether the `LCD` panel is powered / driven.
    powered: bool,
    /// Active 4-bit annunciator icon mask.
    icons: u8,
    /// Raw Maple `FT2` 1bpp `LCD` bitmap (32 rows × 6 bytes, MSB first).
    lcd: [u8; LCD_BYTES],
    /// `FT3` buzzer period byte (`T1LR = 255 - buzzer_period`).
    buzzer_period: u8,
    /// `FT3` buzzer compare offset (`T1LC = T1LR + buzzer_compare`).
    buzzer_compare: u8,
    /// Current 8-bit `T1L` counter value.
    buzzer_counter: u8,
    /// Current 1/6 docked ceramic clock prescaler phase (`0..6`).
    buzzer_div: u8,
    /// Whether an `FT1` 4-phase block write sequence is open.
    write_active: bool,
    /// Next expected `FT1` write phase (`0..=4`).
    expected_phase: u8,
    /// Block number latched on phase 0 of the active write sequence.
    write_block: u16,
    /// Accumulated `FT1` error flags for the active write sequence.
    write_errors: u8,
    /// 512-byte staging buffer for the four 128-byte write phases.
    write_stage: [u8; BLOCK_BYTES],
}

pod_struct!(State {
    1 => mode: Mode,
    2 => at: u64,
    3 => next_sample: u64,
    4 => calendar_seconds: u64 => 0..CALENDAR_END,
    5 => calendar_subticks: u64 => 0..SUBTICKS_END,
    6 => buttons: u8,
    7 => powered: bool,
    8 => icons: u8 => 0..ICONS_END,
    9 => lcd: [u8; LCD_BYTES],
    10 => buzzer_period: u8,
    11 => buzzer_compare: u8,
    12 => buzzer_counter: u8,
    13 => buzzer_div: u8 => 0..BUZZER_DIV_END,
    14 => write_active: bool,
    15 => expected_phase: u8 => 0..PHASE_END,
    16 => write_block: u16,
    17 => write_errors: u8,
    18 => write_stage: [u8; BLOCK_BYTES],
});

impl Default for State {
    fn default() -> Self {
        Self::power_on(0, CivilTime::Y2000)
    }
}

impl State {
    /// Initial power-on state at host tick `at` with calendar seeded to `date`.
    #[must_use]
    pub const fn power_on(at: u64, date: CivilTime) -> Self {
        Self {
            mode: Mode::Waiting,
            at,
            next_sample: at.div_ceil(DcTimebase::HOST_SAMPLE),
            calendar_seconds: date.seconds(),
            calendar_subticks: 0,
            buttons: Buttons::IDLE.wire_byte(),
            powered: true,
            icons: 0,
            lcd: [0; LCD_BYTES],
            buzzer_period: 0,
            buzzer_compare: 0,
            buzzer_counter: 0,
            buzzer_div: 0,
            write_active: false,
            expected_phase: 0,
            write_block: 0,
            write_errors: 0,
            write_stage: [0; BLOCK_BYTES],
        }
    }

    /// Last host tick to which this unit has been caught up.
    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    /// Checks cross-field invariants that a saved state must satisfy on load.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.calendar_seconds < CALENDAR_END
            && self.calendar_subticks < SUBTICKS_END
            && self.icons < ICONS_END
            && self.buzzer_div < BUZZER_DIV_END
            && self.expected_phase < PHASE_END
            && self.next_sample == self.at.div_ceil(DcTimebase::HOST_SAMPLE)
            && (self.write_active || (self.expected_phase == 0 && self.write_errors == 0))
    }

    /// Checks invariants against a machine cut tick `cut`.
    #[must_use]
    pub const fn is_valid_at(&self, cut: u64) -> bool {
        self.is_valid() && self.at == cut
    }
}

/// Protocol-level Sega Dreamcast Visual Memory Unit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Vmu {
    state: State,
    /// Unpacked canonical `Mono` dots (`0` unlit, `1` lit) matching `state.lcd`.
    lcd_dots: [u8; LCD_PIXELS],
}

impl Default for Vmu {
    fn default() -> Self {
        Self::power_on(0, CivilTime::Y2000)
    }
}

impl Vmu {
    /// Creates a docked VMU at host tick `at` with calendar seeded to `date`.
    #[must_use]
    pub fn power_on(at: u64, date: CivilTime) -> Self {
        Self {
            state: State::power_on(at, date),
            lcd_dots: [0; LCD_PIXELS],
        }
    }

    /// Rebuilds a live unit from its serialised scalar state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if cross-field invariants fail.
    pub fn from_state(state: &State) -> Result<Self, StateError> {
        if !state.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        let mut unit = Self {
            state: *state,
            lcd_dots: [0; LCD_PIXELS],
        };
        unit.unpack_lcd();
        Ok(unit)
    }

    /// Returns the serialisable scalar state of this unit.
    #[must_use]
    pub const fn state(&self) -> &State {
        &self.state
    }

    /// Returns the static Maple device status block (US v1.05 VMU).
    #[must_use]
    pub fn info(&self) -> DeviceInfo {
        DeviceInfo {
            functions: FunctionSet::STORAGE
                .union(FunctionSet::LCD)
                .union(FunctionSet::TIMER),
            function_data: [TIMER_DEFINITION, LCD_DEFINITION, STORAGE_DEFINITION],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"Visual Memory"),
            licence: padded(b"Produced By or Under License From SEGA ENTERPRISES,LTD."),
            standby_current: 124,
            maximum_current: 130,
        }
    }

    /// Sets the active-low button state. `Mode` and `Sleep` stay released.
    pub const fn set_buttons(&mut self, buttons: Buttons) {
        self.state.buttons = buttons.wire_byte();
    }

    /// Returns the current active-low button state.
    #[must_use]
    pub const fn buttons(&self) -> Buttons {
        Buttons(self.state.buttons)
    }

    /// Returns the current emulated civil calendar time.
    #[must_use]
    pub const fn calendar(&self) -> CivilTime {
        match CivilTime::new(self.state.calendar_seconds) {
            Some(time) => time,
            None => CivilTime::MAX,
        }
    }

    /// Returns the packed 192-byte Maple `FT2` `LCD` bitmap.
    #[must_use]
    pub const fn lcd_raw(&self) -> &[u8; LCD_BYTES] {
        &self.state.lcd
    }

    /// Returns the active 4-bit annunciator icon bitmask.
    #[must_use]
    pub const fn icons(&self) -> u8 {
        self.state.icons
    }

    /// Returns whether the piezo `PWM` buzzer is actively switching.
    #[must_use]
    pub const fn buzzer_active(&self) -> bool {
        self.state.buzzer_period != 0
            && self.state.buzzer_compare != 0
            && self.state.buzzer_compare <= self.state.buzzer_period
    }

    /// Handles a Maple port reset (`Pattern::Reset`): returns to waiting mode,
    /// clears `LCD` and icons, cancels any open write, and silences the buzzer
    /// while preserving calendar and button state (quirk 1).
    pub fn port_reset(&mut self) {
        self.state.mode = Mode::Waiting;
        self.state.powered = true;
        self.state.icons = 0;
        self.state.lcd.fill(0);
        self.lcd_dots.fill(0);
        self.silence_buzzer();
        self.reset_write_state();
    }

    /// Handles one Maple frame using `flash` as the unit's 128 KiB storage.
    pub fn request_with_flash<F: FlashStorage + ?Sized>(
        &mut self,
        command: u8,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
        flash: &mut F,
    ) -> Reply {
        let command = Command::from_byte(command);
        match (self.state.mode, command) {
            (Mode::Waiting, Some(Command::DeviceRequest)) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.state.mode = Mode::Running;
                return self.handle_device_request(out);
            }
            (Mode::Killed | Mode::Waiting, _) => return Reply::NONE,
            (Mode::Running, _) => {}
        }
        match command {
            Some(Command::DeviceRequest) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.handle_device_request(out)
            }
            Some(Command::AllStatusRequest) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.reset_write_state();
                put_words(out, 0, &self.info().to_words());
                put_words(out, DEVICE_INFO_WORDS, &Self::free_status());
                Reply {
                    command: Command::DeviceAllStatus,
                    words: 48,
                }
            }
            Some(Command::DeviceReset) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.state.mode = Mode::Waiting;
                self.silence_buzzer();
                self.reset_write_state();
                Reply::ACK
            }
            Some(Command::DeviceKill) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.state.mode = Mode::Killed;
                self.silence_buzzer();
                self.reset_write_state();
                Reply::ACK
            }
            Some(
                cmd @ (Command::GetCondition
                | Command::GetMediaInfo
                | Command::BlockRead
                | Command::BlockWrite
                | Command::GetLastError
                | Command::SetCondition),
            ) => self.handle_function_command(cmd, payload, out, flash),
            _ => Reply::UNKNOWN,
        }
    }

    fn handle_device_request(&mut self, out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        self.reset_write_state();
        put_words(out, 0, &self.info().to_words());
        Reply {
            command: Command::DeviceStatus,
            words: 28,
        }
    }

    fn handle_function_command<F: FlashStorage + ?Sized>(
        &mut self,
        command: Command,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
        flash: &mut F,
    ) -> Reply {
        let Some(&func_word) = payload.first() else {
            return Reply::RESEND;
        };
        let func = FunctionSet::from_wire(func_word);
        match (command, func) {
            (Command::GetMediaInfo, FunctionSet::STORAGE) => {
                self.ft1_get_media_info(payload, out, flash.bytes())
            }
            (Command::BlockRead, FunctionSet::STORAGE) => {
                self.ft1_block_read(payload, out, flash.bytes())
            }
            (Command::BlockWrite, FunctionSet::STORAGE) => self.ft1_block_write(payload),
            (Command::GetLastError, FunctionSet::STORAGE) => {
                self.ft1_get_last_error(payload, out, flash)
            }
            (Command::GetMediaInfo, FunctionSet::LCD) => Self::ft2_get_media_info(payload, out),
            (Command::BlockWrite, FunctionSet::LCD) => self.ft2_block_write(payload, out),
            (Command::GetCondition, FunctionSet::TIMER) => self.ft3_get_condition(payload, out),
            (Command::BlockRead, FunctionSet::TIMER) => self.ft3_block_read(payload, out),
            (Command::BlockWrite, FunctionSet::TIMER) => self.ft3_block_write(payload),
            (Command::SetCondition, FunctionSet::TIMER) => self.ft3_set_condition(payload),
            _ => Reply::UNSUPPORTED,
        }
    }

    fn ft1_get_media_info(
        &mut self,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
        flash: &[u8],
    ) -> Reply {
        self.reset_write_state();
        if payload.len() != 2 {
            return error_reply(Command::FileError, ERR_LENGTH, out);
        }
        if payload[1] != 0 {
            return error_reply(Command::FileError, ERR_PARTITION, out);
        }
        let mut record = [0u8; 24];
        for (index, &halfword) in DEFAULT_MEDIA_INFO.iter().enumerate() {
            let at = index * 2;
            record[at..at + 2].copy_from_slice(&halfword.to_le_bytes());
        }
        let root_start = ROOT_BLOCK * BLOCK_BYTES;
        if let Some(root) = flash
            .get(root_start..root_start + BLOCK_BYTES)
            .filter(|root| root[..16] == [0x55; 16])
        {
            record[6..24].copy_from_slice(&root[0x46..0x58]);
        }
        out[0] = FunctionSet::STORAGE.to_wire();
        for (dst, chunk) in out[1..7].iter_mut().zip(record.chunks_exact(4)) {
            *dst = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        Reply {
            command: Command::DataTransfer,
            words: 7,
        }
    }

    fn ft1_block_read(
        &mut self,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
        flash: &[u8],
    ) -> Reply {
        self.reset_write_state();
        let Some(&location) = payload.get(1) else {
            return error_reply(Command::FileError, ERR_LENGTH, out);
        };
        let (partition, phase, block) = decode_location(location);
        let mut errs = 0u8;
        if payload.len() != 2 {
            errs |= ERR_LENGTH;
        }
        if partition != 0 {
            errs |= ERR_PARTITION;
        }
        if phase != 0 {
            errs |= ERR_PHASE;
        }
        if usize::from(block) >= BLOCKS {
            errs |= ERR_BLOCK;
        }
        if errs != 0 {
            return error_reply(Command::FileError, errs, out);
        }
        let start = usize::from(block) * BLOCK_BYTES;
        let Some(slice) = flash.get(start..start + BLOCK_BYTES) else {
            return error_reply(Command::FileError, ERR_VERIFY, out);
        };
        out[0] = FunctionSet::STORAGE.to_wire();
        out[1] = location;
        for (dst, chunk) in out[2..130].iter_mut().zip(slice.chunks_exact(4)) {
            *dst = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        Reply {
            command: Command::DataTransfer,
            words: 130,
        }
    }

    fn ft1_block_write(&mut self, payload: &[u32]) -> Reply {
        self.state.icons |= ICON_FLASH;
        let Some(&location) = payload.get(1) else {
            if !self.state.write_active {
                self.state.write_active = true;
                self.state.expected_phase = 0;
                self.state.write_errors = 0;
            }
            self.state.write_errors |= ERR_LENGTH;
            return Reply::ACK;
        };
        let (partition, phase, block) = decode_location(location);
        if !self.state.write_active {
            self.state.write_active = true;
            self.state.expected_phase = 0;
            self.state.write_errors = 0;
            self.state.write_block = block;
        }
        if partition != 0 {
            self.state.write_errors |= ERR_PARTITION;
        }
        if phase != self.state.expected_phase || phase >= WRITE_PHASES {
            self.state.write_errors |= ERR_PHASE;
        }
        if usize::from(block) >= BLOCKS || block != self.state.write_block {
            self.state.write_errors |= ERR_BLOCK;
        }
        if payload.len() != 34 {
            self.state.write_errors |= ERR_LENGTH;
        }
        if self.state.write_errors == 0 {
            let offset = usize::from(phase) * PHASE_BYTES;
            for (dst, &word) in self.state.write_stage[offset..offset + PHASE_BYTES]
                .chunks_exact_mut(4)
                .zip(&payload[2..34])
            {
                dst.copy_from_slice(&word.to_le_bytes());
            }
            self.state.expected_phase += 1;
        }
        Reply::ACK
    }

    fn ft1_get_last_error<F: FlashStorage + ?Sized>(
        &mut self,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
        flash: &mut F,
    ) -> Reply {
        let mut errs = self.state.write_errors;
        let was_active = self.state.write_active;
        let expected_phase = self.state.expected_phase;
        let expected_block = self.state.write_block;
        if payload.len() != 2 {
            errs |= ERR_LENGTH;
        }
        let target_block = if let Some(&location) = payload.get(1) {
            let (partition, phase, block) = decode_location(location);
            if partition != 0 {
                errs |= ERR_PARTITION;
            }
            if !was_active || phase != expected_phase || expected_phase != WRITE_PHASES {
                errs |= ERR_PHASE;
            }
            if usize::from(block) >= BLOCKS || (was_active && block != expected_block) {
                errs |= ERR_BLOCK;
            }
            block
        } else {
            errs |= ERR_PHASE;
            0
        };
        let staged = self.state.write_stage;
        self.reset_write_state();
        if errs != 0 {
            return error_reply(Command::FileError, errs, out);
        }
        let offset = usize::from(target_block) * BLOCK_BYTES;
        if !flash.write_bytes(offset, &staged) {
            return error_reply(Command::FileError, ERR_VERIFY, out);
        }
        Reply::ACK
    }

    fn ft2_get_media_info(payload: &[u32], out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        let Some(&location) = payload.get(1) else {
            return error_reply(Command::LcdError, ERR_LENGTH, out);
        };
        let (partition, phase, block) = decode_location(location);
        let mut errs = 0u8;
        if payload.len() != 2 {
            errs |= ERR_LENGTH;
        }
        if partition != 0 {
            errs |= ERR_PARTITION;
        }
        if phase != 0 {
            errs |= ERR_PHASE;
        }
        if block != 0 {
            errs |= ERR_BLOCK;
        }
        if errs != 0 {
            return error_reply(Command::LcdError, errs, out);
        }
        out[0] = FunctionSet::LCD.to_wire();
        out[1] = u32::from_le_bytes([0x2F, 0x1F, 0x10, 0x02]);
        Reply {
            command: Command::DataTransfer,
            words: 2,
        }
    }

    fn ft2_block_write(&mut self, payload: &[u32], out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        let Some(&location) = payload.get(1) else {
            return error_reply(Command::LcdError, ERR_LENGTH, out);
        };
        let (partition, phase, block) = decode_location(location);
        let mut errs = 0u8;
        if payload.len() != 50 {
            errs |= ERR_LENGTH;
        }
        if partition != 0 {
            errs |= ERR_PARTITION;
        }
        if phase != 0 {
            errs |= ERR_PHASE;
        }
        if block != 0 {
            errs |= ERR_BLOCK;
        }
        if errs != 0 {
            return error_reply(Command::LcdError, errs, out);
        }
        for (dst, &word) in self.state.lcd.chunks_exact_mut(4).zip(&payload[2..50]) {
            dst.copy_from_slice(&word.to_le_bytes());
        }
        self.state.powered = true;
        self.unpack_lcd();
        Reply::ACK
    }

    fn ft3_get_condition(&self, payload: &[u32], out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        if payload.len() != 1 {
            return Reply::RESEND;
        }
        out[0] = FunctionSet::TIMER.to_wire();
        out[1] = u32::from_le_bytes([self.state.buttons | Buttons::FORCED_RELEASED, 0, 0, 0]);
        Reply {
            command: Command::DataTransfer,
            words: 2,
        }
    }

    fn ft3_block_read(&self, payload: &[u32], out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        if payload.len() != 2 || payload[1] != 0 {
            return Reply::RESEND;
        }
        let civil = self.calendar().civil();
        let [year_lo, year_hi] = civil.year.to_le_bytes();
        out[0] = FunctionSet::TIMER.to_wire();
        out[1] = u32::from_le_bytes([year_lo, year_hi, civil.month, civil.day]);
        out[2] = u32::from_le_bytes([civil.hour, civil.minute, civil.second, 0]);
        Reply {
            command: Command::DataTransfer,
            words: 3,
        }
    }

    fn ft3_block_write(&mut self, payload: &[u32]) -> Reply {
        if payload.len() != 4 || payload[1] != 0 {
            return Reply::RESEND;
        }
        let [year_lo, year_hi, month, day] = payload[2].to_le_bytes();
        let [hour, minute, second, _weekday] = payload[3].to_le_bytes();
        let civil = Civil {
            year: u16::from_le_bytes([year_lo, year_hi]),
            month,
            day,
            weekday: 0,
            hour,
            minute,
            second,
        };
        let Some(time) = CivilTime::from_civil(&civil) else {
            return Reply::RESEND;
        };
        self.state.calendar_seconds = time.seconds();
        self.state.calendar_subticks = 0;
        Reply::ACK
    }

    fn ft3_set_condition(&mut self, payload: &[u32]) -> Reply {
        if payload.len() != 2 {
            return Reply::RESEND;
        }
        let [period, compare, _, _] = payload[1].to_le_bytes();
        self.state.buzzer_period = period;
        self.state.buzzer_compare = compare;
        self.state.buzzer_div = 0;
        self.state.buzzer_counter = if self.buzzer_active() {
            255 - period
        } else {
            0
        };
        Reply::ACK
    }

    fn reset_write_state(&mut self) {
        self.state.write_active = false;
        self.state.expected_phase = 0;
        self.state.write_block = 0;
        self.state.write_errors = 0;
        self.state.write_stage.fill(0);
        self.state.icons &= !ICON_FLASH;
    }

    const fn silence_buzzer(&mut self) {
        self.state.buzzer_period = 0;
        self.state.buzzer_compare = 0;
        self.state.buzzer_counter = 0;
        self.state.buzzer_div = 0;
    }

    fn unpack_lcd(&mut self) {
        for row in 0..usize::from(LCD_HEIGHT) {
            for col in 0..usize::from(LCD_WIDTH) {
                let byte = self.state.lcd[row * 6 + (col / 8)];
                let bit = 7 - (col % 8);
                self.lcd_dots[row * usize::from(LCD_WIDTH) + col] = (byte >> bit) & 1;
            }
        }
    }

    fn advance_calendar(&mut self, delta_ticks: u64) {
        let total = u128::from(self.state.calendar_subticks) + u128::from(delta_ticks);
        let second_ticks = u128::from(DcTimebase::TICKS_PER_SECOND);
        let whole = u64::try_from(total / second_ticks).unwrap_or(u64::MAX);
        self.state.calendar_subticks = u64::try_from(total % second_ticks).unwrap_or(0);
        self.state.calendar_seconds = self
            .state
            .calendar_seconds
            .saturating_add(whole)
            .min(CivilTime::MAX.seconds());
    }

    fn step_buzzer_sample(&mut self) -> i16 {
        let reload = 255 - self.state.buzzer_period;
        let compare = reload.saturating_add(self.state.buzzer_compare);
        let mut high_cycles: i32 = 0;
        for _ in 0..CERAMIC_CYCLES_PER_SAMPLE {
            if self.state.buzzer_counter >= compare {
                high_cycles += 1;
            }
            self.state.buzzer_div += 1;
            if self.state.buzzer_div >= BUZZER_DIV_END {
                self.state.buzzer_div = 0;
                if self.state.buzzer_counter == u8::MAX {
                    self.state.buzzer_counter = reload;
                } else {
                    self.state.buzzer_counter += 1;
                }
            }
        }
        let span = i32::try_from(CERAMIC_CYCLES_PER_SAMPLE).unwrap_or(125);
        let centered = 2 * high_cycles - span;
        i16::try_from((centered * BUZZER_AMPLITUDE) / span).unwrap_or(0)
    }

    /// 80-byte free-status extension returned by `AllStatusRequest` (US v1.05).
    fn free_status() -> [u32; FREE_STATUS_BYTES / 4] {
        let text: [u8; FREE_STATUS_BYTES] = padded(
            b"Version 1.005,1999/10/26,315-6208-05,SEGA Visual Memory System BIOS Produced by Sue",
        );
        let mut words = [0u32; FREE_STATUS_BYTES / 4];
        for (word, chunk) in words.iter_mut().zip(text.chunks_exact(4)) {
            *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        words
    }
}

impl AuxPart for Vmu {
    fn screen_desc(&self) -> AuxScreenDesc {
        SCREEN_DESC
    }

    fn has_speaker(&self) -> bool {
        true
    }

    fn advance_to<S: AuxSink + ?Sized>(&mut self, path: DevicePath, at: u64, sink: &mut S) {
        if at <= self.state.at {
            return;
        }
        let delta = at - self.state.at;
        self.advance_calendar(delta);
        self.state.at = at;

        let target_samples = at.div_ceil(DcTimebase::HOST_SAMPLE);
        if target_samples <= self.state.next_sample {
            return;
        }
        if !self.buzzer_active() {
            self.state.next_sample = target_samples;
            return;
        }
        let mut chunk = [0_i16; 256];
        while self.state.next_sample < target_samples {
            let first = self.state.next_sample;
            let remaining = target_samples - first;
            let cap = u64::try_from(chunk.len()).unwrap_or(256);
            let count = usize::try_from(remaining.min(cap)).unwrap_or(chunk.len());
            for sample in &mut chunk[..count] {
                *sample = self.step_buzzer_sample();
            }
            self.state.next_sample = first + u64::try_from(count).unwrap_or(0);
            sink.aux_audio(AuxAudioBatch {
                path,
                first,
                rate: AUDIO_RATE,
                samples: &chunk[..count],
            });
        }
    }

    fn screen(&self, path: DevicePath) -> AuxScreenRef<'_> {
        AuxScreenRef {
            path,
            desc: SCREEN_DESC,
            powered: self.state.powered,
            icons: u32::from(self.state.icons),
            pixels: &self.lcd_dots,
        }
    }
}

/// Decodes a Maple location word `[partition, phase, block_hi, block_lo]`.
const fn decode_location(word: u32) -> (u8, u8, u16) {
    let [partition, phase, block_hi, block_lo] = word.to_le_bytes();
    (partition, phase, u16::from_be_bytes([block_hi, block_lo]))
}

/// Writes a 1-word `FileError` (`FB`) or `LcdError` (`FA`) reply whose final
/// RAM byte holds `flags`.
fn error_reply(command: Command, flags: u8, out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
    out[0] = u32::from_le_bytes([0, 0, 0, flags]);
    Reply { command, words: 1 }
}

/// Copies `data` into `out` starting at word index `at`.
fn put_words(out: &mut [u32; MAX_PAYLOAD_WORDS], at: usize, data: &[u32]) {
    out[at..at + data.len()].copy_from_slice(data);
}
