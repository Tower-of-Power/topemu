// SPDX-License-Identifier: MPL-2.0
//! The console board as one unit: the CPU, the two firmware chips, the slot,
//! the panel and the video circuit, advanced one machine cycle at a time
//! (crate header quirks 2 to 7, plan decisions D2 and D5).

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

/// Board state that belongs to no chip.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct BoardState {
    /// The last byte on the data bus.
    #[id(1)]
    pub bus: u8,
    /// CPU clocks elapsed in the current scanline.
    #[id(2)]
    pub line_phi: u32,
    /// More than one driver was on the data bus in the last cycle.
    #[id(3)]
    pub conflict: bool,
}

/// The first-board console without its cartridge.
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
            envelope: Envelope::default(),
            state: BoardState::default(),
        }
    }

    #[must_use]
    pub const fn cpu(&self) -> &F3850 {
        &self.cpu
    }

    /// Reset button, savestate and debugger access.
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

    /// Runs one machine cycle on the whole bus and returns it with a flag
    /// that is true when the cycle closed an instruction. Time advances by
    /// `cycle.length.phi()` CPU clocks.
    pub fn step_cycle(&mut self, cartridge: &mut impl Cartridge, panel: Panel) -> (Cycle, bool) {
        let cycle = self.cpu.request();
        let port0 = self.cpu.port_latch(0);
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
        self.envelope.write_port5(self.firmware[0].state().port[1]);
        self.advance(phi);
        (cycle, closed)
    }

    /// Moves the line position forward and runs the retrace of every
    /// scanline that ended inside the cycle.
    fn advance(&mut self, phi: u8) {
        let per_line = self.timing.phi_per_line();
        self.state.line_phi += u32::from(phi);
        while self.state.line_phi >= per_line {
            self.state.line_phi -= per_line;
            let ports = self.firmware[0].state().port;
            let latches = WriteLatches {
                port1: self.cpu.port_latch(1),
                port4: ports[0],
                port5: ports[1],
            };
            let _frame_wrapped = self.video.end_line(latches);
            self.envelope.end_line();
        }
    }
}
