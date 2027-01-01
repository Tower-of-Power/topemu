// SPDX-License-Identifier: MPL-2.0
//! # Atari System 2
//!
//! **Used in:** *Paperboy* (1984), *720 Degrees* (1986), *Super Sprint*
//! (1986), *Championship Sprint* (1986), *APB* (1987).
//!
//! ## Overview
//! A DEC T-11 at 10 MHz runs the game and a 6502 at 1.789773 MHz runs the
//! sound, the coins and the EEPROM. A slapstic chooses what the T-11 sees in
//! its video window. The picture has 512 x 384 visible dots in 640 x 416 at
//! 16 MHz, which gives 60.096 fields per second. Sound comes from two
//! POKEYs, a YM2151 and, except on both Sprint games, a TMS5220C.
//!
//! This crate is the whole board without a cabinet: the caller gives it ROM
//! regions, the DIP switches, the EEPROM and the level of every input, and
//! takes palette words and stereo samples. Facts come from the
//! [hardware research](../../../docs/research/atari-system-2/README.md),
//! which has the confidence of each one. The chips are described in their
//! own crates.
//!
//! ## Time
//! One tick is 1 / 5,040,000,000 s. Every clock is a whole number of ticks:
//!
//! | Event | Ticks |
//! |---|---:|
//! | T-11 clock | 504 |
//! | Dot, line of 640, field of 416 lines | 315, 201,600, 83,865,600 |
//! | 6502 cycle; YM2151 clock and half a POKEY clock | 2,816; 1,408 |
//! | TMS5220C clock, bit 5 of `187C` clear or set | 8,064 or 6,048 |
//! | Periodic 6502 interrupt | 20,643,840 |
//! | Output sample, 48 kHz | 105,000 |
//! | ADC conversion | 516,096 |
//! | Watchdog | 528,482,304 |
//!
//! At one tick the beam goes first, then the sound side, then the T-11.
//!
//! ## Main map
//! ```text
//! 0000-0FFF RW work RAM        1000-11FF RW palette (mirror 0200)
//! 1400 R  ADC result           1400,1402 W ROM bank of window 1, 2
//! 1480 W  ADC channel, A3-A1   1580 W clear CP0   15A0 W 6502 reset
//! 15C0 W  clear CP2            15E0 W clear CP3   1600 W enables
//! 1680 W  sound command        1700 W X scroll    1780 W Y scroll
//! 1800 R  switches, W watchdog 1C00 R sound response
//! 2000-3FFF slapstic bank 0: alphanumerics 2000, objects 3800
//!                       1: nothing   2, 3: playfield halves
//! 4000, 6000 R banked ROM, 8 KiB each      8000-FFFF R program
//! ```
//!
//! ## Sound map
//! ```text
//! 0000-0FFF RW RAM             1000-11FF RW EEPROM (mirror 0600)
//! 1800 RW POKEY 1, left        1830 RW POKEY 2, right
//! 1810 R  LETA counters        1840 R  coins and handshakes
//! 1850 RW YM2151               1860 R  command
//! 1870 W  speech data          1872,1873 W speech /WS high, low
//! 1874 W  response             1876 W coin counters
//! 1878 W  clear IRQ            187A W mixer
//! 187C W  lamps, speech clock  187E W sound enable
//! 4000-FFFF R ROM
//! ```
//!
//! ## Behaviour and quirks
//! 1. The T-11 runs whole instructions. All its accesses count as made at
//!    the start of the instruction. The 6502 runs single bus cycles. The
//!    processor that is further behind always runs next. \[1] §9. Inferred.
//! 2. Every T-11 bus access reaches the slapstic after the board answers
//!    it, so an access that moves the window still sees the old one.
//!    \[1] §4.3. Inferred.
//! 3. The write of a ROM bank inverts data bits 11 and 10 and reorders the
//!    bank number, so a written 0 selects bank 12. \[1] §4.2. Single-source.
//! 4. An enable bit is the value that its interrupt latch takes at the
//!    event. Clearing it later leaves a pending request. \[1] §4.4.
//! 5. A change of the picture shows from the line after the current one. A
//!    vertical scroll value with bit 4 clear counts from the current line,
//!    and one with bit 4 set waits for the top. \[1] §6.3. Single-source.
//! 6. The object list is read again for each line, without a limit per
//!    line. \[1] §6.4. Inferred (U-6545).
//! 7. The DIP banks are on the pot inputs of the POKEYs. A closed switch
//!    grounds the pin and reads 1 in `ALLPOT`. \[2] 800–850. Single-source.
//! 8. With the sound section off, the YM2151 is in reset and its clock
//!    phase with it. Turning it on gives a fresh speech chip. \[1] §5.3.
//! 9. Each output sample is the mean level of the POKEYs and of the YM2151
//!    over the sample period and the speech level at its end. Inferred.
//! 10. Reset stops the 6502 until the program releases it, clears the
//!     enables and the interrupt latches, and returns the slapstic to its
//!     first bank. The beam, the sound clocks, memory and the scroll
//!     registers go on. Inferred.
//!
//! ## Known unknowns
//! * [U-6541](../../../docs/unknowns/U-6541-atarisy2-slapstic-wiring.md):
//!   slapstic wiring and reset.
//! * [U-6542](../../../docs/unknowns/U-6542-atarisy2-ready-slips.md): wait
//!   states on video memory. None here.
//! * [U-6543](../../../docs/unknowns/U-6543-atarisy2-sound-irq.md): source
//!   and phase of the 6502 interrupt.
//! * [U-6544](../../../docs/unknowns/U-6544-atarisy2-scroll-latch.md): when
//!   scroll and bank writes take effect.
//! * [U-6545](../../../docs/unknowns/U-6545-atarisy2-motion-objects.md):
//!   object line limit and list timing.
//! * [U-6546](../../../docs/unknowns/U-6546-atarisy2-palette-levels.md):
//!   palette levels.
//! * [U-6547](../../../docs/unknowns/U-6547-atarisy2-mixer.md): mixer levels.
//! * [U-6549](../../../docs/unknowns/U-6549-atarisy2-leta.md): LETA
//!   resolution.
//! * [U-6551](../../../docs/unknowns/U-6551-atarisy2-eeprom-write.md): EEPROM
//!   write time. Writes are immediate here.
//!
//! ## References
//! 1. `docs/research/atari-system-2/README.md` and its source keys.
//! 2. MAME 7b4d4c14e943847628522d5b9ea053600ac4faf1,
//!    `src/mame/atari/atarisy2.cpp`: maps 743–800, inputs 808–1118, clocks
//!    1179–1252. `atarisy2_v.cpp`: scroll 93–145, palette 158–179, layers
//!    215–265.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod bus;
mod debug;
mod sound;
mod state;
#[cfg(test)]
mod tests;
mod video;

