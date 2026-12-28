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
//! | `FC` Request resend | — | 0 | rebuilds previous reply without side effects (`single-source` \[7]) |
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
//!    the `LCD`, icons, write staging and buzzer while keeping the battery-
//!    backed calendar (`consensus` \[2]\[7]).
//! 2. **Deferred `FT1` write completion (`U-5270`).** Each `BlockWrite` phase
//!    (`0..=3`, 128 bytes each) acknowledges with `07` before reporting errors.
//!    Errors accumulate across the sequence and are reported by `GetLastError`
//!    (`0D`, expecting phase `4`) as a one-word `FB` payload whose final RAM
//!    byte holds bits for partition (0), phase (1), invalid or changed block
//!    (2), verify failure (3) and length (4). The 512-byte staged block commits
//!    to flash only when `GetLastError` succeeds with zero errors, preserving
//!    the firmware distinction between acknowledgement and persistence. Status,
//!    media-info (both `FT1` and `FT2`) and `FT1` block-read queries reset the
//!    expected phase and staging state (`single-source` \[7]).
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
//!    [`DcTimebase`] ticks (never host wall-clock time) and survives console
//!    power cycling (`ADR-0069` A2, O4). `FT3` reads emit zero for the
//!    trailing weekday byte and writes ignore it (`single-source` \[7]).
//!    `FT3` `GetCondition` returns active-low bits `0..=5` (`Up`, `Down`,
//!    `Left`, `Right`, `A`, `B`) with `Mode` and `Sleep` forced high (`1`,
//!    released) and the trailing three bytes zero (`consensus` \[4]\[7]).
//! 6. **Piezo `PWM` buzzer (`ADR-0078` §4).** Docked mode selects the
//!    `LC86K87` 6 MHz ceramic clock with `OCR` divider 1/6 (`1 MHz` `T1L`
//!    tick, `single-source` \[7]) and `T1LR = 255 - period`,
//!    `T1LC = T1LR + compare` from the first two LE bytes of the `FT3`
//!    `SetCondition` sound word (`consensus` \[4]\[7]). One 48 kHz host audio
//!    sample spans exactly `125` ceramic cycles of `67_032` host ticks each
//!    (`125 * 67_032 = DcTimebase::HOST_SAMPLE`). The oscillator advances
//!    strictly to the requested tick `at`, retaining partial-sample integration
//!    in [`State`] across mid-sample cuts, commands and savestates, and emits
//!    each sample only once all 125 ceramic cycles have elapsed. Sound word
//!    `00 00` silences the buzzer (`consensus` \[4]\[7]); `period == 0`,
//!    `compare == 0`, or `compare > period` likewise keep the output silent
//!    (`single-source` \[7]) and emit no batches for fully silent samples.
//! 7. **Flash access icon.** Annunciator bit 3 ([`ICON_FLASH`]) asserts while
//!    an `FT1` block write sequence is open and clears on `GetLastError` or
//!    write-state reset (`single-source` \[7]).
//! 8. **Host `RequestResend` (`FC`).** A running US v1.05 VMU responds to host
//!    `RequestResend` (`FC`) by rebuilding its previous reply without repeating
//!    write side effects (`single-source` \[7]). The compact reply context is
//!    retained in [`State`] across savestates and cleared on reset/kill.
//! 9. **Display delivery** (ADR-0078 §§3, 6). A successful LCD write counts
//!    even when it repeats the bitmap. A flash icon transition or port reset
//!    also requires a fresh view. The pending notification is presentation
//!    bookkeeping. Restoring a unit always requests a fresh view.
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
/// Host [`DcTimebase`] ticks per single 6 MHz docked ceramic clock cycle.
pub const CERAMIC_TICK: u64 = 67_032;
/// Docked 6 MHz ceramic clock cycles per 48 kHz host audio sample.
pub const CERAMIC_CYCLES_PER_SAMPLE: u16 = 125;

const _: () = {
    assert!(CERAMIC_TICK * 6_000_000 == DcTimebase::TICKS_PER_SECOND);
    assert!(CERAMIC_TICK * (CERAMIC_CYCLES_PER_SAMPLE as u64) == DcTimebase::HOST_SAMPLE);
};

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
/// Inclusive lower bound for partial-sample PWM accumulator (`-124..=124`).
const BUZZER_ACCUM_MIN: i16 = -124;
/// Exclusive upper bound for partial-sample PWM accumulator (`-124..125`).
const BUZZER_ACCUM_END: i16 = 125;
/// Exclusive upper bound for `expected_phase` (`0..=4`).
const PHASE_END: u8 = WRITE_PHASES + 1;
/// Block count as `u16` for bounds checks without casts.
const BLOCKS_U16: u16 = 256;

