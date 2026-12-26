// SPDX-License-Identifier: MPL-2.0
//! Intellivoice speech synthesis unit: bus registers, SPB640 FIFO and serial
//! speech bus wiring for the GI SP0256-012 (plan ticket H2, ADR-0050 §3).
//!
//! # Overview
//!
//! The Intellivoice sits on the cartridge pass-through bus and answers only
//! two addresses: `$0080` for the SP0256-012 speech processor (`ALD` write,
//! busy status read in bit 15) and `$0081` for the SPB640 64-decle FIFO
//! (10-bit word write or bit-10 reset, FIFO-full status read in bit 15) \[1]\[2].
//!
//! The SP0256-012 runs from its own 3.12 MHz crystal (312 clocks per output
//! sample = 10 kHz). Its serial speech bus addresses the internal 2 KiB
//! resident ROM at `$1000..=$17FF` (LSB-first) and the SPB640 FIFO at
//! `$1800..=$1FFF`. Writing command `0` to `$0080` enters the resident ROM
//! stub that jumps to `$1800` so cartridges can stream custom speech data
//! through the FIFO \[1]\[2]\[3].
//!
//! # Register map
//!
//! ```text
//! $0080  R  bit 15 = 1 while speech processor cannot accept a command (!LRQ)
//!        W  bits 7:0 = phrase address (ALD)
//! $0081  R  bit 15 = 1 while SPB640 FIFO is full (64 decles)
//!        W  bit 10 = 1 resets FIFO and speech processor;
//!           otherwise bits 9:0 push one decle into the FIFO
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Bus status bits** (consensus \[1]\[2]\[3]). Both ports return status in
//!    bit 15 and zero in bits 14:0. A CP1610 poll using `MVI` must test the
//!    loaded word before branching on its sign. The load leaves flags alone \[4].
//! 2. **FIFO alignment on branch** (single \[2]\[3], U-4306). A `JMP`/`LOAD`
//!    into `$1800..=$1FFF` discards any remaining bits of a partly consumed
//!    10-bit FIFO word. Returning from a ROM subroutine (`load_return`) back
//!    into the FIFO keeps the bit position so packed subroutine calls continue
//!    across 10-bit word boundaries.
//! 3. **Reset via `$0081` bit 10** (consensus \[1]\[3]). Writing with bit 10
//!    (`$0400`) set empties the FIFO, resets the SP0256 and clears the serial
//!    ROM counters.
//!
//! # Known unknowns
//!
//! - [U-4306](../../../docs/unknowns/U-4306-intv-sp0256-filter-and-fifo.md) —
//!   SP0256 filter arithmetic, output scaling and SPB640 edge cases.
//!
//! # References
//!
//! - \[1] Intellivision Wiki, pages "Intellivoice", "SPB640", "SP0256-012". <http://wiki.intellivision.us/>
//! - \[2] `TopEmu`, `crates/top-sp0256/src/lib.rs` and `docs/research/intv/hardware.md` §7.2.
//! - \[3] MAME, `src/devices/bus/intv/voice.cpp` and `src/devices/sound/sp0256.cpp` (read for observed register/FIFO behaviour; no code copied).
//! - \[4] CP1610 flag rules, `crates/top-cp1610/src/lib.rs:92-97` (official).

use top_sp0256::{CLOCKS_PER_SAMPLE, Fifo, FifoWrite, RomPosition, Sp0256, SpeechMemory};
use top_state::{Pod, StateError};

/// Intellivoice crystal frequency in hertz.
pub const VOICE_CRYSTAL_HZ: u32 = 3_120_000;
/// Output sample rate of the SP0256-012 (10,000 Hz).
pub const VOICE_SAMPLE_RATE: u32 = VOICE_CRYSTAL_HZ / CLOCKS_PER_SAMPLE;
/// Size in bytes of the SP0256-012 resident speech ROM (`$1000..=$17FF`).
pub const VOICE_ROM_LEN: usize = 0x800;

/// Bus address of the speech processor command/status port.
pub const VOICE_ALD_ADDRESS: u16 = 0x0080;
/// Bus address of the SPB640 FIFO data/status port.
pub const VOICE_FIFO_ADDRESS: u16 = 0x0081;

/// Base serial address of the internal 2 KiB speech ROM.
const ROM_BASE: u16 = 0x1000;
/// Serial address mask and tag selecting the SPB640 FIFO (`$1800..=$1FFF`).
const FIFO_MASK: u16 = 0xf800;
const FIFO_BASE: u16 = 0x1800;

