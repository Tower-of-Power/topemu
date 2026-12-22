// SPDX-License-Identifier: MPL-2.0
//! Jerry's board attachment (ADR-0035). Host beats reach the DSP through
//! its 16-bit I/O latch. External DSP accesses use the DSP arbiter slot,
//! while the DSP reaches the audio registers and wave ROM on its own bus.
//! Serial pin changes are sampled before tied bus and DSP effects.

use top_audio::StereoBox;
use top_jerry::{Jerry as Peripherals, Sample, SerialInput};
use top_jrisc::{Continuation, Cpu, Kind, State, Variant, Width};
use top_state::{MemBlock, MemClass, MemId};

use super::{
    av::AudioCapture,
    board::read_image,
    bus::{Arbiter, Beat, RiscPort},
    debug::{Capture, DebugEvent, observe_risc},
    firmware::Image,
    machine::DSP,
};

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JJRY", [4, 0, 0, 0]);
pub(super) const DSP_CHUNK: ([u8; 4], [u8; 4]) = (*b"JRIS", [4, 1, 0, 0]);
pub(super) const AUDIO_CHUNK: ([u8; 4], [u8; 4]) = (*b"JAUD", [8, 0, 0, 0]);
pub(super) const DSP_RAM: MemId = MemId {
    path: DSP_CHUNK.1,
    key: 1,
};
const RAM_BASE: u32 = Variant::Dsp.sram_base();
const RAM_LEN: usize = Variant::Dsp.sram_size() as usize;
const RAM_END: u32 = RAM_BASE + Variant::Dsp.sram_size() - 1;
const WAVE_BASE: u32 = 0xf1_d000;
const CTRL: u32 = Variant::Dsp.control_base() + 0x14;

pub(super) struct Jerry {
    pub chip: Peripherals,
    pub dsp: alloc::boxed::Box<Cpu>,
    pub ram: MemBlock,
    pub audio: StereoBox,
    control: Option<(u16, u16)>,
    host_busy: bool,
}

impl Jerry {
    pub const MASTER: u8 = DSP;

    pub fn new() -> Self {
        Self {
            chip: Peripherals::default(),
            dsp: alloc::boxed::Box::new(Cpu::new(Variant::Dsp)),
            ram: MemBlock::new(DSP_RAM, MemClass::Volatile, RAM_LEN),
            audio: StereoBox::default(),
            control: None,
            host_busy: false,
        }
    }

    pub fn reset(&mut self, at: u64) {
        self.chip = Peripherals::default();
        *self.dsp = Cpu::new(Variant::Dsp);
        let written = self.ram.write(0, &[0; RAM_LEN]);
        debug_assert!(written);
        self.audio.advance(at);
        self.audio.hold([0; 2]);
        self.control = None;
        self.host_busy = false;
    }

    pub fn restore(&mut self, chip: Peripherals, dsp: &Continuation, audio: StereoBox) {
        let mut words = [0; RAM_LEN / 4];
        for (src, dst) in self.ram.bytes().chunks_exact(4).zip(&mut words) {
            *dst = u32::from_be_bytes([src[0], src[1], src[2], src[3]]);
        }
        self.chip = chip;
        *self.dsp =
            Cpu::from_state(&State::with_sram(*dsp, words)).expect("validated DSP continuation");
        self.audio = audio;
        self.host_busy = false;
        self.control = None;
    }

    pub fn deadline(&self, audio_period: u64) -> u64 {
        self.audio
            .deadline(audio_period)
            .min(self.chip.deadline().unwrap_or(u64::MAX))
    }

    pub fn close_audio(&mut self, at: u64, period: u64, sink: &mut AudioCapture) {
        if at == self.audio.deadline(period) {
            self.audio.advance(at);
            let (index, pair) = self.audio.close(period);
            sink.frame(index, pair);
        }
    }

    pub fn sample(
        &mut self,
        at: u64,
        system: u64,
        input: Option<SerialInput>,
        debug: &mut impl Capture,
    ) -> u8 {
        let Sample { sources, pair } = self.chip.sample(at, system, input);
        if let Some(pair) = pair {
            self.audio.advance(at);
            self.audio.hold(pair);
            if debug.audio_enabled() {
                debug.push(DebugEvent::I2sOutput(pair));
            }
        }
        sources
    }

