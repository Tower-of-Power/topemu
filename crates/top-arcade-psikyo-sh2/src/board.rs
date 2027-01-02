// SPDX-License-Identifier: MPL-2.0
//! The boards and their event loop. They differ in the addresses of their
//! devices, see `map`, in the raster and, on PS4, in the video chip.
//!
//! # Behaviour and quirks
//! 1. The loop goes from event to event. Between two of them the CPU runs
//!    alone. The events are the end of an access that could not be settled
//!    inside the call, the entry to vertical blank, a start of the DMAC, a
//!    timer that wakes or resets the CPU, a timer of the sound chip that
//!    interrupts, and the cut of the caller.
//! 2. Extra stops change nothing, so the result does not depend on how a
//!    caller divides the time.
//! 3. An access to an on-chip register ends its run, since a write there
//!    can move a timer or start the DMAC.
//! 4. The reset button reaches the CPU alone. Video, sound, EEPROM and
//!    interrupt requests keep their state (model, U-6503).
//! 5. Transfers of the DMAC that the serial port of the CPU asks for are
//!    not scheduled. No known game of these boards connects that port.
//! 6. The CPU filters a new level of its interrupt pins for five clocks.
//!    The loop visits each of them, since a CPU that sleeps does not ask to
//!    be called at the end of the filter.
//! 7. The loop also goes clock by clock from a press of the reset button to
//!    the clock where the CPU takes it. A beat that ends before then counts.
//! 8. PS4 drives two monitors next to each other. Head 0 is the left one,
//!    with players 1 and 2, coins 1 and 2 and service switch 1. Head 1 is the
//!    right one, with players 3 and 4, coins 3 and 4 and service switch 2.
//!    This comes from names and comments of the comparison alone \[1], not
//!    from a cabinet (U-6534).
//!
//! # Known unknowns
//! U-6503 reset, U-6532 the EEPROM and U-6534 monitors and seats of PS4.
//!
//! # References
//! - `docs/research/psikyo-sh2/plan.md` §3, scheduling.
//! - \[1] MAME 0.289, `src/mame/psikyo/psikyo4.cpp:323-348,375,423-432,
//!   534-557`, by `docs/research/psikyo-sh2/README.md` §§4, 7.

use crate::{
    Config, Event, Pending, Profile, VideoCounters,
    bus::{Counters, Io, Media, Slot},
    clock::LOCAL,
    input::{Contacts, Region},
    map::Map,
};
use alloc::vec::Vec;
use core::num::NonZeroU8;
use top_bus::{Limit, Master};
use top_eeprom_93c46::{Eeprom93c56, Timing};
use top_sh7604::{
    Inputs, Sh7604,
    isa::{IsaHypotheses, Registers},
};
use top_state::{MemBlock, MemClass, MemId};
use top_ymf278b::Ymf278b;

const MIB: usize = 1 << 20;

/// Longest program times of a 93C56C at 5 V, in CPU clocks: 2, 2, 15 and
/// 6 ms. The fitted part is unknown (U-6532).
pub(crate) const SERIAL: Timing = Timing {
    write: 57_273,
    erase: 57_273,
    write_all: 429_545,
    erase_all: 171_818,
};

/// Clocks until the CPU trusts a new level of its interrupt pins.
const FILTER: u64 = 5;

pub(crate) const CPU: top_sh7604::Config = top_sh7604::Config {
    master: 0,
    io_bus_wait: true,
    frt_access_clocks: [11; 4],
    standby_wake_clocks: [0; 8],
    stopped_mac_reads: true,
    isa: IsaHypotheses {
        reverse_mac_bus: false,
        macw_overflow_flag: false,
        untaken_slot: false,
    },
    load_source_stalls: false,
    early_mac: false,
    rte_id_stall: false,
    purge_resets_lru: false,
    purge_read: None,
    array_mirrors: false,
    prefetch: false,
    rte_overrun: false,
    no_branch_overrun: false,
    split_slot: false,
    squash_redirect_fetch: false,
    external_vectors: false,
    resample_vector: false,
    manual_reset: false,
    warm_restart_vectors: false,
    watchdog_pin: false,
    serial_link: false,
    external_break: false,
    odd_vectors: [64, 65, 66, 67, 68, 69, 70, 71],
    irl_samples: NonZeroU8::MIN,
    divide_floor: false,
    divide_partial: [0; 2],
};

