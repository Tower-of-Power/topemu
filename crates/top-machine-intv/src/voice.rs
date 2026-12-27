// SPDX-License-Identifier: MPL-2.0
//! Intellivoice unit wiring on the board (lib.rs note 11): its resident ROM,
//! sample schedule on the board's tick grid and its part of saved state.

use alloc::boxed::Box;

use top_intv::{
    profile::{FirmwareRole, LaunchError, Model, VideoStandard, identities},
    voice::{VOICE_ROM_LEN, VOICE_SAMPLE_RATE, VoiceBoard},
};
use top_sp0256::Sp0256;
use top_state::{Pod, StateError, file::Schema};

use crate::FirmwareImage;

/// Instance path of the Intellivoice module latches (ADR-0050 §3).
pub(crate) const VOICE_PATH: [u8; 4] = [6, 0, 0, 0];
/// Instance path of the Intellivoice SP0256-012 chip (ADR-0050 §3).
pub(crate) const SPEECH_PATH: [u8; 4] = [6, 1, 0, 0];

pub(crate) const VOICE_SCHEMA: Schema<VoiceModuleScalars> = Schema {
    tag: *b"IVVO",
    version: 1,
    previous: None,
};
pub(crate) const SPEECH_SCHEMA: Schema<Sp0256> = Schema {
    tag: Sp0256::CHUNK,
    version: Sp0256::VERSION,
    previous: None,
};

/// Joins the launch identity only when the Intellivoice is attached, keeping
/// launches without it unchanged.
pub(crate) const VOICE_WIRING: &[u8] =
    b"Intellivoice; SP0256-012 at 3.12 MHz, 312 clocks per sample, SPB640 FIFO, output step 64, revision 2";

/// Output amplitude per SP0256 converter step (U-4306). The full swing
/// (`-128..=127`) is `-8192..=8128`, well within `LEVEL_LIMIT`.
const OUTPUT_STEP: i32 = 64;

const SAMPLE_RATE: u128 = VOICE_SAMPLE_RATE as u128;

// Guarantee that at most one 10 kHz speech sample falls inside a single
// CP1610 machine cycle (~89.49 cycles on NTSC, exactly 100 cycles on PAL).
const _: () = {
    assert!(
        VideoStandard::Ntsc.ticks_per_second() / VOICE_SAMPLE_RATE as u64
            > VideoStandard::Ntsc.ticks_per_cycle()
    );
    assert!(
        VideoStandard::Pal.ticks_per_second() / VOICE_SAMPLE_RATE as u64
            > VideoStandard::Pal.ticks_per_cycle()
    );
};

/// Picks the Intellivoice resident ROM out of `images` by its SHA-1.
///
/// # Errors
/// Returns [`LaunchError::MissingFirmware`] with [`FirmwareRole::SpeechRom`]
/// when no offered image matches.
pub fn speech_rom_from_images(images: &[FirmwareImage<'_>]) -> Result<Box<[u8]>, LaunchError> {
    identities(Model::MasterComponent, FirmwareRole::SpeechRom)
        .find_map(|known| {
            images
                .iter()
                .find(|image| image.sha1 == known.sha1 && image.bytes.len() == known.bytes)
                .map(|image| Box::<[u8]>::from(image.bytes))
        })
        .ok_or(LaunchError::MissingFirmware(FirmwareRole::SpeechRom))
}

/// Intellivoice module latches saved under `IVVO` v1.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct VoiceModuleScalars {
    #[id(1)]
    board: VoiceBoard,
    /// Converter level held since the last 10 kHz sample.
    #[id(2)]
    pub(crate) level: i8,
}

/// Module latches plus the SP0256 chip, saved as two separate instances
/// (`IVVO` and `S256`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct VoiceScalars {
    #[id(1)]
    pub(crate) module: VoiceModuleScalars,
    #[id(2)]
    pub(crate) speech: Sp0256,
}

impl Default for VoiceScalars {
    fn default() -> Self {
        Self::COLD
    }
}

