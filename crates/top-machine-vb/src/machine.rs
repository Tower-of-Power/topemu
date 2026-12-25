// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy machine: the processor, the parts and one clock.
//!
//! This is the stepping core. [`crate::run`] puts it on the kernel.

use top_cart::vb::Pak;
use top_v810::{Beat, Bus, BusResult, Event, Grant, InterruptLines, NvcCpu, Space, WordBus};
use top_vb::map::{Interrupt, Requests};
use top_vb::pad::button;
use top_vip::{
    Column, LEFT_END, RIGHT_END, Vip,
    origin::{OriginBlock, Tracer},
};
use top_vsu::CPU_CLOCKS_PER_CLOCK;

use crate::{
    bus::Parts,
    output::{Eye, Picture, Sound},
    state::Parameters,
};

/// The board's answer to the processor's configuration queries: a 16-bit
/// data bus in every space, and the instruction cache available.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wiring;

impl Bus for Wiring {
    fn word_bus(&self, _space: Space, _address: u32, _write: bool) -> WordBus {
        WordBus::Split16
    }
}

/// Where a machine puts what the chips produce.
pub trait Output {
    /// Whether [`Self::pass`] and [`Self::origins`] are called. The chip
    /// then draws with code of its own.
    const ORIGINS: bool = false;

    /// A drawing pass into this frame-buffer pair starts.
    fn pass(&mut self, _pair: u8, _vip: &Vip) {}
    /// What drew the dots of one block of one eye ([`top_vip::origin`]).
    fn origins(&mut self, _pair: u8, _right: bool, _block: u8, _rows: &OriginBlock) {}
    /// The display shows one column of one eye.
    fn column(&mut self, _column: &Column) {}
    /// The window of one eye ends (behaviour 8). A frame that is not shown
    /// has both eyes too, and they are dark.
    fn eye(&mut self, _eye: &Eye<'_>) {}
    /// The sound chip finished a native sample, left and right.
    fn sample(&mut self, _sides: [u16; 2]) {}
    /// A frame of 48 kHz sound ends (behaviour 9).
    fn frame(&mut self, _index: u64, _frame: [i16; 2]) {}
    /// The board served a beat, a write with this data or a read that got it.
    fn access(&mut self, _beat: &Beat, _data: u32) {}
}

/// Drops everything.
impl Output for () {}

/// One console with a game pak inserted.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) cpu: NvcCpu,
    pub(crate) parts: Parts,
    /// Processor clocks since power-on.
    pub(crate) clock: u64,
    /// The pad word of the buttons held now (`top_vb::pad::button`), without
    /// the signature bit.
    pub(crate) held: u16,
    pub(crate) picture: Picture,
    pub(crate) sound: Sound,
}

impl Machine {
    /// Cold power with a game pak inserted. The processor starts at its
    /// reset vector, inside the pak ROM.
    #[must_use]
    pub fn new(pak: Pak) -> Self {
        Self {
            params: Parameters::new(&pak),
            cpu: NvcCpu::new(),
            parts: Parts::new(pak),
            clock: 0,
            held: 0,
            picture: Picture::new(),
            sound: Sound::COLD,
        }
    }

    /// The processor.
    #[must_use]
    pub const fn cpu(&self) -> &NvcCpu {
        &self.cpu
    }

    /// The parts on the bus.
    #[must_use]
    pub const fn parts(&self) -> &Parts {
        &self.parts
    }

    /// The same, writable, for the debugger.
    #[must_use]
    pub fn parts_mut(&mut self) -> &mut Parts {
        &mut self.parts
    }

    /// Processor clocks since power-on.
    #[must_use]
    pub const fn clock(&self) -> u64 {
        self.clock
    }

    /// The buttons held now, without the signature bit.
    #[must_use]
    pub const fn buttons(&self) -> u16 {
        self.held
    }

    /// Set the buttons held from now on. The pad drives the signature bit
    /// itself.
    pub fn set_buttons(&mut self, held: u16) {
        self.held = held & !button::SIGNATURE;
    }

