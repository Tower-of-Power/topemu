// SPDX-License-Identifier: MPL-2.0
//! JLP (Jean-Luc Picard) enhanced Intellivision cartridge board: 16-bit extra
//! RAM, hardware multiply/divide/CRC-16/PRNG accelerators, and row/sector
//! flash storage (plan ticket I1).
//!
//! # Used in
//!
//! Modern Mattel Intellivision homebrew cartridges built on Left Turn Only's
//! JLP PIC24H board and compatible flash cartridges such as LTO Flash! \[1]\[2].
//!
//! # Overview
//!
//! A JLP cartridge carries a PIC24H microcontroller on the cartridge bus that
//! provides three extensions beyond plain ROM/RAM mapping (consensus \[1]\[2]):
//!
//! 1. **16-bit extra RAM** at `$8040..=$9F7F` (`8,000` words = `16,000` bytes).
//! 2. **Hardware accelerators** at `$9F80..=$9FFF`: signed and unsigned
//!    16×16→32-bit multiplication, signed and unsigned 16÷16-bit division with
//!    remainder, a right-shifting CRC-16 accumulator (polynomial `$AD52`), and
//!    a 16-bit random number register.
//! 3. **Non-volatile flash storage** organised into 96-word rows and 8-row
//!    (`768`-word, `1,536`-byte) erasable sectors, transferred to and from JLP
//!    RAM through magic-keyed command registers in `$8023..=$802F`.
//!
//! Depending on the board mode configured in `.cfg` `[vars]` (`jlp` or
//! `jlp_accel`, values `0..=3`), JLP RAM and accelerators can be fixed on or
//! toggled at runtime via `$8033`/`$8034`, revealing any cartridge ROM mapped
//! underneath `$8040..=$9FFF` when disabled \[1]\[2].
//!
//! # Register map
//!
//! Control and flash registers sit in `$8000..=$803F` at addresses that avoid
//! active STIC write-alias offsets (`$00..=$21`, `$28..=$2C`, `$30..=$32`):
//!
//! ```text
//! $8000       R   Ready status ($0000 when flash is allocated and idle)
//! $8023       R   First valid flash row (0 for the dedicated save area; 0 with $8024 = 0 when no flash)
//! $8024       R   Last valid flash row (sectors * 8 - 1, or 0 when no flash)
//! $8025       W   Source/destination JLP RAM word address ($8040..=$9F20)
//! $8026       W   Target flash row index (first_row..=last_row)
//! $802D       R/W W $C0DE: copy 96 words from JLP RAM to flash row; R: $0000 when ready
//! $802E       R/W W $DEC0: copy 96 words from flash row to JLP RAM; R: $0000 when ready
//! $802F       R/W W $BEEF: erase 8-row (768-word) sector containing row; R: $0000 when ready
//! $8033       W   Write $4A5A: enable JLP RAM and accelerators (if switchable)
//! $8034       W   Write $6A7A: disable JLP RAM and accelerators (if switchable)
//!
//! $8040..$9F7F  R/W  8,000 × 16-bit JLP RAM (when active)
//!
//! $9F80, $9F81  R/W  MPYSS: signed 16 × signed 16 → $9F8E (lo), $9F8F (hi)
//! $9F82, $9F83  R/W  MPYSU: signed 16 × unsigned 16 → $9F8E (lo), $9F8F (hi)
//! $9F84, $9F85  R/W  MPYUS: unsigned 16 × signed 16 → $9F8E (lo), $9F8F (hi)
//! $9F86, $9F87  R/W  MPYUU: unsigned 16 × unsigned 16 → $9F8E (lo), $9F8F (hi)
//! $9F88, $9F89  R/W  DIVSS: signed 16 ÷ signed 16 → $9F8E (quot), $9F8F (rem)
//! $9F8A, $9F8B  R/W  DIVUU: unsigned 16 ÷ unsigned 16 → $9F8E (quot), $9F8F (rem)
//! $9F8E         R/W  Math result low word / quotient
//! $9F8F         R/W  Math result high word / remainder
//! $9FFC         W    CRC-16 data input (16-bit word, right shift, poly $AD52)
//! $9FFD         R/W  CRC-16 accumulator (write seeds, read retrieves)
//! $9FFE         R    Random number register (scrambles on each bus read)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Immediate math recomputation** (consensus \[1]\[2]). Writing either
//!    operand of any `MPY*` or `DIV*` pair updates `$9F8E` and `$9F8F` from
//!    that pair's current two operand latches. Division by zero leaves `$9F8E`
//!    and `$9F8F` unchanged (U-4315); signed `-32768 / -1` produces `$8000`
//!    with remainder `0`.
//! 2. **Reflected CRC-16 (`$AD52`)** (consensus \[1]\[2]). Writing a 16-bit
//!    word `w` to `$9FFC` applies exclusive-OR with `w` into the accumulator
//!    and performs 16 right shifts, conditionally applying exclusive-OR with
//!    `$AD52` whenever the shifted-out bit is 1.
//! 3. **Deterministic PRNG** (project determinism policy; U-4315). Real JLP
//!    hardware mixes PIC24H oscillator/bus timing entropy into `$9FFE` and
//!    scrambles it with CRC on every read. TopEmu replaces wall-clock entropy
//!    with a deterministic 32-bit xorshift + CRC-16 generator stored in saved
//!    state. Live bus reads advance the generator; debugger [`JlpScalars::peek`]
//!    reads are side-effect-free.
//! 4. **Flash row and sector geometry** (consensus \[1]\[2]\[3]). Flash holds
//!    `flash_sectors` sectors of 8 rows × 96 words (`768` words / `1,536`
//!    bytes, stored big-endian in persistent save media). Because save storage
//!    is allocated as a dedicated region rather than sharing PIC24H program
//!    flash, `$8023` reports `0` and `$8024` reports `sectors * 8 - 1`. Erased
//!    flash words are `$FFFF`. `$802F` (`$BEEF`) erases the entire 8-row
//!    sector containing `flash_row` (`flash_row & !7`). `$802D` (`$C0DE`)
//!    programs 96 words from JLP RAM by bitwise AND with flash
//!    (`flash &= ram`, matching NOR/PIC flash physics; U-4315). While a flash
//!    command runs on real hardware, polling `$802D`–`$802F` sees `$FFFF`
//!    (floating bus, `-1` for the `IntyBASIC` `ADD@ R1, PC` wait loop) and
//!    reads `$0000` once ready; here commands complete synchronously so
//!    `$802D`–`$802F` and `$8000` read `$0000` immediately. Operations with
//!    out-of-range rows or RAM ranges extending past `$9F7F` are ignored.
//! 5. **Enable/disable window** (consensus \[1]\[2]). In switchable modes
//!    (`SwitchableOff`, `SwitchableOn`), `$8033` (`$4A5A`) and `$8034`
//!    (`$6A7A`) remain decoded even while JLP RAM and accelerators are
//!    switched off, so software can toggle between underlying ROM and JLP
//!    features.
//!
//! # Known unknowns
//!
//! - [U-4315](../../../docs/unknowns/U-4315-intv-jlp-flash-timing-and-corner-cases.md)
//!   — real-hardware flash stall duration, non-erased write fault behaviour,
//!   divide-by-zero and reserved register readback, soft-reset RAM state, and
//!   physical `$9FFE` entropy mixing.
//!
//! # References
//!
//! - \[1] Left Turn Only, LLC (Joseph Zbiciak), *JLP Board Design Developer
//!   Guide*: memory map (`$8000`–`$803F`, `$8040`–`$9F7F`, `$9F80`–`$9FFF`),
//!   flash row/sector geometry and magic triggers (`$C0DE`, `$DEC0`, `$BEEF`),
//!   multiply/divide registers, CRC-16 polynomial `$AD52`, RNG register
//!   `$9FFE`, enable/disable registers (`$8033`/`$8034`).
//! - \[2] Joseph Zbiciak, `jzIntv` and SDK-1600 documentation (`doc/jlp/` and
//!   `.cfg` `[vars]` `jlp`, `jlp_accel`, `jlp_flash`).
//! - \[3] Oscar Toledo G., `IntyBASIC` documentation (`--jlp`, `FLASH.FIRST`,
//!   `FLASH.LAST`, `FLASH READ`/`WRITE`/`ERASE`).
//! - \[4] `TopEmu`, `docs/research/intv/hardware.md` §6.1 and `plan.md` D8/I1.
//!
//! # Provenance
//!
//! Written clean-room from the specifications and documentation above. No
//! emulator source code was copied or translated.

