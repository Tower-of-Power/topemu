// SPDX-License-Identifier: MPL-2.0
//! Namco 163 / 129 cartridge board and wavetable synthesizer (mapper 19).
//!
//! # Used in
//!
//! Namco 163 and 129 Famicom cartridges (iNES / NES 2.0 mapper 19, submappers
//! 0, 2, 3, 4, and 5). Mapper 210 (`Namco 175` / `Namco 340`) is a separate
//! silent board family handled outside this module (`S-NES-BOARD2`).
//!
//! # Overview
//!
//! Mapper 19 provides three switchable 8 KiB PRG-ROM windows at `$8000–$DFFF`
//! with the last 8 KiB fixed at `$E000–$FFFF`, eight 1 KiB CHR selectors at
//! `$0000–$1FFF`, four 1 KiB nametable selectors at `$2000–$2FFF`, optional
//! external WRAM at `$6000–$7FFF` with four 2 KiB write-protect windows, a
//! 15-bit CPU-cycle saturating IRQ counter, and 128 bytes of internal sound
//! RAM driving 1–8 time-multiplexed 4-bit wavetable channels \[1].
//!
//! # Register map
//!
//! ```text
//! CPU address     Access  Function
//! $4800–$4FFF     RW      Internal 128-byte sound RAM data port
//! $5000–$57FF     RW      IRQ counter low byte (write acknowledges)
//! $5800–$5FFF     RW      IRQ counter high D6:0, enable D7 (write acknowledges)
//! $6000–$7FFF     RW      Optional external WRAM (up to 8 KiB, write-protected)
//! $8000–$BFFF     W       Eight 1 KiB CHR selectors ($800 strides)
//! $C000–$DFFF     W       Four 1 KiB nametable selectors ($800 strides)
//! $E000–$E7FF     W       PRG bank 0 ($8000) D5:0, audio disable D6
//! $E800–$EFFF     W       PRG bank 1 ($A000) D5:0, CHR low/high CIRAM disable D6/D7
//! $F000–$F7FF     W       PRG bank 2 ($C000) D5:0, board wiring outputs D7:6
//! $F800–$FFFF     W       Sound RAM address D6:0, auto-increment D7, WRAM protect
//! ```
//!
//! # Quirks
//!
//! 1. **CHR and nametable CIRAM gating** (hardware documentation / consensus \[1]).
//!    CHR and nametable selectors below `$E0` select 1 KiB CHR pages. For
//!    pattern-table selectors `$E0–$FF`, `$E800.6` disables CIRAM for
//!    `$0000–$0FFF` and `$E800.7` disables CIRAM for `$1000–$1FFF`; when the
//!    disable bit is clear, bank bit 0 selects CIRAM page A or B. Nametable
//!    selectors `$E0–$FF` always map to CIRAM page `bank & 1`.
//! 2. **WRAM write protection** (hardware documentation \[1], `U-1155`).
//!    Writes to `$6000–$7FFF` require `$F800` high nibble equal to `$4` and
//!    the matching 2 KiB low-nibble protect bit clear (bit 0 = `$6000–$67FF`
//!    through bit 3 = `$7800–$7FFF`). Reads remain enabled whenever external
//!    WRAM is populated. Auto-incrementing the sound RAM cursor on `$4800`
//!    accesses does not alter the latched WRAM protect byte.
//! 3. **15-bit CPU-cycle IRQ** (hardware documentation / consensus \[1]).
//!    On each CPU `M2` tick while enabled and below `$7FFF`, the 15-bit
//!    counter increments by one and asserts `/IRQ` when reaching `$7FFF`.
//!    Any write to `$5000–$5FFF` acknowledges `/IRQ`. Reads return the live
//!    counter, with `$5800` bit 7 reporting the enable flag.
//! 4. **Internal sound RAM and battery persistence** (consensus \[1]).
//!    CPU reads and writes at `$4800–$4FFF` access `sound_ram[cursor]` and
//!    increment the 7-bit cursor modulo 128 when `$F800.7` is set; peeks
//!    preserve the cursor. Battery-backed internal sound RAM persists even
//!    when no external PRG-NVRAM is populated and is excluded from external
//!    PRG-NVRAM size.
//! 5. **Time-multiplexed wavetable audio** (hardware documentation \[1],
//!    `U-1154`, `U-1159`). Every 15 `M2` cycles while `$E000.6` is clear,
//!    the active channel advances in descending order from channel 7 down
//!    through `8 - count`, where `count = (($7F >> 4) & 7) + 1`. Each channel
//!    block at `$40 + 8c` holds an 18-bit frequency (`+0`, `+2`, `+4.1:0`),
//!    24-bit phase (`+1`, `+3`, `+5`), length `256 - (+4 & $FC)` nibbles,
//!    start nibble offset (`+6`), and 4-bit volume (`+7.3:0`). Phase advances
//!    by frequency modulo `length * 65536` and is written back to sound RAM.
//!    The centered sample `(nibble - 8) * volume` is held until the next slot
//!    and scaled by positive integer submapper gain into the canonical mixer.
//!    Setting `$E000.6` freezes slot advancement and gates the stem to zero.
//! 6. **Submapper 2, no expansion sound** (consensus \[7]\[8]). The submapper
//!    describes the mixing resistor of the cartridge, and submapper 2 is a board
//!    without the sound connection. Banking, IRQ, WRAM protection and the
//!    `$4800` data port are unchanged, and the 128 bytes of internal RAM are
//!    often the battery save. The synthesizer is not clocked, so it never writes
//!    a channel phase to the internal RAM (`TopEmu policy`, `U-3461`).
//!    Submapper 1 is a deprecated name for the same board and stays refused.
//!
//! # Known unknowns
//!
//! - `U-1147`: cold power-on RAM/latch state and `M2`-only reset retention.
//! - `U-1154`: DAC handoff on mute transitions and live channel-count writes.
//! - `U-1155`: board-specific WRAM protection key and auxiliary output pins.
//! - `U-1159`: calibrated console and cartridge expansion mixer gain matrix.
//! - `U-3461`: phase write-back to internal RAM on boards without sound.
//!
//! # References
//!
//! 1. `S-NES-EXP` §3 and §7, `crates/top-cart/src/nes/expansion.rs:58-70`,
//!    `crates/top-cart/src/nes/expansion.rs:213-267`,
//!    `crates/top-cart/src/nes/expansion.rs:512-519`.
//! 2. `S-NES-BOARD` §§3–4, `crates/top-cart/src/nes/mod.rs:113-134`,
//!    `crates/top-cart/src/nes/mod.rs:446-536`.
//! 3. `docs/unknowns/U-1147-nes-board-poweron-ram-and-latch-undefined-state.md`.
//! 4. `docs/unknowns/U-1154-nes-n163-multiplexing.md`.
//! 5. `docs/unknowns/U-1155-nes-n163-protect-and-test-pins.md`.
//! 6. `docs/unknowns/U-1159-nes-expansion-mixer-calibration.md`.
//! 7. `NESdev` wiki, iNES Mapper 019, revision 24709,
//!    <https://www.nesdev.org/wiki/INES_Mapper_019>.
//! 8. `NESdev` wiki, iNES Mapper 019 submapper table, revision 3957,
//!    <https://www.nesdev.org/wiki/INES_Mapper_019/Submapper_table>.
//!
//! Provenance of the submapper 2 text and code: written by Claude Opus 5.6 from
//! references 7 and 8. No emulator source was opened.