/// Bit 15 status mask reported by `$0080` (busy) and `$0081` (FIFO full).
const STATUS_BUSY: u16 = 0x8000;

/// Board-side latches of the Intellivoice unit: the SPB640 FIFO and the
/// serial ROM address counters. The [`Sp0256`] core is kept beside it so the
/// chip's state is saved in the shared `S256` chunk.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct VoiceBoard {
    #[id(1)]
    fifo: Fifo,
    #[id(2)]
    position: RomPosition,
}

impl VoiceBoard {
    /// Power-on state: empty FIFO, zeroed serial counters.
    pub const COLD: Self = Self {
        fifo: Fifo::EMPTY,
        position: RomPosition::COLD,
    };

    /// The SPB640 64-decle FIFO.
    #[must_use]
    pub const fn fifo(&self) -> &Fifo {
        &self.fifo
    }

    /// The serial speech bus address counters.
    #[must_use]
    pub const fn position(&self) -> &RomPosition {
        &self.position
    }

    /// Whether the serial bus program counter currently points at the FIFO.
    #[must_use]
    pub const fn reading_fifo(&self) -> bool {
        self.position.address & FIFO_MASK == FIFO_BASE
    }

    /// Decodes a bus read at `address`. Returns `None` outside `$0080..=$0081`.
    #[must_use]
    pub const fn read(&self, speech: &Sp0256, address: u16) -> Option<u16> {
        match address {
            VOICE_ALD_ADDRESS => Some(if speech.ready() { 0 } else { STATUS_BUSY }),
            VOICE_FIFO_ADDRESS => Some(if self.fifo.full() { STATUS_BUSY } else { 0 }),
            _ => None,
        }
    }

    /// Decodes a bus write at `address`. Returns `true` when the unit handled
    /// the write (`$0080` or `$0081`).
    pub fn write(&mut self, speech: &mut Sp0256, address: u16, data: u16) -> bool {
        match address {
            VOICE_ALD_ADDRESS => {
                speech.command(data.to_le_bytes()[0]);
                true
            }
            VOICE_FIFO_ADDRESS => {
                if self.fifo.write(data) == FifoWrite::Reset {
                    speech.reset();
                    self.position = RomPosition::COLD;
                }
                true
            }
            _ => false,
        }
    }

    /// Advances the speech processor by one 10 kHz sample period and returns
    /// the converter output level.
    pub fn sample(&mut self, speech: &mut Sp0256, rom: &[u8]) -> i8 {
        speech.sample(&mut Stream {
            rom,
            fifo: &mut self.fifo,
            position: &mut self.position,
        })
    }