/// Valid protocol error bits for `FT1` `BlockWrite` staging and `FileError`
/// replies (excluding standalone `ERR_VERIFY`).
const FT1_WRITE_ERR_MASK: u8 = ERR_PARTITION | ERR_PHASE | ERR_BLOCK | ERR_LENGTH;
/// Valid error bits in an `FT2` `LcdError` reply.
const FT2_ERR_MASK: u8 = ERR_PARTITION | ERR_PHASE | ERR_BLOCK | ERR_LENGTH;

/// Bytes in the `AllStatusRequest` free-status extension (20 words).
const FREE_STATUS_BYTES: usize = 80;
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

/// Kind of the previous Maple reply rebuilt on host `RequestResend` (`FC`,
/// quirk 8).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
enum LastReplyKind {
    /// No previous reply (before `DeviceRequest` or after reset/kill).
    #[default]
    None = 0,
    DeviceStatus = 1,
    DeviceAllStatus = 2,
    Ack = 3,
    Ft1MediaInfo = 4,
    Ft1BlockRead = 5,
    Ft2MediaInfo = 6,
    Ft3Condition = 7,
    Ft3Calendar = 8,
    FileError = 9,
    LcdError = 10,
    FunctionNotSupported = 11,
    UnknownCommand = 12,
    RequestResend = 13,
}

pod_enum!(LastReplyKind: u8 {
    None = 0,
    DeviceStatus = 1,
    DeviceAllStatus = 2,
    Ack = 3,
    Ft1MediaInfo = 4,
    Ft1BlockRead = 5,
    Ft2MediaInfo = 6,
    Ft3Condition = 7,
    Ft3Calendar = 8,
    FileError = 9,
    LcdError = 10,
    FunctionNotSupported = 11,
    UnknownCommand = 12,
    RequestResend = 13,
});