pub use top_slapstic::Part;
use top_slapstic::Slapstic;
use top_state::Pod;
use top_t11::T11;

use debug::Unwatched;
pub use debug::{Access, EditError, Instruction, Processor, Space, Watch};

use bus::{Hardware, Main, Rom, WATCHDOG, word};
use sound::{HALF_CLOCK, INTERRUPT, Sound};
pub use state::{Config, Registers, Scalars};
use video::Video;
pub use video::color;

/// Ticks per second.
pub const MASTER_HZ: u64 = 5_040_000_000;
pub const LINE: u64 = 201_600;
pub const LINES: u64 = 416;
pub const FIELD: u64 = LINE * LINES;
/// Ticks between two output samples, at 48 kHz.
pub const SAMPLE: u64 = 105_000;
pub const WIDTH: usize = 512;
pub const HEIGHT: usize = 384;

const T11_CLOCK: u64 = 504;
const SOUND_CYCLE: u64 = 2 * HALF_CLOCK;
/// Start at 8000, 16-bit bus, normal microcycles.
const MODE: u16 = 0x36ff;

/// What differs between the boards of the five games.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Profile {
    pub slapstic: Part,
    /// Whether the speech chip is fitted.
    pub speech: bool,
}

/// Assembled ROM regions. The T-11 regions have the low byte first.
#[derive(Clone, Copy, Debug)]
pub struct Regions<'a> {
    /// 32 KiB at `8000`.
    pub program: &'a [u8],
    /// 64 banks of 8 KiB, with smaller chips repeated.
    pub banked: &'a [u8],
    /// 48 KiB at `4000`.
    pub sound: &'a [u8],
    /// Playfield cells, the two high planes first.
    pub tiles: &'a [u8],
    /// Motion objects as the chips hold them, which is inverted.
    pub sprites: &'a [u8],
    pub characters: &'a [u8],
}