#![deny(clippy::float_arithmetic)]

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::board::{AudioStrobe, CpuReadResult, Mirroring, NesBoardTrait};

const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];
const PRG_BANK_BYTES: usize = 0x2000;
const CHR_BANK_BYTES: usize = 0x0400;
const SOUND_RAM_BYTES: usize = 128;
const TRAINER_OFFSET: usize = 0x1000;
const PRG_BANK_MASK: u8 = 0x3f;
const CIRAM_BANK_START: u8 = 0xe0;
const WRAM_ENABLE_KEY: u8 = 0x40;
const IRQ_MAX: u16 = 0x7fff;
const SOUND_ADDR_MASK: u8 = 0x7f;
const AUDIO_SLOT_CYCLES: u8 = 15;
const MIN_DAC: i16 = -120;
const MAX_DAC: i16 = 105;

/// Positive Q15-scale integer gain per `NES 2.0` mapper 19 submapper (`S-NES-EXP` §7).
///
/// Relative to one full-volume native APU pulse (`PULSE_LUT[15] = 4895`),
/// peak-to-peak 1-channel N163 swing (`225 * gain`) lands within each
/// measured submapper band without overflowing signed `i16`:
/// - `Silent` (2): `0` (no expansion sound on the board)
/// - `Unspecified` (0) / `Low` (3): `87` (+12.0 dB; spec +11 to +13 dB)
/// - `Medium` (4): `146` (+16.5 dB; spec +16 to +17 dB)
/// - `High` (5): `189` (+18.8 dB; spec +18 to +19.5 dB)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum N163AudioLevel {
    Unspecified = 0,
    /// Submapper 2: the board has no expansion sound.
    Silent = 2,
    Low = 3,
    Medium = 4,
    High = 5,
}

