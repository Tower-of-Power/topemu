// SPDX-License-Identifier: MPL-2.0
//! Twenty-four wavetable slots and the sample memory port.
//! See behaviour notes 5 to 11 in the crate header.

use top_state::{pod_enum, pod_struct};
use top_synth::envelope;
use top_synth::wave::{self, ADDRESS_MASK, Format, HEADER_BYTES};

use crate::WaveBus;

pub(crate) const SLOTS: usize = 24;
/// Envelope loss, in 3/32 dB steps, from which the chip outputs nothing.
const SILENCE: u16 = 0x280;
/// Loss in steps of 3/32 dB for 3, 12 and 18 dB.
const LOSS_3_DB: u16 = 0x20;
const LOSS_12_DB: u16 = 4 * LOSS_3_DB;
const LOSS_18_DB: u16 = 6 * LOSS_3_DB;
/// Steps of the modulation oscillator in one turn.
const TURN: u32 = 1 << 18;
/// Total level reached by register value 7F.
const LEVEL_OFF: u8 = 0xff;
/// First sample memory slot register and the first register above the slots.
const FIRST_SLOT: u8 = 0x08;
const AFTER_SLOTS: u8 = 0xf8;

/// Amplitude in 1/32 for pan and mixer codes, 3 dB apart, the last one silent.
pub(crate) const STEP_GAIN: [i32; 8] = [32, 24, 16, 12, 8, 6, 4, 0];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Stage {
    Off,
    Attack,
    Decay,
    Sustain,
    Release,
}

pod_enum!(Stage: u8 { Off = 0, Attack = 1, Decay = 2, Sustain = 3, Release = 4 });

/// Register groups of a slot, in address order from 08.
#[derive(Clone, Copy)]
enum Group {
    WaveLow,
    Pitch,
    Octave,
    Level,
    Key,
    Modulation,
    Attack,
    Sustain,
    Release,
    Tremolo,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Slot {
    pub(crate) registers: [u8; 10],
    pub(crate) header: wave::Header,
    /// Sample index in the upper half, fraction in the lower half.
    pub(crate) position: u32,
    pub(crate) envelope: u16,
    pub(crate) level: u8,
    pub(crate) stage: Stage,
    /// Oscillator phase at frame zero. The phase at any frame follows from it.
    pub(crate) oscillator: u32,
}

pod_struct!(Slot {
    1 => registers: [u8; 10],
    2 => header: [u8; 12],
    3 => position: u32,
    4 => envelope: u16 => 0..641,
    5 => level: u8,
    6 => stage: Stage,
    7 => oscillator: u32 => 0..262_144,
});

impl Slot {
    const RESET: Self = Self {
        registers: [0; 10],
        header: [0; 12],
        position: 0,
        envelope: SILENCE,
        level: 0,
        stage: Stage::Off,
        oscillator: 0,
    };

    fn register(&self, group: Group) -> u8 {
        self.registers[group as usize]
    }

    fn keyed(&self) -> bool {
        self.register(Group::Key) & 0x80 != 0
    }

    fn damped(&self) -> bool {
        self.register(Group::Key) & 0x40 != 0
    }

    fn oscillator_held(&self) -> bool {
        self.register(Group::Key) & 0x20 != 0
    }

    /// Octave plus eight.
    fn octave(&self) -> u8 {
        (self.register(Group::Octave) >> 4) ^ 8
    }

    /// Sustain level in envelope steps. The last code jumps to 93 dB.
    fn sustain_loss(&self) -> u16 {
        match self.register(Group::Sustain) >> 4 {
            15 => 31 * LOSS_3_DB,
            code => u16::from(code) * LOSS_3_DB,
        }
    }

    fn rate(&self, code: u8) -> u8 {
        match code & 15 {
            0 => 0,
            15 => 63,
            code => {
                let correction = self.register(Group::Release) >> 4;
                if correction == 15 {
                    return 4 * code;
                }
                let sum = (self.octave() + correction).saturating_sub(8).min(15);
                let top_bit = (self.register(Group::Octave) >> 2) & 1;
                (4 * code + 2 * sum + top_bit).min(63)
            }
        }
    }

    fn decay_rate(&self, code: u8) -> u8 {
        if self.damped() {
            if self.envelope < LOSS_12_DB { 48 } else { 63 }
        } else if self.register(Group::Octave) & 8 != 0 && self.envelope >= LOSS_18_DB {
            20
        } else {
            self.rate(code)
        }
    }

