// SPDX-License-Identifier: MPL-2.0
//! The console board as one unit: the CPU, the two firmware chips, the slot,
//! the panel and the video circuit, advanced one machine cycle at a time
//! (crate header quirks 2 to 7, plan decisions D2 and D5).
//!
//! Order of events (ADR-0049 §4). A machine cycle has its effects at its
//! end: the bus settles, every device takes the byte, latches change and
//! pins are sampled. A scanline ends at its own clock, every 112 NTSC or 128 PAL clocks.
//! When both fall on the same clock the line comes first, so the retrace
//! takes the latches from before the cycle (a choice, U-4082).

use alloc::boxed::Box;

use top_f8::{Cycle, F3850, Inputs, Psu3851, PsuMask, PsuPins, ROM_LEN};
use top_state::{MemId, Pod};

use crate::{
    ports::Panel,
    slot::Cartridge,
    timing::Timing,
    tone::{self, Envelope},
    video::{Video, WriteLatches},
};

/// Mask of the first firmware chip: page `0000`, ports 4 to 7.
const FIRST_CHIP: PsuMask = PsuMask {
    page: 0,
    port_group: 1,
    vector: 0,
};
/// Mask of the second firmware chip: page `0400`. Its ports are not
/// connected; the group 8 to 11 is unverified.
const SECOND_CHIP: PsuMask = PsuMask {
    page: 1,
    port_group: 2,
    vector: 0,
};

/// The data bus when nobody drives it (U-4084).
const UNDRIVEN: u8 = 0xff;

/// What the board hands on while it runs. Clocks count from power-on.
pub trait Output {
    /// A scanline starts at this clock. No cell changes before it ends.
    fn line(&mut self, _clock: u64, _video: &Video) {}

    /// The sound output held this level up to this clock. Calls come in
    /// order and leave no gap.
    fn sound_until(&mut self, _clock: u64, _level: u16) {}
}

/// No output.
impl Output for () {}

/// Board state that belongs to no chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardState {
    /// The last byte on the data bus.
    #[id(1)]
    pub bus: u8,
    /// CPU clocks since power-on.
    #[id(2)]
    pub phi: u64,
    /// CPU clocks since the machine cycle in progress began. The cycle has
    /// had no effect yet.
    #[id(3)]
    pub cycle_phi: u8,
    /// More than one driver was on the data bus in the last cycle.
    #[id(4)]
    pub conflict: bool,
    /// The reset button was pressed; it acts when the machine cycle in
    /// progress ends.
    #[id(5)]
    pub reset: bool,
}

impl BoardState {
    /// Clock 0, before the first machine cycle.
    pub const POWER_ON: Self = Self {
        bus: 0,
        phi: 0,
        cycle_phi: 0,
        conflict: false,
        reset: false,
    };
}

/// The console without its cartridge.
pub struct Board {
    timing: Timing,
    cpu: F3850,
    firmware: [Psu3851; 2],
    roms: [Box<[u8; ROM_LEN]>; 2],
    video: Video,
    envelope: Envelope,
    state: BoardState,
}

impl Board {
    /// A console at power-on with the two firmware images, in address
    /// order. `cells` names the frame-buffer block.
    #[must_use]
    pub fn new(timing: Timing, roms: [Box<[u8; ROM_LEN]>; 2], cells: MemId) -> Self {
        Self {
            timing,
            cpu: F3850::new(),
            firmware: [Psu3851::new(FIRST_CHIP), Psu3851::new(SECOND_CHIP)],
            roms,
            video: Video::new(timing, cells),
            envelope: Envelope::POWER_ON,
            state: BoardState::POWER_ON,
        }
    }

    #[must_use]
    pub const fn cpu(&self) -> &F3850 {
        &self.cpu
    }

    /// Savestate and debugger access. The reset button is
    /// [`Self::press_reset`].
    pub fn cpu_mut(&mut self) -> &mut F3850 {
        &mut self.cpu
    }

    #[must_use]
    pub const fn firmware(&self) -> &[Psu3851; 2] {
        &self.firmware
    }

    /// Savestate and debugger access.
    pub fn firmware_mut(&mut self) -> &mut [Psu3851; 2] {
        &mut self.firmware
    }

    #[must_use]
    pub const fn video(&self) -> &Video {
        &self.video
    }

    /// Savestate and debugger access.
    pub fn video_mut(&mut self) -> &mut Video {
        &mut self.video
    }

    #[must_use]
    pub const fn state(&self) -> &BoardState {
        &self.state
    }

    /// Savestate and debugger access.
    pub fn state_mut(&mut self) -> &mut BoardState {
        &mut self.state
    }

    #[must_use]
    pub const fn envelope(&self) -> &Envelope {
        &self.envelope
    }

    /// Savestate and debugger access.
    pub fn envelope_mut(&mut self) -> &mut Envelope {
        &mut self.envelope
    }

    /// The sound output now, from 0 to 65535.
    #[must_use]
    pub fn sound(&self) -> u16 {
        self.envelope.output(self.tone_level())
    }

    /// The tone multiplexer output now.
    #[must_use]
    pub fn tone_level(&self) -> bool {
        tone::level(self.firmware[0].state().port[1], self.video.row_counter())
    }