use top_cart::intv::{JLP_FLASH_ROW_WORDS, JLP_FLASH_ROWS_PER_SECTOR, JlpConfig, JlpMode};
use top_state::{Pod, StateError};

pub use top_cart::intv::{
    JLP_FLASH_ROW_WORDS as FLASH_ROW_WORDS, JLP_FLASH_ROWS_PER_SECTOR as FLASH_ROWS_PER_SECTOR,
    JLP_FLASH_SECTOR_BYTES as FLASH_SECTOR_BYTES, JLP_FLASH_SECTOR_WORDS as FLASH_SECTOR_WORDS,
    JLP_MAX_FLASH_BYTES as MAX_FLASH_BYTES, JLP_MAX_FLASH_SECTORS as MAX_FLASH_SECTORS,
};

/// First bus address of JLP 16-bit RAM.
pub const RAM_START: u16 = 0x8040;
/// Last bus address of JLP 16-bit RAM, inclusive.
pub const RAM_END: u16 = 0x9f7f;
/// Number of 16-bit words in JLP RAM (`8,000` words).
pub const RAM_WORDS: usize = 0x1f40;
/// Size in bytes of JLP RAM (`16,000` bytes).
pub const RAM_BYTES: usize = RAM_WORDS * 2;
const _: () = assert!(RAM_WORDS == (RAM_END as usize - RAM_START as usize) + 1);

