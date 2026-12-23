// SPDX-License-Identifier: MPL-2.0

#[path = "echo.rs"]
mod echo;
#[path = "voice.rs"]
mod voice;

use echo::Echo;
use top_state::{pod_enum, pod_struct};
pub use voice::{EnvelopeMode, VoiceView, decode_brr_block};
use voice::{
    Voice,
    VoiceStage::{S1, S2, S3, S3a, S3b, S4, S5, S6, S7, S8, S9},
};

const MVOLL: usize = 0x0c;
const MVOLR: usize = 0x1c;
const EVOLL: usize = 0x2c;
const EVOLR: usize = 0x3c;
const KON: usize = 0x4c;
const KOFF: usize = 0x5c;
const FLG: usize = 0x6c;
const ENDX: usize = 0x7c;
const EFB: usize = 0x0d;
const PMON: usize = 0x2d;
const NON: usize = 0x3d;
const EON: usize = 0x4d;
const DIR: usize = 0x5d;
const ESA: usize = 0x6d;
const EDL: usize = 0x7d;

const ECHO_WRITE_DISABLE: u8 = 0x20;
const MUTE: u8 = 0x40;
const SOFT_RESET: u8 = 0x80;

/// Native stereo output and mixer taps captured together at T27.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleStems {
    /// Each voice after panning, before bus saturation and master volume.
    /// The signed volume edge case (-32768 × -128) produces +32768.
    pub voices: [[i32; 2]; 8],
    /// Filtered stereo echo return before echo volume.
    pub echo: [i16; 2],
    /// Final stereo PCM after main and echo volume, saturation, and mute.
    pub output: [i16; 2],
}

/// The seed an optional sample decodes into.
impl Default for SampleStems {
    fn default() -> Self {
        Self::SILENT
    }
}

impl SampleStems {
    /// Silence on every tap.
    pub const SILENT: Self = Self {
        voices: [[0; 2]; 8],
        echo: [0; 2],
        output: [0; 2],
    };
}

/// Complete S-DSP continuation. Clone it at either ARAM slot and save the
/// shared ARAM separately, or clone the owning S-SMP when used with that core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dsp {
    registers: [u8; 128],
    flags: u8,
    step: u8,
    second: Option<Transfer>,
    voice: [Voice; 8],
    pipe: Pipeline,
    echo: Echo,
    counter: u16,
    noise: u16,
    every_other_sample: bool,
    new_key_on: u8,
    key_on: u8,
    key_off: u8,
    main: [i16; 2],
    left_output: i16,
    voice_stems: [[i32; 2]; 8],
    sample: Option<SampleStems>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pipeline {
    directory: u8,
    source_number: u8,
    sample_address: u16,
    next_brr_address: u16,
    pitch: i32,
    adsr1: u8,
    brr_header: u8,
    brr_data: u8,
    voice_output: i16,
    looped: u8,
    end_buffer: u8,
    out_buffer: u8,
    env_buffer: u8,
    pitch_modulation: u8,
    noise_enable: u8,
    echo_enable: u8,
}

impl Pipeline {
    /// Latches between voice steps at power-on. The references state no
    /// contents, so they start at zero like the register file (U-1556).
    const COLD: Self = Self {
        directory: 0,
        source_number: 0,
        sample_address: 0,
        next_brr_address: 0,
        pitch: 0,
        adsr1: 0,
        brr_header: 0,
        brr_data: 0,
        voice_output: 0,
        looped: 0,
        end_buffer: 0,
        out_buffer: 0,
        env_buffer: 0,
        pitch_modulation: 0,
        noise_enable: 0,
        echo_enable: 0,
    };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TransferKind {
    #[default]
    None,
    Directory,
    BrrData,
    EchoRead,
    EchoWrite,
}

pod_enum!(TransferKind: u8 { None = 0, Directory = 1, BrrData = 2, EchoRead = 3, EchoWrite = 4 });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Transfer {
    kind: TransferKind,
    address: u16,
    data: [u8; 2],
    index: u8,
    enabled: bool,
}

pod_struct!(Transfer {
    1 => kind: TransferKind, 2 => address: u16, 3 => data: [u8; 2],
    4 => index: u8, 5 => enabled: bool,
});
pod_struct!(SampleStems {
    1 => voices: [[i32; 2]; 8], 2 => echo: [i16; 2], 3 => output: [i16; 2],
});
pod_struct!(Pipeline {
    1 => directory: u8, 2 => source_number: u8, 3 => sample_address: u16,
    4 => next_brr_address: u16, 5 => pitch: i32, 6 => adsr1: u8, 7 => brr_header: u8,
    8 => brr_data: u8, 9 => voice_output: i16, 10 => looped: u8, 11 => end_buffer: u8,
    12 => out_buffer: u8, 13 => env_buffer: u8, 14 => pitch_modulation: u8,
    15 => noise_enable: u8, 16 => echo_enable: u8,
});
pod_struct!(Dsp {
    1 => registers: [u8; 128], 2 => flags: u8, 3 => step: u8, 4 => second: Option<Transfer>,
    5 => voice: [Voice; 8], 6 => pipe: Pipeline, 7 => echo: Echo, 8 => counter: u16,
    9 => noise: u16, 10 => every_other_sample: bool, 11 => new_key_on: u8, 12 => key_on: u8,
    13 => key_off: u8, 14 => main: [i16; 2], 15 => left_output: i16,
    16 => voice_stems: [[i32; 2]; 8], 17 => sample: Option<SampleStems>,
});

/// Physical ARAM accessed by the DSP. A board can track writes in its
/// savestate memory block while standalone callers use slices or arrays.
pub trait Aram {
    fn read_byte(&self, address: u16) -> u8;
    fn write_byte(&mut self, address: u16, value: u8);
}

impl Aram for [u8] {
    fn read_byte(&self, address: u16) -> u8 {
        self.get(usize::from(address)).copied().unwrap_or(0)
    }

