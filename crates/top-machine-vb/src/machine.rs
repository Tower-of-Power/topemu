// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy machine: the processor, the parts and one clock.
//!
//! This is the stepping core. [`crate::run`] puts it on the kernel.

use top_cart::vb::Pak;
use top_v810::{
    Beat, Bus, BusResult, Event, Grant, Halt, InterruptLines, Memory, NvcCpu, Space, Width, WordBus,
};
use top_vb::{
    link,
    map::{Interrupt, Region, Requests, decode},
    pad::button,
    timer,
};
use top_vip::{
    BLOCK_CLOCKS, Column, FRAME_CLOCKS, LEFT_END, RIGHT_END, Vip,
    origin::{OriginBlock, Tracer},
};
use top_vsu::{CLOCKS_PER_SAMPLE, CPU_CLOCKS_PER_CLOCK};

use crate::{
    bus::Parts,
    output::{Eye, Picture, Sound},
    state::Parameters,
};

const _: () = assert!(CPU_CLOCKS_PER_CLOCK == 4);

/// Whether one address lies inside memory whose reads and writes have no
/// side effects outside the processor and itself.
const fn is_private_address(address: u32) -> bool {
    matches!(
        decode(address).0,
        Region::WorkRam | Region::PakRam | Region::PakRom | Region::Unmapped | Region::Expansion
    )
}

/// Private-memory view of [`Parts`] for [`NvcCpu::leap`].
struct PrivateMemory<'a> {
    parts: &'a mut Parts,
}

impl Bus for PrivateMemory<'_> {
    fn word_bus(&self, space: Space, address: u32, write: bool) -> WordBus {
        Wiring.word_bus(space, address, write)
    }
}