impl N163AudioLevel {
    /// Resolve a supported mapper 19 submapper into its audio gain class.
    #[must_use]
    pub const fn from_submapper(submapper: u8) -> Option<Self> {
        match submapper {
            0 => Some(Self::Unspecified),
            2 => Some(Self::Silent),
            3 => Some(Self::Low),
            4 => Some(Self::Medium),
            5 => Some(Self::High),
            _ => None,
        }
    }

    /// Integer gain multiplier applied to raw centered DAC codes (`-120..=105`).
    #[must_use]
    pub const fn gain(self) -> i16 {
        match self {
            Self::Silent => 0,
            Self::Unspecified | Self::Low => 87,
            Self::Medium => 146,
            Self::High => 189,
        }
    }
}

/// Resolved wiring, memory geometry, and audio level for a Namco 163 board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct N163Config {
    pub audio_level: N163AudioLevel,
    pub mirroring: Mirroring,
    pub prg_ram_len: usize,
    pub chr_ram_len: usize,
    pub prg_battery: bool,
    pub sound_ram_battery: bool,
    pub expansion_audio: bool,
    pub payload_sha256: [u8; 32],
}

/// Incompatible cartridge geometry or wiring for mapper 19.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum N163LoadError {
    PrgRom,
    ChrRom,
    PrgRam,
    ChrRam,
    Mirroring,
    Trainer,
}

/// Complete scalar and internal-RAM continuation for a Namco 163 board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[allow(clippy::struct_excessive_bools, reason = "Frozen NESC Pod wire layout")]
pub struct N163State {
    #[id(1)]
    pub prg_banks: [u8; 3],
    #[id(2)]
    pub chr_banks: [u8; 8],
    #[id(3)]
    pub nt_banks: [u8; 4],
    #[id(4)]
    pub ciram_disable: u8,
    #[id(5)]
    pub wram_protect: u8,
    #[id(6)]
    pub irq_counter: u16,
    #[id(7)]
    pub irq_enabled: bool,
    #[id(8)]
    pub irq_pending: bool,
    #[id(9)]
    pub sound_addr: u8,
    #[id(10)]
    pub sound_auto_inc: bool,
    #[id(11)]
    pub sound_disable: bool,
    #[id(12)]
    pub audio_channel: u8,
    #[id(13)]
    pub audio_timer: u8,
    #[id(14)]
    pub held_dac: i16,
    #[id(15)]
    pub sound_ram: [u8; SOUND_RAM_BYTES],
}

impl N163State {
    /// Deterministic cold-boot registers and zeroed internal sound RAM.
    #[must_use]
    pub const fn cold(mirroring: Mirroring) -> Self {
        Self {
            prg_banks: [0; 3],
            chr_banks: [0; 8],
            nt_banks: cold_nt_banks(mirroring),
            ciram_disable: 0,
            wram_protect: 0,
            irq_counter: 0,
            irq_enabled: false,
            irq_pending: false,
            sound_addr: 0,
            sound_auto_inc: false,
            sound_disable: false,
            audio_channel: 7,
            audio_timer: 0,
            held_dac: 0,
            sound_ram: [0; SOUND_RAM_BYTES],
        }
    }

    pub(super) fn valid_shape(&self) -> bool {
        self.prg_banks.iter().all(|&bank| bank <= PRG_BANK_MASK)
            && self.ciram_disable <= 3
            && self.irq_counter <= IRQ_MAX
            && (!self.irq_pending || (self.irq_enabled && self.irq_counter == IRQ_MAX))
            && self.sound_addr <= SOUND_ADDR_MASK
            && self.audio_channel < 8
            && self.audio_timer < AUDIO_SLOT_CYCLES
            && (MIN_DAC..=MAX_DAC).contains(&self.held_dac)
    }

