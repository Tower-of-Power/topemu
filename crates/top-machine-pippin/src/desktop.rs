// SPDX-License-Identifier: MPL-2.0
//! The VIA, the Cuda behind it and the two buses that the Cuda drives
//! (crate notes 18 to 23).
//!
//! # Wires
//!
//! ```text
//! VIA PB3   from Cuda  TREQ      VIA CB1  from Cuda  shift clock
//! VIA PB4   to Cuda    BYTEACK   VIA CB2  both       shift data
//! VIA PB5   to Cuda    TIP       VIA IRQ  interrupt 0x12
//! ```
//!
//! The wires, the register spacing of 512 bytes and the clock generator at
//! `0x29` are `reference` (MAME `apple/pippin.cpp` 245-267; `DingusPPC`
//! `viacuda.h`, `grandcentral.cpp` 209 and `taos.cpp` 43-52, which also puts
//! the television encoder at `0x44`).

use top_adb::{Data, Device, Link, transact};
use top_cuda::{Answer, CLOCK_HZ, Cuda, Pins, clocks_from_us};
use top_pippin::clock::{BUS_ADDRESS, ClockGenerator};
use top_state::Pod;
use top_time::PippinTimebase;
use top_via6522::{PORT_B, Register, Via};

use crate::beam::Beam;

const TREQ: u8 = 0x08;
const BYTEACK: u8 = 0x10;
const TIP: u8 = 0x20;

/// Address of the television encoder on the serial bus.
const ENCODER: u8 = 0x44;

/// A clock whose edges are not on the grid: `clocks` edges in `ticks` ticks,
/// counted from tick zero, so that no remainder has to be saved. An edge belongs
/// to the first tick at or after it.
struct Clock {
    ticks: u64,
    clocks: u64,
}

const VIA: Clock = Clock {
    ticks: PippinTimebase::VIA_CLOCK.0,
    clocks: PippinTimebase::VIA_CLOCK.1,
};
/// 2,097,152 Hz.
const CUDA: Clock = Clock {
    ticks: 75_796_875,
    clocks: 16_384,
};
const _: () =
    assert!(CUDA.ticks * CLOCK_HZ as u64 == CUDA.clocks * PippinTimebase::TICKS_PER_SECOND);

impl Clock {
    /// Edges after tick zero, up to and including those of `tick`.
    const fn edges(&self, tick: u64) -> u64 {
        tick / self.ticks * self.clocks + tick % self.ticks * self.clocks / self.ticks
    }

    /// The tick of an edge.
    const fn tick(&self, edge: u64) -> u64 {
        let whole = (edge / self.clocks).saturating_mul(self.ticks);
        whole.saturating_add((edge % self.clocks * self.ticks).div_ceil(self.clocks))
    }

    /// Edges after `from`, up to and including those of `to`.
    fn between(&self, from: u64, to: u64) -> u32 {
        // The parts stop at every event, and the VIA has one within 65,536
        // clocks.
        u32::try_from(self.edges(to) - self.edges(from)).unwrap_or(u32::MAX)
    }
}

/// What the devices on the serial bus of the Cuda remember of a transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Wires {
    /// One of the constants below.
    #[id(1)]
    transfer: u8,
    /// Register of the clock generator for the next byte.
    #[id(2)]
    register: u8,
}

/// No device listens.
const NOBODY: u8 = 0;
/// The next byte from the Cuda selects a register of the clock generator.
const SELECT: u8 = 1;
/// The bytes that follow go to its registers.
const WRITE: u8 = 2;
/// It sends its registers.
const READ: u8 = 3;
/// The television encoder takes the bytes.
const ENCODE: u8 = 4;

impl Wires {
    const IDLE: Self = Self {
        transfer: NOBODY,
        register: 0,
    };
}

/// Writes a register of the clock generator at tick `now`, to which the
/// raster has run. Returns `false` when there is no register with this
/// number.
pub(crate) fn program_clock(
    generator: &mut ClockGenerator,
    beam: &mut Beam,
    now: u64,
    register: u8,
    value: u8,
) -> bool {
    let before = generator.clock();
    let known = generator.write(register, value);
    let after = generator.clock();
    if before != after {
        beam.retime(now, before, after);
    }
    known
}

/// No unit is plugged into a controller port yet.
enum Nobody {}

impl Device for Nobody {
    fn link(&self) -> &Link {
        match *self {}
    }