const FLASH_ROW_WORDS_U16: u16 = 96;
const _: () = assert!(FLASH_ROW_WORDS_U16 as usize == JLP_FLASH_ROW_WORDS);
const FLASH_ROWS_PER_SECTOR_U16: u16 = 8;
const _: () = assert!(FLASH_ROWS_PER_SECTOR_U16 as usize == JLP_FLASH_ROWS_PER_SECTOR);

/// Highest JLP RAM start address that still fits one full 96-word flash row.
pub const FLASH_RAM_MAX_START: u16 = RAM_END - (FLASH_ROW_WORDS_U16 - 1);

/// First bus address of the JLP hardware accelerator block.
pub const ACCEL_START: u16 = 0x9f80;
/// Last bus address of the JLP hardware accelerator block, inclusive.
pub const ACCEL_END: u16 = 0x9fff;

/// Flash ready/busy status register (bit 15 clear when ready).
pub const REG_FLASH_STATUS: u16 = 0x8000;
/// First valid flash row (read-only).
pub const REG_FLASH_FIRST_ROW: u16 = 0x8023;
/// Last valid flash row (read-only).
pub const REG_FLASH_LAST_ROW: u16 = 0x8024;
/// JLP RAM word address latch for flash row copy (write-only).
pub const REG_FLASH_RAM_ADDR: u16 = 0x8025;
/// Flash row index latch for flash copy/erase commands (write-only).
pub const REG_FLASH_ROW: u16 = 0x8026;
/// Trigger copy from JLP RAM to flash when written with [`MAGIC_FLASH_WRITE`].
pub const REG_FLASH_WRITE: u16 = 0x802d;
/// Trigger copy from flash to JLP RAM when written with [`MAGIC_FLASH_READ`].
pub const REG_FLASH_READ: u16 = 0x802e;
/// Trigger erase of 8-row flash sector when written with [`MAGIC_FLASH_ERASE`].
pub const REG_FLASH_ERASE: u16 = 0x802f;
/// Enable JLP RAM and accelerators when written with [`MAGIC_RAM_ENABLE`].
pub const REG_RAM_ENABLE: u16 = 0x8033;
/// Disable JLP RAM and accelerators when written with [`MAGIC_RAM_DISABLE`].
pub const REG_RAM_DISABLE: u16 = 0x8034;

/// Magic value written to [`REG_FLASH_WRITE`] (`$802D`) to program a flash row.
pub const MAGIC_FLASH_WRITE: u16 = 0xc0de;
/// Magic value written to [`REG_FLASH_READ`] (`$802E`) to read a flash row.
pub const MAGIC_FLASH_READ: u16 = 0xdec0;
/// Magic value written to [`REG_FLASH_ERASE`] (`$802F`) to erase a flash sector.
pub const MAGIC_FLASH_ERASE: u16 = 0xbeef;
/// Magic value written to [`REG_RAM_ENABLE`] (`$8033`) to enable JLP RAM/accel.
pub const MAGIC_RAM_ENABLE: u16 = 0x4a5a;
/// Magic value written to [`REG_RAM_DISABLE`] (`$8034`) to disable JLP RAM/accel.
pub const MAGIC_RAM_DISABLE: u16 = 0x6a7a;

/// CRC-16 data input register (write-only).
pub const REG_CRC_DATA: u16 = 0x9ffc;
/// CRC-16 accumulator register (read/write).
pub const REG_CRC_ACCUM: u16 = 0x9ffd;
/// Hardware RNG register (read-only; advances on live bus read).
pub const REG_RNG: u16 = 0x9ffe;

/// Reflected CRC-16 generator polynomial used by the JLP accelerator.
pub const CRC16_POLY: u16 = 0xad52;
/// Fixed non-zero deterministic seed for `$9FFE` at power-on/reset (`"JLP1"`).
pub const COLD_RNG_SEED: u32 = 0x4a4c_5031;

/// Erased 16-bit flash word value.
pub const FLASH_ERASED_WORD: u16 = 0xffff;

/// A validated flash command triggered by a write to `$802D`, `$802E`, or `$802F`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum FlashOp {
    /// Program 96 words from JLP RAM starting at word index `ram_word` into
    /// flash row `row` (bitwise AND against existing flash contents).
    WriteRow { ram_word: usize, row: usize },
    /// Read 96 words from flash row `row` into JLP RAM starting at `ram_word`.
    ReadRow { ram_word: usize, row: usize },
    /// Erase the 8-row (`768`-word) sector starting at `sector_first_row` to `$FFFF`.
    EraseSector { sector_first_row: usize },
}