    fn advance_sound_cursor(&mut self) {
        if self.sound_auto_inc {
            self.sound_addr = self.sound_addr.wrapping_add(1) & SOUND_ADDR_MASK;
        }
    }

    /// Read `$4800` internal sound RAM data port and auto-increment the cursor if enabled.
    pub fn read_sound_data(&mut self) -> u8 {
        let byte = self.sound_ram[usize::from(self.sound_addr)];
        self.advance_sound_cursor();
        byte
    }

    /// Write `$4800` internal sound RAM data port and auto-increment the cursor if enabled.
    pub fn write_sound_data(&mut self, value: u8) {
        self.sound_ram[usize::from(self.sound_addr)] = value;
        self.advance_sound_cursor();
    }

    /// Write `$F800` sound RAM address (`D6:0`) and auto-increment (`D7`) latch.
    pub fn write_sound_addr(&mut self, value: u8) {
        self.sound_addr = value & SOUND_ADDR_MASK;
        self.sound_auto_inc = (value & 0x80) != 0;
    }

    /// Advance the time-multiplexed Namco 163 wavetable synthesizer by one CPU `M2` cycle.
    pub fn tick_audio(&mut self) {
        if !self.sound_disable {
            self.audio_timer += 1;
            if self.audio_timer >= AUDIO_SLOT_CYCLES {
                self.audio_timer = 0;
                self.step_audio_channel();
            }
        }
    }

    /// Current signed Q15 Namco 163 expansion-audio sample for `level`.
    #[must_use]
    pub const fn audio_sample(&self, level: N163AudioLevel) -> i16 {
        if self.sound_disable {
            0
        } else {
            self.held_dac * level.gain()
        }
    }

    fn step_audio_channel(&mut self) {
        let channel = usize::from(self.audio_channel & 7);
        let base = 0x40 + channel * 8;
        let ram = &mut self.sound_ram;

        let freq_lo = u32::from(ram[base]);
        let freq_mid = u32::from(ram[base + 2]);
        let reg4 = ram[base + 4];
        let freq_hi = u32::from(reg4 & 0x03);
        let freq = freq_lo | (freq_mid << 8) | (freq_hi << 16);

        let phase_lo = u32::from(ram[base + 1]);
        let phase_mid = u32::from(ram[base + 3]);
        let phase_hi = u32::from(ram[base + 5]);
        let phase = phase_lo | (phase_mid << 8) | (phase_hi << 16);

        let wave_len = 256u32 - u32::from(reg4 & 0xfc);
        let period = wave_len << 16;
        let next_phase = (phase + freq) % period;
        let [low, mid, high, _] = next_phase.to_le_bytes();
        ram[base + 1] = low;
        ram[base + 3] = mid;
        ram[base + 5] = high;

        let start_nibble = ram[base + 6];
        let nibble_index = start_nibble.wrapping_add(high);
        let packed = ram[usize::from(nibble_index >> 1)];
        let nibble = if (nibble_index & 1) == 0 {
            packed & 0x0f
        } else {
            packed >> 4
        };
        let volume = i16::from(ram[base + 7] & 0x0f);
        self.held_dac = (i16::from(nibble) - 8) * volume;

        let extra_channels = (ram[0x7f] >> 4) & 0x07;
        let min_channel = 7 - extra_channels;
        let current = self.audio_channel & 7;
        self.audio_channel = if current <= min_channel {
            7
        } else {
            current - 1
        };
    }
}

const fn cold_nt_banks(mirroring: Mirroring) -> [u8; 4] {
    match mirroring {
        Mirroring::Horizontal => [0xe0, 0xe0, 0xe1, 0xe1],
        Mirroring::OneScreenLow => [0xe0, 0xe0, 0xe0, 0xe0],
        Mirroring::OneScreenHigh => [0xe1, 0xe1, 0xe1, 0xe1],
        Mirroring::Vertical | Mirroring::FourScreen => [0xe0, 0xe1, 0xe0, 0xe1],
    }
}

/// Mounted Namco 163 cartridge board with banking, IRQ, and wavetable synth.
pub struct N163Board {
    config: N163Config,
    state: N163State,
    prg_rom: Box<[u8]>,
    chr_rom: Box<[u8]>,
    prg_ram: Option<MemBlock>,
    chr_ram: Option<MemBlock>,
    confirmed_prg_ram: Option<Box<[u8]>>,
    confirmed_sound_ram: Option<[u8; SOUND_RAM_BYTES]>,
    pending_strobe: Option<AudioStrobe>,
}