    fn link_mut(&mut self) -> &mut Link {
        match *self {}
    }

    fn reset(&mut self) {
        match *self {}
    }

    fn flush(&mut self) {
        match *self {}
    }

    fn talk(&self, _: u8) -> Option<Data> {
        match *self {}
    }

    fn sent(&mut self, _: u8) {
        match *self {}
    }

    fn listen(&mut self, _: u8, _: &Data) {
        match *self {}
    }

    fn wants_service(&self) -> bool {
        match *self {}
    }

    fn knows_handler(&self, _: u8) -> bool {
        match *self {}
    }
}

/// The parts around the Cuda at tick `now`.
struct Around<'a> {
    via: &'a mut Via,
    wires: &'a mut Wires,
    generator: &'a mut ClockGenerator,
    beam: &'a mut Beam,
    now: u64,
}

impl Around<'_> {
    /// The data line comes before the clock, which samples it.
    fn connect(via: &mut Via, pins: Pins) {
        via.set_port(PORT_B, if pins.treq { 0xFF } else { !TREQ });
        via.set_cb2(pins.data);
        via.set_cb1(pins.clock);
    }
}

impl top_cuda::Board for Around<'_> {
    fn link(&mut self, pins: Pins) -> bool {
        Self::connect(self.via, pins);
        self.via.cb2().unwrap_or(pins.data)
    }

    fn desktop_bus(&mut self, command: u8, data: &[u8]) -> Answer {
        // A Listen carries 2 to 8 bytes. With another length none is sent.
        let outcome = transact::<Nobody>(&mut [], command, Data::new(data));
        let mut answer = Answer {
            service: outcome.service_request,
            clocks: clocks_from_us(outcome.duration_us()),
            ..Answer::default()
        };
        // What crosses the bus for a Listen is no answer.
        if let (top_adb::Command::Talk { .. }, Some(data)) = (outcome.command, outcome.data) {
            let bytes = data.as_slice();
            answer.data[..bytes.len()].copy_from_slice(bytes);
            answer.length = bytes.len() as u8;
        }
        answer
    }

    fn i2c_start(&mut self, address: u8) -> bool {
        self.wires.transfer = match (address >> 1, address & 1) {
            (BUS_ADDRESS, 0) => SELECT,
            (BUS_ADDRESS, _) => READ,
            (ENCODER, 0) => ENCODE,
            _ => NOBODY,
        };
        self.wires.transfer != NOBODY
    }

    fn i2c_write(&mut self, data: u8) -> bool {
        match self.wires.transfer {
            SELECT if self.generator.read(data).is_some() => {
                self.wires.transfer = WRITE;
                self.wires.register = data;
                true
            }
            WRITE => {
                let register = self.wires.register;
                self.wires.register = register.wrapping_add(1);
                program_clock(self.generator, self.beam, self.now, register, data)
            }
            ENCODE => true,
            _ => false,
        }
    }

    fn i2c_read(&mut self) -> u8 {
        if self.wires.transfer != READ {
            return 0xFF;
        }
        let register = self.wires.register;
        self.wires.register = register.wrapping_add(1);
        self.generator.read(register).unwrap_or(0xFF)
    }

    fn i2c_stop(&mut self) {
        self.wires.transfer = NOBODY;
    }
}

/// What the Cuda has beside its own state.
#[derive(Clone, Copy, Pod)]
pub(crate) struct CudaScalars {
    #[id(1)]
    cuda: Cuda,
    #[id(2)]
    wires: Wires,
    /// Tick up to which the Cuda and the VIA have run.
    #[id(3)]
    pub(crate) at: u64,
    /// The Cuda has switched the machine off.
    #[id(4)]
    off: bool,
}

impl CudaScalars {
    /// Whether the machine can have this state with its clock at tick `now`.
    pub(crate) const fn is_valid(&self, now: u64, halted: bool) -> bool {
        self.wires.transfer <= ENCODE && self.at <= now && (halted || !self.off)
    }

    /// Whether everything before the cut has happened.
    pub(crate) const fn has_reached(&self, cut: u64) -> bool {
        self.at >= cut
    }
}

/// The VIA, the Cuda and its buses.
pub struct Desktop {
    pub(crate) via: Via,
    pub(crate) cuda: Cuda,
    wires: Wires,
    at: u64,
    pub(crate) off: bool,
    /// Tick of the next change that either can make on its own, or an
    /// earlier one. It follows from the state.
    next: u64,
}