/// The region that has a wrong size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegionError(pub &'static str);

impl Regions<'_> {
    const fn all(&self) -> [&[u8]; 6] {
        [
            self.program,
            self.banked,
            self.sound,
            self.tiles,
            self.sprites,
            self.characters,
        ]
    }

    fn check(&self) -> Result<(), RegionError> {
        const LIMITS: [(&str, usize, usize); 6] = [
            ("program", 0x8000, 0x8000),
            ("banked", 0x8_0000, 0x8_0000),
            ("sound", 0xc000, 0xc000),
            ("tiles", 0x2_0000, 0x8_0000),
            ("sprites", 0x4_0000, 0x10_0000),
            ("characters", 0x2000, 0x4000),
        ];
        for (region, (name, least, most)) in self.all().iter().zip(LIMITS) {
            let size = region.len();
            let one_size = least == most;
            if !(least..=most).contains(&size) || !(one_size || size.is_power_of_two()) {
                return Err(RegionError(name));
            }
        }
        Ok(())
    }
}

/// Everything that reaches the board from the cabinet.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Inputs {
    /// Pin levels at `1800`. The board supplies bits 5 and 4.
    #[id(1)]
    pub switches: u16,
    /// Pin levels of the coin contacts, in bits 7–5.
    #[id(2)]
    pub coins: u8,
    /// Voltages of ADC channels 0–3.
    #[id(3)]
    pub analog: [u8; 4],
    /// Counts of the four LETA counters.
    #[id(4)]
    pub counters: [u8; 4],
}

impl Inputs {
    /// Nothing pressed or connected.
    pub const RELEASED: Self = Self {
        switches: 0xffff,
        coins: 0xff,
        analog: [0xff; 4],
        counters: [0xff; 4],
    };
}

/// One Atari System 2 board.
pub struct Board {
    cpu: T11,
    hw: Hardware,
}

impl Board {
    /// Powers a board on at tick 0. A 1 in `dips` is a closed switch. The
    /// banks are 6/7A and 5/6A, with switch 8 in bit 0.
    ///
    /// # Errors
    /// Returns the first region with a wrong size.
    pub fn new(
        profile: Profile,
        regions: &Regions<'_>,
        dips: [u8; 2],
        eeprom: &[u8; 512],
    ) -> Result<Self, RegionError> {
        regions.check()?;
        let words = |region: &[u8]| (0..region.len() / 2).map(|i| word(region, i)).collect();
        Ok(Self {
            cpu: T11::new(MODE),
            hw: Hardware {
                config: Config::new(profile, regions, dips),
                rom: Rom {
                    program: words(regions.program),
                    banked: words(regions.banked),
                    sound: regions.sound.into(),
                },
                main: Main::new(),
                inputs: Inputs::RELEASED,
                work: Hardware::work_ram(),
                slapstic: Slapstic::new(profile.slapstic),
                video: Video::new(regions.tiles, regions.sprites, regions.characters),
                sound: Sound::new(dips, eeprom),
            },
        })
    }

    /// The reset switch.
    pub fn reset(&mut self) {
        self.restart(self.tick());
    }

    fn restart(&mut self, at: u64) {
        self.cpu.reset();
        let hw = &mut self.hw;
        hw.main.at = at;
        hw.main.watchdog = at + WATCHDOG;
        hw.main.enables = 0;
        hw.main.requests = 0;
        hw.slapstic = Slapstic::new(hw.config.slapstic);
        hw.reset_sound(at.saturating_sub(1), true);
    }