    /// The reset button. It drives the CPU's reset pin and nothing else
    /// \[2] sheet 1, and acts at the end of the machine cycle in progress.
    pub fn press_reset(&mut self) {
        self.state.reset = true;
    }

    /// Runs to the end of the machine cycle in progress, with every event of
    /// that clock, and returns the cycle with a flag that is true when it
    /// closed an instruction.
    pub fn step_cycle(&mut self, cartridge: &mut impl Cartridge, panel: Panel) -> (Cycle, bool) {
        self.step(cartridge, panel, &mut ())
    }

    fn step(
        &mut self,
        cartridge: &mut impl Cartridge,
        panel: Panel,
        output: &mut impl Output,
    ) -> (Cycle, bool) {
        let cycle = self.cpu.request();
        let (start, end) = self.span(cycle);
        self.end_line(start, end, end + 1, output);
        let closed = self.end_cycle(cycle, end, cartridge, panel, output);
        self.state.phi = end;
        self.state.cycle_phi = 0;
        (cycle, closed)
    }

    /// Runs every event before the clock `target`, counted from power-on,
    /// and stops there. The events of `target` itself wait for the next run.
    /// A target in the past does nothing. Returns the number of machine
    /// cycles that ended.
    pub fn run_until(
        &mut self,
        target: u64,
        cartridge: &mut impl Cartridge,
        panel: Panel,
        output: &mut impl Output,
    ) -> u64 {
        if self.state.phi >= target {
            return 0;
        }
        if self.state.phi == 0 {
            // The first line starts at power-on, where no line ends.
            output.line(0, &self.video);
        }
        let mut cycles = 0;
        while self.state.phi < target {
            let (start, end) = self.span(self.cpu.request());
            if end < target {
                self.step(cartridge, panel, output);
                cycles += 1;
            } else {
                self.end_line(start, end, target, output);
                self.state.phi = target;
                // At most the length of one machine cycle.
                self.state.cycle_phi = u8::try_from(target - start).unwrap_or(u8::MAX);
            }
        }
        output.sound_until(target, self.sound());
        cycles
    }

    /// First and last clock of the machine cycle in progress.
    fn span(&self, cycle: Cycle) -> (u64, u64) {
        let start = self.state.phi - u64::from(self.state.cycle_phi);
        (start, start + u64::from(cycle.length.phi()))
    }

    /// Runs the retrace of a scanline that ends in a machine cycle after its
    /// first clock, unless it already ran or falls on `before` or later.
    fn end_line(&mut self, start: u64, end: u64, before: u64, output: &mut impl Output) {
        let line_end = end - end % u64::from(self.timing.phi_per_line);
        // A cycle is shorter than a line, so it meets one line end at most.
        if line_end <= start || line_end < self.state.phi || line_end >= before {
            return;
        }
        output.sound_until(line_end, self.sound());
        let ports = self.firmware[0].state().port;
        let latches = WriteLatches {
            port1: self.cpu.port_latch(1),
            port4: ports[0],
            port5: ports[1],
        };
        let _frame_wrapped = self.video.end_line(latches);
        self.envelope.end_line();
        output.line(line_end, &self.video);
    }

    /// The effects of a machine cycle, all at its end.
    fn end_cycle(
        &mut self,
        cycle: Cycle,
        end: u64,
        cartridge: &mut impl Cartridge,
        panel: Panel,
        output: &mut impl Output,
    ) -> bool {
        let port0 = self.cpu.port_latch(0);
        let port5 = self.firmware[0].state().port[1];
        // Neither firmware chip has its interrupt pins wired, so their
        // requests reach nobody and they never answer an acknowledge.
        let first = PsuPins {
            port: [panel.port4(port0), 0],
            ext_int: false,
            priority_in: false,
        };
        let second = PsuPins::default();

        let driven = [
            cycle.drive,
            self.firmware[0].drive(cycle.romc, &self.roms[0], first),
            self.firmware[1].drive(cycle.romc, &self.roms[1], second),
            cartridge.drive(cycle.romc),
        ];
        // An undriven bus reads all ones, as in the references. Several
        // drivers combine as a wired AND, a placeholder (U-4063, U-4084).
        let drivers = driven.iter().flatten().count();
        let data = driven
            .iter()
            .flatten()
            .copied()
            .reduce(|held, byte| held & byte)
            .unwrap_or(UNDRIVEN);
        self.state.conflict = drivers > 1;
        self.state.bus = data;

        let phi = cycle.length.phi();
        self.firmware[0].commit(cycle.romc, phi, data, first);
        self.firmware[1].commit(cycle.romc, phi, data, second);
        cartridge.commit(cycle.romc, phi, data);

        let port1 = self.cpu.port_latch(1);
        let inputs = Inputs {
            int_req: cartridge.int_req(),
            port_pins: [port0 | panel.port0(), port1 | panel.port1(port0)],
        };
        let closed = self.cpu.complete_cycle(data, inputs);

        let latch = self.cpu.port_latch(0);
        if latch != port0 {
            self.video.write_port0(latch);
        }
        let latch = self.firmware[0].state().port[1];
        if latch != port5 {
            let level = tone::level(port5, self.video.row_counter());
            output.sound_until(end, self.envelope.output(level));
            self.envelope.write_port5(latch);
        }
        if self.state.reset {
            self.state.reset = false;
            self.cpu.reset();
        }
        closed
    }
}
