// SPDX-License-Identifier: MPL-2.0
//! # Fujitsu FM Towns Marty, the machine
//!
//! Used in: FM Towns Marty, Marty 2, TC Marty, Car Marty.
//!
//! # Overview
//!
//! This crate puts the 386SX of [`top_i386`] on the board of [`top_marty`].
//! The time is a tick of the family grid, from power-on: ADR-0055, section 2.
//!
//! # Modules
//!
//! | Module | Content |
//! |---|---|
//! | [`step`] | steps of a processor that can stop at any tick |
//! | [`processor`] | the 386SX as such a processor |
//! | [`board`] | the devices, their time, their interrupt lines, the cycles of the processor and of DMA |
//! | [`disk`] | the floppy in the drive |
//! | `video` | the video devices and the picture that they make |
//! | [`machine`] | the console: boundaries, reset, halt, a run to a target |
//! | [`state`] | what a state holds, its checks, and the identity of a launch |
//! | [`run`] | the console on the kernel |
//! | [`output`] | picture and sound for the host |
//!
//! # Behaviour
//!
//! 1. **Open step.** An instruction can be longer than the time that is left
//!    before the target of a run. The board then gets only the calls before the
//!    target, and the next run makes the same step again, with those calls
//!    answered from a record. A device sees each access once, at its own tick.
//!    The rules are in [`step`].
//! 2. **Schedule.** A device runs when a cycle can observe or change it, and
//!    when an interrupt line can change. The rules are in [`board`] and
//!    [`machine`].
//! 3. **Picture and sound.** A run gives strips of picture lines and sample
//!    pairs to a [`board::Sink`]. The rules are in `video` and in
//!    [`top_marty::mixer`]. [`output`] turns them into the fields of ADR-0063.
//! 4. **State.** A state can be taken between any two runs, also inside an
//!    instruction. Its blocks take about 5 MiB (7 MiB with the RAM card),
//!    including 2.2 MiB for the writes on a floppy. By ADR-0071 section 5.4
//!    rewind is off by default until the family has its row of section 5.5.
//!    The rules are in [`state`].
//! 5. **Battery.** [`Launch`] takes what the battery kept of the settings memory,
//!    the backup memory and the clock. At a cut [`machine::Machine::memory`] and
//!    [`machine::Machine::clock`] give it back. None of it is part of the
//!    identity: a state brings its own.
//!
//! 6. **Floppy.** [`Launch`] takes a [`Disk`], and [`machine::Machine::disk`]
//!    gives it back with its writes. The Car Marty has no such device.
//!    The rules are in [`disk`].
//!
//! # Not here yet
//!
//! - A disc, an IC card and a keyboard.
//! - A change of the floppy while the console runs.
//! - A reset of the whole board. Only the processor can be reset.
//!
//! # References
//!
//! 1. `docs/adr/0055-fm-towns-marty-family.md`, sections 2 to 6.
//! 2. The headers of the crates named above, with their citations.
#![no_std]
#![forbid(unsafe_code)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "record lengths are bounded and bus values are fixed bit patterns"
)]

extern crate alloc;

/// Behaviour epoch of the machine. A change of the behaviour that a state or a
/// movie can see raises it. Epoch 2 keeps the restored floppy protection
/// switch across power cycles, including when it differs from launch.
pub const BEHAVIOUR_EPOCH: u16 = 2;
/// The car board has its own composition and no floppy device or writes block.
pub const CAR_BEHAVIOUR_EPOCH: u16 = 3;

pub mod board;
pub mod debug;
pub mod disk;
pub mod machine;
pub mod output;
pub mod processor;
pub mod run;
pub mod state;
pub mod step;
mod video;

pub use board::Launch;
pub use debug::{AccessEvent, DebugObserver, RunDebugStop};
pub use disk::Disk;
pub use machine::Machine;
pub use output::{FIELD_CODES, FIELD_ROWS, FieldTarget};
pub use run::{Marty, MartyDebugRun, MartyExt, PowerOnError};
pub use top_floppy::{FloppyImage, ImageError};
pub use top_i386::{
    Cpu, Event as CpuEvent, Mode as CpuMode, Purpose, Registers as CpuRegisters, Seg, Segment,
    disassemble, regs as cpu_regs, translate::PeekTranslation,
};
pub use top_marty::{
    CdSpeed, CpuClock, Enhancements, MACHINE_TAG, Model,
    firmware::{CAR, CONSOLE, Firmware, Part},
    map::{BACKUP_RAM_SIZE, MAIN_RAM_SIZE, RamSize, SETTINGS_RAM_SIZE},
    memory::{Battery, Roms},
    pad::{Buttons, Mouse, Unit},
    rtc::{Kept, KeptClock, Start},
    system::{SERIAL_ROM_SIZE, blank_serial_rom},
};

pub use top_state::file::{FillProfile, PowerOn};

#[cfg(test)]
mod testing;

#[cfg(test)]
mod tests {
    use top_marty::clock;
    use top_time::MartyTimebase as Grid;

    #[test]
    fn the_board_counts_on_the_grid_of_the_timebase() {
        for (board, grid) in [
            (clock::GRID_HZ, Grid::TICKS_PER_SECOND),
            (clock::CPU, Grid::CPU_CLOCK),
            (clock::VIDEO, Grid::VIDEO_CLOCK),
            (clock::LINE, Grid::LINE),
            (clock::FIELD, Grid::FIELD),
            (clock::SOUND, Grid::SOUND_CLOCK),
            (clock::FM_SAMPLE, Grid::FM_SAMPLE),
            (clock::PCM_SAMPLE, Grid::PCM_SAMPLE),
            (clock::TIMER, Grid::TIMER_CLOCK),
            (clock::SERIAL_TIMER, Grid::SERIAL_TIMER_CLOCK),
            (clock::MICROSECOND, Grid::MICROSECOND),
            (clock::CD_SECTOR, Grid::DISC_SECTOR),
            (top_marty::mixer::PAIR, Grid::HOST_SAMPLE),
        ] {
            assert_eq!(board, grid);
        }
    }
}
