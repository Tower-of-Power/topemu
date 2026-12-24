// SPDX-License-Identifier: MPL-2.0
//! Saved layouts of the machine (ADR-0056 §3), registered in
//! `schemas/saturn.lock`. The processors and the chips have their own.

use top_state::Pod;

use crate::processor::{Line, LocalTime, NmiLine, ResetLine, SystemClock};
use crate::sound::SoundPins;

/// The instance path of the board.
pub const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
pub const BOARD_CHUNK: [u8; 4] = *b"SABD";
pub const BOARD_VERSION: u16 = 3;

/// The scalars of the board itself. The two entries of a pair are the master
/// and the slave.
#[allow(clippy::struct_excessive_bools, reason = "independent signals")]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardScalars {
    /// The relation of both processors to the time of the board.
    #[id(1)]
    pub clock: SystemClock,
    /// The NMI line of the master.
    #[id(2)]
    pub nmi: NmiLine,
    /// The reset lines. The slave is off while its line is held.
    #[id(3)]
    pub resets: [ResetLine; 2],
    /// The interrupt level pins, active low.
    #[id(4)]
    pub irl: [Line; 2],
    /// A processor that nothing but a reset starts again.
    #[id(5)]
    pub halted: [bool; 2],
    /// What the devices have reached.
    #[id(6)]
    pub now: LocalTime,
    /// The end of the last access to the bus of the processors.
    #[id(7)]
    pub bus_free: LocalTime,
    /// The end of the last DMA unit between the A-bus and the B-bus.
    #[id(8)]
    pub scu_free: LocalTime,
    /// `top_saturn::bus::BusTiming`, counted from `bus_free`.
    #[id(9)]
    pub b_bus_busy: u32,
    #[id(10)]
    pub ram_busy: u32,
    /// What the last access left on the data lines.
    #[id(11)]
    pub data: u32,
    /// When the next unit of an SCU transfer can start; `None` without one.
    #[id(12)]
    pub dma_at: Option<LocalTime>,
    /// When the VDP1 reads its next command table; `None` while it is idle.
    #[id(13)]
    pub draw_at: Option<LocalTime>,
    /// When the next long word of a DSP transfer moves; `None` without one.
    #[id(14)]
    pub word_at: Option<LocalTime>,
    /// The first H-blank of the current V-blank.
    #[id(15)]
    pub blank_from: Option<LocalTime>,
    /// The CD block is out of reset.
    #[id(17)]
    pub cd_on: bool,
    /// The interrupt outputs of the SCSP and the CD block as the SCU saw them.
    #[id(18)]
    pub sound_line: bool,
    #[id(19)]
    pub cd_line: bool,
    /// The closed switches of the two pads.
    #[id(20)]
    pub pads: [u16; 2],
    /// The input pins of the sound processor. Version 2 had only the reset
    /// line, with number 16.
    #[id(21)]
    pub sound: SoundPins,
}

impl BoardScalars {
    /// The board after power-on: the master starts, the slave and the sound
    /// processor wait for the SMPC, and the CD block runs.
    #[must_use]
    pub const fn power_on(clock: SystemClock) -> Self {
        const IDLE: ResetLine = crate::processor::Pins::IDLE.reset;
        const LEVEL: Line = crate::processor::Pins::IDLE.irl;
        const ZERO: LocalTime = LocalTime::from_clocks(0);
        let mut slave = IDLE;
        slave.hold(ZERO);
        Self {
            clock,
            nmi: NmiLine::IDLE,
            resets: [IDLE, slave],
            irl: [LEVEL; 2],
            halted: [false; 2],
            now: ZERO,
            bus_free: ZERO,
            scu_free: ZERO,
            b_bus_busy: 0,
            ram_busy: 0,
            data: 0,
            dma_at: None,
            draw_at: None,
            word_at: None,
            blank_from: None,
            cd_on: true,
            sound_line: false,
            cd_line: false,
            pads: [0; 2],
            sound: SoundPins::HELD,
        }
    }
}
