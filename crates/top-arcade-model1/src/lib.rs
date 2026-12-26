// SPDX-License-Identifier: MPL-2.0
//! # Sega Model 1, single cabinet
//!
//! ## Overview
//! CPU and memory PCBs, video PCB, first I/O board and dual-PCM sound.
//! The cabinet supplies assembled sockets and advances an 80 MHz timeline.
//! Geometry interconnect evidence is incomplete. This board is for bring-up.
//!
//! ## Register / port map
//! See `main_bus.rs` for the `µPD70615` map, `tgp.rs` for the coprocessor's
//! word spaces, `audio.rs` for the 68000, `io.rs` for the Z80 and `video.rs`
//! for display storage. Only the V60 can issue 315-5465 acknowledges.
//!
//! ## Behaviour and quirks
//! 1. Single-source timings. One V60 strobe/dot per five ticks, DSP input
//!    every two ticks, 68000 and PCM every eight, FM every ten, Z80 every
//!    twenty, serial every 160. Derive phase from absolute time.
//! 2. At ties integrate audio, finish device edges and scanout, execute
//!    DSPs in socket order, then V60, sound and I/O buses. Sample each
//!    CPU's interrupt inputs at its edge. This ordering is provisional.
//! 3. Use the plan's DSP grid for all sockets. A transfer with no known
//!    destination stays pending. Report the exact instruction boundary
//!    and wait to the observer. No CPU-side list execution.
//!
//! ## Known unknowns
//! U-5760..5764 cover reset, clocks and peripherals. U-5770..5776 include
//! program quality and the four geometry DSP connections. U-5780..5783
//! cover video and U-5790..5792 cover sound. No game compatibility claim.
//!
//! ## References
//! - docs/research/model1/README.md:33-115,315-365,423-452
//! - docs/research/model1/plan.md:15-26,109-194
//! - MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/sega/model1.cpp:193-215,803-968,1811-1859.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod audio;
mod io;
mod local;
mod main_bus;
mod raster;
mod regions;
mod state;
mod tgp;
mod video;

#[cfg(test)]
mod tests;

pub use io::Inputs;
pub use raster::{Face, Raster, Viewport};
pub use regions::{RegionError, Regions};
pub use state::{Config, Scalars};
pub use tgp::Ports;
pub use top_eeprom_93c46::Timing as EepromTiming;
pub use video::{HEIGHT, Tile, WIDTH};

use main_bus::Fabric;
use top_bus::{CycleKind, CycleStatus, Transaction};
use top_m68000::M68000;
use top_mb86233::Mb86233;
use top_state::{MemBlock, MemClass, MemId};
use top_v60::V60;
use top_z80::Z80;

pub const MASTER_HZ: u32 = 80_000_000;
pub const LINE_TICKS: u64 = 656 * 5;
pub const FRAME_TICKS: u64 = 424 * LINE_TICKS;
pub const VBLANK: u64 = 384 * LINE_TICKS;
pub const AUDIO_HZ: u32 = 48_000;
const DSP_PERIOD: u64 = 2 * top_mb86233::CLOCKS_PER_CYCLE as u64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Main(Option<top_v60::Cycle>, top_v60::Step),
    Dsp {
        socket: usize,
        pc: u16,
        result: top_mb86233::Cycle,
    },
    Local {
        master: u8,
        kind: CycleKind,
        address: u32,
        data: u32,
    },
    VBlank,
    Pcm(usize, [i16; 2]),
    Fm([i16; 2]),
    Stereo([i16; 2]),
}

pub struct Board {
    config: Config,
    tick: u64,
    main: V60,
    dsp: [Mb86233; 5],
    sound_cpu: M68000,
    io_cpu: Z80,
    cycles: [Transaction; 2],
    bus: Fabric,
}

fn ram(group: u8, key: u8, len: usize) -> MemBlock {
    MemBlock::new(
        MemId {
            path: [1, group, 0, 0],
            key,
        },
        MemClass::Volatile,
        len,
    )
}

fn le16(data: &[u8], byte: usize) -> u16 {
    u16::from_le_bytes([data[byte], data[byte + 1]])
}

fn le32(data: &[u8], word: usize) -> u32 {
    let i = word * 4;
    u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]])
}

fn merge(old: &mut u16, value: u16, mask: u16) {
    *old = (*old & !mask) | (value & mask);
}