    fn write_byte(&mut self, address: u16, value: u8) {
        if let Some(byte) = self.get_mut(usize::from(address)) {
            *byte = value;
        }
    }
}

impl Aram for top_state::MemBlock {
    fn read_byte(&self, address: u16) -> u8 {
        self.bytes().read_byte(address)
    }

    fn write_byte(&mut self, address: u16, value: u8) {
        let _ = self.write(usize::from(address), &[value]);
    }
}

impl Default for Dsp {
    fn default() -> Self {
        Self::new()
    }
}

impl Dsp {
    /// Cold power-on using the deterministic zero-filled register profile
    /// (U-1556). The internal FLG latch starts at $E0.
    #[must_use]
    pub fn new() -> Self {
        Self {
            registers: [0; 128],
            flags: SOFT_RESET | MUTE | ECHO_WRITE_DISABLE,
            step: 0,
            second: None,
            voice: [Voice::default(); 8],
            pipe: Pipeline::COLD,
            echo: Echo::COLD,
            counter: 0,
            noise: 0x4000,
            every_other_sample: true,
            new_key_on: 0,
            key_on: 0,
            key_off: 0,
            main: [0; 2],
            left_output: 0,
            voice_stems: [[0; 2]; 8],
            sample: None,
        }
    }

    /// Reset the sequencer and internal latches, preserving external register
    /// RAM. A subsequent FLG write replaces the forced internal $E0 value.
    pub fn reset(&mut self) {
        *self = Self {
            registers: self.registers,
            ..Self::new()
        };
    }

    /// Read the register selected by the S-SMP's $F2 latch at the $F3 strobe.
    /// Masking the address to seven bits makes every read in bounds.
    ///
    /// # Panics
    ///
    /// This method is panic-free.
    #[must_use]
    pub fn read_register(&mut self, address: u8) -> u8 {
        self.peek_register(address)
    }

    /// Read a register without a guest bus effect.
    ///
    /// # Panics
    ///
    /// Never panics by construction; `address & 0x7f` is always in `0..128`.
    #[must_use]
    pub fn peek_register(&self, address: u8) -> u8 {
        self.registers[usize::from(address & 0x7f)]
    }

    /// Check bounds used by the sequencer when resuming from a saved cut.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.step < 32
            && self.counter < 30_720
            && self.noise <= 0x7fff
            && (0..=0x7fff).contains(&self.pipe.pitch)
            && self.echo.valid()
            && self.voice.iter().all(Voice::valid)
            && self.second.is_none_or(|transfer| match transfer.kind {
                TransferKind::None => true,
                TransferKind::Directory | TransferKind::BrrData => transfer.index < 8,
                TransferKind::EchoRead | TransferKind::EchoWrite => transfer.index < 2,
            })
    }

    /// Write the register selected by $F2 at the $F3 strobe. The upper half is
    /// a read-only mirror. Output-register writes also affect staging latches.
    ///
    /// # Panics
    ///
    /// This method is panic-free because writes are limited to $00–$7F.
    pub fn write_register(&mut self, address: u8, value: u8) {
        if address >= 0x80 {
            return;
        }
        let register = usize::from(address);
        self.registers[register] = value;
        match register {
            KON => self.new_key_on = value,
            FLG => self.flags = value,
            ENDX => {
                self.registers[ENDX] = 0;
                self.pipe.end_buffer = 0;
            }
            _ => match register & 0x0f {
                8 => self.pipe.env_buffer = value,
                9 => self.pipe.out_buffer = value,
                _ => {}
            },
        }
    }

