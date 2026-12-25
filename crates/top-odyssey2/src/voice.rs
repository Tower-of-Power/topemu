// SPDX-License-Identifier: MPL-2.0
//! The Voice: the speech module between the console and a cartridge
//! (note 11 of the crate header).
//!
//! The machine owns the ROM contents, runs the processor once per sample and
//! mixes the result.
//!
//! Known gap: no front-end loader passes a cartridge's own speech ROM yet.
//! That needs two files for one cartridge in `top-content` and `top-runtime`
//! (ADR-0066, issue #4195).

use top_sp0256::{RomPosition, Sp0256, SpeechMemory};
use top_state::{Pod, StateError};

use crate::ports::p1;

/// Bytes of the ROM inside the speech processor.
pub const VOICE_INTERNAL_LEN: usize = 0x800;
/// Bytes of the module's serial speech ROM.
pub const VOICE_ROM_LEN: usize = 0x4000;
/// Bytes of the known cartridge serial speech ROM (issue #4195, U-4196).
pub const CARTRIDGE_SPEECH_LEN: usize = 0x4000;
/// Maximum bytes available to a cartridge speech ROM at `$8000..=0xffff`
/// (U-4196).
pub const CARTRIDGE_SPEECH_MAX_LEN: usize = 0x8000;
/// SHA-1 of the ROM inside the speech processor (`sp0256b-019.bin`, CRC-32
/// `4bb43724`, from reference \[4] `hash/videopac.xml`, `voice` set; not yet
/// confirmed from an owner dump).
pub const VOICE_INTERNAL_SHA1: &str = "49f5326ad45392dc96c89d1d4e089a20bd21e609";
/// SHA-1 of the module's serial speech ROM (`spr128-003.bin`, CRC-32
/// `509367b5`, from reference \[4] `hash/videopac.xml`, `voice` set; not yet
/// confirmed from an owner dump).
pub const VOICE_ROM_SHA1: &str = "0f31f46bc02e9272885779a6dd7102c78b18895b";

/// The crystal of the module in hertz (reference \[4], U-4196).
pub const VOICE_CRYSTAL_HZ: u32 = 3_120_000;

/// Data bit that lets the speech processor run. Low holds it in reset.
const RUN: u8 = 0x20;

const INTERNAL_BASE: u16 = 0x1000;
const MODULE_BASE: u16 = 0x4000;
const CARTRIDGE_BASE: u16 = 0x8000;

const _: () = assert!(CARTRIDGE_SPEECH_MAX_LEN == (u16::MAX - CARTRIDGE_BASE) as usize + 1);

/// The module's own latches: the reset flip-flop and the counters of the
/// serial speech ROMs.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct VoiceBoard {
    /// The last write held the speech processor in reset.
    #[id(1)]
    held: bool,
    #[id(2)]
    position: RomPosition,
}

impl VoiceBoard {
    pub const POWER_ON: Self = Self {
        held: false,
        position: RomPosition::COLD,
    };

    /// Whether the speech processor is held in reset.
    #[must_use]
    pub const fn held(&self) -> bool {
        self.held
    }

    /// Where the serial speech ROMs are in their stream.
    #[must_use]
    pub const fn position(&self) -> &RomPosition {
        &self.position
    }

    /// An external data write by the processor. The one that ends the reset
    /// starts no phrase.
    pub fn write(&mut self, speech: &mut Sp0256, port1: u8, address: u8, data: u8) {
        if port1 & (p1::RAM_N | p1::COPY) != 0 || address & 0x80 == 0 {
            return;
        }
        let hold = data & RUN == 0;
        if hold {
            speech.reset();
        } else if !self.held {
            // A phrase is lost while another waits.
            speech.command(address & 0x7f);
        }
        self.held = hold;
    }

    /// Runs the speech processor for one sample period.
    pub fn sample(&mut self, speech: &mut Sp0256, roms: VoiceRoms<'_>) -> i8 {
        speech.sample(&mut Stream {
            roms,
            position: &mut self.position,
        })
    }

    /// Checks a restored state.
    ///
    /// # Errors
    /// Rejects a bit counter past the end of a byte.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.position.bit < 8 {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// The level of T0: low while the speech processor can take a phrase.
#[must_use]
pub const fn t0(speech: &Sp0256) -> bool {
    !speech.ready()
}

/// The contents on the serial speech bus.
#[derive(Clone, Copy)]
pub struct VoiceRoms<'a> {
    /// Inside the speech processor.
    pub internal: &'a [u8],
    /// Inside the module.
    pub module: &'a [u8],
    /// In the cartridge; empty for most of them.
    pub cartridge: &'a [u8],
}

impl VoiceRoms<'_> {
    /// The byte at a serial address. Addresses without a ROM give zero.
    #[must_use]
    pub fn byte(&self, address: u16) -> u8 {
        let (rom, base) = match address {
            CARTRIDGE_BASE.. => (self.cartridge, CARTRIDGE_BASE),
            MODULE_BASE.. => (self.module, MODULE_BASE),
            INTERNAL_BASE.. => (self.internal, INTERNAL_BASE),
            _ => return 0,
        };
        rom.get(usize::from(address - base)).copied().unwrap_or(0)
    }
}

struct Stream<'a> {
    roms: VoiceRoms<'a>,
    position: &'a mut RomPosition,
}

impl SpeechMemory for Stream<'_> {
    fn load(&mut self, address: u16) {
        self.position.load(address);
    }

    fn bit(&mut self) -> Option<bool> {
        let byte = self.roms.byte(self.position.address);
        Some(self.position.take(byte))
    }

    fn save_return(&mut self) {
        self.position.save_return();
    }

    fn load_return(&mut self) {
        self.position.load_return();
    }
}