    fn after_attack(&self) -> Stage {
        if self.sustain_loss() == 0 {
            Stage::Sustain
        } else {
            Stage::Decay
        }
    }

    fn restart(&mut self) {
        self.position = 0;
        if self.rate(self.register(Group::Attack) >> 4) == 63 {
            self.envelope = 0;
            self.stage = self.after_attack();
        } else {
            self.envelope = SILENCE;
            self.stage = Stage::Attack;
        }
    }

    fn target_level(&self) -> u8 {
        match self.register(Group::Level) >> 1 {
            0x7f => LEVEL_OFF,
            level => level,
        }
    }

    /// Oscillator steps per frame.
    fn speed(&self) -> u32 {
        [1, 12, 19, 25, 31, 35, 37, 42][usize::from(self.register(Group::Modulation) >> 3 & 7)]
    }

    fn turned(&self, frame: u64) -> u32 {
        // Only the position within a turn matters, so the low 18 bits are enough.
        let frame = u32::try_from(frame % u64::from(TURN)).expect("18-bit remainder");
        (self.speed() * frame) % TURN
    }

    pub(crate) fn phase(&self, frame: u64) -> u32 {
        (self.oscillator + self.turned(frame)) % TURN
    }

    fn set_phase(&mut self, phase: u32, frame: u64) {
        self.oscillator = (phase + TURN - self.turned(frame)) % TURN;
    }

    /// Change one register with its immediate effects, before frame `frame`.
    fn write(&mut self, group: usize, data: u8, frame: u64) {
        let keyed = self.keyed();
        let held = self.oscillator_held();
        let phase = self.phase(frame);
        self.registers[group] = data;
        if group == Group::Level as usize {
            if data & 1 != 0 {
                self.level = self.target_level();
            }
        } else if group == Group::Modulation as usize {
            self.set_phase(phase, frame);
        } else if group == Group::Key as usize {
            if held || self.oscillator_held() {
                self.set_phase(0, frame);
            }
            if self.keyed() && !keyed {
                self.restart();
            } else if keyed && !self.keyed() && self.stage != Stage::Off {
                self.stage = Stage::Release;
            }
        }
    }

    /// Install a directory entry. A held key starts the new sample.
    fn load(&mut self, header: wave::Header, frame: u64) {
        self.header = header;
        for (group, &data) in (Group::Modulation as usize..).zip(&header[7..]) {
            self.write(group, data, frame);
        }
        self.position = 0;
        if self.keyed() {
            self.restart();
        }
    }

    /// Move `samples` (Q16) forward. Past the end, go back by the loop span once.
    fn moved(&self, samples: u32) -> u32 {
        let next = u64::from(self.position) + u64::from(samples);
        let length = u64::from(wave::length(&self.header)) << 16;
        let next = if next < length {
            next
        } else {
            next - length + (u64::from(wave::loop_start(&self.header)) << 16)
        };
        u32::try_from(next & 0xffff_ffff).expect("masked to 32 bits")
    }

    /// Samples per frame, Q16.
    pub(crate) fn step(&self, phase: u32) -> u32 {
        let octave = self.octave();
        if octave == 0 {
            return 0;
        }
        let high = u32::from(self.register(Group::Octave) & 7) << 7;
        let number = 1024 + high + u32::from(self.register(Group::Pitch) >> 1);
        let depth = [0, 2, 3, 4, 6, 12, 24, 48][usize::from(self.register(Group::Modulation) & 7)];
        let number = if depth == 0 || self.oscillator_held() {
            number
        } else {
            // Sixty-four steps: up, down, then the same below the centre.
            let step = phase >> 12;
            let height = if step & 16 == 0 {
                step & 15
            } else {
                15 - (step & 15)
            };
            let bend = height * depth / 12;
            if step & 32 == 0 {
                number + bend
            } else {
                number - bend
            }
        };
        (number << octave) >> 3
    }

    /// Tremolo loss in envelope steps.
    pub(crate) fn tremolo(&self, phase: u32) -> u16 {
        let depth = [0, 0x14, 0x20, 0x28, 0x30, 0x40, 0x50, 0x80_u32]
            [usize::from(self.register(Group::Tremolo) & 7)];
        if depth == 0 || self.oscillator_held() {
            return 0;
        }
        let step = phase >> 10;
        let height = if step < 128 { step } else { 255 - step };
        u16::try_from(height * depth / 128).expect("at most 127")
    }