    /// Direct view of the 128 physical register bytes.
    #[must_use]
    pub const fn registers(&self) -> &[u8; 128] {
        &self.registers
    }

    /// Whether the sample boundary has no audible voice or echo continuation.
    #[must_use]
    pub fn spc_quiescent(&self) -> bool {
        self.step == 0
            && self.second.is_none()
            && self.new_key_on == 0
            && self.key_on == 0
            && self.registers[KON] == 0
            && self.voices_at_rest()
            && self.flags & (ECHO_WRITE_DISABLE | SOFT_RESET) == ECHO_WRITE_DISABLE
            && self.registers[EVOLL] == 0
            && self.registers[EVOLR] == 0
            && self.registers[EON] == 0
            && self.registers[NON] == 0
    }

    /// Project selected dry voice taps at the current master volume.
    /// Echo feedback is shared and the filtered return has no per-voice stems.
    #[must_use]
    pub fn monitor_voices(&self, stems: SampleStems, audible: u8) -> [i16; 2] {
        if self.muted() {
            return [0; 2];
        }
        let mixed = (0u8..8)
            .zip(stems.voices)
            .fold([0; 2], |mix, (index, voice)| {
                if audible & (1 << index) == 0 {
                    mix
                } else {
                    [
                        clip16(i32::from(mix[0]) + voice[0]),
                        clip16(i32::from(mix[1]) + voice[1]),
                    ]
                }
            });
        [
            clip16(scale(mixed[0], self.registers[MVOLL])),
            clip16(scale(mixed[1], self.registers[MVOLR])),
        ]
    }

    /// The pending T0–T31 phase.
    #[must_use]
    pub const fn step(&self) -> u8 {
        self.step
    }

    /// Whether the second DSP ARAM slot of the current phase is pending.
    #[must_use]
    pub const fn at_second_slot(&self) -> bool {
        self.second.is_some()
    }

    /// Whether the internal `FLG.6` global DAC mute gate is asserted.
    #[must_use]
    pub const fn muted(&self) -> bool {
        self.flags & MUTE != 0
    }

    /// Consume the most recent unread sample, if T27 has emitted one.
    ///
    /// Each new sample replaces any unread sample. Drain after each tick when
    /// collecting a stream.
    #[must_use]
    pub fn take_sample(&mut self) -> Option<SampleStems> {
        self.sample.take()
    }

    /// Complete one sequencer step against the S-SMP's physical 64 KiB ARAM.
    /// In the S-SMP baseline both DSP slots precede the SMP bus effect.
    /// If resuming at the second slot, finish the partially completed step.
    ///
    /// # Panics
    ///
    /// This method is panic-free. On a shorter slice, missing bytes read as
    /// zero and writes to those bytes have no effect.
    pub fn tick(&mut self, aram: &mut [u8]) {
        if !self.at_second_slot() {
            self.tick_slot(aram);
        }
        self.tick_slot(aram);
    }

    /// Advance one of the two DSP slots within a step. Save this state and
    /// ARAM together to resume between the two bytes of a pending transfer.
    ///
    /// # Panics
    ///
    /// This method is panic-free for any ARAM slice.
    pub fn tick_slot(&mut self, aram: &mut [u8]) {
        self.tick_aram_slot(aram);
    }

    /// Advance one slot using the board's physical ARAM backing.
    pub fn tick_aram_slot(&mut self, aram: &mut (impl Aram + ?Sized)) {
        if let Some(transfer) = self.second.take() {
            self.finish_step(transfer, aram);
            self.step = (self.step + 1) & 31;
        } else {
            self.second = Some(self.start_step(aram));
        }
    }

