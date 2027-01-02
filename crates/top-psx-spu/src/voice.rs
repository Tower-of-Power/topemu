// SPDX-License-Identifier: MPL-2.0
//! One voice: block decoder, pitch counter and interpolation (crate header,
//! notes 3 to 6).

use crate::envelope::{Envelope, Volume};
use crate::gauss::GAUSS;
use crate::{SoundMemory, Watch, saturate};
use top_state::pod_struct;

/// Halfword addresses of sound memory.
pub(crate) const ADDRESS: u32 = 0x3_ffff;
/// Samples the decoder holds at most.
const RING: u8 = 32;
/// The decoder rests while it has this many samples ready.
const ENOUGH: u8 = 11;

/// Flag bits of a block header.
const END: u8 = 1;
const REPEAT: u8 = 2;
const START: u8 = 4;

/// Registers of a voice, by halfword.
mod register {
    pub(super) const PITCH: usize = 2;
    pub(super) const START: usize = 3;
    pub(super) const ENVELOPE_FIRST: usize = 4;
    pub(super) const ENVELOPE_SECOND: usize = 5;
}

/// What a voice hands to the mixer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Output {
    /// After the envelope, before the two volumes.
    pub(crate) mono: i32,
    /// Left and right.
    pub(crate) sides: [i32; 2],
    /// The voice jumped to its repeat address.
    pub(crate) ended: bool,
}

/// The state of one voice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Voice {
    /// Decoded samples, a ring.
    samples: [i16; RING as usize],
    /// The oldest sample the interpolation uses.
    read: u8,
    /// Samples decoded and not yet passed.
    ready: u8,
    /// The last two decoded samples, the newest first.
    last: [i16; 2],
    /// The low byte of the header: shift and filter.
    header: u8,
    flags: u8,
    /// Next halfword the decoder reads.
    address: u32,
    /// The repeat address in 8 bytes, as software reads it.
    pub(crate) repeat: u16,
    /// Software wrote the repeat address, so headers do not change it.
    repeat_held: bool,
    /// Position between two samples, 12 bits.
    fraction: u16,
    /// Samples until the voice starts to move after a key on.
    delay: u8,
    pub(crate) envelope: Envelope,
    pub(crate) volume: [Volume; 2],
}

pod_struct!(Voice {
    1 => samples: [i16; 32], 2 => read: u8 => 0 .. 32, 3 => ready: u8 => 0 .. 33,
    4 => last: [i16; 2], 5 => header: u8, 6 => flags: u8, 7 => address: u32,
    8 => repeat: u16, 9 => repeat_held: bool, 10 => fraction: u16, 11 => delay: u8 => 0 .. 5,
    12 => envelope: Envelope, 13 => volume: [Volume; 2],
});

impl Voice {
    pub(crate) const RESET: Self = Self {
        samples: [0; RING as usize],
        read: 0,
        ready: 0,
        last: [0; 2],
        header: 0,
        flags: 0,
        address: 0,
        repeat: 0,
        repeat_held: false,
        fraction: 0,
        delay: 0,
        envelope: Envelope::RESET,
        volume: [Volume::RESET; 2],
    };

    pub(crate) const fn is_valid(&self) -> bool {
        self.read < RING
            && self.ready <= RING
            && self.address <= ADDRESS
            && self.fraction < 0x1000
            && self.delay <= 4
            && self.envelope.is_valid()
    }

    /// Byte offset of the next decoder read in sound memory.
    #[must_use]
    pub const fn current_address(&self) -> u32 {
        self.address * 2
    }

    /// Attack, decay, sustain and release are numbered 0 through 3.
    #[must_use]
    pub const fn envelope_phase(&self) -> u8 {
        self.envelope.phase()
    }

    /// Software writes the repeat address.
    pub(crate) const fn hold_repeat(&mut self, value: u16) {
        self.repeat = value;
        self.repeat_held = true;
    }

    /// Key on (note 3).
    pub(crate) fn start(&mut self, registers: &[u16]) {
        self.envelope.start();
        self.read = 0;
        self.ready = 0;
        self.last = [0; 2];
        self.flags = 0;
        self.fraction = 0;
        self.delay = 4;
        self.address = block(registers[register::START]);
        self.repeat_held = false;
    }

    /// Key off (note 3).
    pub(crate) const fn stop(&mut self) {
        if self.delay < 3 {
            self.envelope.release();
        }
    }

