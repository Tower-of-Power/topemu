// SPDX-License-Identifier: MPL-2.0
//! Famicom DA-15 wiring for the HVC-007 and HVC-008 (S-NES-FAMIBASIC §1–5).

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU32;
use top_io::{
    cassette::{CassetteClock, CassetteKey, CassetteRate, CassetteState},
    nes_famibasic::FamilyBasicMatrix,
};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};
use top_time::NesTimebase;

pub const PATH: [u8; 4] = [7, 0, 0, 0];
pub const CHUNK: [u8; 4] = *b"NESK";
pub const VERSION: u16 = 1;
const TAPE_BYTES: usize = 1024 * 1024;
const TAPE_SAMPLES: u64 = 8 * 1024 * 1024;
const RECORDING_RATE: CassetteRate = CassetteRate::Hertz(NonZeroU32::new(44_100).unwrap());

/// The digital tape image independent of the emulated motor or file storage.
///
/// A new blank tape records at 44,100 Hz. The working cassette holds at most
/// 8,388,608 samples (about 190 seconds at that rate).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesTapeImage {
    rate: CassetteRate,
    samples: u64,
    bits: Box<[u8]>,
}

impl NesTapeImage {
    /// Import explicit timing, sample count and LSB-first comparator bits.
    /// Returns None for an oversized image or inconsistent packed length.
    #[must_use]
    pub fn from_packed(rate: CassetteRate, samples: u64, bits: &[u8]) -> Option<Self> {
        if samples > TAPE_SAMPLES || u64::try_from(bits.len()).ok()? != samples.div_ceil(8) {
            return None;
        }
        let mut bits = Box::<[u8]>::from(bits);
        if let Some(last) = bits.last_mut() {
            let padding = (8 - samples % 8) % 8;
            *last &= u8::MAX >> padding;
        }
        Some(Self {
            rate,
            samples,
            bits,
        })
    }

    /// Import mono 8- or 16-bit PCM using the existing WAV comparator threshold.
    /// Returns None for unsupported, invalid or oversized media.
    #[must_use]
    pub fn from_wav(bytes: &[u8]) -> Option<Self> {
        let tape = top_a2600::cart::tape::Tape::from_wav(bytes).ok()?;
        if tape.len() > TAPE_SAMPLES {
            return None;
        }
        let mut bits = vec![0; usize::try_from(tape.len().div_ceil(8)).ok()?];
        for (byte, packed) in bits.iter_mut().enumerate() {
            for bit in 0..8u8 {
                let sample = u64::try_from(byte).ok()? * 8 + u64::from(bit);
                *packed |= u8::from(tape.level(sample)) << bit;
            }
        }
        Some(Self {
            rate: CassetteRate::Hertz(NonZeroU32::new(tape.rate())?),
            samples: tape.len(),
            bits: bits.into_boxed_slice(),
        })
    }

    /// Import a headerless FBT stream at exactly 88 CPU cycles per bit.
    #[must_use]
    pub fn from_fbt(bytes: &[u8]) -> Option<Self> {
        let samples = u64::try_from(bytes.len()).ok()?.checked_mul(8)?;
        Self::from_packed(CassetteRate::CpuCycles88, samples, bytes)
    }

    /// Save a fixed-rate tape as unsigned mono 8-bit PCM WAV.
    /// Returns None for an empty tape, a CPU-cycle-based image or an
    /// unsupported WAV sample rate. The packed view retains every image's timing.
    #[must_use]
    pub fn to_wav(&self) -> Option<Vec<u8>> {
        let CassetteRate::Hertz(rate) = self.rate else {
            return None;
        };
        if self.samples == 0 || !(8_000..=192_000).contains(&rate.get()) {
            return None;
        }
        let samples = u32::try_from(self.samples).ok()?;
        let padding = samples % 2;
        let mut wav = Vec::with_capacity(usize::try_from(44 + samples + padding).ok()?);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + samples + padding).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&[1, 0, 1, 0]); // PCM, mono.
        wav.extend_from_slice(&rate.get().to_le_bytes());
        wav.extend_from_slice(&rate.get().to_le_bytes()); // One byte per sample.
        wav.extend_from_slice(&[1, 0, 8, 0]); // One-byte alignment, 8-bit depth.
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&samples.to_le_bytes());
        wav.extend(
            self.bits
                .iter()
                .flat_map(|byte| {
                    (0..8).map(move |bit| if byte & (1 << bit) != 0 { 255 } else { 0 })
                })
                .take(usize::try_from(samples).ok()?),
        );
        if padding != 0 {
            wav.push(0);
        }
        Some(wav)
    }

    /// Canonical timing, sample count and LSB-first comparator bits.
    #[must_use]
    pub fn packed(&self) -> (CassetteRate, u64, &[u8]) {
        (self.rate, self.samples, &self.bits)
    }
}