impl N163Board {
    /// Mount raw ROM chips and initialize registers, external RAM, and sound RAM.
    ///
    /// # Errors
    /// Refuses incompatible ROM or RAM sizes, four-screen mirroring, or a trainer
    /// without external PRG-RAM.
    pub fn new(
        prg_rom: Box<[u8]>,
        chr_rom: Box<[u8]>,
        config: N163Config,
        trainer: Option<&[u8; 512]>,
    ) -> Result<Self, N163LoadError> {
        if !(4 * PRG_BANK_BYTES..=64 * PRG_BANK_BYTES).contains(&prg_rom.len())
            || prg_rom.len() % (PRG_BANK_BYTES) != 0
        {
            return Err(N163LoadError::PrgRom);
        }
        if chr_rom.len() > 256 * CHR_BANK_BYTES || chr_rom.len() % (CHR_BANK_BYTES) != 0 {
            return Err(N163LoadError::ChrRom);
        }
        let valid_chr_ram = if chr_rom.is_empty() {
            (8 * CHR_BANK_BYTES..=256 * CHR_BANK_BYTES).contains(&config.chr_ram_len)
                && config.chr_ram_len % (CHR_BANK_BYTES) == 0
        } else {
            config.chr_ram_len == 0
        };
        if !valid_chr_ram {
            return Err(N163LoadError::ChrRam);
        }
        if config.prg_ram_len > PRG_BANK_BYTES || (config.prg_battery && config.prg_ram_len == 0) {
            return Err(N163LoadError::PrgRam);
        }
        if config.mirroring == Mirroring::FourScreen {
            return Err(N163LoadError::Mirroring);
        }

        let prg_class = if config.prg_battery {
            MemClass::Durable
        } else {
            MemClass::Volatile
        };
        let mut wram = ram_block(1, prg_class, config.prg_ram_len);
        if let Some(trainer) = trainer {
            let Some(ram) = wram.as_mut().filter(|ram| ram.len() >= trainer.len()) else {
                return Err(N163LoadError::Trainer);
            };
            for (index, &byte) in trainer.iter().enumerate() {
                let written = ram.set((TRAINER_OFFSET + index) % ram.len(), byte);
                debug_assert!(written);
            }
        }
        let confirmed_prg_ram = wram
            .as_ref()
            .filter(|_| config.prg_battery)
            .map(|ram| Box::from(ram.bytes()));
        let state = N163State::cold(config.mirroring);
        let confirmed_sound_ram = config.sound_ram_battery.then_some(state.sound_ram);

        Ok(Self {
            config,
            state,
            prg_rom,
            chr_rom,
            prg_ram: wram,
            chr_ram: ram_block(2, MemClass::Volatile, config.chr_ram_len),
            confirmed_prg_ram,
            confirmed_sound_ram,
            pending_strobe: None,
        })
    }

    #[must_use]
    pub const fn config(&self) -> N163Config {
        self.config
    }

    /// Channel index (`0..=7`) that produced [`N163State::held_dac`] on the
    /// most recent 15-`M2` wavetable slot.
    #[must_use]
    pub const fn last_audio_channel(&self) -> u8 {
        let extra = (self.state.sound_ram[0x7f] >> 4) & 0x07;
        let min_ch = 7 - extra;
        let next = self.state.audio_channel & 7;
        if next == 7 { min_ch } else { next + 1 }
    }

    #[must_use]
    pub const fn payload_sha256(&self) -> [u8; 32] {
        self.config.payload_sha256
    }

    #[must_use]
    pub fn prg_len(&self) -> usize {
        self.prg_rom.len()
    }

    #[must_use]
    pub fn chr_len(&self) -> usize {
        self.chr_rom.len()
    }

    #[must_use]
    pub const fn prg_ram_len(&self) -> usize {
        self.config.prg_ram_len
    }

    /// Whether external `$6000–$7FFF` PRG-RAM is battery-backed.
    #[must_use]
    pub const fn battery(&self) -> bool {
        self.config.prg_battery
    }

    /// Whether the internal 128-byte sound RAM is battery-backed.
    #[must_use]
    pub const fn sound_ram_battery(&self) -> bool {
        self.config.sound_ram_battery
    }