    /// Interpolated 16-bit sample. `read` receives absolute byte addresses.
    fn fetch(&self, mut read: impl FnMut(u32) -> u8) -> i32 {
        let format = match self.header[0] >> 6 {
            0 => Format::Eight,
            1 => Format::Twelve,
            2 => Format::Sixteen,
            _ => return 0,
        };
        let start = wave::start_address(&self.header);
        let mut at = |position: u32| {
            i32::from(wave::sample(format, position >> 16, |offset| {
                read((start + offset) & ADDRESS_MASK)
            }))
        };
        let current = at(self.position);
        let fraction = i32::try_from(self.position & 0xffff).expect("16-bit fraction");
        if fraction == 0 {
            return current;
        }
        let next = at(self.moved(1 << 16));
        (current * (0x1_0000 - fraction) + next * fraction) >> 16
    }

    /// Stereo output and the selected pin pair, then move to the next frame.
    /// A slot at silence skips the sample fetch, which nothing can observe.
    fn mix(&mut self, frame: u64, read: impl FnMut(u32) -> u8) -> (usize, [i32; 2]) {
        let phase = self.phase(frame);
        let loss = self.envelope + self.tremolo(phase);
        let level_loss = u16::from(self.level) * 4;
        let sample = if loss >= SILENCE || level_loss >= SILENCE {
            0
        } else {
            attenuate(attenuate(self.fetch(read), loss), level_loss)
        };
        self.position = self.moved(self.step(phase));

        let key = self.register(Group::Key);
        let [left, right] = match key & 15 {
            pan @ 0..=7 => [pan, 0],
            8 => [7, 7],
            pan => [0, 16 - pan],
        };
        let gain = |code: u8| (sample * STEP_GAIN[usize::from(code)]) >> 5;
        (usize::from(key >> 4 & 1), [gain(left), gain(right)])
    }

    /// One envelope step. `count` is the number of frames completed.
    fn clock_envelope(&mut self, count: u16) {
        let rate = match self.stage {
            Stage::Off => return,
            Stage::Attack => match self.rate(self.register(Group::Attack) >> 4) {
                // The instant rate only acts on a key edge.
                63 => return,
                rate => rate,
            },
            Stage::Decay => self.decay_rate(self.register(Group::Attack)),
            Stage::Sustain => self.decay_rate(self.register(Group::Sustain)),
            Stage::Release => self.decay_rate(self.register(Group::Release)),
        };
        if rate < 4 {
            return;
        }
        let shift = 12_u8.saturating_sub(rate >> 2);
        if count & ((1 << shift) - 1) != 0 {
            return;
        }
        let index = u8::try_from((count >> shift) & 7).expect("three bits");
        let increment = match rate >> 2 {
            1..=12 => u16::from(envelope::moves(rate, index)),
            13 => 1 + u16::from(envelope::doubles(rate, index)),
            14 => 2 + 2 * u16::from(envelope::doubles(rate, index)),
            _ if self.stage == Stage::Attack => 8,
            _ => 4,
        };
        if self.stage == Stage::Attack {
            // Close a fixed share of the remaining gap, rounding away from it.
            let gain = ((self.envelope + 1) * increment).div_ceil(16);
            self.envelope = self.envelope.saturating_sub(gain);
            if self.envelope == 0 {
                self.stage = self.after_attack();
            }
            return;
        }
        self.envelope = (self.envelope + increment).min(SILENCE);
        if self.envelope == SILENCE {
            self.stage = Stage::Off;
        } else if self.stage == Stage::Decay && self.envelope >= self.sustain_loss() {
            self.stage = Stage::Sustain;
        }
    }