/// Serialisable scalar state of a protocol-level Visual Memory Unit
/// (embedded in savestate chunk `DCVM`, path `[5, port, socket, 0]`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    mode: Mode,
    /// Last host tick to which calendar and buzzer have been caught up.
    at: u64,
    /// Next 48 kHz host audio grid sample index (`at / HOST_SAMPLE`).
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
    /// Signed sum of active ceramic cycles (`+1` high, `-1` low) in the
    /// current incomplete 48 kHz sample (`-124..=124`).
    buzzer_accum: i16,
    /// Whether at least one ceramic cycle in the current incomplete sample had
    /// the buzzer actively switching.
    sample_active: bool,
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
    /// Kind of previous reply for host `RequestResend` (`FC`).
    last_reply_kind: LastReplyKind,
    /// First auxiliary context word for rebuilding the previous reply.
    last_reply_w0: u32,
    /// Second auxiliary context word for rebuilding the previous reply.
    last_reply_w1: u32,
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
    14 => buzzer_accum: i16 => BUZZER_ACCUM_MIN..BUZZER_ACCUM_END,
    15 => sample_active: bool,
    16 => write_active: bool,
    17 => expected_phase: u8 => 0..PHASE_END,
    18 => write_block: u16,
    19 => write_errors: u8,
    20 => write_stage: [u8; BLOCK_BYTES],
    21 => last_reply_kind: LastReplyKind,
    22 => last_reply_w0: u32,
    23 => last_reply_w1: u32,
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
            next_sample: at / DcTimebase::HOST_SAMPLE,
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
            buzzer_accum: 0,
            sample_active: false,
            write_active: false,
            expected_phase: 0,
            write_block: 0,
            write_errors: 0,
            write_stage: [0; BLOCK_BYTES],
            last_reply_kind: LastReplyKind::None,
            last_reply_w0: 0,
            last_reply_w1: 0,
        }
    }

    /// State after a console power cycle (`ADR-0069` A2, O4): preserves the
    /// battery-backed calendar, fractional second phase and held buttons while
    /// resetting volatile Maple, display, write and buzzer state to tick zero.
    #[must_use]
    pub const fn power_cycled(&self) -> Self {
        Self {
            mode: Mode::Waiting,
            at: 0,
            next_sample: 0,
            calendar_seconds: self.calendar_seconds,
            calendar_subticks: self.calendar_subticks,
            buttons: self.buttons | Buttons::FORCED_RELEASED,
            powered: true,
            icons: 0,
            lcd: [0; LCD_BYTES],
            buzzer_period: 0,
            buzzer_compare: 0,
            buzzer_counter: 0,
            buzzer_div: 0,
            buzzer_accum: 0,
            sample_active: false,
            write_active: false,
            expected_phase: 0,
            write_block: 0,
            write_errors: 0,
            write_stage: [0; BLOCK_BYTES],
            last_reply_kind: LastReplyKind::None,
            last_reply_w0: 0,
            last_reply_w1: 0,
        }
    }

    /// Last host tick to which this unit has been caught up.
    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    /// Checks cross-field invariants that a saved state must satisfy on load
    /// (`ADR-0003` §2.2).
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let expected_icons = if self.write_active { ICON_FLASH } else { 0 };
        if !(self.calendar_seconds < CALENDAR_END
            && self.calendar_subticks < SUBTICKS_END
            && self.next_sample == self.at / DcTimebase::HOST_SAMPLE
            && self.buttons & Buttons::FORCED_RELEASED == Buttons::FORCED_RELEASED
            && self.powered
            && self.icons == expected_icons)
        {
            return false;
        }
        let Some(locked_cycles) = self.last_reply_locked_cycles() else {
            return false;
        };
        self.buzzer_and_sample_valid(locked_cycles) && self.write_stage_valid()
    }

    fn buzzer_and_sample_valid(&self, locked_cycles: u64) -> bool {
        let total_cycles = self.at / CERAMIC_TICK;
        let partial = total_cycles % u64::from(CERAMIC_CYCLES_PER_SAMPLE);
        let buzzer_silent = self.buzzer_period == 0
            && self.buzzer_compare == 0
            && self.buzzer_counter == 0
            && self.buzzer_div == 0;
        let buzzer_running = self.buzzer_period != 0
            && self.buzzer_compare != 0
            && self.buzzer_compare <= self.buzzer_period
            && self.buzzer_counter >= 255 - self.buzzer_period
            && self.buzzer_div < BUZZER_DIV_END;
        let buzzer_ok = match self.mode {
            Mode::Running => buzzer_silent || buzzer_running,
            Mode::Waiting | Mode::Killed => buzzer_silent,
        };
        if !buzzer_ok {
            return false;
        }

        let (mandatory, mandatory_sum, free_cycles) = if buzzer_running {
            let reload = 255 - self.buzzer_period;
            let div_end = u64::from(BUZZER_DIV_END);
            let period_cycles = (u64::from(self.buzzer_period) + 1) * div_end;
            let low_cycles = u64::from(self.buzzer_compare) * div_end;
            let offset =
                u64::from(self.buzzer_counter - reload) * div_end + u64::from(self.buzzer_div);
            let min_run = if offset >= locked_cycles {
                offset
            } else {
                let wraps = (locked_cycles - offset).div_ceil(period_cycles);
                let Some(run) = wraps
                    .checked_mul(period_cycles)
                    .and_then(|added| offset.checked_add(added))
                else {
                    return false;
                };
                run
            };
            if min_run > total_cycles {
                return false;
            }
            let mandatory = min_run.min(partial);
            let sum = pwm_tail_sum(offset, mandatory, period_cycles, low_cycles);
            (mandatory, sum, partial - mandatory)
        } else {
            (0, 0, partial.saturating_sub(locked_cycles))
        };

        if !self.sample_active {
            return mandatory == 0 && self.buzzer_accum == 0;
        }
        if mandatory == 0 && free_cycles == 0 {
            return false;
        }
        let Ok(free) = i32::try_from(free_cycles) else {
            return false;
        };
        let prev = i32::from(self.buzzer_accum) - mandatory_sum;
        if total_cycles < u64::from(CERAMIC_CYCLES_PER_SAMPLE) {
            // Sample 0 begins silent; any active buzzer spends at least 6
            // ceramic cycles below its compare threshold (-1) before emitting +1.
            let max_prev = if mandatory > 0 {
                (free - 12).max(0)
            } else if free < 12 {
                -1
            } else {
                free - 12
            };
            (-free..=max_prev).contains(&prev)
        } else if mandatory == 0 && free == 1 {
            prev == -1 || prev == 1
        } else {
            (-free..=free).contains(&prev)
        }
    }

    fn write_stage_valid(&self) -> bool {
        if !self.write_active {
            return self.expected_phase == 0
                && self.write_block == 0
                && self.write_errors == 0
                && trailing_stage_zero(&self.write_stage, 0);
        }
        if !matches!(self.mode, Mode::Running)
            || self.expected_phase >= PHASE_END
            || self.write_errors & !FT1_WRITE_ERR_MASK != 0
            || !trailing_stage_zero(&self.write_stage, self.expected_phase)
        {
            return false;
        }
        let phase_and_errors_ok = match self.expected_phase {
            0 if self.write_block >= BLOCKS_U16 => self.write_errors & ERR_BLOCK != 0,
            0 => self.write_errors & (ERR_PARTITION | ERR_PHASE | ERR_LENGTH) != 0,
            1..WRITE_PHASES => self.write_block < BLOCKS_U16,
            WRITE_PHASES => {
                self.write_block < BLOCKS_U16
                    && (self.write_errors & (ERR_PARTITION | ERR_BLOCK) == 0
                        || self.write_errors & ERR_PHASE != 0)
            }
            _ => false,
        };
        let write_reply_ok = !matches!(
            self.last_reply_kind,
            LastReplyKind::None
                | LastReplyKind::DeviceStatus
                | LastReplyKind::DeviceAllStatus
                | LastReplyKind::Ft1MediaInfo
                | LastReplyKind::Ft1BlockRead
                | LastReplyKind::Ft2MediaInfo
                | LastReplyKind::FileError
        );
        phase_and_errors_ok && write_reply_ok
    }

    /// Validates `last_reply_*` and returns the minimum number of completed
    /// ceramic cycles since the cached reply during which no Maple command
    /// (including buzzer `SetCondition`) could have executed.
    fn last_reply_locked_cycles(&self) -> Option<u64> {
        if !matches!(self.mode, Mode::Running) {
            return (matches!(self.last_reply_kind, LastReplyKind::None)
                && self.last_reply_w0 == 0
                && self.last_reply_w1 == 0)
                .then_some(0);
        }
        let (w0, w1) = (self.last_reply_w0, self.last_reply_w1);
        let ok = match self.last_reply_kind {
            LastReplyKind::None => false,
            LastReplyKind::DeviceStatus
            | LastReplyKind::DeviceAllStatus
            | LastReplyKind::Ack
            | LastReplyKind::Ft1MediaInfo
            | LastReplyKind::Ft2MediaInfo
            | LastReplyKind::FunctionNotSupported
            | LastReplyKind::UnknownCommand
            | LastReplyKind::RequestResend => w0 == 0 && w1 == 0,
            LastReplyKind::Ft1BlockRead => {
                let (partition, phase, block) = decode_location(w0);
                w1 == 0 && partition == 0 && phase == 0 && block < BLOCKS_U16
            }
            LastReplyKind::Ft3Condition => {
                let [buttons, b1, b2, b3] = w0.to_le_bytes();
                w1 == 0
                    && buttons & Buttons::FORCED_RELEASED == Buttons::FORCED_RELEASED
                    && b1 == 0
                    && b2 == 0
                    && b3 == 0
            }
            LastReplyKind::Ft3Calendar => return self.cached_calendar_locked_cycles(w0, w1),
            LastReplyKind::FileError => {
                w1 == 0
                    && u8::try_from(w0).is_ok_and(|flags| {
                        flags == ERR_VERIFY || (flags != 0 && flags & !FT1_WRITE_ERR_MASK == 0)
                    })
            }
            LastReplyKind::LcdError => {
                w1 == 0
                    && u8::try_from(w0).is_ok_and(|flags| flags != 0 && flags & !FT2_ERR_MASK == 0)
            }
        };
        ok.then_some(0)
    }

    fn cached_calendar_locked_cycles(&self, w0: u32, w1: u32) -> Option<u64> {
        let [year_lo, year_hi, month, day] = w0.to_le_bytes();
        let [hour, minute, second, weekday] = w1.to_le_bytes();
        if weekday != 0 {
            return None;
        }
        let reply_time = CivilTime::from_civil(&Civil {
            year: u16::from_le_bytes([year_lo, year_hi]),
            month,
            day,
            weekday: 0,
            hour,
            minute,
            second,
        })?;
        let reply_secs = reply_time.seconds();
        if reply_secs > self.calendar_seconds {
            return None;
        }
        let elapsed_secs = self.calendar_seconds - reply_secs;
        let second_ticks = u128::from(DcTimebase::TICKS_PER_SECOND);
        let min_ticks =
            u128::from(elapsed_secs) * second_ticks + u128::from(self.calendar_subticks);
        let min_delta = min_ticks.saturating_sub(second_ticks - 1);
        let min_delta = u64::try_from(min_delta).ok()?;
        let max_t_read = self.at.checked_sub(min_delta)?;
        Some((self.at / CERAMIC_TICK) - (max_t_read / CERAMIC_TICK))
    }

    /// Checks invariants against a machine cut tick `cut`.
    #[must_use]
    pub fn is_valid_at(&self, cut: u64) -> bool {
        self.is_valid() && self.at == cut
    }
}