/// Scalars inside the optional NESK v1 chunk.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct FamilyBasicState {
    #[id(1)]
    matrix: FamilyBasicMatrix,
    #[id(2)]
    deck: CassetteState,
    #[id(3)]
    connection: u8,
}

impl FamilyBasicState {
    pub const ABSENT: Self = Self {
        matrix: FamilyBasicMatrix::cold(),
        deck: CassetteState::cold(RECORDING_RATE, 0),
        connection: 0,
    };
    const ATTACHED: u8 = 1;
    const UNPLUGGED: u8 = 2;

    pub const fn fitted(self) -> bool {
        self.connection != 0
    }

    /// Validate the stored connector and cassette state at the current cut.
    ///
    /// # Errors
    /// Returns an error if the connector or cassette state is invalid for this cut.
    pub fn validate(self, fitted: bool, timebase: NesTimebase, at: u64) -> Result<(), StateError> {
        if !fitted {
            return if self == Self::ABSENT {
                Ok(())
            } else {
                Err(StateError::InvalidScalar)
            };
        }
        if !self.fitted()
            || self.connection > Self::UNPLUGGED
            || !self.matrix.valid()
            || !self.deck.valid(clock(timebase), at, TAPE_SAMPLES)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

pub struct FamilyBasic {
    pub state: FamilyBasicState,
    pub tape: MemBlock,
    clock: CassetteClock,
}

impl FamilyBasic {
    pub fn new(timebase: NesTimebase, image: Option<&NesTapeImage>) -> Self {
        let mut tape = MemBlock::new(MemId { path: PATH, key: 1 }, MemClass::Volatile, TAPE_BYTES);
        let mut deck = CassetteState::cold(RECORDING_RATE, 0);
        if let Some(image) = image {
            let ok = tape.write(0, &image.bits);
            debug_assert!(ok);
            deck = CassetteState::cold(image.rate, image.samples);
        }
        Self {
            state: FamilyBasicState {
                matrix: FamilyBasicMatrix::cold(),
                deck,
                connection: FamilyBasicState::ATTACHED,
            },
            tape,
            clock: clock(timebase),
        }
    }

    // Disconnecting releases keyboard contacts and drives the deck input low.
    // The independently operated deck keeps its current transport mode.
    pub fn connect(&mut self, at: u64, pins: u8, attached: bool) {
        let connection = if attached {
            FamilyBasicState::ATTACHED
        } else {
            FamilyBasicState::UNPLUGGED
        };
        if self.state.connection != connection {
            self.state.connection = connection;
            self.state.matrix = FamilyBasicMatrix::cold();
            self.commit(at, 0, pins);
        }
    }

    pub fn key(&mut self, contact: u8, pressed: bool) {
        if self.state.connection == FamilyBasicState::ATTACHED {
            self.state.matrix.set_key(contact, pressed);
        }
    }

    pub fn commit(&mut self, at: u64, previous: u8, pins: u8) {
        let connected = self.state.connection == FamilyBasicState::ATTACHED;
        if connected {
            self.state.matrix.commit(previous, pins);
        }
        self.state
            .deck
            .output(&mut self.tape, self.clock, at, connected && pins & 1 != 0);
    }

    pub fn read(&self, port: usize, pins: u8, at: u64) -> u8 {
        if self.state.connection != FamilyBasicState::ATTACHED {
            return 0;
        }
        if port == 1 {
            self.state.matrix.read(pins)
        } else {
            u8::from(pins & 4 != 0 && self.state.deck.input(&self.tape, self.clock, at)) << 1
        }
    }

    pub fn transport(&mut self, at: u64, key: CassetteKey) {
        self.state
            .deck
            .transport(&mut self.tape, self.clock, at, key);
    }

    pub fn flush(&mut self, at: u64) {
        self.state.deck.flush(&mut self.tape, self.clock, at);
    }

    pub fn image(&self) -> Option<NesTapeImage> {
        let len = self.state.deck.len_samples();
        let size = usize::try_from(len.div_ceil(8)).ok()?;
        NesTapeImage::from_packed(self.state.deck.rate(), len, self.tape.bytes().get(..size)?)
    }
}

fn clock(timebase: NesTimebase) -> CassetteClock {
    let (num, den) = timebase.ticks_per_second_ratio();
    CassetteClock {
        ticks_per_second: (
            NonZeroU32::new(u32::try_from(num).expect("NES clock numerator fits u32"))
                .expect("positive NES clock"),
            u32::try_from(den).expect("NES clock denominator fits u32"),
        ),
        raw_sample_ticks: NonZeroU32::new(
            u32::try_from(88 * timebase.cpu_ticks()).expect("NES CPU period fits u32"),
        )
        .expect("positive NES CPU period"),
    }
}
