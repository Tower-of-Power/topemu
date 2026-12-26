// SPDX-License-Identifier: MPL-2.0
//! The Voice in the cartridge slot (note 9 of the crate header): its ROMs,
//! the time of its samples and its part of the state.

use alloc::boxed::Box;

use top_odyssey2::voice::{
    VOICE_CRYSTAL_HZ, VOICE_INTERNAL_LEN, VOICE_ROM_LEN, VoiceBoard, VoiceRoms, t0,
};
use top_sp0256::{CLOCKS_PER_SAMPLE, Sp0256};
use top_state::{Pod, StateError};
use top_time::Odyssey2Timebase;

use crate::Cartridge;

/// Output of one converter step of the speech processor (U-4196). The full
/// swing is 16,320, about that of the video chip.
const STEP: u16 = 64;
/// Converter level zero, so that the output is never negative.
const CENTRE: u8 = 0x80;

/// Samples per second of the speech processor.
const SAMPLE_RATE: u64 = (VOICE_CRYSTAL_HZ / CLOCKS_PER_SAMPLE) as u64;

/// Due tick of the next sample without a module.
pub(crate) const NEVER: u64 = u64::MAX;

/// The Voice, with the contents of its two ROMs.
#[derive(Clone, Eq, PartialEq)]
pub struct VoiceModule {
    /// The ROM inside the speech processor.
    pub internal: Box<[u8; VOICE_INTERNAL_LEN]>,
    /// The module's serial speech ROM.
    pub rom: Box<[u8; VOICE_ROM_LEN]>,
}

/// What is plugged into the console's slot when it is switched on: a
/// cartridge, The Voice, or The Voice with a cartridge in it.
#[derive(Clone, Default)]
pub struct CartridgePort {
    /// The module between the console and the cartridge.
    pub voice: Option<VoiceModule>,
    /// The cartridge, in the module if there is one.
    pub cartridge: Option<Cartridge>,
}

impl From<Option<Cartridge>> for CartridgePort {
    fn from(cartridge: Option<Cartridge>) -> Self {
        Self {
            voice: None,
            cartridge,
        }
    }
}

/// The module's own state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct ModuleScalars {
    #[id(1)]
    pub(crate) board: VoiceBoard,
    /// Converter level since the last sample.
    #[id(2)]
    pub(crate) level: i8,
}

/// State of the module and of its speech processor, saved as two instances.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct VoiceScalars {
    #[id(1)]
    pub(crate) module: ModuleScalars,
    #[id(2)]
    pub(crate) speech: Sp0256,
}

impl Default for VoiceScalars {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl VoiceScalars {
    const POWER_ON: Self = Self {
        module: ModuleScalars {
            board: VoiceBoard::POWER_ON,
            level: 0,
        },
        speech: Sp0256::COLD,
    };

    pub(crate) fn validate(&self) -> Result<(), StateError> {
        self.module.board.validate()?;
        // Reset clears the processor at the strobe. The last converter
        // level can still be audible until the next sample.
        if self.module.board.held() && self.speech != Sp0256::COLD {
            return Err(StateError::InvalidScalar);
        }
        self.speech.validate()
    }

    /// Output that the module adds to the chip's.
    pub(crate) fn output(&self) -> u16 {
        u16::from(self.module.level.to_le_bytes()[0] ^ CENTRE) * STEP
    }
}

/// The module in a running console.
pub(crate) struct Voice {
    roms: VoiceModule,
    pub(crate) scalars: VoiceScalars,
}

impl Voice {
    pub(crate) const fn new(roms: VoiceModule) -> Self {
        Self {
            roms,
            scalars: VoiceScalars::POWER_ON,
        }
    }

    pub(crate) const fn t0(&self) -> bool {
        t0(&self.scalars.speech)
    }

    pub(crate) fn write(&mut self, port1: u8, address: u8, data: u8) {
        let VoiceScalars { module, speech } = &mut self.scalars;
        module.board.write(speech, port1, address, data);
    }

    pub(crate) fn sample(&mut self, cartridge: &[u8]) {
        let VoiceScalars { module, speech } = &mut self.scalars;
        module.level = module.board.sample(
            speech,
            VoiceRoms {
                internal: &self.roms.internal[..],
                module: &self.roms.rom[..],
                cartridge,
            },
        );
    }
}

/// Tick of the first sample at or after `tick`. Sample n ends n sample
/// periods after power-on, on the next whole tick, and there is no sample 0.
pub(crate) fn sample_due(grid: Odyssey2Timebase, tick: u64) -> u64 {
    let (rate, parts) = grid.rate();
    let (rate, parts) = (u128::from(rate), u128::from(parts * SAMPLE_RATE));
    let index = u128::from(tick.saturating_sub(1)) * parts / rate + 1;
    u64::try_from((index * rate).div_ceil(parts)).unwrap_or(NEVER)
}