    /// Reads and decodes one halfword, if there is room (note 4). Returns
    /// whether the voice jumped to its repeat address.
    fn decode(&mut self, memory: &SoundMemory, watch: &mut Watch, noise: bool) -> bool {
        if self.ready >= ENOUGH {
            watch.voice(self.address.wrapping_sub(1) & ADDRESS);
            return false;
        }
        let mut ended = false;
        if self.address % 8 == 0 {
            if self.flags & END != 0 {
                ended = true;
                self.address = block(self.repeat);
                if self.flags & REPEAT == 0 && !noise {
                    self.envelope.cut();
                }
            }
            watch.voice(self.address);
            let [header, flags] = memory.get(self.address as usize).to_le_bytes();
            self.header = header;
            self.flags = flags;
            if flags & START != 0 && !self.repeat_held {
                self.repeat = (self.address >> 2) as u16;
            }
            self.address += 1;
        } else {
            watch.voice(self.address);
        }
        let data = memory.get(self.address as usize);
        self.address = (self.address + 1) & ADDRESS;
        for nibble in 0..4 {
            let sample = self.expand(data >> (nibble * 4));
            self.last = [sample, self.last[0]];
            self.samples[usize::from((self.read + self.ready) % RING)] = sample;
            self.ready += 1;
        }
        ended
    }

    /// Decodes the low four bits of `data` (note 5).
    fn expand(&self, data: u16) -> i16 {
        let top = (data << 12) as i16;
        let coded = match self.header & 0xf {
            shift @ 0..=12 => top >> shift,
            // U-4531.
            _ => top >> 9,
        };
        let (newest, older) = match self.header >> 4 {
            1 => (60, 0),
            2 => (115, -52),
            3 => (98, -55),
            4 => (122, -60),
            _ => (0, 0),
        };
        let predicted =
            ((i32::from(self.last[0]) * newest) >> 6) + ((i32::from(self.last[1]) * older) >> 6);
        saturate(i32::from(coded) + predicted)
    }

    /// The value between the four samples at the read position (note 6).
    fn interpolate(&self) -> i32 {
        // The fraction has 12 bits, so this takes nothing away.
        let at = usize::from(self.fraction >> 4) & 0xff;
        let weights = [0xff - at, 0x1ff - at, 0x100 + at, at];
        let sum: i32 = (0..RING)
            .zip(weights)
            .map(|(age, weight)| {
                let sample = self.samples[usize::from((self.read + age) % RING)];
                (i32::from(sample) * i32::from(GAUSS[weight])) >> 14
            })
            .sum();
        sum >> 1
    }

    /// Moves the read position (note 6).
    const fn advance(&mut self, pitch: u16, modulation: Option<i32>) {
        let mut step = pitch;
        if let Some(previous) = modulation {
            step = ((pitch as i16 as i32 * (previous + 0x8000)) >> 15) as u16;
        }
        if step > 0x3fff {
            step = 0x3fff;
        }
        let position = self.fraction + step;
        let passed = (position >> 12) as u8;
        self.fraction = position & 0xfff;
        self.ready = self.ready.saturating_sub(passed);
        self.read = (self.read + passed) % RING;
    }

    /// Produces one sample and advances the voice. `noise` replaces the
    /// decoded samples; `modulation` is the output of the voice before.
    pub(crate) fn step(
        &mut self,
        registers: &[u16],
        memory: &SoundMemory,
        watch: &mut Watch,
        noise: Option<i16>,
        modulation: Option<i32>,
    ) -> Output {
        if self.delay > 0 {
            self.repeat_held = false;
        }
        let ended = self.decode(memory, watch, noise.is_some());
        // A silent voice gives zero whatever its samples are. Only its state
        // moves on.
        let (mut mono, mut sides) = (0, [0; 2]);
        if self.envelope.level != 0 {
            let sample = noise.map_or_else(|| self.interpolate(), i32::from);
            mono = (sample * i32::from(self.envelope.level)) >> 15;
            sides = self.volume.map(|volume| volume.apply(mono));
        }
        for (volume, &control) in self.volume.iter_mut().zip(registers) {
            volume.step(control);
        }
        if self.delay > 0 {
            self.delay -= 1;
        } else {
            self.envelope.step(
                registers[register::ENVELOPE_FIRST],
                registers[register::ENVELOPE_SECOND],
            );
            self.advance(registers[register::PITCH], modulation);
        }
        Output { mono, sides, ended }
    }
}

/// The halfword address of the block at a register value.
const fn block(value: u16) -> u32 {
    ((value as u32) << 2) & ADDRESS & !7
}
