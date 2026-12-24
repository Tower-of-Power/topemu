// SPDX-License-Identifier: MPL-2.0
//! Saved state of the board: one scalar instance per unit on the paths of
//! ADR-0054 §3. The processor's instance goes between the board's and the
//! on-chip devices' when it is on main.

use top_bus::RecordPhase;
use top_cdi::slave::{POINTER_MAX_X, POINTER_MAX_Y};
use top_cdic::Cdic;
use top_m48t08::M48t08;
use top_mcd212::{Mcd212, Mcd212State};
use top_scc68070::Peripherals;
use top_state::{
    MemBlock, Pod, StateError, Stateful,
    file::{self, Schema, Visitor},
};
use top_time::{CdiTimebase, DomainId, Time};

use crate::board::{
    self, Attenuator, BOARD_PATH, Board, POLL_PERIOD, Pointer, SLAVE_PERIOD, SlaveUnit, Target,
    Wires,
};

const ON_CHIP_PATH: [u8; 4] = [1, 1, 0, 0];
const VIDEO_PATH: [u8; 4] = [2, 0, 0, 0];
const DISC_PATH: [u8; 4] = [3, 0, 0, 0];
const SLAVE_PATH: [u8; 4] = [4, 0, 0, 0];
const POINTER_PATHS: [[u8; 4]; 2] = [[4, 1, 0, 0], [4, 2, 0, 0]];
const BATTERY_PATH: [u8; 4] = [5, 0, 0, 0];
const AUDIO_PATH: [u8; 4] = [7, 0, 0, 0];

/// Every scalar of the board, one instance per unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardScalars {
    #[id(1)]
    wires: Wires,
    #[id(2)]
    on_chip: Peripherals,
    #[id(3)]
    video: Mcd212State,
    #[id(4)]
    disc: top_cdic::State,
    #[id(5)]
    slave: SlaveUnit,
    #[id(6)]
    pointer_one: Pointer,
    #[id(7)]
    pointer_two: Pointer,
    #[id(8)]
    battery: top_m48t08::Time,
    #[id(9)]
    audio: Attenuator,
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(wires, BOARD_PATH, *b"CIBD", 2);
        $visit!(on_chip, ON_CHIP_PATH, *b"CICH", 1);
        $visit!(video, VIDEO_PATH, Mcd212::CHUNK, Mcd212::VERSION);
        $visit!(disc, DISC_PATH, Cdic::CHUNK, Cdic::VERSION);
        $visit!(slave, SLAVE_PATH, *b"CISL", 1);
        $visit!(pointer_one, POINTER_PATHS[0], *b"CIPT", 1);
        $visit!(pointer_two, POINTER_PATHS[1], *b"CIPT", 1);
        $visit!(battery, BATTERY_PATH, M48t08::CHUNK, M48t08::VERSION);
        $visit!(audio, AUDIO_PATH, *b"CIAU", 1);
    };
}

/// Periods that are over before an exclusive cut.
const fn passed(cut: u64, period: u64) -> u64 {
    cut.saturating_sub(1) / period
}

impl Board {
    #[must_use]
    pub fn scalars(&self) -> BoardScalars {
        let mut battery = top_m48t08::Time::default();
        self.battery.save_scalars(&mut battery);
        let mut disc = top_cdic::State::RESET;
        self.cdic.save_scalars(&mut disc);
        let [pointer_one, pointer_two] = self.pointers;
        BoardScalars {
            wires: self.wires,
            on_chip: self.chip,
            video: *self.video.state(),
            disc,
            slave: self.slave,
            pointer_one,
            pointer_two,
            battery,
            audio: self.attenuator,
        }
    }

    /// Takes scalars that [`Self::validate_cut`] accepted.
    pub fn load_scalars(&mut self, s: &BoardScalars) {
        self.wires = s.wires;
        self.chip = s.on_chip;
        self.video.load_scalars(&s.video);
        self.cdic.load_scalars(&s.disc);
        self.slave = s.slave;
        self.pointers = [s.pointer_one, s.pointer_two];
        self.battery.load_scalars(&s.battery);
        self.attenuator = s.audio;
    }