/// Saved scalar registers of a JLP cartridge board (`IVJL` v1).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct JlpScalars {
    /// Whether JLP RAM (`$8040..=$9F7F`) and accelerators (`$9F80..=$9FFF`) are active.
    #[id(1)]
    pub ram_enabled: bool,
    /// Multiply/divide register file (`$9F80..=$9F8F`): inputs in `0..=11`,
    /// reserved words in `12..=13`, low/quotient in `14`, high/remainder in `15`.
    #[id(2)]
    pub accel: [u16; 16],
    /// CRC-16 accumulator (`$9FFD`).
    #[id(3)]
    pub crc: u16,
    /// Deterministic 32-bit PRNG state backing `$9FFE` (always non-zero).
    #[id(4)]
    pub rng: u32,
    /// Latched JLP RAM word address from `$8025`.
    #[id(5)]
    pub flash_ram_addr: u16,
    /// Latched flash row index from `$8026`.
    #[id(6)]
    pub flash_row: u16,
}

impl Default for JlpScalars {
    fn default() -> Self {
        Self::cold(JlpConfig::NONE)
    }
}

impl JlpScalars {
    /// Power-on / reset state for a board with `config`.
    #[must_use]
    pub const fn cold(config: JlpConfig) -> Self {
        Self {
            ram_enabled: config.mode.active_at_power_on(),
            accel: [0; 16],
            crc: 0,
            rng: COLD_RNG_SEED,
            flash_ram_addr: 0,
            flash_row: 0,
        }
    }

    /// Resets volatile JLP latches on a console reset. Flash storage is external
    /// and keeps its non-volatile contents.
    pub fn reset(&mut self, config: JlpConfig) {
        *self = Self::cold(config);
    }