fn phase_range_sum(start: u64, end: u64, low_cycles: u64) -> i32 {
    let low = end.min(low_cycles).saturating_sub(start);
    let high = (end - start) - low;
    i32::try_from(high).unwrap_or(0) - i32::try_from(low).unwrap_or(0)
}

fn pwm_tail_sum(offset: u64, count: u64, period_cycles: u64, low_cycles: u64) -> i32 {
    let tail = count.min(offset);
    let mut sum = phase_range_sum(offset - tail, offset, low_cycles);
    let rem = count - tail;
    if rem > 0 {
        let full_periods = rem / period_cycles;
        let full_sum = phase_range_sum(0, period_cycles, low_cycles);
        let wrap_tail = rem % period_cycles;
        sum += i32::try_from(full_periods).unwrap_or(0) * full_sum;
        sum += phase_range_sum(period_cycles - wrap_tail, period_cycles, low_cycles);
    }
    sum
}

fn trailing_stage_zero(stage: &[u8; BLOCK_BYTES], expected_phase: u8) -> bool {
    let used = usize::from(expected_phase) * PHASE_BYTES;
    stage
        .get(used..)
        .is_some_and(|rest| rest.iter().all(|&b| b == 0))
}

/// Protocol-level Sega Dreamcast Visual Memory Unit.
#[derive(Clone, Debug)]
pub struct Vmu {
    state: State,
    /// Unpacked canonical `Mono` dots (`0` unlit, `1` lit) matching `state.lcd`.
    lcd_dots: [u8; LCD_PIXELS],
    screen_pending: bool,
}