impl Board {
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.tick
    }

    #[must_use]
    pub fn frame_rgb(&self) -> &[u8] {
        self.bus.video.frame.bytes()
    }

    #[must_use]
    pub fn tile(&self, pair: usize, x: usize, y: usize) -> Option<Tile> {
        self.bus.video.tile(pair, x, y)
    }

    #[must_use]
    pub fn display_slot(&self, index: usize) -> Option<u32> {
        self.bus.video.slot(index)
    }

    #[must_use]
    pub fn main(&self) -> &V60 {
        &self.main
    }

    #[must_use]
    pub fn dsp(&self, socket: usize) -> Option<&Mb86233> {
        self.dsp.get(socket)
    }

    #[must_use]
    pub const fn ports(&self) -> &Ports {
        &self.bus.ports
    }

    #[must_use]
    pub fn battery(&self) -> &[u8] {
        self.bus.battery.bytes()
    }

    #[must_use]
    pub fn eeprom(&self) -> &[u8] {
        self.bus.io.eeprom.bytes()
    }

    #[must_use]
    pub const fn inputs(&self) -> Inputs {
        self.bus.io.pins.inputs
    }

    /// Apply a timestamped panel sample at the current cut, before the next edge.
    pub fn set_inputs(&mut self, inputs: Inputs) {
        self.bus.io.pins.inputs = inputs;
    }

    #[must_use]
    pub fn outputs(&self) -> u8 {
        self.bus.io.outputs()
    }

    fn dsp_edge(&mut self, emit: &mut impl FnMut(u64, Event)) {
        let bus = &mut self.bus;
        for (socket, chip) in self.dsp.iter_mut().enumerate() {
            let pc = chip.registers().pc;
            let result = if socket == 0 {
                chip.cycle(&mut tgp::Copro {
                    rom: &bus.rom,
                    ports: &mut bus.ports,
                    ram: &mut bus.shared,
                })
            } else {
                chip.cycle(&mut tgp::Geometry(&bus.rom.geometry[(socket - 1) / 2]))
            };
            emit(self.tick, Event::Dsp { socket, pc, result });
        }
    }

    fn local_edge(&mut self, index: usize, edge: u64, emit: &mut impl FnMut(u64, Event)) {
        let record = &mut self.cycles[index];
        let bus = &mut self.bus;
        if record.pending_effect() == Some(edge) {
            let req = *record.req();
            let data = if index == 0 {
                bus.sound.access(&bus.rom, &req)
            } else {
                bus.io
                    .access(&bus.rom, self.config.identity.dips, self.tick, &req)
            };
            record.mark_sample_taken();
            assert!(record.apply_effect(data, CycleStatus::Ok));
            emit(
                self.tick,
                Event::Local {
                    master: req.master,
                    kind: req.kind,
                    address: req.addr,
                    data,
                },
            );
        }
        if index == 0 {
            let mut pins = top_m68000::Inputs::default();
            pins.ipl.level = u8::from(bus.sound.uart[1].rx_ready()) * 2;
            local::run(&mut self.sound_cpu, &pins, record, edge);
        } else {
            local::run(
                &mut self.io_cpu,
                &top_z80::Z80Inputs::default(),
                record,
                edge,
            );
        }
    }

    fn edge(&mut self, emit: &mut impl FnMut(u64, Event)) {
        let tick = self.tick;
        let bus = &mut self.bus;
        bus.io.eeprom.advance(tick);
        if tick % 5 == 0 {
            bus.system.clock();
            bus.video.dot(tick);
            match tick % FRAME_TICKS {
                VBLANK => {
                    bus.system.raise(1);
                    emit(tick, Event::VBlank);
                }
                0 => bus.video.frame_edge((tick / FRAME_TICKS) & 1 != 0),
                _ => {}
            }
        }
        if tick % 160 == 0 {
            let before = bus.ready();
            bus.sound.serial_clock();
            if bus.ready() & !before != 0 {
                bus.system.raise(3);
            }
        }
        if tick % 60 == 0 {
            emit(tick, Event::Fm(bus.sound.fm_slot()));
        }
        if tick % 8 == 0 {
            bus.sound.pcm_clock(&bus.rom, tick, emit);
        }
        if tick % DSP_PERIOD == 0 {
            self.dsp_edge(emit);
        }
        if tick % 5 == 0 {
            self.main.set_int(self.bus.system.pending != 0);
            let request = self.main.pending();
            let result = self.main.step(&mut self.bus);
            emit(tick, Event::Main(request, result));
        }
        if tick % 8 == 0 {
            self.local_edge(0, tick / 8 - 1, emit);
        }
        if tick % 20 == 0 {
            self.local_edge(1, tick / 20 - 1, emit);
        }
    }

    /// Advance by board ticks, stopping exactly at the requested cut.
    /// All slower periodic edges coincide with a CPU or DSP edge.
    pub fn advance(&mut self, ticks: u64, mut emit: impl FnMut(u64, Event)) {
        let end = self.tick.saturating_add(ticks);
        while self.tick < end {
            let now = self.tick;
            let next_sample = (5000 - now % 5000 * 3 % 5000).div_ceil(3);
            let mut step = (end - now).min(next_sample);
            for period in [5, DSP_PERIOD, 8] {
                step = step.min(period - now % period);
            }
            if let Some(deadline) = self.bus.io.eeprom.busy_until() {
                if deadline > now {
                    step = step.min(deadline - now);
                }
            }
            self.tick += step;
            if let Some(level) = self.bus.sound.mixer.integrate(now, step) {
                emit(self.tick, Event::Stereo(level));
            }
            self.edge(&mut emit);
        }
    }
}