impl Desktop {
    pub(crate) fn new() -> Self {
        let mut desktop = Self {
            via: Via::new(),
            cuda: Cuda::new(),
            wires: Wires::IDLE,
            at: 0,
            off: false,
            next: 0,
        };
        desktop.plan();
        desktop
    }

    #[must_use]
    pub const fn via(&self) -> &Via {
        &self.via
    }

    #[must_use]
    pub const fn cuda(&self) -> &Cuda {
        &self.cuda
    }

    /// Whether the program has switched the machine off (crate note 22).
    #[must_use]
    pub const fn is_off(&self) -> bool {
        self.off
    }

    pub(crate) const fn cuda_scalars(&self) -> CudaScalars {
        CudaScalars {
            cuda: self.cuda,
            wires: self.wires,
            at: self.at,
            off: self.off,
        }
    }

    pub(crate) fn load(&mut self, via: &Via, scalars: &CudaScalars) {
        self.via = *via;
        self.cuda = scalars.cuda;
        self.wires = scalars.wires;
        self.at = scalars.at;
        self.off = scalars.off;
        self.plan();
    }

    /// The tick of the next change, if it comes by `now`.
    pub(crate) fn due(&self, now: u64) -> Option<u64> {
        (self.next <= now).then_some(self.next)
    }

    fn plan(&mut self) {
        let via = VIA.edges(self.at) + u64::from(self.via.clocks_to_event());
        self.next = VIA.tick(via);
        if let Some(clocks) = self.cuda.clocks_to_event() {
            let cuda = CUDA.tick(CUDA.edges(self.at) + u64::from(clocks));
            // An edge of the present tick is due now.
            self.next = self.next.min(cuda.max(self.at));
        }
    }

    /// Runs both to tick `now`, with no change before it. On one tick the
    /// Cuda comes before the VIA (ADR-0058 §4). The raster has run to `now`.
    pub(crate) fn run(&mut self, now: u64, generator: &mut ClockGenerator, beam: &mut Beam) {
        let Some(before) = now.checked_sub(1).filter(|&before| before >= self.at) else {
            // Nothing passes, but the Cuda may have something to start.
            if now == self.at {
                self.run_cuda(0, now, generator, beam);
                self.plan();
            }
            return;
        };
        self.via.run(VIA.between(self.at, before));
        self.run_cuda(CUDA.between(self.at, now), now, generator, beam);
        self.via.run(VIA.between(before, now));
        self.at = now;
        self.plan();
    }

    fn run_cuda(&mut self, clocks: u32, now: u64, generator: &mut ClockGenerator, beam: &mut Beam) {
        let mut around = Around {
            via: &mut self.via,
            wires: &mut self.wires,
            generator,
            beam,
            now,
        };
        self.cuda.run(clocks, &mut around);
    }

    /// The register at an offset in the block of the VIA.
    const fn register(offset: u32) -> Register {
        Register::from_select((offset >> 9) as u8)
    }

    /// Reads a register at the tick to which both have run.
    pub(crate) fn read(&mut self, offset: u32) -> u8 {
        let value = self.via.read(Self::register(offset));
        self.plan();
        value
    }

    /// Writes a register at the tick to which both have run.
    pub(crate) fn write(&mut self, offset: u32, value: u8) {
        let before = self.host_lines();
        self.via.write(Self::register(offset), value);
        let after = self.host_lines();
        if before != after {
            self.cuda.set_host(after.0, after.1);
        }
        self.plan();
    }

    /// TIP and BYTEACK. A pin that the VIA does not drive is high.
    const fn host_lines(&self) -> (bool, bool) {
        let pins = self.via.pins(PORT_B);
        (pins & TIP != 0, pins & BYTEACK != 0)
    }

    /// The reset line of the board (crate notes 9 and 22).
    pub(crate) fn reset(&mut self) {
        self.wires = Wires::IDLE;
        self.off = false;
        self.cuda.reset();
        // The reset of the VIA comes after the lines, so no edge of theirs
        // leaves a flag.
        Around::connect(&mut self.via, self.cuda.pins());
        self.via.reset();
        let (tip, byteack) = self.host_lines();
        self.cuda.set_host(tip, byteack);
        self.plan();
    }

    /// Goes to a tick without running, for a test of the far future.
    #[cfg(test)]
    pub(crate) fn skip_to(&mut self, tick: u64) {
        self.at = tick;
        self.plan();
    }
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