    /// Validates restored scalars against the launch's [`JlpConfig`].
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `rng == 0` or `ram_enabled`
    /// disagrees with a non-switchable [`JlpMode`].
    pub const fn validate(&self, config: JlpConfig) -> Result<(), StateError> {
        if self.rng == 0 {
            return Err(StateError::InvalidScalar);
        }
        let ram_ok = match config.mode {
            JlpMode::Disabled => !self.ram_enabled,
            JlpMode::Enabled => self.ram_enabled,
            JlpMode::SwitchableOff | JlpMode::SwitchableOn => true,
        };
        if ram_ok {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// JLP RAM word index (`0..RAM_WORDS`) when `address` hits active JLP RAM.
    #[must_use]
    pub const fn ram_word(&self, address: u16) -> Option<usize> {
        if self.ram_enabled && address >= RAM_START && address <= RAM_END {
            Some((address - RAM_START) as usize)
        } else {
            None
        }
    }

    /// Side-effect-free register read (debugger `peek`). Does not advance `$9FFE`.
    #[must_use]
    pub const fn peek(&self, config: JlpConfig, address: u16) -> Option<u16> {
        if let Some(value) = flash_read(config, address) {
            return Some(value);
        }
        if !self.ram_enabled {
            return None;
        }
        match address {
            0x9f80..=0x9f8f => Some(self.accel[(address - ACCEL_START) as usize]),
            REG_CRC_ACCUM => Some(self.crc),
            REG_RNG => Some(next_rng(self.rng).1),
            0x9f90..=0x9ffc | 0x9fff => Some(0),
            _ => None,
        }
    }

    /// Live processor read of JLP registers. Reading `$9FFE` advances the PRNG.
    #[must_use]
    pub fn read(&mut self, config: JlpConfig, address: u16) -> Option<u16> {
        if let Some(value) = flash_read(config, address) {
            return Some(value);
        }
        if !self.ram_enabled {
            return None;
        }
        match address {
            0x9f80..=0x9f8f => Some(self.accel[usize::from(address - ACCEL_START)]),
            REG_CRC_ACCUM => Some(self.crc),
            REG_RNG => {
                let (next, word) = next_rng(self.rng);
                self.rng = next;
                Some(word)
            }
            0x9f90..=0x9ffc | 0x9fff => Some(0),
            _ => None,
        }
    }

    /// Processor write to JLP control, flash command, or accelerator registers.
    /// Returns a validated [`FlashOp`] when a flash command trigger succeeds.
    pub fn write(&mut self, config: JlpConfig, address: u16, data: u16) -> Option<FlashOp> {
        match address {
            REG_RAM_ENABLE => {
                if config.mode.switchable() && data == MAGIC_RAM_ENABLE {
                    self.ram_enabled = true;
                }
                return None;
            }
            REG_RAM_DISABLE => {
                if config.mode.switchable() && data == MAGIC_RAM_DISABLE {
                    self.ram_enabled = false;
                }
                return None;
            }
            REG_FLASH_RAM_ADDR => {
                self.flash_ram_addr = data;
                return None;
            }
            REG_FLASH_ROW => {
                self.flash_row = data;
                return None;
            }
            REG_FLASH_WRITE if data == MAGIC_FLASH_WRITE => {
                return self
                    .checked_row_op(config)
                    .map(|(ram_word, row)| FlashOp::WriteRow { ram_word, row });
            }
            REG_FLASH_READ if data == MAGIC_FLASH_READ => {
                return self
                    .checked_row_op(config)
                    .map(|(ram_word, row)| FlashOp::ReadRow { ram_word, row });
            }
            REG_FLASH_ERASE if data == MAGIC_FLASH_ERASE => {
                let rows = config.flash_rows();
                if rows == 0 || self.flash_row >= rows {
                    return None;
                }
                let sector_mask = !(FLASH_ROWS_PER_SECTOR_U16 - 1);
                let sector_first_row = usize::from(self.flash_row & sector_mask);
                return Some(FlashOp::EraseSector { sector_first_row });
            }
            _ => {}
        }

        if !self.ram_enabled {
            return None;
        }

        match address {
            0x9f80..=0x9f8f => {
                let index = usize::from(address - ACCEL_START);
                self.accel[index] = data;
                match index {
                    0 | 1 => {
                        let (lo, hi) = mpy_ss(self.accel[0], self.accel[1]);
                        self.accel[14] = lo;
                        self.accel[15] = hi;
                    }
                    2 | 3 => {
                        let (lo, hi) = mpy_su(self.accel[2], self.accel[3]);
                        self.accel[14] = lo;
                        self.accel[15] = hi;
                    }
                    4 | 5 => {
                        let (lo, hi) = mpy_us(self.accel[4], self.accel[5]);
                        self.accel[14] = lo;
                        self.accel[15] = hi;
                    }
                    6 | 7 => {
                        let (lo, hi) = mpy_uu(self.accel[6], self.accel[7]);
                        self.accel[14] = lo;
                        self.accel[15] = hi;
                    }
                    8 | 9 => {
                        if let Some((quot, rem)) = div_ss(self.accel[8], self.accel[9]) {
                            self.accel[14] = quot;
                            self.accel[15] = rem;
                        }
                    }
                    10 | 11 => {
                        if let Some((quot, rem)) = div_uu(self.accel[10], self.accel[11]) {
                            self.accel[14] = quot;
                            self.accel[15] = rem;
                        }
                    }
                    _ => {}
                }
            }
            REG_CRC_DATA => {
                self.crc = crc16_step(self.crc, data);
            }
            REG_CRC_ACCUM => {
                self.crc = data;
            }
            _ => {}
        }
        None
    }

    fn checked_row_op(&self, config: JlpConfig) -> Option<(usize, usize)> {
        let rows = config.flash_rows();
        if !self.ram_enabled || rows == 0 || self.flash_row >= rows {
            return None;
        }
        if self.flash_ram_addr < RAM_START || self.flash_ram_addr > FLASH_RAM_MAX_START {
            return None;
        }
        Some((
            usize::from(self.flash_ram_addr - RAM_START),
            usize::from(self.flash_row),
        ))
    }
}

/// Computes one right-shifting JLP CRC-16 step for 16-bit word `data` using
/// polynomial [`CRC16_POLY`] (`$AD52`).
#[must_use]
pub const fn crc16_step(accumulator: u16, data: u16) -> u16 {
    let mut acc = accumulator ^ data;
    let mut bit = 0;
    while bit < 16 {
        let lsb = acc & 1;
        acc >>= 1;
        if lsb != 0 {
            acc ^= CRC16_POLY;
        }
        bit += 1;
    }
    acc
}

const fn flash_read(config: JlpConfig, address: u16) -> Option<u16> {
    let rows = config.flash_rows();
    match address {
        REG_FLASH_STATUS | REG_FLASH_WRITE | REG_FLASH_READ | REG_FLASH_ERASE if rows > 0 => {
            Some(0)
        }
        REG_FLASH_FIRST_ROW if config.enabled() => Some(0),
        REG_FLASH_LAST_ROW if config.enabled() => Some(rows.saturating_sub(1)),
        _ => None,
    }
}

const fn to_signed(word: u16) -> i32 {
    i16::from_be_bytes(word.to_be_bytes()) as i32
}

const fn split_u32(value: u32) -> (u16, u16) {
    let [b3, b2, b1, b0] = value.to_be_bytes();
    (u16::from_be_bytes([b1, b0]), u16::from_be_bytes([b3, b2]))
}

const fn split_i32(value: i32) -> (u16, u16) {
    split_u32(u32::from_be_bytes(value.to_be_bytes()))
}

const fn mpy_ss(a: u16, b: u16) -> (u16, u16) {
    split_i32(to_signed(a) * to_signed(b))
}

const fn mpy_su(a: u16, b: u16) -> (u16, u16) {
    split_i32(to_signed(a) * (b as i32))
}

const fn mpy_us(a: u16, b: u16) -> (u16, u16) {
    split_i32((a as i32) * to_signed(b))
}

const fn mpy_uu(a: u16, b: u16) -> (u16, u16) {
    split_u32((a as u32) * (b as u32))
}

const fn div_ss(dividend: u16, divisor: u16) -> Option<(u16, u16)> {
    let denom = to_signed(divisor);
    if denom == 0 {
        return None;
    }
    let num = to_signed(dividend);
    let (quot, _) = split_i32(num / denom);
    let (rem, _) = split_i32(num % denom);
    Some((quot, rem))
}

const fn div_uu(dividend: u16, divisor: u16) -> Option<(u16, u16)> {
    if divisor == 0 {
        return None;
    }
    Some((dividend / divisor, dividend % divisor))
}

/// Advances the deterministic 32-bit xorshift state and scrambles the folded
/// 16-bit word through the JLP CRC-16 polynomial.
const fn next_rng(mut state: u32) -> (u32, u16) {
    state ^= state << 13;
    state ^= state >> 17;
    state ^= state << 5;
    let [b3, b2, b1, b0] = state.to_be_bytes();
    let folded = u16::from_be_bytes([b3 ^ b1, b2 ^ b0]);
    (state, crc16_step(folded, CRC16_POLY))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG_ON: JlpConfig = JlpConfig {
        mode: JlpMode::Enabled,
        flash_sectors: 4,
    };
    const CFG_SWITCH_OFF: JlpConfig = JlpConfig {
        mode: JlpMode::SwitchableOff,
        flash_sectors: 2,
    };

    #[test]
    fn multiply_variants_compute_exact_32_bit_products() {
        let mut jlp = JlpScalars::cold(CFG_ON);

        // MPYSS: (-1234) * 5678 = -7,006,652 = 0xFF95_1644
        jlp.write(CFG_ON, 0x9f80, (-1234i16).to_be_bytes().into_u16());
        jlp.write(CFG_ON, 0x9f81, 5678);
        assert_eq!(jlp.read(CFG_ON, 0x9f8e), Some(0x1644));
        assert_eq!(jlp.read(CFG_ON, 0x9f8f), Some(0xff95));

        // MPYSS extreme: (-32768) * (-32768) = +0x4000_0000
        jlp.write(CFG_ON, 0x9f80, 0x8000);
        jlp.write(CFG_ON, 0x9f81, 0x8000);
        assert_eq!(jlp.read(CFG_ON, 0x9f8e), Some(0x0000));
        assert_eq!(jlp.read(CFG_ON, 0x9f8f), Some(0x4000));

        // MPYSU: (-2) * 0xFFFF = -131,070 = 0xFFFE_0002
        jlp.write(CFG_ON, 0x9f82, 0xfffe);
        jlp.write(CFG_ON, 0x9f83, 0xffff);
        assert_eq!(jlp.read(CFG_ON, 0x9f8e), Some(0x0002));
        assert_eq!(jlp.read(CFG_ON, 0x9f8f), Some(0xfffe));

        // MPYUS: 0xFFFF * (-3) = -196,605 = 0xFFFD_0003
        jlp.write(CFG_ON, 0x9f84, 0xffff);
        jlp.write(CFG_ON, 0x9f85, 0xfffd);
        assert_eq!(jlp.read(CFG_ON, 0x9f8e), Some(0x0003));
        assert_eq!(jlp.read(CFG_ON, 0x9f8f), Some(0xfffd));

        // MPYUU: 0xFFFF * 0xFFFF = 0xFFFE_0001
        jlp.write(CFG_ON, 0x9f86, 0xffff);
        jlp.write(CFG_ON, 0x9f87, 0xffff);
        assert_eq!(jlp.read(CFG_ON, 0x9f8e), Some(0x0001));
        assert_eq!(jlp.read(CFG_ON, 0x9f8f), Some(0xfffe));

        // Updating only the first operand recomputes from the latched second operand.
        jlp.write(CFG_ON, 0x9f86, 2);
        assert_eq!(jlp.read(CFG_ON, 0x9f8e), Some(0xfffe));
        assert_eq!(jlp.read(CFG_ON, 0x9f8f), Some(0x0001));
    }

    #[test]
    fn divide_variants_compute_quotient_remainder_and_handle_zero_and_overflow() {
        let mut jlp = JlpScalars::cold(CFG_ON);

        // DIVSS: (-100) / 7 = -14 rem -2
        jlp.write(CFG_ON, 0x9f88, (-100i16).to_be_bytes().into_u16());
        jlp.write(CFG_ON, 0x9f89, 7);
        assert_eq!(
            jlp.read(CFG_ON, 0x9f8e),
            Some((-14i16).to_be_bytes().into_u16())
        );
        assert_eq!(
            jlp.read(CFG_ON, 0x9f8f),
            Some((-2i16).to_be_bytes().into_u16())
        );

        // Divide by zero leaves $9F8E/$9F8F unchanged.
        jlp.write(CFG_ON, 0x9f89, 0);
        assert_eq!(
            jlp.read(CFG_ON, 0x9f8e),
            Some((-14i16).to_be_bytes().into_u16())
        );
        assert_eq!(
            jlp.read(CFG_ON, 0x9f8f),
            Some((-2i16).to_be_bytes().into_u16())
        );

        // Signed overflow: -32768 / -1 -> quotient 0x8000, remainder 0 (no panic).
        jlp.write(CFG_ON, 0x9f88, 0x8000);
        jlp.write(CFG_ON, 0x9f89, 0xffff);
        assert_eq!(jlp.read(CFG_ON, 0x9f8e), Some(0x8000));
        assert_eq!(jlp.read(CFG_ON, 0x9f8f), Some(0x0000));

        // DIVUU: 60000 / 700 = 85 rem 500
        jlp.write(CFG_ON, 0x9f8a, 60_000);
        jlp.write(CFG_ON, 0x9f8b, 700);
        assert_eq!(jlp.read(CFG_ON, 0x9f8e), Some(85));
        assert_eq!(jlp.read(CFG_ON, 0x9f8f), Some(500));

        // Unsigned divide by zero leaves $9F8E/$9F8F unchanged.
        jlp.write(CFG_ON, 0x9f8b, 0);
        assert_eq!(jlp.read(CFG_ON, 0x9f8e), Some(85));
        assert_eq!(jlp.read(CFG_ON, 0x9f8f), Some(500));
    }

    #[test]
    fn crc16_matches_bit_by_bit_reflected_polynomial_ad52() {
        let bit_by_bit = |mut acc: u16, word: u16| -> u16 {
            for shift in 0..16 {
                let bit = (word >> shift) & 1;
                let feedback = (acc ^ bit) & 1;
                acc >>= 1;
                if feedback != 0 {
                    acc ^= CRC16_POLY;
                }
            }
            acc
        };

        let mut jlp = JlpScalars::cold(CFG_ON);
        jlp.write(CFG_ON, REG_CRC_ACCUM, 0xffff);
        let mut expected = 0xffffu16;
        for word in [0x0000, 0x0001, 0x1234, 0xabcd, 0xffff, 0x5a5a] {
            jlp.write(CFG_ON, REG_CRC_DATA, word);
            expected = bit_by_bit(expected, word);
            assert_eq!(jlp.read(CFG_ON, REG_CRC_ACCUM), Some(expected));
        }
        // Resetting accumulator via $9FFD works immediately.
        jlp.write(CFG_ON, REG_CRC_ACCUM, 0);
        assert_eq!(jlp.read(CFG_ON, REG_CRC_ACCUM), Some(0));
    }

    #[test]
    fn rng_is_deterministic_steps_on_read_and_peek_is_side_effect_free() {
        let mut a = JlpScalars::cold(CFG_ON);
        let mut b = JlpScalars::cold(CFG_ON);
        let peeked = a.peek(CFG_ON, REG_RNG).unwrap();
        assert_eq!(a.peek(CFG_ON, REG_RNG), Some(peeked));
        let first = a.read(CFG_ON, REG_RNG).unwrap();
        assert_eq!(first, peeked);
        let second = a.read(CFG_ON, REG_RNG).unwrap();
        assert_ne!(first, second);

        // Identical cold board produces the exact same sequence.
        assert_eq!(b.read(CFG_ON, REG_RNG), Some(first));
        assert_eq!(b.read(CFG_ON, REG_RNG), Some(second));
    }

    #[test]
    fn switchable_modes_toggle_ram_and_accel_while_fixed_mode_ignores_switches() {
        let mut jlp = JlpScalars::cold(CFG_SWITCH_OFF);
        assert!(!jlp.ram_enabled);
        assert_eq!(jlp.ram_word(RAM_START), None);
        assert_eq!(jlp.read(CFG_SWITCH_OFF, 0x9f8e), None);
        // Flash bounds stay readable even when RAM/accel is toggled off.
        assert_eq!(jlp.read(CFG_SWITCH_OFF, REG_FLASH_FIRST_ROW), Some(0));
        assert_eq!(jlp.read(CFG_SWITCH_OFF, REG_FLASH_LAST_ROW), Some(15));

        // Wrong magic value does nothing.
        jlp.write(CFG_SWITCH_OFF, REG_RAM_ENABLE, 0x1234);
        assert!(!jlp.ram_enabled);

        // $4A5A at $8033 enables RAM + accelerators.
        jlp.write(CFG_SWITCH_OFF, REG_RAM_ENABLE, MAGIC_RAM_ENABLE);
        assert!(jlp.ram_enabled);
        assert_eq!(jlp.ram_word(RAM_START), Some(0));
        assert_eq!(jlp.ram_word(RAM_END), Some(RAM_WORDS - 1));

        // $6A7A at $8034 disables them again.
        jlp.write(CFG_SWITCH_OFF, REG_RAM_DISABLE, MAGIC_RAM_DISABLE);
        assert!(!jlp.ram_enabled);

        // Non-switchable Enabled ignores $8034.
        let mut fixed = JlpScalars::cold(CFG_ON);
        fixed.write(CFG_ON, REG_RAM_DISABLE, MAGIC_RAM_DISABLE);
        assert!(fixed.ram_enabled);
    }

    #[test]
    fn flash_commands_check_magic_bounds_and_sector_alignment() {
        let mut jlp = JlpScalars::cold(CFG_ON);
        assert_eq!(jlp.read(CFG_ON, REG_FLASH_STATUS), Some(0));
        assert_eq!(jlp.read(CFG_ON, REG_FLASH_WRITE), Some(0));
        assert_eq!(jlp.read(CFG_ON, REG_FLASH_READ), Some(0));
        assert_eq!(jlp.read(CFG_ON, REG_FLASH_ERASE), Some(0));
        assert_eq!(jlp.read(CFG_ON, REG_FLASH_FIRST_ROW), Some(0));
        assert_eq!(jlp.read(CFG_ON, REG_FLASH_LAST_ROW), Some(31));

        let no_flash = JlpConfig {
            mode: JlpMode::Enabled,
            flash_sectors: 0,
        };
        assert_eq!(jlp.read(no_flash, REG_FLASH_WRITE), None);
        assert_eq!(jlp.read(no_flash, REG_FLASH_READ), None);
        assert_eq!(jlp.read(no_flash, REG_FLASH_ERASE), None);
        assert_eq!(jlp.read(no_flash, REG_FLASH_FIRST_ROW), Some(0));
        assert_eq!(jlp.read(no_flash, REG_FLASH_LAST_ROW), Some(0));

        jlp.write(CFG_ON, REG_FLASH_RAM_ADDR, RAM_START + 10);
        jlp.write(CFG_ON, REG_FLASH_ROW, 13);
        assert_eq!(jlp.write(CFG_ON, REG_FLASH_WRITE, 0x0000), None);
        assert_eq!(
            jlp.write(CFG_ON, REG_FLASH_WRITE, MAGIC_FLASH_WRITE),
            Some(FlashOp::WriteRow {
                ram_word: 10,
                row: 13
            })
        );
        assert_eq!(
            jlp.write(CFG_ON, REG_FLASH_READ, MAGIC_FLASH_READ),
            Some(FlashOp::ReadRow {
                ram_word: 10,
                row: 13
            })
        );
        // Sector erase rounds row 13 down to sector base row 8.
        assert_eq!(
            jlp.write(CFG_ON, REG_FLASH_ERASE, MAGIC_FLASH_ERASE),
            Some(FlashOp::EraseSector {
                sector_first_row: 8
            })
        );

        // Out-of-range RAM start (past FLASH_RAM_MAX_START) is rejected.
        jlp.write(CFG_ON, REG_FLASH_RAM_ADDR, FLASH_RAM_MAX_START + 1);
        assert_eq!(jlp.write(CFG_ON, REG_FLASH_WRITE, MAGIC_FLASH_WRITE), None);
        assert_eq!(jlp.write(CFG_ON, REG_FLASH_READ, MAGIC_FLASH_READ), None);

        // Out-of-range row is rejected for write, read and erase.
        jlp.write(CFG_ON, REG_FLASH_RAM_ADDR, RAM_START);
        jlp.write(CFG_ON, REG_FLASH_ROW, 32);
        assert_eq!(jlp.write(CFG_ON, REG_FLASH_WRITE, MAGIC_FLASH_WRITE), None);
        assert_eq!(jlp.write(CFG_ON, REG_FLASH_ERASE, MAGIC_FLASH_ERASE), None);

        // Validation rejects zero RNG and illegal fixed-mode ram_enabled.
        assert_eq!(jlp.validate(CFG_ON), Ok(()));
        let mut bad_rng = jlp;
        bad_rng.rng = 0;
        assert_eq!(bad_rng.validate(CFG_ON), Err(StateError::InvalidScalar));
        let mut bad_mode = jlp;
        bad_mode.ram_enabled = false;
        assert_eq!(bad_mode.validate(CFG_ON), Err(StateError::InvalidScalar));
    }

    trait BytesToU16 {
        fn into_u16(self) -> u16;
    }

    impl BytesToU16 for [u8; 2] {
        fn into_u16(self) -> u16 {
            u16::from_be_bytes(self)
        }
    }
}