    /// One step of the total level toward its target, if that target lies in the
    /// given direction.
    fn ramp(&mut self, quieter: bool) {
        let target = self.target_level();
        if quieter && self.level < target {
            self.level += 1;
        } else if !quieter && self.level > target {
            self.level -= 1;
        }
    }
}

/// Apply a loss in 3/32 dB steps: halve every 64 steps, linear in between.
fn attenuate(sample: i32, loss: u16) -> i32 {
    let gain = (i32::from(128 - (loss & 63)) << 8) >> (loss >> 6);
    (sample * gain) >> 15
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Wave {
    pub(crate) slots: [Slot; SLOTS],
    /// Registers 00 to 07, then F8 to FF.
    pub(crate) globals: [u8; 16],
    /// Address of the memory port, and of every fetch while it is open.
    pub(crate) address: u32,
}

pod_struct!(Wave {
    1 => slots: [Slot; 24],
    2 => globals: [u8; 16],
    3 => address: u32 => 0..4_194_304,
});

impl Wave {
    pub(crate) const RESET: Self = Self {
        slots: [Slot::RESET; SLOTS],
        globals: [
            0xff, 0xff, 0, 0, 0, 0, 0xff, 0xff, 0x1b, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        ],
        address: 0,
    };

    pub(crate) fn valid(&self) -> bool {
        self.address <= ADDRESS_MASK
            && self
                .slots
                .iter()
                .all(|s| s.envelope <= SILENCE && s.oscillator < TURN)
    }

    fn memory_open(&self) -> bool {
        self.globals[2] & 1 != 0
    }

    /// Mixer codes of the primary pair: FM then wave, left and right.
    pub(crate) fn mixer(&self) -> [[u8; 2]; 2] {
        [self.globals[8], self.globals[9]].map(|code| [code & 7, code >> 3 & 7])
    }

    /// Read back a register without side effects.
    pub(crate) fn peek(&self, register: u8) -> u8 {
        match register {
            2 => (self.globals[2] & 0x1f) | 0x20,
            6 => 0xff,
            0..FIRST_SLOT => self.globals[usize::from(register)],
            AFTER_SLOTS.. => self.globals[usize::from(register - 0xf0)],
            _ => {
                let index = usize::from(register - FIRST_SLOT);
                self.slots[index % SLOTS].registers[index / SLOTS]
            }
        }
    }

    pub(crate) fn read(&mut self, register: u8, bus: &mut impl WaveBus) -> u8 {
        if register == 6 && self.memory_open() {
            let data = bus.read(self.address);
            self.address = (self.address + 1) & ADDRESS_MASK;
            data
        } else {
            self.peek(register)
        }
    }

    pub(crate) fn write(&mut self, register: u8, data: u8, frame: u64, bus: &mut impl WaveBus) {
        match register {
            3 => self.globals[3] = data & 0x3f,
            5 => {
                self.globals[5] = data;
                self.address = u32::from_be_bytes([0, self.globals[3], self.globals[4], data]);
            }
            6 => {
                if self.memory_open() {
                    bus.write(self.address, data);
                    self.address = (self.address + 1) & ADDRESS_MASK;
                }
            }
            0..FIRST_SLOT => self.globals[usize::from(register)] = data,
            AFTER_SLOTS.. => self.globals[usize::from(register - 0xf0)] = data,
            _ => {
                let index = usize::from(register - FIRST_SLOT);
                let (slot, group) = (index % SLOTS, index / SLOTS);
                self.slots[slot].write(group, data, frame);
                if group == Group::WaveLow as usize {
                    let header = self.fetch_header(slot, bus);
                    self.slots[slot].load(header, frame);
                }
            }
        }
    }

    fn fetch_header(&self, slot: usize, bus: &mut impl WaveBus) -> wave::Header {
        let slot = &self.slots[slot];
        let number = u16::from_be_bytes([
            slot.register(Group::Pitch) & 1,
            slot.register(Group::WaveLow),
        ]);
        let bank = u32::from(self.globals[2] >> 2 & 7);
        let base = if number >= 384 && bank != 0 {
            (bank << 19) + u32::from(number - 384) * HEADER_BYTES
        } else {
            u32::from(number) * HEADER_BYTES
        };
        let mut header = [0; 12];
        for (offset, byte) in (0..HEADER_BYTES).zip(&mut header) {
            *byte = bus.read(if self.memory_open() {
                self.address
            } else {
                base + offset
            });
        }
        header
    }

    /// Produce frame number `frame`, counting from zero: the primary pair, then
    /// the secondary one.
    pub(crate) fn frame(&mut self, frame: u64, bus: &mut impl WaveBus) -> [[i32; 2]; 2] {
        let port = self.memory_open().then_some(self.address);
        let count = frame + 1;
        let envelope_count = u16::try_from(count & 0x7fff).expect("15 bits");
        let mut sums = [[0; 2]; 2];
        for slot in &mut self.slots {
            if slot.stage == Stage::Off {
                continue;
            }
            let (pair, [left, right]) =
                slot.mix(frame, |address| bus.read(port.unwrap_or(address)));
            sums[pair][0] += left;
            sums[pair][1] += right;
            slot.clock_envelope(envelope_count);
        }
        if count % 9 == 0 {
            // One step in 27 frames toward quieter, two in 27 toward louder.
            for slot in &mut self.slots {
                slot.ramp(count % 27 == 0);
            }
        }
        sums
    }
}