    /// Live 128-byte internal sound RAM image.
    #[must_use]
    pub const fn sound_ram(&self) -> &[u8; SOUND_RAM_BYTES] {
        &self.state.sound_ram
    }

    /// Load initial persisted internal 128-byte sound RAM and mark it confirmed.
    pub fn load_sound_ram(&mut self, bytes: &[u8; SOUND_RAM_BYTES]) {
        self.state.sound_ram = *bytes;
        if self.config.sound_ram_battery {
            self.confirmed_sound_ram = Some(*bytes);
        }
    }

    /// Whether battery-backed internal sound RAM differs from its confirmed copy.
    #[must_use]
    pub fn sound_ram_dirty(&self) -> bool {
        self.confirmed_sound_ram
            .as_ref()
            .is_some_and(|confirmed| *confirmed != self.state.sound_ram)
    }

    /// Mark the current internal sound RAM contents as durably confirmed.
    pub fn clear_sound_ram_dirty(&mut self) {
        if let Some(confirmed) = &mut self.confirmed_sound_ram {
            *confirmed = self.state.sound_ram;
        }
    }

    #[must_use]
    pub const fn prg_ram_block(&self) -> Option<&MemBlock> {
        self.prg_ram.as_ref()
    }

    pub const fn prg_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.prg_ram.as_mut()
    }

    #[must_use]
    pub const fn chr_ram_block(&self) -> Option<&MemBlock> {
        self.chr_ram.as_ref()
    }

    pub const fn chr_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.chr_ram.as_mut()
    }

    /// Resolved submapper audio level class.
    #[must_use]
    pub const fn audio_level(&self) -> N163AudioLevel {
        self.config.audio_level
    }

    /// Stable boot identity bytes covering wiring, submapper level, and cold policy.
    #[must_use]
    pub fn board_identity_bytes(&self) -> [u8; 9] {
        [
            b'N',
            b'1',
            b'6',
            b'3',
            1, // Board policy revision.
            self.config.audio_level as u8,
            self.config.mirroring as u8,
            u8::from(self.config.sound_ram_battery),
            u8::from(self.config.expansion_audio),
        ]
    }

    #[must_use]
    pub const fn cold_mirroring(&self) -> Mirroring {
        self.config.mirroring
    }

    #[must_use]
    pub const fn save_state(&self) -> N163State {
        self.state
    }

    /// Validate a Namco 163 scalar continuation against this mounted board.
    ///
    /// # Errors
    /// Refuses out-of-range registers, inconsistent IRQ flags, or invalid audio phase.
    pub fn validate_state(&self, state: &N163State) -> Result<(), StateError> {
        let audio_allowed = self.config.expansion_audio
            || (state.audio_channel == 7 && state.audio_timer == 0 && state.held_dac == 0);
        if state.valid_shape() && audio_allowed {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Validate and install a Namco 163 continuation.
    ///
    /// # Errors
    /// Refuses invalid state without mutating the board.
    pub fn load_state(&mut self, state: &N163State) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = *state;
        self.pending_strobe = None;
        Ok(())
    }

    const fn wram_writable(&self, addr: u16) -> bool {
        if (self.state.wram_protect & 0xf0) != WRAM_ENABLE_KEY {
            return false;
        }
        let region = ((addr - 0x6000) >> 11) & 3;
        (self.state.wram_protect & (1u8 << region)) == 0
    }

    fn chr_len_total(&self) -> usize {
        self.chr_rom.len().max(self.config.chr_ram_len)
    }

    fn read_chr_bank(&self, bank: u8, addr14: u16) -> u8 {
        let len = self.chr_len_total();
        let offset = (usize::from(bank) * CHR_BANK_BYTES + usize::from(addr14 & 0x03ff)) % len;
        if let Some(ram) = &self.chr_ram {
            ram.get(offset).unwrap_or(0)
        } else {
            self.chr_rom.get(offset).copied().unwrap_or(0)
        }
    }

    fn write_chr_bank(&mut self, bank: u8, addr14: u16, value: u8) {
        if let Some(ram) = &mut self.chr_ram {
            let offset =
                (usize::from(bank) * CHR_BANK_BYTES + usize::from(addr14 & 0x03ff)) % ram.len();
            let written = ram.set(offset, value);
            debug_assert!(written);
        }
    }

    fn ciram_page_offset(bank: u8, addr14: u16) -> usize {
        (usize::from(bank & 1) << 10) | usize::from(addr14 & 0x03ff)
    }
}