    fn start_step(&mut self, aram: &mut (impl Aram + ?Sized)) -> Transfer {
        let mut transfer = Transfer::default();
        for &stage in voice::SCHEDULE[usize::from(self.step)] {
            match stage {
                S1(v) => self.source(v),
                S2(v) => transfer = self.begin_directory(v, aram),
                S3(v) => {
                    self.pitch_high(v);
                    transfer = self.begin_brr(v, aram);
                }
                S3a => self.pitch_high(0),
                S3b => transfer = self.begin_brr(0, aram),
                S4(v) => self.decode_and_mix_left(v, aram),
                S5(v) => self.mix_right_and_stage_end(v),
                S6 => self.pipe.out_buffer = self.pipe.voice_output.to_le_bytes()[1],
                S7(v) => {
                    self.registers[ENDX] = self.pipe.end_buffer;
                    self.pipe.env_buffer = self.voice[v].env_output;
                }
                S8(v) => self.registers[v * 16 + 9] = self.pipe.out_buffer,
                S9(v) => self.registers[v * 16 + 8] = self.pipe.env_buffer,
            }
        }

        match self.step {
            22 => {
                self.echo.begin_sample();
                transfer = self.echo.begin_read(0, aram);
            }
            23 => transfer = self.echo.begin_read(1, aram),
            24 => self.echo.accumulate_taps(&self.registers, 3..6),
            25 => self.echo.finish_filter(&self.registers),
            26 => {
                self.left_output = self.mix_output(0, MVOLL, EVOLL);
                self.echo.add_feedback(self.registers[EFB]);
            }
            27 => self.pipe.pitch_modulation = self.registers[PMON] & 0xfe,
            28 => {
                self.pipe.directory = self.registers[DIR];
                self.pipe.noise_enable = self.registers[NON];
                self.pipe.echo_enable = self.registers[EON];
                self.echo.latch_write_enable(self.flags);
            }
            29 => {
                self.every_other_sample = !self.every_other_sample;
                if self.every_other_sample {
                    self.new_key_on &= !self.key_on;
                }
                self.echo.advance(self.registers[EDL], self.registers[ESA]);
                transfer = self.echo.begin_write(0, aram);
            }
            30 => {
                self.clock_misc();
                self.render_voice(0);
                transfer = self.echo.begin_write(1, aram);
            }
            _ => {}
        }
        transfer
    }

    fn finish_step(&mut self, transfer: Transfer, aram: &mut (impl Aram + ?Sized)) {
        let index = usize::from(transfer.index);
        match transfer.kind {
            TransferKind::None => {}
            TransferKind::Directory => {
                self.pipe.next_brr_address =
                    u16::from_le_bytes([transfer.data[0], aram.read_byte(transfer.address)]);
                self.pipe.adsr1 = self.registers[index * 16 + 5];
                self.pipe.pitch = i32::from(self.registers[index * 16 + 2]);
            }
            TransferKind::BrrData => {
                self.pipe.brr_data = aram.read_byte(transfer.address);
                if index != 0 {
                    self.render_voice(index);
                }
            }
            TransferKind::EchoRead => {
                self.echo
                    .finish_read(index, [transfer.data[0], aram.read_byte(transfer.address)]);
                let taps = if index == 0 { 0..1 } else { 1..3 };
                self.echo.accumulate_taps(&self.registers, taps);
            }
            TransferKind::EchoWrite => {
                if transfer.enabled {
                    aram.write_byte(transfer.address.wrapping_add(1), transfer.data[1]);
                }
                self.echo.clear_send(index);
                if index == 0 {
                    self.echo.latch_write_enable(self.flags);
                }
            }
        }
        if self.step == 27 {
            self.emit_sample();
        }
    }

    fn clock_misc(&mut self) {
        if self.every_other_sample {
            self.key_on = self.new_key_on;
            self.key_off = self.registers[KOFF];
        }
        self.counter = if self.counter == 0 {
            0x77ff
        } else {
            self.counter - 1
        };
        if rate_fires(self.counter, self.flags & 31) {
            let feedback = ((self.noise & 1) ^ ((self.noise >> 1) & 1)) << 14;
            self.noise = (self.noise >> 1) | feedback;
        }
    }

    fn mix_output(&self, channel: usize, mvol: usize, evol: usize) -> i16 {
        let main = scale(self.main[channel], self.registers[mvol]);
        let echo = scale(self.echo.filtered[channel], self.registers[evol]);
        clip16(main + echo)
    }

    fn emit_sample(&mut self) {
        let right = self.mix_output(1, MVOLR, EVOLR);
        let output = if self.flags & MUTE == 0 {
            [self.left_output, right]
        } else {
            [0; 2]
        };
        self.sample = Some(SampleStems {
            voices: self.voice_stems,
            echo: self.echo.filtered,
            output,
        });
        self.main = [0; 2];
        self.voice_stems = [[0; 2]; 8];
    }
}

fn clip16(value: i32) -> i16 {
    wrap16(value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)))
}

fn wrap16(value: i32) -> i16 {
    let [low, high, ..] = value.to_le_bytes();
    i16::from_le_bytes([low, high])
}

fn scale(sample: i16, volume: u8) -> i32 {
    (i32::from(sample) * i32::from(i8::from_ne_bytes([volume]))) >> 7
}

fn rate_fires(counter: u16, rate: u8) -> bool {
    const RATE: [u16; 32] = [
        1, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40,
        32, 24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1,
    ];
    const OFFSET: [u16; 32] = [
        0, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0,
        1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 0, 0,
    ];
    let index = usize::from(rate);
    rate != 0 && (counter + OFFSET[index]) % RATE[index] == 0
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