impl Memory for PrivateMemory<'_> {
    fn serves(&self, address: u32, _width: Width, _write: bool) -> bool {
        // `Core::leap` splits word beats into `address` and `address + 2` after
        // calling `serves` once, so verify the whole 4-byte span is private and
        // zero-wait.
        is_private_address(address)
            && is_private_address(address.wrapping_add(3))
            && self.parts.wait_clocks(address) == 0
    }

    fn access(&mut self, address: u32, width: Width, write: Option<u32>) -> (u32, u8) {
        if let Some(data) = write {
            let [b0, b1, b2, b3] = data.to_le_bytes();
            match width {
                Width::Byte => self.parts.write_byte(address, b0),
                Width::Half => self.parts.write_half(address, u16::from_le_bytes([b0, b1])),
                Width::Word => {
                    self.parts.write_half(address, u16::from_le_bytes([b0, b1]));
                    self.parts
                        .write_half(address.wrapping_add(2), u16::from_le_bytes([b2, b3]));
                }
            }
            (0, 0)
        } else {
            let read = match width {
                Width::Byte => u32::from(self.parts.read_byte(address)),
                Width::Half => u32::from(self.parts.read_half(address)),
                Width::Word => {
                    let [b0, b1] = self.parts.read_half(address).to_le_bytes();
                    let [b2, b3] = self.parts.read_half(address.wrapping_add(2)).to_le_bytes();
                    u32::from_le_bytes([b0, b1, b2, b3])
                }
            };
            (read, 0)
        }
    }
}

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

    /// Advance the video chip by `clocks` processor clocks.
    fn show_many<O: Output>(&mut self, clocks: u32, output: &mut O) {
        let mut screen = Screen {
            picture: &mut self.picture,
            output,
        };
        if O::ORIGINS {
            self.parts.vip.run_traced(clocks, &mut screen);
        } else {
            self.parts.vip.run(clocks, |column| screen.column(column));
        }
    }

    /// Advance the video chip by one processor clock.
    fn show<O: Output>(&mut self, output: &mut O) {
        self.show_many(1, output);
    }

    /// Processor clocks until the VSU finishes its next native sample (`1..=480`).
    fn clocks_to_vsu_sample(&self) -> u32 {
        let vsu_left = CLOCKS_PER_SAMPLE - u32::from(self.parts.vsu.state().sample_phase);
        let phase = u32::from(self.clock.to_le_bytes()[0] & 3);
        let first = CPU_CLOCKS_PER_CLOCK - phase;
        first + (vsu_left - 1) * CPU_CLOCKS_PER_CLOCK
    }

    /// Processor clocks until the VIP next reaches `LEFT_END` or `RIGHT_END`.
    fn clocks_to_eye_end(&self) -> u32 {
        let phase = self.parts.vip.state().phase;
        if phase < LEFT_END {
            LEFT_END - phase
        } else if phase < RIGHT_END {
            RIGHT_END - phase
        } else {
            FRAME_CLOCKS - phase + LEFT_END
        }
    }

    /// Conservative lower bound on processor clocks until any interrupt line
    /// can change while no board/VIP register is written (`>= 1`).
    pub(crate) fn clocks_to_interrupt_edge(&self) -> u32 {
        const TIMER_ARMED: u8 = timer::ENABLE | timer::ZERO_INTERRUPT;
        let mut clocks = u32::MAX;
        if let Some(left) = self.parts.board.pad.clocks_to_end() {
            clocks = clocks.min(u32::from(left));
        }
        if !self.parts.board.timer.interrupt() {
            let tcr = self.parts.board.timer.read_control();
            if tcr & TIMER_ARMED == TIMER_ARMED {
                clocks = clocks.min(u32::from(self.parts.board.timer.clocks_to_tick()));
            }
        }
        let ccr = self.parts.board.link.read_control();
        if ccr & link::BUSY != 0 && ccr & link::EXTERNAL_CLOCK == 0 {
            return 1;
        }
        let vip = self.parts.vip.state();
        if vip.intenb != 0 && !self.parts.vip.interrupt() {
            clocks = clocks.min(FRAME_CLOCKS - vip.phase);
            if vip.phase < LEFT_END {
                clocks = clocks.min(LEFT_END - vip.phase);
            } else if vip.phase < RIGHT_END {
                clocks = clocks.min(RIGHT_END - vip.phase);
            }
            if vip.drawing_busy {
                clocks = clocks.min(BLOCK_CLOCKS - vip.block_clocks);
            }
        }
        clocks
    }

    /// Advance every peripheral by `clocks` processor clocks. Identical to
    /// calling [`Self::tick`] `clocks` times.
    pub(crate) fn tick_many(&mut self, mut clocks: u32, output: &mut impl Output) {
        while clocks != 0 {
            let slice = clocks
                .min(self.clocks_to_vsu_sample())
                .min(self.clocks_to_eye_end());
            self.sound.advance_many(self.clock, slice, |index, frame| {
                output.frame(index, frame);
            });
            let prev_vsu = self.clock / u64::from(CPU_CLOCKS_PER_CLOCK);
            self.clock += u64::from(slice);
            let next_vsu = self.clock / u64::from(CPU_CLOCKS_PER_CLOCK);
            self.parts.board.advance(slice, self.held);
            let vsu_clocks = u32::try_from(next_vsu - prev_vsu).unwrap_or(u32::MAX);
            if vsu_clocks != 0 {
                self.parts.vsu.run(vsu_clocks, |sides| {
                    self.sound.set(sides);
                    output.sample(sides);
                });
            }
            self.show_many(slice, output);
            match self.parts.vip.state().phase {
                LEFT_END => {
                    let pair = self.parts.vip.state().shown;
                    output.eye(&Eye::new(self.clock, false, pair, &self.picture));
                    self.picture.clear();
                }
                RIGHT_END => {
                    let pair = self.parts.vip.state().shown;
                    output.eye(&Eye::new(self.clock, true, pair, &self.picture));
                    self.picture.clear();
                }
                _ => {}
            }
            clocks -= slice;
        }
    }

    /// Unobserved, uncounted fast-path run to `target_clock`. Exact: produces
    /// the same state and output as calling [`Self::step`] until `target_clock`.
    pub(crate) fn advance_fast(&mut self, target_clock: u64, output: &mut impl Output) {
        while self.clock < target_clock {
            let remaining = u32::try_from(target_clock - self.clock).unwrap_or(u32::MAX);
            let edge = self.clocks_to_interrupt_edge();
            let limit = remaining.min(edge);
            if limit > 1 {
                self.cpu.set_interrupts(self.interrupt_lines());
                let mut memory = PrivateMemory {
                    parts: &mut self.parts,
                };
                let leap = self.cpu.leap(&mut memory, limit);
                if leap.clocks != 0 {
                    self.tick_many(leap.clocks, output);
                    continue;
                }
            }
            let before = self.interrupt_lines();
            let event = self.step(output);
            if let Event::Halted(halt) = event
                && self.clock < target_clock
                && (halt == Halt::Fatal || self.interrupt_lines() == before)
            {
                let remaining = u32::try_from(target_clock - self.clock).unwrap_or(u32::MAX);
                let skip = if halt == Halt::Fatal {
                    remaining
                } else {
                    remaining.min(self.clocks_to_interrupt_edge())
                };
                if skip != 0 {
                    self.tick_many(skip, output);
                }
            }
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