    pub fn mmio(
        &mut self,
        beat: Beat,
        owner: u8,
        write: bool,
        at: u64,
        system: u64,
        source: Option<&mut Cpu>,
    ) -> Option<u64> {
        let addr = beat.addr;
        let (data, lanes) = beat.word();
        if matches!(addr, 0xf1_a100..=0xf1_a123 | RAM_BASE..=RAM_END) {
            if owner != DSP {
                self.host_busy = true;
            }
            let dsp = source
                .filter(|core| core.variant() == Variant::Dsp)
                .unwrap_or(&mut self.dsp);
            if write {
                if beat.len == 2 && lanes == u16::MAX {
                    dsp.host_write_word(addr, data);
                    if let Some(word) = dsp.read_local(addr) {
                        Self::mirror_word(&mut self.ram, addr, word);
                    }
                }
                return None;
            }
            return dsp
                .host_read_word(addr & !1)
                .map(|word| beat.select_word(word));
        }
        let offset = u16::from_be_bytes([addr.to_be_bytes()[2], addr.to_be_bytes()[3]]);
        if write {
            if offset & !1 == 0x20 {
                self.control = Some((data, lanes));
            } else {
                self.chip.write(offset, data, lanes, at, system);
            }
            None
        } else {
            self.chip
                .read(offset, at, system)
                .map(|word| beat.select_word(word))
        }
    }

    fn sync_word(&mut self, addr: u32) {
        if let Some(word) = self.dsp.read_local(addr) {
            Self::mirror_word(&mut self.ram, addr, word);
        }
    }

    pub fn mirror_word(ram: &mut MemBlock, addr: u32, word: u32) {
        if (RAM_BASE..=RAM_END).contains(&addr) {
            let index = ((addr - RAM_BASE) & !3) as usize;
            let written = ram.write(index, &word.to_be_bytes());
            debug_assert!(written);
        }
    }

    pub fn mark_host_busy(&mut self) {
        self.host_busy = true;
    }

    pub fn take_host_busy(&mut self) -> bool {
        core::mem::take(&mut self.host_busy)
    }

    pub fn local(
        chip: &mut Peripherals,
        wave: &Image,
        beat: Beat,
        write: bool,
        at: u64,
        system: u64,
    ) -> Option<u64> {
        if beat.addr >= WAVE_BASE {
            return (!write).then(|| read_image(Some(wave), beat, WAVE_BASE));
        }
        let [_, _, high, low] = beat.addr.to_be_bytes();
        let offset = u16::from_be_bytes([high, low]);
        if write {
            let (data, lanes) = beat.word();
            chip.write(offset, data, lanes, at, system);
            None
        } else {
            chip.read(offset, at, system)
                .map(|word| beat.select_word(word))
        }
    }

    /// Return whether a local register write could have changed a deadline.
    pub fn tick<D: Capture, const DRAIN: bool>(
        &mut self,
        at: u64,
        bus: &mut Arbiter,
        wave: &Image,
        debug: &mut D,
    ) -> bool {
        let system = bus.period;
        let chip = &mut self.chip;
        let mut wrote_register = false;
        let mut port = RiscPort {
            bus,
            at,
            device: |beat: Beat, write: bool| {
                wrote_register |= write && beat.addr < WAVE_BASE;
                Self::local(chip, wave, beat, write, at, system)
            },
        };
        let busy = core::mem::take(&mut self.host_busy);
        let tick = if D::ENABLED {
            let (tick, trace) = self
                .dsp
                .tick_debug_faults(&mut port, busy, debug.faults_enabled());
            observe_risc(debug, Variant::Dsp, tick, trace);
            tick
        } else if DRAIN {
            self.dsp.drain_play(&mut port, busy)
        } else {
            self.dsp.tick(&mut port, busy)
        };
        if let Some(transfer) = tick.transfer {
            if transfer.seq.is_none() && transfer.kind == Kind::Write {
                self.sync_word(transfer.address);
                if transfer.width == Width::Phrase {
                    self.sync_word(transfer.address + 4);
                }
            }
        }
        wrote_register
    }

    pub fn settle(&mut self, mut sources: u8) -> bool {
        sources |= u8::from(self.dsp.take_cpu_irq()) << 1;
        let control = self.control.take();
        let clears = self.dsp.take_irq_clears();
        if sources == 0 && control.is_none() {
            return self.chip.dint();
        }
        let irq = self.chip.settle(sources, control);
        for line in 1..=4 {
            if irq.contains(line) && clears & (1 << line) == 0 {
                self.dsp.assert_irq(line);
            }
        }
        self.chip.dint()
    }

    pub fn dma_enabled(&self) -> bool {
        self.dsp.flags() & 0x8000 != 0
    }

    pub fn held_rank(&self) -> Option<u8> {
        (self.dsp.running()
            && !matches!(self.dsp.pc(), RAM_BASE..=RAM_END)
            && self
                .dsp
                .read_local(CTRL)
                .is_some_and(|ctrl| ctrl & (1 << 11) != 0))
        .then_some(7)
    }

    pub fn can_skip_clocks(&self, dint: bool) -> bool {
        !self.host_busy
            && self.control.is_none()
            && self.chip.dint() == dint
            && self.dsp.can_skip_idle_clocks()
    }
}
