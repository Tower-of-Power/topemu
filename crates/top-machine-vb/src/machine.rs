// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy machine: the processor, the parts and one clock.
//!
//! This is the stepping core only. The kernel interface, the picture and
//! sound outputs and the state chunks are listed as not written in the
//! crate header.

use top_v810::{Bus, Cpu, Event, Grant, InterruptLines, Space, WordBus};
use top_vb::map::{Interrupt, Requests};
use top_vb::pak::Pak;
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

/// One console with a game pak inserted.
#[derive(Clone, Debug)]
pub struct Machine {
    cpu: Cpu,
    parts: Parts,
    /// Processor clocks since power-on.
    clock: u64,
    /// The receipt number of the next bus grant.
    token: u64,
    /// Processor clocks until the next edge of the display frame.
    to_edge: u32,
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
        let to_edge = parts.vip.clocks_to_edge();
        Self {
            cpu: Cpu::new(),
            parts,
            clock: 0,
            token: 0,
            to_edge,
            sound_phase: 0,
            held: 0,
        }
    }

    /// The processor.
    #[must_use]
    pub const fn cpu(&self) -> &Cpu {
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
    /// a bus request is granted and applied at once (behaviour 2).
    ///
    /// # Panics
    ///
    /// In debug builds, if the processor rejects the grant or the result
    /// of its own request, which would be a defect in this function.
    pub fn step(&mut self) -> Event {
        self.cpu.set_interrupts(InterruptLines {
            irq: self.requests().highest().map(Interrupt::level),
            nmi: false,
        });
        let event = self.cpu.advance(&Wiring);
        match event {
            // A halted processor waits for an interrupt while time passes.
            Event::Clock | Event::Halted(_) => self.tick(),
            Event::Request(beat) => {
                let grant = Grant {
                    beat,
                    token: self.token,
                };
                self.token += 1;
                let granted = self.cpu.grant(grant);
                debug_assert!(granted.is_ok());
                let result = self.parts.apply(beat);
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
    fn tick(&mut self) {
        self.clock += 1;
        self.parts.board.advance(1, self.held);
        self.sound_phase += 1;
        if self.sound_phase == CPU_CLOCKS_PER_CLOCK {
            self.sound_phase = 0;
            self.parts.vsu.advance_waves(1);
        }
        self.to_edge -= 1;
        if self.to_edge == 0 {
            // The drawing pass a game frame starts and the scan-out of
            // the two display windows are not written (crate header).
            // Nothing is faked: a started pass stays busy.
            self.parts.vip.step_edge();
            self.to_edge = self.parts.vip.clocks_to_edge();
        }
    }
}
