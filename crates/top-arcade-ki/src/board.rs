// SPDX-License-Identifier: MPL-2.0
//! Integer clock grid and externally visible edges. The cut is exclusive.
//! CPU, DSP and dot zero coincide at tick zero. Audio closes the preceding
//! interval before a tied change (crate note 5).

use crate::{Disk, FRAME_TICKS, Inputs, VBLANK, bus::Bus, ide::Ide, sound::PERIOD, video::DOT};
use alloc::{boxed::Box, sync::Arc};
use top_adsp21xx::Cycle;
use top_r4600::{Cpu, Reset};

pub const MASTER_HZ: u64 = 300_000_000;
const CPU: u64 = 3;
const DSP: u64 = MASTER_HZ / top_dcs::CLOCK_HZ as u64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Profile {
    Ki,
    Ki2,
    Ki2Kit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// A complete picture is available, at the rising edge of blank.
    VBlank,
    /// External interrupt levels sampled by the CPU, `IP2` in bit zero.
    Interrupts(u8),
    Native(i16),
    Stereo(u64, [i16; 2]),
    DspFault(Cycle),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoardError {
    BootLength,
    SoundLength,
    Overlay(top_overlay::Error),
}

pub struct Board {
    pub(crate) cpu: Box<Cpu>,
    pub(crate) bus: Bus,
    pub(crate) sampled: u8,
}

impl Board {
    /// Supply the complete 512 KiB `U98` and assembled DCS word space.
    /// Short synthetic sound regions have erased trailing bytes. Production
    /// regions have eight low-byte sockets at 2 MiB intervals, holes high.
    ///
    /// # Errors
    /// Rejects invalid ROM lengths or an overlay that cannot be allocated.
    pub fn new(
        profile: Profile,
        boot: Arc<[u8]>,
        audio: Arc<[u8]>,
        disk: Disk,
    ) -> Result<Self, BoardError> {
        if boot.len() != 0x8_0000 {
            return Err(BoardError::BootLength);
        }
        if audio.is_empty() || audio.len() > 0x100_0000 || audio.len() & 0x01 != 0 {
            return Err(BoardError::SoundLength);
        }
        let ide = Ide::new(disk, profile == Profile::Ki2Kit).map_err(BoardError::Overlay)?;
        Ok(Self {
            cpu: Box::default(),
            bus: Bus::new(profile, boot, audio, ide),
            sampled: 0,
        })
    }

    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.bus.tick
    }

    #[must_use]
    pub fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    #[must_use]
    pub fn frame_rgba(&self) -> &[u8] {
        &self.bus.video.frame
    }

    #[must_use]
    pub const fn inputs(&self) -> Inputs {
        self.bus.inputs
    }

    pub fn set_inputs(&mut self, inputs: Inputs) {
        self.bus.inputs = inputs;
    }

    #[must_use]
    pub const fn coin_output(&self) -> u32 {
        self.bus.coin
    }

    #[must_use]
    pub fn sound_status(&self) -> u16 {
        self.bus.sound.dcs.status()
    }

    /// Diagnostic access only. `U96` has no reply read port.
    pub fn take_reply(&mut self) -> Option<u16> {
        self.bus.sound.dcs.take_reply()
    }

    #[must_use]
    pub fn overlay(&self) -> &[u8] {
        self.bus.ide.overlay.body()
    }

    /// Attach the retained sector differences for this cabinet. The caller
    /// binds the body to the base disk identity before attachment.
    ///
    /// # Errors
    /// Rejects late attachment or malformed sector differences.
    pub fn mount_overlay(&mut self, body: &[u8]) -> Result<(), top_overlay::Error> {
        if self.tick() != 0 {
            return Err(top_overlay::Error::InvalidBody);
        }
        self.bus.ide.overlay.load(body)
    }

    /// Pulse the supervisor output (S3 or externally signalled watchdog).
    /// U-6302 leaves autonomous expiry disabled. Preserve RAM, kit latches,
    /// raster phase, cabinet pins and completed writes on this warm reset.
    pub fn reset(&mut self) {
        self.cpu.reset(Reset::ColdReset);
        self.bus.ide.reset();
        self.bus.video.page = 0;
        self.bus.coin = 0;
        self.bus.sound.data = 0;
        self.bus.sound.strobe = 0;
        self.bus.sound.reset(true, self.bus.tick);
        self.sampled = 0;
    }

    /// Process all edges strictly before `end`. Earlier cuts are a no-op.
    /// Event consumers have no influence on the chip clocks.
    pub fn run_until(&mut self, end: u64, mut emit: impl FnMut(u64, Event)) {
        let bus = &mut self.bus;
        let mut next = bus.tick.saturating_add((CPU - bus.tick % CPU) % CPU);
        while bus.tick < end {
            let audio = bus.sound.mixer.deadline(PERIOD);
            let tick = next.min(audio).min(end);
            bus.tick = tick;
            if tick == end {
                break;
            }
            if tick == audio {
                bus.sound.mixer.advance(tick);
                let (index, pair) = bus.sound.mixer.close(PERIOD);
                emit(tick, Event::Stereo(index, pair));
            }
            if tick != next {
                continue;
            }
            next = next.saturating_add(CPU);
            bus.ide.clock();
            let phase = tick % FRAME_TICKS;
            if phase % DOT == 0 {
                bus.video.start_dot(phase);
                if phase == VBLANK {
                    emit(tick, Event::VBlank);
                }
            }
            if tick % DSP == 0 {
                let (cycle, sample) = bus.sound.clock(tick);
                if matches!(cycle, Cycle::InvalidBoot | Cycle::Trap(..)) {
                    emit(tick, Event::DspFault(cycle));
                }
                if let Some(level) = sample {
                    emit(tick, Event::Native(level));
                }
            }
            let pins = bus.interrupts();
            if pins != self.sampled {
                self.sampled = pins;
                emit(tick, Event::Interrupts(pins));
            }
            self.cpu.clock(bus);
            if phase % DOT == 0 {
                bus.video.fetch(phase, &bus.sram);
            }
        }
        bus.sound.mixer.advance(bus.tick);
    }
}