    /// Validates restored latches before accepting a savestate.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if the FIFO or bit position is
    /// out of bounds.
    pub fn validate(&self) -> Result<(), StateError> {
        self.fifo.validate()?;
        if self.position.bit < 8 {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

struct Stream<'a> {
    rom: &'a [u8],
    fifo: &'a mut Fifo,
    position: &'a mut RomPosition,
}

impl SpeechMemory for Stream<'_> {
    fn load(&mut self, address: u16) {
        self.position.load(address);
        if address & FIFO_MASK == FIFO_BASE {
            self.fifo.align();
        }
    }

    fn bit(&mut self) -> Option<bool> {
        if self.position.address & FIFO_MASK == FIFO_BASE {
            return self.fifo.bit();
        }
        let byte = self
            .position
            .address
            .checked_sub(ROM_BASE)
            .and_then(|offset| self.rom.get(usize::from(offset)))
            .copied()
            .unwrap_or(0);
        Some(self.position.take(byte))
    }

    fn save_return(&mut self) {
        self.position.save_return();
    }

    fn load_return(&mut self) {
        self.position.load_return();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_ports_report_ready_and_fifo_full_in_bit_15_and_reset_on_bit_10() {
        let mut board = VoiceBoard::COLD;
        let mut speech = Sp0256::COLD;
        assert_eq!(board.read(&speech, VOICE_ALD_ADDRESS), Some(0));
        assert_eq!(board.read(&speech, VOICE_FIFO_ADDRESS), Some(0));
        assert_eq!(board.read(&speech, 0x0082), None);

        // Loading a phrase marks $0080 busy until a sample consumes it.
        assert!(board.write(&mut speech, VOICE_ALD_ADDRESS, 0x0001));
        assert_eq!(board.read(&speech, VOICE_ALD_ADDRESS), Some(STATUS_BUSY));

        // Filling all 64 decles marks $0081 full.
        for word in 0..64u16 {
            assert!(board.write(&mut speech, VOICE_FIFO_ADDRESS, word));
        }
        assert_eq!(board.fifo().held(), 64);
        assert_eq!(board.read(&speech, VOICE_FIFO_ADDRESS), Some(STATUS_BUSY));

        // Bit 10 on $0081 resets both FIFO and SP0256.
        assert!(board.write(&mut speech, VOICE_FIFO_ADDRESS, 0x0400));
        assert_eq!(board.fifo().held(), 0);
        assert_eq!(board.read(&speech, VOICE_FIFO_ADDRESS), Some(0));
        assert_eq!(board.read(&speech, VOICE_ALD_ADDRESS), Some(0));
        assert!(speech.standby());
    }

    #[test]
    fn command_zero_stub_jumps_to_fifo_and_streams_speech_data() {
        // Minimal resident ROM: entry 0 ($1000) executes JMP $1800 (FIFO).
        // Op 14 (JMP) = 0xE, high nibble of $1800 is 8 -> reverse(8)>>4 = 1 -> 0xE1, low = 0x00.
        let mut rom = [0u8; VOICE_ROM_LEN];
        rom[0] = 0xe1;
        rom[1] = 0x00;

        let mut board = VoiceBoard::COLD;
        let mut speech = Sp0256::COLD;
        // Queue a silence(1) instruction (0xF1 = op 15, imm 1) and RTS (0x00) in two 10-bit decles.
        // Word 0 bits 7:0 = 0xF1, bits 9:8 = 00; word 1 bits 5:0 = 000000 -> RTS (0x00).
        board.write(&mut speech, VOICE_FIFO_ADDRESS, 0x00f1);
        board.write(&mut speech, VOICE_FIFO_ADDRESS, 0x0000);
        board.write(&mut speech, VOICE_ALD_ADDRESS, 0x0000);

        let _ = board.sample(&mut speech, &rom);
        assert!(board.reading_fifo());
        assert_eq!(board.read(&speech, VOICE_ALD_ADDRESS), Some(0));
        assert!(!speech.standby());

        // Silence lasts 64 samples; after 65 samples the RTS halts the chip.
        for _ in 0..65 {
            let _ = board.sample(&mut speech, &rom);
        }
        assert!(speech.standby());
    }

    #[test]
    fn subroutine_called_from_fifo_returns_to_fifo_without_losing_bits() {
        // Resident ROM:
        // $1000: JMP $1800 (0xE1, 0x00)
        // $1020: SILENCE 1 (0xF1), RTS (0x00)
        let mut rom = [0u8; VOICE_ROM_LEN];
        rom[0] = 0xe1;
        rom[1] = 0x00;
        rom[0x20] = 0xf1;
        rom[0x21] = 0x00;

        // Pack JSR $1020 (op 13 = 0xD, page 1, high nibble 0 -> 0xD0; low 0x20 reversed -> 0x04)
        // followed immediately by RTS (0x00) across three 10-bit FIFO words (24 bits total):
        // bit stream: [0xD0 (8), 0x04 (8), 0x00 (8)]
        // word 0 = bits 0..9   = 0x0D0 | ((0x04 & 0x03) << 8) = 0x0D0
        // word 1 = bits 10..19 = (0x04 >> 2) | ((0x00 & 0x0F) << 6) = 0x001
        // word 2 = bits 20..29 = 0x000
        let mut board = VoiceBoard::COLD;
        let mut speech = Sp0256::COLD;
        board.write(&mut speech, VOICE_FIFO_ADDRESS, 0x00d0);
        board.write(&mut speech, VOICE_FIFO_ADDRESS, 0x0001);
        board.write(&mut speech, VOICE_FIFO_ADDRESS, 0x0000);
        board.write(&mut speech, VOICE_ALD_ADDRESS, 0x0000);

        // First sample enters ROM $1000 -> JMP $1800 -> JSR $1020 -> SILENCE 1.
        let _ = board.sample(&mut speech, &rom);
        assert!(!board.reading_fifo());
        assert!(!speech.standby());

        // After 64 samples of silence, RTS returns to FIFO, reads top-level RTS, and halts.
        for _ in 0..65 {
            let _ = board.sample(&mut speech, &rom);
        }
        assert!(board.reading_fifo());
        assert!(speech.standby());
    }

    #[test]
    fn validation_rejects_corrupted_bit_position() {
        let mut board = VoiceBoard::COLD;
        assert_eq!(board.validate(), Ok(()));
        board.position.bit = 8;
        assert_eq!(board.validate(), Err(StateError::InvalidScalar));
    }
}