fn ram_block(key: u8, class: MemClass, len: usize) -> Option<MemBlock> {
    (len != 0).then(|| {
        MemBlock::new(
            MemId {
                path: CART_MEM_PATH,
                key,
            },
            class,
            len,
        )
    })
}

impl NesBoardTrait for N163Board {
    fn read_cpu(&mut self, addr: u16, open_bus: u8, _m2_cycle: u64) -> CpuReadResult {
        if (0x4800..=0x4fff).contains(&addr) {
            return CpuReadResult::Driven(self.state.read_sound_data());
        }
        self.peek_cpu(addr, open_bus)
    }

    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        let mut audio_reg = false;
        match addr {
            0x4800..=0x4fff => {
                self.state.write_sound_data(value);
                audio_reg = true;
            }
            0x5000..=0x57ff => {
                self.state.irq_counter = (self.state.irq_counter & 0x7f00) | u16::from(value);
                self.state.irq_pending = false;
            }
            0x5800..=0x5fff => {
                self.state.irq_counter =
                    (self.state.irq_counter & 0x00ff) | (u16::from(value & 0x7f) << 8);
                self.state.irq_enabled = (value & 0x80) != 0;
                self.state.irq_pending = false;
            }
            0x6000..=0x7fff => {
                if self.wram_writable(addr)
                    && let Some(ram) = &mut self.prg_ram
                {
                    let offset = usize::from(addr - 0x6000) % ram.len();
                    let written = ram.set(offset, value);
                    debug_assert!(written);
                }
            }
            0x8000..=0xbfff => {
                let slot = usize::from((addr - 0x8000) >> 11);
                self.state.chr_banks[slot] = value;
            }
            0xc000..=0xdfff => {
                let slot = usize::from((addr - 0xc000) >> 11);
                self.state.nt_banks[slot] = value;
            }
            0xe000..=0xe7ff => {
                self.state.prg_banks[0] = value & PRG_BANK_MASK;
                self.state.sound_disable = (value & 0x40) != 0;
                audio_reg = true;
            }
            0xe800..=0xefff => {
                self.state.prg_banks[1] = value & PRG_BANK_MASK;
                self.state.ciram_disable = (value >> 6) & 3;
            }
            0xf000..=0xf7ff => {
                self.state.prg_banks[2] = value & PRG_BANK_MASK;
            }
            0xf800..=0xffff => {
                self.state.wram_protect = value;
                self.state.write_sound_addr(value);
                audio_reg = true;
            }
            _ => {}
        }
        (audio_reg && self.config.expansion_audio).then_some(AudioStrobe::WriteReg { addr, value })
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        if addr14 < 0x2000 {
            let slot = usize::from(addr14 >> 10);
            let bank = self.state.chr_banks[slot];
            let disable_bit = if slot < 4 { 1 } else { 2 };
            if bank >= CIRAM_BANK_START && (self.state.ciram_disable & disable_bit) == 0 {
                ciram[Self::ciram_page_offset(bank, addr14)] = value;
            } else {
                self.write_chr_bank(bank, addr14, value);
            }
        } else {
            let slot = usize::from((addr14 & 0x0fff) >> 10);
            let bank = self.state.nt_banks[slot];
            if bank >= CIRAM_BANK_START {
                ciram[Self::ciram_page_offset(bank, addr14)] = value;
            } else {
                self.write_chr_bank(bank, addr14, value);
            }
        }
    }

    fn tick_m2(&mut self, m2_cycle: u64) {
        if self.state.irq_enabled && self.state.irq_counter < IRQ_MAX {
            self.state.irq_counter += 1;
            if self.state.irq_counter == IRQ_MAX {
                self.state.irq_pending = true;
            }
        }
        if self.config.expansion_audio && !self.state.sound_disable {
            self.state.tick_audio();
            self.pending_strobe = Some(AudioStrobe::TickM2 { m2_cycle });
        }
    }

    fn irq_asserted(&self) -> bool {
        self.state.irq_pending
    }

    fn audio_strobe(&mut self) -> Option<AudioStrobe> {
        self.pending_strobe.take()
    }

    fn audio_sample(&self) -> Option<i16> {
        let sample = if self.config.expansion_audio {
            self.state.audio_sample(self.config.audio_level)
        } else {
            0
        };
        Some(sample)
    }

    fn prg_rom_len(&self) -> usize {
        self.prg_len()
    }

    fn prg_rom_byte(&self, offset: usize) -> Option<u8> {
        self.prg_rom.get(offset).copied()
    }

    fn prg_rom_offset(&self, addr: u16) -> Option<usize> {
        if addr < 0x8000 {
            return None;
        }
        let banks = self.prg_rom.len() / PRG_BANK_BYTES;
        let bank = match addr {
            0x8000..=0x9fff => usize::from(self.state.prg_banks[0]) % banks,
            0xa000..=0xbfff => usize::from(self.state.prg_banks[1]) % banks,
            0xc000..=0xdfff => usize::from(self.state.prg_banks[2]) % banks,
            _ => banks - 1,
        };
        Some(bank * PRG_BANK_BYTES + usize::from(addr & 0x1fff))
    }

    fn peek_cpu(&self, addr: u16, _open_bus: u8) -> CpuReadResult {
        match addr {
            0x4800..=0x4fff => {
                CpuReadResult::Driven(self.state.sound_ram[usize::from(self.state.sound_addr)])
            }
            0x5000..=0x57ff => CpuReadResult::Driven(self.state.irq_counter.to_le_bytes()[0]),
            0x5800..=0x5fff => {
                let high = self.state.irq_counter.to_le_bytes()[1] & 0x7f;
                CpuReadResult::Driven(high | (u8::from(self.state.irq_enabled) << 7))
            }
            0x6000..=0x7fff => self
                .prg_ram
                .as_ref()
                .and_then(|ram| ram.get(usize::from(addr - 0x6000) % ram.len()))
                .map_or(CpuReadResult::OpenBus, CpuReadResult::Driven),
            0x8000..=0xffff => self
                .prg_rom_offset(addr)
                .and_then(|offset| self.prg_rom_byte(offset))
                .map_or(CpuReadResult::OpenBus, CpuReadResult::Driven),
            _ => CpuReadResult::OpenBus,
        }
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        if addr14 < 0x2000 {
            let slot = usize::from(addr14 >> 10);
            let bank = self.state.chr_banks[slot];
            let disable_bit = if slot < 4 { 1 } else { 2 };
            if bank >= CIRAM_BANK_START && (self.state.ciram_disable & disable_bit) == 0 {
                ciram[Self::ciram_page_offset(bank, addr14)]
            } else {
                self.read_chr_bank(bank, addr14)
            }
        } else {
            let slot = usize::from((addr14 & 0x0fff) >> 10);
            let bank = self.state.nt_banks[slot];
            if bank >= CIRAM_BANK_START {
                ciram[Self::ciram_page_offset(bank, addr14)]
            } else {
                self.read_chr_bank(bank, addr14)
            }
        }
    }

    fn nvram_dirty(&self) -> bool {
        let prg_dirty = self
            .confirmed_prg_ram
            .as_deref()
            .zip(self.prg_ram.as_ref())
            .is_some_and(|(confirmed, current)| confirmed != current.bytes());
        prg_dirty || self.sound_ram_dirty()
    }

    fn clear_nvram_dirty(&mut self) {
        if let Some((confirmed, current)) = self
            .confirmed_prg_ram
            .as_deref_mut()
            .zip(self.prg_ram.as_ref())
        {
            confirmed.copy_from_slice(current.bytes());
        }
        self.clear_sound_ram_dirty();
    }

    fn mirroring(&self) -> Mirroring {
        if self
            .state
            .nt_banks
            .iter()
            .any(|&bank| bank < CIRAM_BANK_START)
        {
            return self.config.mirroring;
        }
        let pages = self.state.nt_banks.map(|bank| bank & 1);
        match pages {
            [0, 0, 1, 1] => Mirroring::Horizontal,
            [0, 1, 0, 1] => Mirroring::Vertical,
            [0, 0, 0, 0] => Mirroring::OneScreenLow,
            [1, 1, 1, 1] => Mirroring::OneScreenHigh,
            _ => self.config.mirroring,
        }
    }

    fn reset_m2_only(&mut self) {
        // The cartridge edge has no /RST pin; latches and RAM retain state (U-1147).
    }
}