    /// The reset line. The video and sound chips go on (project choice, U-4134).
    pub fn reset(&mut self) {
        self.cpu.request_reset();
        self.parts.board.reset();
    }

    /// The request lines of the five interrupt sources (behaviour 1). The
    /// pak line is never driven: no retail pak uses it.
    #[must_use]
    pub fn requests(&self) -> Requests {
        let mut requests = self.parts.board.requests();
        requests.set(Interrupt::Vip, self.parts.vip.interrupt());
        requests
    }

    /// What the interrupt inputs of the processor see now.
    pub(crate) fn interrupt_lines(&self) -> InterruptLines {
        InterruptLines {
            irq: self.requests().highest().map(Interrupt::level),
            nmi: false,
        }
    }

    /// Run one processor phase and return what it was. A clock phase, or
    /// a phase spent halted, advances every part by one processor clock;
    /// a bus request waits as long as [`Parts::wait_clocks`] says, then is
    /// granted and applied (behaviour 2).
    ///
    /// # Panics
    ///
    /// In debug builds, if the processor rejects the grant or the result
    /// of its own request, which would be a defect in this function.
    pub fn step(&mut self, output: &mut impl Output) -> Event {
        self.cpu.set_interrupts(self.interrupt_lines());
        let event = self.cpu.advance(&Wiring);
        match event {
            // A halted processor waits for an interrupt while time passes.
            Event::Clock | Event::Halted(_) => self.tick(output),
            Event::Request(beat) => {
                for _ in 0..self.parts.wait_clocks(beat.address) {
                    self.tick(output);
                }
                let grant = Grant {
                    beat,
                    token: beat.sequence,
                };
                let register = self.cpu.store_register();
                let granted = self.cpu.grant(grant);
                debug_assert!(granted.is_ok());
                let result = self.parts.apply(beat, register);
                output.access(
                    &beat,
                    match result {
                        BusResult::Read(data) => data,
                        BusResult::Written => beat.write.unwrap_or_default(),
                    },
                );
                let delivered = self.cpu.complete_bus(grant, result);
                debug_assert!(delivered.is_ok());
            }
            Event::Instruction(_)
            | Event::Waiting(_)
            | Event::Exception(_)
            | Event::Retired(_)
            | Event::StringProgress => {}
        }
        event
    }

    /// Advance every part by one processor clock.
    fn tick(&mut self, output: &mut impl Output) {
        if let Some((index, frame)) = self.sound.advance(self.clock) {
            output.frame(index, frame);
        }
        self.clock += 1;
        self.parts.board.advance(1, self.held);
        if self.clock % u64::from(CPU_CLOCKS_PER_CLOCK) == 0 {
            self.parts.vsu.run(1, |sides| {
                self.sound.set(sides);
                output.sample(sides);
            });
        }
        self.show(output);
        let right = match self.parts.vip.state().phase {
            LEFT_END => false,
            RIGHT_END => true,
            _ => return,
        };
        let pair = self.parts.vip.state().shown;
        output.eye(&Eye::new(self.clock, right, pair, &self.picture));
        self.picture.clear();
    }

    /// Advance the video chip by one processor clock.
    fn show<O: Output>(&mut self, output: &mut O) {
        let mut screen = Screen {
            picture: &mut self.picture,
            output,
        };
        if O::ORIGINS {
            self.parts.vip.run_traced(1, &mut screen);
        } else {
            self.parts.vip.run(1, |column| screen.column(column));
        }
    }
}

/// Keeps the columns of the open window and passes on what the chip draws.
struct Screen<'a, O> {
    picture: &'a mut Picture,
    output: &'a mut O,
}

impl<O: Output> Tracer for Screen<'_, O> {
    fn column(&mut self, column: &Column) {
        self.picture.store(column);
        self.output.column(column);
    }

    fn pass(&mut self, pair: u8, vip: &Vip) {
        self.output.pass(pair, vip);
    }

    fn block(&mut self, pair: u8, right: bool, block: u8, rows: &OriginBlock) {
        self.output.origins(pair, right, block, rows);
    }
}