impl VoiceScalars {
    pub(crate) const COLD: Self = Self {
        module: VoiceModuleScalars {
            board: VoiceBoard::COLD,
            level: 0,
        },
        speech: Sp0256::COLD,
    };

    pub(crate) fn validate(&self) -> Result<(), StateError> {
        self.module.board.validate()?;
        self.speech.validate()
    }

    pub(crate) const fn output_delta(&self) -> i32 {
        self.module.level as i32 * OUTPUT_STEP
    }
}

/// Attached Intellivoice unit in a running console.
pub struct Voice {
    rom: Box<[u8]>,
    ticks_per_second: u64,
    scalars: VoiceScalars,
    next_sample: u64,
}

impl Voice {
    /// Builds an Intellivoice unit at power-on with its 2 KiB resident ROM.
    ///
    /// # Errors
    /// Returns [`LaunchError::MissingFirmware`] with [`FirmwareRole::SpeechRom`]
    /// if the image length is not 2048 bytes.
    pub(crate) fn new(rom: Box<[u8]>, video: VideoStandard) -> Result<Self, LaunchError> {
        if rom.len() != VOICE_ROM_LEN {
            return Err(LaunchError::MissingFirmware(FirmwareRole::SpeechRom));
        }
        let ticks_per_second = video.ticks_per_second();
        Ok(Self {
            rom,
            ticks_per_second,
            scalars: VoiceScalars::COLD,
            next_sample: next_sample_after(0, ticks_per_second),
        })
    }

    /// The resident 2 KiB speech ROM.
    #[must_use]
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    /// The SPB640 FIFO and serial ROM address counters.
    #[must_use]
    pub const fn board(&self) -> &VoiceBoard {
        &self.scalars.module.board
    }

    /// The SP0256-012 speech processor.
    #[must_use]
    pub const fn speech(&self) -> &Sp0256 {
        &self.scalars.speech
    }

    /// Converter level held since the last sample.
    #[must_use]
    pub const fn level(&self) -> i8 {
        self.scalars.module.level
    }

    pub(crate) const fn scalars(&self) -> VoiceScalars {
        self.scalars
    }

    pub(crate) const fn output_delta(&self) -> i32 {
        self.scalars.output_delta()
    }

    pub(crate) fn restore(&mut self, scalars: VoiceScalars, tick: u64) {
        self.scalars = scalars;
        self.next_sample = next_sample_after(tick, self.ticks_per_second);
    }

    pub(crate) const fn read(&self, address: u16) -> Option<u16> {
        self.scalars
            .module
            .board
            .read(&self.scalars.speech, address)
    }

    pub(crate) fn write(&mut self, address: u16, data: u16) -> bool {
        self.scalars
            .module
            .board
            .write(&mut self.scalars.speech, address, data)
    }

    /// Advance one machine cycle. Return the end tick and level of the
    /// preceding hold if the speech clock crossed a sample boundary.
    pub(crate) fn advance_to(&mut self, tick: u64) -> Option<(u64, i32)> {
        if tick < self.next_sample {
            return None;
        }
        let previous = (self.next_sample, self.output_delta());
        let VoiceScalars { module, speech } = &mut self.scalars;
        module.level = module.board.sample(speech, &self.rom);
        self.next_sample = next_sample_after(tick, self.ticks_per_second);
        Some(previous)
    }
}

/// First 10 kHz sample tick strictly after `tick`.
///
/// Sample `n` (`n >= 1`) falls at `ceil(n * ticks_per_second / SAMPLE_RATE)`.
/// Since `tick` is an integer, `ceil(n * R / S) > tick` iff
/// `n > floor(tick * S / R)`, so the smallest such `n` is
/// `floor(tick * S / R) + 1`.
pub(crate) fn next_sample_after(tick: u64, ticks_per_second: u64) -> u64 {
    let rate = u128::from(ticks_per_second);
    let index = u128::from(tick) * SAMPLE_RATE / rate + 1;
    u64::try_from((index * rate).div_ceil(SAMPLE_RATE)).unwrap_or(u64::MAX)
}
