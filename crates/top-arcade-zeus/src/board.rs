// SPDX-License-Identifier: MPL-2.0
//! Published cuts are 60 MHz input clocks. Board outputs are edge events,
//! so suppressing presentation never changes execution.
use crate::{Bus, Dot, PicWiring, sound::PicPins};
use alloc::sync::Arc;
use top_adsp21xx::Cycle;
use top_pic16c5x::RomLoadError;
use top_state::{Pod, Xxh64, xxh64};
use top_tms320c3x::{Boundary, Pins, Tms320c3x};

const INPUT: u32 = 60_000_000;
const GRAPHICS: u32 = 66_666_700;
const AUDIO: u32 = 16_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub cpu: top_tms320c3x::Config,
    pub pic: PicWiring,
    pub io_enabled: bool,
    /// External timeout in input clocks, zero leaves the timer disconnected.
    pub watchdog_ticks: u64,
    /// Additional asserted INT pins, including boot source selection.
    pub int_pins: u8,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            cpu: top_tms320c3x::Config::default(),
            pic: PicWiring::Disconnected,
            io_enabled: true,
            watchdog_ticks: 0,
            int_pins: 0,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Tick {
    pub cpu: Option<Boundary>,
    pub dsp: Option<Cycle>,
    pub audio: Option<[i16; 2]>,
    pub dot: Option<Dot>,
    pub watchdog: bool,
}

#[derive(Clone, Copy, Default, Pod)]
pub(crate) struct Clocks {
    #[id(1)]
    ticks: u64,
    #[id(2)]
    video: u32,
    #[id(3)]
    audio: u32,
    #[id(4)]
    pic: u64,
    #[id(5)]
    hold: u32,
    #[id(6)]
    reset: bool,
}

impl Clocks {
    pub fn valid(&self) -> bool {
        self.video < INPUT
            && self.audio < INPUT
            && self.pic < u64::from(INPUT) * 4
            && self.hold <= 1
    }
}

pub struct Board {
    pub(crate) cpu: Tms320c3x,
    pub(crate) bus: Bus,
    pub(crate) phase: Clocks,
    pub(crate) identity: [u64; 4],
}

impl Board {
    /// Assemble immutable little-endian regions. Processor mode reads its
    /// vector from RAM word zero. A nonempty loader selects MCBL instead.
    /// No implicit ROM copy or vector scaling (U-6340).
    ///
    /// # Errors
    /// Rejects an image exceeding the PIC program capacity.
    pub fn new(
        config: Config,
        program: Arc<[u8]>,
        audio: Arc<[u8]>,
        loader: Arc<[u32]>,
        pic: &[u16],
    ) -> Result<Self, RomLoadError> {
        let mut firmware = Xxh64::new(0);
        for word in pic {
            word.put(&mut firmware);
        }
        let mut bootstrap = Xxh64::new(0);
        u64::try_from(loader.len())
            .unwrap_or_default()
            .put(&mut bootstrap);
        for word in &*loader {
            word.put(&mut bootstrap);
        }
        config.cpu.revision_2.put(&mut bootstrap);
        config.io_enabled.put(&mut bootstrap);
        config.watchdog_ticks.put(&mut bootstrap);
        config.int_pins.put(&mut bootstrap);
        if let PicWiring::Diagnostic { oscillator_hz } = config.pic {
            oscillator_hz.put(&mut bootstrap);
        }
        let identity = [
            xxh64(0, &program),
            xxh64(0, &audio),
            bootstrap.finish(),
            firmware.finish(),
        ];
        let mut bus = Bus::new(config, program, loader, audio);
        bus.pic.load_rom_words(pic)?;
        Ok(Self {
            cpu: Tms320c3x::power_on(config.cpu),
            bus,
            phase: Clocks::default(),
            identity,
        })
    }

    #[must_use]
    pub const fn cpu(&self) -> &Tms320c3x {
        &self.cpu
    }
    #[must_use]
    pub const fn bus(&self) -> &Bus {
        &self.bus
    }
    pub fn bus_mut(&mut self) -> &mut Bus {
        &mut self.bus
    }
    #[must_use]
    pub const fn ticks(&self) -> u64 {
        self.phase.ticks
    }

    /// Pulse external CPU reset on the next H1. The caller chooses when
    /// a physical watchdog would trip if no timeout is configured.
    pub fn watchdog_reset(&mut self) {
        self.bus.latches.elapsed = 0;
        self.bus.latches.watchdog = true;
        self.bus.latches.armed = false;
        self.phase.reset = true;
    }

    fn clock_pic(&mut self) {
        let PicWiring::Diagnostic { oscillator_hz } = self.bus.config.pic else {
            return;
        };
        self.phase.pic += u64::from(oscillator_hz);
        while self.phase.pic >= u64::from(INPUT) * 4 {
            self.phase.pic -= u64::from(INPUT) * 4;
            if self.phase.hold == 0 {
                let mut pins = PicPins {
                    request: self.bus.latches.io[12].to_le_bytes()[0] & 0x1f,
                };
                self.phase.hold = self.bus.pic.step(&mut pins) - 1;
            } else {
                self.phase.hold -= 1;
            }
        }
    }

    /// The three independent peripherals cannot observe one another.
    /// Complete their fractional edges before the next external CPU beat.
    pub fn clock(&mut self) -> Tick {
        let mut out = Tick::default();
        self.phase.ticks = self.phase.ticks.wrapping_add(1);
        let timeout = self.bus.config.watchdog_ticks;
        if timeout != 0 {
            self.bus.latches.elapsed += 1;
            if self.bus.latches.elapsed >= timeout {
                self.watchdog_reset();
                out.watchdog = true;
            }
        }
        let video = &mut self.bus.video;
        video.s.pulse = video.s.pulse.saturating_sub(1);
        self.phase.video += GRAPHICS;
        while self.phase.video >= INPUT {
            self.phase.video -= INPUT;
            if let Some(dot) = video.clock() {
                out.dot = Some(dot);
            }
        }
        self.phase.audio += AUDIO;
        if self.phase.audio >= INPUT {
            self.phase.audio -= INPUT;
            let (cycle, frame) = self.bus.sound.clock();
            out.dsp = Some(cycle);
            out.audio = frame;
        }
        self.clock_pic();
        if self.phase.ticks & 1 == 0 {
            let pins = Pins {
                reset: core::mem::take(&mut self.phase.reset),
                mcbl: !self.bus.loader.is_empty(),
                int: self.bus.video.interrupts() | (self.bus.config.int_pins & 0xf),
                ..Pins::default()
            };
            out.cpu = self.cpu.clock(&mut self.bus, pins);
        }
        out
    }
}