const POWER: Registers = Registers {
    r: [0; 16],
    pc: 0,
    sr: 0xf0,
    pr: 0,
    gbr: 0,
    vbr: 0,
    mach: 0,
    macl: 0,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoardError {
    /// The program is not 1 MiB long.
    Program,
    /// The auxiliary ROM does not fit its socket.
    Auxiliary,
}

/// A board from power-on.
pub struct Board {
    pub(crate) config: Config,
    pub(crate) cpu: Sh7604,
    /// Host choice, never saved.
    balanced: bool,
    pub(crate) io: Io,
}

impl Board {
    /// `seed` is the EEPROM as the cabinet holds it at power-on.
    ///
    /// # Errors
    /// Refuses ROMs that do not fit their sockets.
    pub fn new(
        profile: Profile,
        media: Media,
        seed: &[u8; 256],
        region: Region,
    ) -> Result<Self, BoardError> {
        let map = Map::of(profile.board());
        if media.program.len() != MIB {
            return Err(BoardError::Program);
        }
        if media.auxiliary.len() > map.auxiliary_len as usize {
            return Err(BoardError::Auxiliary);
        }
        let id = |device| MemId {
            path: [device, 0, 0, 0],
            key: 1,
        };
        let io = Io::new(
            profile,
            map,
            region,
            media,
            MemBlock::new(id(1), MemClass::Volatile, MIB),
            Eeprom93c56::new(id(5), SERIAL, seed),
        );
        let mut cpu = Sh7604::new(CPU, [2, 0, 0, 0], POWER);
        cpu.set_fast_paths(false);
        Ok(Self {
            config: Config { profile, region },
            cpu,
            balanced: false,
            io,
        })
    }

    #[must_use]
    pub const fn profile(&self) -> Profile {
        self.config.profile
    }

    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.io.regs.tick
    }

    /// Process every event before `tick`. A tick in the past does nothing.
    pub fn run_to(&mut self, tick: u64) {
        self.io.sound.clear();
        if tick <= self.tick() {
            return;
        }
        let cut = self.io.clock.clock_from(tick);
        // The clock where the last call stopped is always visited. That is
        // an extra stop at most, and it takes in a press of the reset button.
        let mut next = self.io.clock.clock_from(self.tick());
        while next < cut {
            next = self.visit(next, cut);
        }
        // Beats and rows before the cut that nobody had to wait for.
        if let Some(last) = cut.checked_sub(1) {
            self.io.settle(last);
        }
        self.io.draw(tick);
        self.io.cut_sound(tick);
        self.io.regs.tick = tick;
    }

    /// Output at 48 kHz that the last call of `run_to` finished: the tick in
    /// which a sample ends, and its left and right half.
    #[must_use]
    pub fn samples(&self) -> &[(u64, [i16; 2])] {
        self.io.sound.samples()
    }

    #[must_use]
    pub const fn sound_chip(&self) -> &Ymf278b {
        self.io.sound.chip()
    }

    /// Beats from the current tick on read these contacts, as far as the
    /// harness has them and lets them close.
    pub fn set_contacts(&mut self, contacts: Contacts) {
        let harness = self.config.profile.harness();
        self.io
            .set_contacts(contacts.through(harness, self.contacts()));
    }

    /// Press and release the reset button at the current tick.
    pub fn reset(&mut self) {
        let clock = self.io.clock.clock_from(self.tick());
        self.io.press_reset(clock);
    }

    /// The Proved paths of the processor are on.
    #[must_use]
    pub const fn balanced(&self) -> bool {
        self.balanced
    }

    /// Turn the Proved paths on or off at any cut. The guest cannot tell.
    pub fn set_balanced(&mut self, on: bool) {
        self.balanced = on;
        self.cpu.set_fast_paths(on);
        self.cpu.set_wait_skip(on);
    }

    #[must_use]
    pub const fn cpu(&self) -> &Sh7604 {
        &self.cpu
    }

    #[must_use]
    pub fn work_ram(&self) -> &[u8] {
        self.io.work.bytes()
    }

    /// The 32 banks of a PS6406B, or the objects of a PS6807.
    #[must_use]
    pub fn video_banks(&self) -> &[u8] {
        self.io.video.banks()
    }

    /// Object memory as the chip took them at the last vertical blank.
    #[must_use]
    pub fn captured_objects(&self) -> &[u8] {
        self.io.video.captured()
    }

    /// Rows of 320 dots, red, green and blue, before the monitor is turned.
    /// On PS4 a row has the line of head 0 and then the one of head 1.
    /// Dots that the beam has not reached yet are from the field before. At
    /// an entry to vertical blank the whole picture is from one field.
    #[must_use]
    pub fn frame_rgb(&self) -> &[u8] {
        self.io.video.frame()
    }

    #[must_use]
    pub const fn contacts(&self) -> Contacts {
        self.io.regs.contacts()
    }

    #[must_use]
    pub const fn video_counters(&self) -> VideoCounters {
        self.io.video.counters()
    }

    #[must_use]
    pub fn eeprom(&self) -> &[u8] {
        self.io.eeprom.bytes()
    }

    /// Requests that hold the interrupt pins.
    #[must_use]
    pub const fn pending(&self) -> Pending {
        self.io.regs.pending
    }

    #[must_use]
    pub const fn counters(&self) -> Counters {
        self.io.counters
    }

    /// Start or stop the trace. It never changes the board.
    pub fn record(&mut self, on: bool) {
        self.io.trace = on.then(Vec::new);
    }

    /// Events since the last call, each with its tick. Events of different
    /// owners at one tick can be out of order.
    pub fn take_trace(&mut self) -> Vec<(u64, Event)> {
        self.io
            .trace
            .as_mut()
            .map(core::mem::take)
            .unwrap_or_default()
    }

    /// Process the events of one clock and run the CPU up to the next one,
    /// which is returned.
    fn visit(&mut self, clock: u64, cut: u64) -> u64 {
        self.io.counters.visits += 1;
        self.io.settle(clock);
        self.io.now = clock;
        let inputs = self.io.pins();
        self.watchdog(clock, &inputs);
        self.cpu.skip_to(clock * LOCAL);
        self.dma(clock, &inputs);
        loop {
            let until = self.horizon(clock, cut, &inputs);
            self.run_cpu(until, &inputs);
            // A write to an on-chip register moved it back to this clock.
            if self.io.until > clock {
                break;
            }
        }
        let access = self.io.regs.slots[0].map_or(u64::MAX, Slot::due);
        let wake = self.cpu.dormant_deadline().div_ceil(LOCAL);
        self.io.until.min(access).min(wake).max(clock + 1)
    }

    fn run_cpu(&mut self, until: u64, inputs: &Inputs) {
        self.io.until = until;
        let limit = Limit {
            until: until * LOCAL,
            steps: u32::MAX,
        };
        self.cpu.run(&mut self.io, inputs, limit);
    }

    /// First clock that the CPU may not reach in this visit.
    fn horizon(&self, clock: u64, cut: u64, inputs: &Inputs) -> u64 {
        let regs = &self.io.regs;
        let after = clock + 1;
        if clock < regs.level_since + FILTER || self.cpu.external_reset_pending(inputs) {
            return after;
        }
        let dma = if let Some(slot) = regs.slots[1] {
            slot.due()
        } else if regs.waiting[1] {
            // An access of the CPU ends the hold, and it is visited.
            if regs.hold { u64::MAX } else { regs.free }
        } else {
            self.cpu
                .next_dma_start(after * LOCAL)
                .map_or(u64::MAX, |at| at.div_ceil(LOCAL))
        };
        let watchdog = self
            .cpu
            .next_watchdog_event()
            .map_or(u64::MAX, |at| at.div_ceil(LOCAL));
        cut.min(self.io.blank_at)
            .min(self.io.sound.irq_at())
            .min(dma)
            .min(watchdog)
            .max(after)
    }

    fn watchdog(&mut self, clock: u64, inputs: &Inputs) {
        let now = clock * LOCAL;
        if self.cpu.next_watchdog_event().is_none_or(|at| at > now) {
            return;
        }
        let bsc = self.io.regs.bsc;
        self.io.until = clock + 1;
        if self.cpu.service_watchdog(&mut self.io, inputs, now)
            && self.cpu.state().peripherals.watchdog_reset_is_manual()
        {
            // The bus dropped the bus controller, as in any other reset.
            self.io.regs.bsc = bsc;
        }
    }

    fn dma(&mut self, clock: u64, inputs: &Inputs) {
        if let Some(slot) = self.io.regs.slots[1] {
            if slot.due() > clock {
                return;
            }
            self.step_dma(clock);
        }
        // Between two units the bus goes to a CPU that waits for it.
        if self.io.regs.waiting[0] && !self.cpu.dma_retains_bus() {
            self.run_cpu(clock + 1, inputs);
        }
        let now = clock * LOCAL;
        if self.io.regs.waiting[1] || self.cpu.next_dma_start(now).is_some_and(|at| at <= now) {
            self.step_dma(clock);
        }
    }

    fn step_dma(&mut self, clock: u64) {
        self.io.until = clock + 1;
        let limit = Limit {
            until: (clock + 1) * LOCAL,
            steps: 1,
        };
        self.cpu.run_dma_at(&mut self.io, 1, limit, clock * LOCAL);
    }
}