// Whether the host has taken a view has no bearing on the device.
impl PartialEq for Vmu {
    fn eq(&self, other: &Self) -> bool {
        self.state == other.state && self.lcd_dots == other.lcd_dots
    }
}

impl Eq for Vmu {}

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
            screen_pending: true,
        }
    }

    /// Calendar phase in Dreamcast ticks, kept with the date by the unit's battery.
    #[must_use]
    pub const fn calendar_phase(&self) -> u64 {
        self.state.calendar_subticks
    }

    /// Starts with the battery-backed date and phase of an earlier session.
    #[must_use]
    pub fn from_battery(at: u64, date: CivilTime, phase: u64) -> Option<Self> {
        if phase >= SUBTICKS_END {
            return None;
        }
        let mut unit = Self::power_on(at, date);
        unit.state.calendar_subticks = phase;
        Some(unit)
    }

    /// Returns this unit after a console power cycle (`ADR-0069` A2, O4),
    /// preserving its independent calendar and sub-second phase while resetting
    /// volatile docked state to tick zero.
    #[must_use]
    pub fn power_cycled(&self) -> Self {
        Self {
            state: self.state.power_cycled(),
            lcd_dots: [0; LCD_PIXELS],
            screen_pending: true,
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
            screen_pending: true,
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

    /// Take the latest display once per update interval (quirk 9). Independent
    /// readers can always borrow [`AuxPart::screen`] without consuming it.
    pub fn take_screen_update(&mut self, path: DevicePath) -> Option<AuxScreenRef<'_>> {
        core::mem::take(&mut self.screen_pending).then(|| self.screen(path))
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
    /// clears `LCD` and icons, cancels any open write, clears retransmit
    /// context and silences the buzzer while preserving calendar, partial
    /// audio sample contribution and button state (quirk 1).
    pub fn port_reset(&mut self) {
        self.screen_pending = true;
        self.state.mode = Mode::Waiting;
        self.state.powered = true;
        self.state.icons = 0;
        self.state.lcd.fill(0);
        self.lcd_dots.fill(0);
        self.silence_buzzer();
        self.reset_write_state();
        self.clear_last_reply();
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
            Some(Command::RequestResend) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.rebuild_last_reply(out, flash.bytes())
            }
            Some(Command::DeviceRequest) => {
                if !payload.is_empty() {
                    self.record_reply(LastReplyKind::RequestResend, 0, 0);
                    return Reply::RESEND;
                }
                self.handle_device_request(out)
            }
            Some(Command::AllStatusRequest) => {
                if !payload.is_empty() {
                    self.record_reply(LastReplyKind::RequestResend, 0, 0);
                    return Reply::RESEND;
                }
                self.reset_write_state();
                self.record_reply(LastReplyKind::DeviceAllStatus, 0, 0);
                self.encode_all_status(out)
            }
            Some(Command::DeviceReset) => {
                if !payload.is_empty() {
                    self.record_reply(LastReplyKind::RequestResend, 0, 0);
                    return Reply::RESEND;
                }
                self.state.mode = Mode::Waiting;
                self.silence_buzzer();
                self.reset_write_state();
                self.clear_last_reply();
                Reply::ACK
            }
            Some(Command::DeviceKill) => {
                if !payload.is_empty() {
                    self.record_reply(LastReplyKind::RequestResend, 0, 0);
                    return Reply::RESEND;
                }
                self.state.mode = Mode::Killed;
                self.silence_buzzer();
                self.reset_write_state();
                self.clear_last_reply();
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
            _ => {
                self.record_reply(LastReplyKind::UnknownCommand, 0, 0);
                Reply::UNKNOWN
            }
        }
    }

    fn handle_device_request(&mut self, out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        self.reset_write_state();
        self.record_reply(LastReplyKind::DeviceStatus, 0, 0);
        self.encode_device_status(out)
    }

    fn encode_device_status(&self, out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        put_words(out, 0, &self.info().to_words());
        Reply {
            command: Command::DeviceStatus,
            words: 28,
        }
    }

    fn encode_all_status(&self, out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        put_words(out, 0, &self.info().to_words());
        put_words(out, DEVICE_INFO_WORDS, &Self::free_status());
        Reply {
            command: Command::DeviceAllStatus,
            words: 48,
        }
    }

    fn rebuild_last_reply(&self, out: &mut [u32; MAX_PAYLOAD_WORDS], flash: &[u8]) -> Reply {
        let (w0, w1) = (self.state.last_reply_w0, self.state.last_reply_w1);
        match self.state.last_reply_kind {
            LastReplyKind::DeviceStatus => self.encode_device_status(out),
            LastReplyKind::DeviceAllStatus => self.encode_all_status(out),
            LastReplyKind::Ack => Reply::ACK,
            LastReplyKind::Ft1MediaInfo => encode_ft1_media_info(out, flash),
            LastReplyKind::Ft1BlockRead => encode_ft1_block_read(w0, out, flash),
            LastReplyKind::Ft2MediaInfo => encode_ft2_media_info(out),
            LastReplyKind::Ft3Condition => {
                out[0] = FunctionSet::TIMER.to_wire();
                out[1] = w0;
                Reply {
                    command: Command::DataTransfer,
                    words: 2,
                }
            }
            LastReplyKind::Ft3Calendar => {
                out[0] = FunctionSet::TIMER.to_wire();
                out[1] = w0;
                out[2] = w1;
                Reply {
                    command: Command::DataTransfer,
                    words: 3,
                }
            }
            LastReplyKind::FileError => {
                error_reply(Command::FileError, u8::try_from(w0).unwrap_or(0), out)
            }
            LastReplyKind::LcdError => {
                error_reply(Command::LcdError, u8::try_from(w0).unwrap_or(0), out)
            }
            LastReplyKind::FunctionNotSupported => Reply::UNSUPPORTED,
            LastReplyKind::None | LastReplyKind::UnknownCommand => Reply::UNKNOWN,
            LastReplyKind::RequestResend => Reply::RESEND,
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
            self.record_reply(LastReplyKind::RequestResend, 0, 0);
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
            (Command::GetMediaInfo, FunctionSet::LCD) => self.ft2_get_media_info(payload, out),
            (Command::BlockWrite, FunctionSet::LCD) => self.ft2_block_write(payload, out),
            (Command::GetCondition, FunctionSet::TIMER) => self.ft3_get_condition(payload, out),
            (Command::BlockRead, FunctionSet::TIMER) => self.ft3_block_read(payload, out),
            (Command::BlockWrite, FunctionSet::TIMER) => self.ft3_block_write(payload),
            (Command::SetCondition, FunctionSet::TIMER) => self.ft3_set_condition(payload),
            _ => {
                self.record_reply(LastReplyKind::FunctionNotSupported, 0, 0);
                Reply::UNSUPPORTED
            }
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
            self.record_reply(LastReplyKind::FileError, u32::from(ERR_LENGTH), 0);
            return error_reply(Command::FileError, ERR_LENGTH, out);
        }
        if payload[1] != 0 {
            self.record_reply(LastReplyKind::FileError, u32::from(ERR_PARTITION), 0);
            return error_reply(Command::FileError, ERR_PARTITION, out);
        }
        self.record_reply(LastReplyKind::Ft1MediaInfo, 0, 0);
        encode_ft1_media_info(out, flash)
    }

    fn ft1_block_read(
        &mut self,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
        flash: &[u8],
    ) -> Reply {
        self.reset_write_state();
        let Some(&location) = payload.get(1) else {
            self.record_reply(LastReplyKind::FileError, u32::from(ERR_LENGTH), 0);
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
            self.record_reply(LastReplyKind::FileError, u32::from(errs), 0);
            return error_reply(Command::FileError, errs, out);
        }
        let reply = encode_ft1_block_read(location, out, flash);
        if reply.command == Command::DataTransfer {
            self.record_reply(LastReplyKind::Ft1BlockRead, location, 0);
        } else {
            self.record_reply(LastReplyKind::FileError, u32::from(ERR_VERIFY), 0);
        }
        reply
    }

    fn ft1_block_write(&mut self, payload: &[u32]) -> Reply {
        self.screen_pending |= self.state.icons & ICON_FLASH == 0;
        self.state.icons |= ICON_FLASH;
        let Some(&location) = payload.get(1) else {
            if !self.state.write_active {
                self.state.write_active = true;
                self.state.expected_phase = 0;
                self.state.write_errors = 0;
            }
            self.state.write_errors |= ERR_LENGTH;
            self.record_reply(LastReplyKind::Ack, 0, 0);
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
        self.record_reply(LastReplyKind::Ack, 0, 0);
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
            self.record_reply(LastReplyKind::FileError, u32::from(errs), 0);
            return error_reply(Command::FileError, errs, out);
        }
        let offset = usize::from(target_block) * BLOCK_BYTES;
        if !flash.write_bytes(offset, &staged) {
            self.record_reply(LastReplyKind::FileError, u32::from(ERR_VERIFY), 0);
            return error_reply(Command::FileError, ERR_VERIFY, out);
        }
        self.record_reply(LastReplyKind::Ack, 0, 0);
        Reply::ACK
    }

    fn ft2_get_media_info(&mut self, payload: &[u32], out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        self.reset_write_state();
        let Some(&location) = payload.get(1) else {
            self.record_reply(LastReplyKind::LcdError, u32::from(ERR_LENGTH), 0);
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
            self.record_reply(LastReplyKind::LcdError, u32::from(errs), 0);
            return error_reply(Command::LcdError, errs, out);
        }
        self.record_reply(LastReplyKind::Ft2MediaInfo, 0, 0);
        encode_ft2_media_info(out)
    }

    fn ft2_block_write(&mut self, payload: &[u32], out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        let Some(&location) = payload.get(1) else {
            self.record_reply(LastReplyKind::LcdError, u32::from(ERR_LENGTH), 0);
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
            self.record_reply(LastReplyKind::LcdError, u32::from(errs), 0);
            return error_reply(Command::LcdError, errs, out);
        }
        for (dst, &word) in self.state.lcd.chunks_exact_mut(4).zip(&payload[2..50]) {
            dst.copy_from_slice(&word.to_le_bytes());
        }
        self.state.powered = true;
        self.screen_pending = true;
        self.unpack_lcd();
        self.record_reply(LastReplyKind::Ack, 0, 0);
        Reply::ACK
    }

    fn ft3_get_condition(&mut self, payload: &[u32], out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        if payload.len() != 1 {
            self.record_reply(LastReplyKind::RequestResend, 0, 0);
            return Reply::RESEND;
        }
        let word = u32::from_le_bytes([self.state.buttons | Buttons::FORCED_RELEASED, 0, 0, 0]);
        out[0] = FunctionSet::TIMER.to_wire();
        out[1] = word;
        self.record_reply(LastReplyKind::Ft3Condition, word, 0);
        Reply {
            command: Command::DataTransfer,
            words: 2,
        }
    }

    fn ft3_block_read(&mut self, payload: &[u32], out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
        if payload.len() != 2 || payload[1] != 0 {
            self.record_reply(LastReplyKind::RequestResend, 0, 0);
            return Reply::RESEND;
        }
        let civil = self.calendar().civil();
        let [year_lo, year_hi] = civil.year.to_le_bytes();
        let w0 = u32::from_le_bytes([year_lo, year_hi, civil.month, civil.day]);
        let w1 = u32::from_le_bytes([civil.hour, civil.minute, civil.second, 0]);
        out[0] = FunctionSet::TIMER.to_wire();
        out[1] = w0;
        out[2] = w1;
        self.record_reply(LastReplyKind::Ft3Calendar, w0, w1);
        Reply {
            command: Command::DataTransfer,
            words: 3,
        }
    }

    fn ft3_block_write(&mut self, payload: &[u32]) -> Reply {
        if payload.len() != 4 || payload[1] != 0 {
            self.record_reply(LastReplyKind::RequestResend, 0, 0);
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
            self.record_reply(LastReplyKind::RequestResend, 0, 0);
            return Reply::RESEND;
        };
        self.state.calendar_seconds = time.seconds();
        self.state.calendar_subticks = 0;
        self.record_reply(LastReplyKind::Ack, 0, 0);
        Reply::ACK
    }

    fn ft3_set_condition(&mut self, payload: &[u32]) -> Reply {
        if payload.len() != 2 {
            self.record_reply(LastReplyKind::RequestResend, 0, 0);
            return Reply::RESEND;
        }
        let [period, compare, _, _] = payload[1].to_le_bytes();
        if period != 0 && compare != 0 && compare <= period {
            self.state.buzzer_period = period;
            self.state.buzzer_compare = compare;
            self.state.buzzer_div = 0;
            self.state.buzzer_counter = 255 - period;
        } else {
            self.silence_buzzer();
        }
        self.record_reply(LastReplyKind::Ack, 0, 0);
        Reply::ACK
    }

    const fn record_reply(&mut self, kind: LastReplyKind, w0: u32, w1: u32) {
        self.state.last_reply_kind = kind;
        self.state.last_reply_w0 = w0;
        self.state.last_reply_w1 = w1;
    }

    const fn clear_last_reply(&mut self) {
        self.record_reply(LastReplyKind::None, 0, 0);
    }

    fn reset_write_state(&mut self) {
        self.state.write_active = false;
        self.state.expected_phase = 0;
        self.state.write_block = 0;
        self.state.write_errors = 0;
        self.state.write_stage.fill(0);
        self.screen_pending |= self.state.icons & ICON_FLASH != 0;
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

    fn step_buzzer_cycles(&mut self, cycles: u64) {
        let reload = 255 - self.state.buzzer_period;
        let compare = reload.saturating_add(self.state.buzzer_compare);
        let mut accum = i32::from(self.state.buzzer_accum);
        for _ in 0..cycles {
            if self.state.buzzer_counter >= compare {
                accum += 1;
            } else {
                accum -= 1;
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
        self.state.buzzer_accum = i16::try_from(accum).unwrap_or(0);
        self.state.sample_active = true;
    }

    fn finish_partial_sample(&mut self) -> i16 {
        let span = i32::from(CERAMIC_CYCLES_PER_SAMPLE);
        let sample = (i32::from(self.state.buzzer_accum) * BUZZER_AMPLITUDE) / span;
        self.state.buzzer_accum = 0;
        self.state.sample_active = false;
        i16::try_from(sample).unwrap_or(0)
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
        let old_at = self.state.at;
        self.advance_calendar(at - old_at);
        self.state.at = at;

        let target_samples = at / DcTimebase::HOST_SAMPLE;
        if !self.buzzer_active() {
            if self.state.sample_active && target_samples > self.state.next_sample {
                let sample = self.finish_partial_sample();
                let first = self.state.next_sample;
                self.state.next_sample = first + 1;
                sink.aux_audio(AuxAudioBatch {
                    path,
                    first,
                    rate: AUDIO_RATE,
                    samples: &[sample],
                });
            }
            self.state.next_sample = target_samples;
            return;
        }

        let old_cycles = old_at / CERAMIC_TICK;
        let new_cycles = at / CERAMIC_TICK;
        let mut remaining = new_cycles - old_cycles;
        if remaining == 0 {
            return;
        }

        let span = u64::from(CERAMIC_CYCLES_PER_SAMPLE);
        let mut pos_in_sample = old_cycles % span;
        let mut chunk = [0_i16; 256];
        let mut chunk_first = self.state.next_sample;
        let mut chunk_len = 0usize;

        while remaining > 0 {
            let need = span - pos_in_sample;
            let step = remaining.min(need);
            self.step_buzzer_cycles(step);
            remaining -= step;
            pos_in_sample += step;
            if pos_in_sample == span {
                pos_in_sample = 0;
                chunk[chunk_len] = self.finish_partial_sample();
                chunk_len += 1;
                self.state.next_sample += 1;
                if chunk_len == chunk.len() {
                    sink.aux_audio(AuxAudioBatch {
                        path,
                        first: chunk_first,
                        rate: AUDIO_RATE,
                        samples: &chunk[..chunk_len],
                    });
                    chunk_first = self.state.next_sample;
                    chunk_len = 0;
                }
            }
        }
        if chunk_len > 0 {
            sink.aux_audio(AuxAudioBatch {
                path,
                first: chunk_first,
                rate: AUDIO_RATE,
                samples: &chunk[..chunk_len],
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

fn encode_ft1_media_info(out: &mut [u32; MAX_PAYLOAD_WORDS], flash: &[u8]) -> Reply {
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

fn encode_ft1_block_read(location: u32, out: &mut [u32; MAX_PAYLOAD_WORDS], flash: &[u8]) -> Reply {
    let (_, _, block) = decode_location(location);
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

fn encode_ft2_media_info(out: &mut [u32; MAX_PAYLOAD_WORDS]) -> Reply {
    out[0] = FunctionSet::LCD.to_wire();
    out[1] = u32::from_le_bytes([0x2F, 0x1F, 0x10, 0x02]);
    Reply {
        command: Command::DataTransfer,
        words: 2,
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