    /// Whether this board can hold these scalars at an exclusive cut.
    ///
    /// # Errors
    ///
    /// Refuses values that no run of this board reaches.
    pub fn validate_cut(&self, s: &BoardScalars, cut: Time) -> Result<(), StateError> {
        Mcd212::validate(&s.video, &())?;
        Cdic::validate(&s.disc, &())?;
        M48t08::validate(&s.battery, &())?;
        if cut.domain != DomainId::Cdi || !self.timebase().is_live(cut) {
            return Err(StateError::InvalidScalar);
        }
        // An event before the cut would never come.
        let grid = self.timebase();
        let at = &s.wires.at;
        let mut video = Mcd212::new();
        video.load_scalars(&s.video);
        let wires = self.wires_valid(&s.wires, cut.edge)
            && board::next_line(grid, &video, at.video) >= cut.edge
            && board::next_serial(grid, &s.on_chip, at.serial).is_none_or(|at| at >= cut.edge)
            && board::next_answer(&s.slave.messages, at.slave).is_none_or(|at| at >= cut.edge);
        let (x, y) = s.slave.messages.pointer();
        let idle = |pointer: &Pointer| pointer.connected || *pointer == Pointer::default();
        if wires
            && x <= POINTER_MAX_X
            && y <= POINTER_MAX_Y
            && idle(&s.pointer_one)
            && idle(&s.pointer_two)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn wires_valid(&self, wires: &Wires, cut: u64) -> bool {
        let grid = self.timebase();
        let clock = grid.processor_clock();
        let at = &wires.at;
        // The grids run by themselves; the other devices may lag behind.
        let positions = at.timer == passed(cut, grid.timer_tick())
            && at.sector == passed(cut, CdiTimebase::DISC_SECTOR)
            && at.poll == passed(cut, POLL_PERIOD)
            && at.second == passed(cut, CdiTimebase::TICKS_PER_SECOND)
            && at.video <= passed(cut, grid.video_crystal())
            // The number has room to grow.
            && at.field <= u64::MAX / 2
            && at.serial <= passed(cut, clock)
            && at.slave <= passed(cut, SLAVE_PERIOD);
        let record = &wires.transaction;
        let due = |end: Option<u64>| end.is_none_or(|end| end >= cut && end % clock == 0);
        let cycle = record.is_valid()
            && match record.phase() {
                RecordPhase::Idle => true,
                RecordPhase::Posted => wires.dma_cycle.is_some(),
                RecordPhase::Granted => {
                    Target::from_id(record.target()).is_some()
                        && due(record.pending_effect())
                        && wires.dma_cycle.is_none()
                        && !wires.locked
                }
                // The processor takes a result on the tick it appears.
                RecordPhase::Effected => false,
            };
        let reset = &wires.reset;
        let release = match wires.release {
            Some(release) => {
                reset.level == 1 && reset.released.is_none() && release >= cut && due(Some(release))
            }
            None => reset.level == 0,
        };
        positions
            && cycle
            && release
            && reset.since % clock == 0
            && wires.ipl.level <= 7
            && wires.ipl.since <= cut
            && wires
                .dma_cycle
                .is_none_or(|cycle| due(cycle.end) && wires.dma_request.is_some())
    }

    /// Gives each instance to a state file visitor, in path order.
    ///
    /// # Errors
    ///
    /// Returns the visitor's error.
    pub fn visit<V: Visitor>(s: &mut BoardScalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut s.$field,
                )?;
            };
        }
        instances!(visit);
        Ok(())
    }

    /// The memories, in the order of their identities.
    pub fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.dram.iter().for_each(&mut f);
        self.cdic.blocks(&mut f);
        self.battery.blocks(&mut f);
    }

    pub fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.dram.iter_mut().for_each(&mut f);
        self.cdic.blocks_mut(&mut f);
        self.battery.blocks_mut(&mut f);
    }
}
