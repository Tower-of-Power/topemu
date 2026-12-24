// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy machine: the processor, the parts and one clock.
//!
//! This is the stepping core only. The kernel interface, the picture and
//! sound as kernel outputs and the state chunks are listed as not written in the
//! crate header.

use top_cart::vb::Pak;
use top_v810::{Bus, Event, Grant, InterruptLines, NvcCpu, Space, WordBus};
use top_vb::map::{Interrupt, Requests};
use top_vip::Column;
use top_vsu::CPU_CLOCKS_PER_CLOCK;

use crate::bus::Parts;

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
    /// The display shows one column of one eye.
    fn column(&mut self, column: &Column);
    /// The sound chip finished a native sample, left and right.
    fn sample(&mut self, sides: [u16; 2]);
}

/// Drops everything.
impl Output for () {
    fn column(&mut self, _column: &Column) {}
    fn sample(&mut self, _sides: [u16; 2]) {}
}

/// One console with a game pak inserted.
#[derive(Clone, Debug)]
pub struct Machine {
    cpu: NvcCpu,
    parts: Parts,
    /// Processor clocks since power-on.
    clock: u64,
    /// The receipt number of the next bus grant.
    token: u64,
    /// Processor clocks into the current sound chip clock, 0..4.
    sound_phase: u32,
    /// The pad word of the buttons held now (`top_vb::pad::button`).
    held: u16,
}

impl Machine {
    /// Cold power with a game pak inserted. The processor starts at its
    /// reset vector, inside the pak ROM.
    #[must_use]
    pub fn new(pak: Pak) -> Self {
        let parts = Parts::new(pak);
        Self {
            cpu: NvcCpu::new(),
            parts,
            clock: 0,
            token: 0,
            sound_phase: 0,
            held: 0,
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

    /// Set the buttons held from now on.
    pub fn set_buttons(&mut self, held: u16) {
        self.held = held;
    }

    /// The reset line.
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
        self.cpu.set_interrupts(InterruptLines {
            irq: self.requests().highest().map(Interrupt::level),
            nmi: false,
        });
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
                    token: self.token,
                };
                self.token += 1;
                let register = self.cpu.store_register();
                let granted = self.cpu.grant(grant);
                debug_assert!(granted.is_ok());
                let result = self.parts.apply(beat, register);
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
        self.clock += 1;
        self.parts.board.advance(1, self.held);
        self.sound_phase += 1;
        if self.sound_phase == CPU_CLOCKS_PER_CLOCK {
            self.sound_phase = 0;
            self.parts.vsu.run(1, |sides| output.sample(sides));
        }
        self.parts.vip.run(1, |column| output.column(column));
    }
}