    /// Runs every event before `end`. Calls `sample` with the tick and the
    /// left and right levels of each output sample.
    pub fn run_until(&mut self, end: u64, sample: impl FnMut(u64, [i16; 2])) {
        self.run_watched(&mut Unwatched(end), sample);
    }

    /// Runs every event before the end of the watch and reports what both
    /// processors do. The watch can lower its end during the run. When that
    /// is before something that already ran, the board is good only for a
    /// replay from a saved state.
    pub fn run_watched<W: Watch>(&mut self, watch: &mut W, mut sample: impl FnMut(u64, [i16; 2])) {
        let start = self.hw.main.tick;
        if watch.end() <= start {
            return;
        }
        let speech = self.hw.config.speech;
        let after_power = start.max(1);
        let mut line_at = start.next_multiple_of(LINE);
        let mut interrupt_at = after_power.next_multiple_of(INTERRUPT);
        let mut sample_at = after_power.next_multiple_of(SAMPLE);
        let mut sound_at = start.next_multiple_of(SOUND_CYCLE);
        let mut origin = None;
        let end = loop {
            let event = line_at
                .min(interrupt_at)
                .min(sample_at)
                .min(self.hw.main.watchdog);
            sound_at = self.run_processors(sound_at, event, watch, &mut origin);
            let end = watch.end();
            if event >= end {
                break end;
            }
            if event == line_at {
                self.hw.begin_line(bus::line_at(event));
                line_at += LINE;
            }
            if self.hw.main.watchdog <= event {
                self.restart(event);
            }
            if event == interrupt_at {
                self.hw.sound.registers.irq = true;
                interrupt_at += INTERRUPT;
            }
            if event == sample_at {
                let sound = &mut self.hw.sound;
                sound.settle(event - 1, speech);
                sample(event, sound.sample(event - 1, speech));
                sample_at += SAMPLE;
            }
        };
        self.hw.sound.settle(end - 1, speech);
        self.hw.main.tick = end;
    }

    /// Runs what starts before the event and the end of the watch, in order.
    /// Returns the time of the next 6502 cycle. `origin` is the address of
    /// the 6502 instruction in progress, for the watch.
    fn run_processors<W: Watch>(
        &mut self,
        mut sound_at: u64,
        event: u64,
        watch: &mut W,
        origin: &mut Option<u16>,
    ) -> u64 {
        loop {
            let stop = event.min(watch.end());
            let at = self.hw.main.at;
            if sound_at <= at {
                if sound_at >= stop {
                    return sound_at;
                }
                if W::ACTIVE {
                    if !self.watch_sound_cycle(sound_at, watch, origin) {
                        return sound_at;
                    }
                } else {
                    self.hw.sound_cycle(sound_at);
                }
                sound_at += SOUND_CYCLE;
            } else {
                if at >= stop {
                    return sound_at;
                }
                self.cpu.set_request_lines(self.hw.main.requests);
                let clocks = if W::ACTIVE {
                    let Some(clocks) = self.watch_step(watch) else {
                        return sound_at;
                    };
                    clocks
                } else {
                    self.cpu.step(&mut self.hw)
                };
                self.hw.main.at = at + u64::from(clocks) * T11_CLOCK;
            }
        }
    }

    /// Every event before this tick has happened.
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.hw.main.tick
    }

    pub fn set_inputs(&mut self, inputs: Inputs) {
        self.hw.inputs = inputs;
    }

    #[must_use]
    pub const fn inputs(&self) -> Inputs {
        self.hw.inputs
    }

    /// The picture as palette words, low byte first. [`color`] converts one.
    /// It is complete from line 384 to the end of the field.
    #[must_use]
    pub fn picture(&self) -> &[u8] {
        self.hw.video.frame.bytes()
    }

    #[must_use]
    pub fn eeprom(&self) -> &[u8] {
        self.hw.sound.eeprom.bytes()
    }

    /// Coin counters in bits 1–0.
    #[must_use]
    pub const fn coin_counters(&self) -> u8 {
        self.hw.sound.registers.coin_counters
    }

    /// Cabinet lamps, in bits 3–2.
    #[must_use]
    pub const fn lamps(&self) -> u8 {
        self.hw.sound.registers.latch & 0x0c
    }
}
