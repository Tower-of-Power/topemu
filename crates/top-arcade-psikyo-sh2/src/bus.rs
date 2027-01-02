// SPDX-License-Identifier: MPL-2.0
//! External bus, chip selects and interrupt pins of a board. The addresses
//! of the devices are in `map`.
//!
//! # Interrupt control
//! Byte 1 written with bits 7 and 6 clear releases level 4. A read feeds the
//! supervisor on PS3-V1. Single-source \[1].
//!
//! # Behaviour and quirks
//! 1. All times here are CPU clocks from power-on. Every event of the board
//!    falls on one: a start of the beam acts at the first clock at or after
//!    its tick.
//! 2. An access is cut into beats as wide as its port (`bsc`). Each beat
//!    has its effect once, at its last clock. The CPU gets the data with
//!    the last beat.
//! 3. An access of the CPU that ends before the next event of the board is
//!    settled inside the call. The others wait in a slot and the board
//!    visits their end. Both ways give the same times and effects.
//! 4. The DMAC and the CPU share the bus. The CPU keeps it from the first
//!    to the last beat of a line fill and between the two halves of TAS.
//!    The DMAC keeps it while a unit or a burst lasts. Official \[2].
//! 5. Nothing drives an address without a device. It reads 0 and is
//!    counted (model, U-6501).
//! 6. The write that acknowledges vertical blank needs its own byte lane.
//!    Reads of that register return 0 (model, U-6502).
//! 7. Each byte of a beat to the YMF278B is an access to its own port, in
//!    rising order. See `sound`.
//! 8. A write to the sample banks of PS4 needs the lanes of the selectors
//!    that it changes. The sound chip runs with the old pages up to the end
//!    of the beat. A page past the fitted ROMs leaves its selector as it
//!    was (model, U-6523).
//!
//! # Known unknowns
//! U-6501 waits and arbitration, U-6502 interrupt control, U-6503 supervisor,
//! U-6532 program times of the EEPROM.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §§1, 2, 7.
//! - \[2] Hitachi SH7604 hardware manual ADE-602-085C §§7, 9.
//! - Microchip DS21794F, table 1-2, program times of a 93C56C.
//! - `docs/research/psikyo-sh2/plan.md` §3.

use crate::{
    Beam, BoardKind, Clock, Event, Harness, Irq, Pending, Profile,
    bsc::Bsc,
    clock::LOCAL,
    display::Display,
    input::{Contacts, Region},
    map::{Map, Target, physical},
    picture::WIDTH,
    sound::{PAGES, Rom, Sound},
};
use alloc::{boxed::Box, vec::Vec};
use top_bus::{
    Access, AsyncIn, Bus, Cycle, CycleKind, CycleStatus, Finish, Hold, Received, SampleAt, Size,
};
use top_eeprom_93c46::Eeprom93c56;
use top_sh7604::{Inputs, ProcessorRequest, ProcessorTime, Scalars};
use top_state::{MemBlock, pod_struct};

const CPU: usize = 0;
const DMA: usize = 1;
/// No access has left an area selected.
const NO_AREA: u8 = 4;
/// More clocks than any access or wait for a grant takes.
pub(crate) const AHEAD: u64 = 4096;

/// Amount of work done. It never feeds back into the board, and it does not
/// include the passes of a wait loop that the CPU skipped.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Counters {
    /// Stops of the event loop, caller cuts included.
    pub visits: u64,
    /// External accesses of the CPU settled inside the call.
    pub inline: u64,
    /// External accesses of the CPU that waited in a slot.
    pub deferred: u64,
    /// Beats on the external pins.
    pub beats: u64,
    /// Accesses of the DMAC.
    pub dma: u64,
    /// Clocks that the CPU waited for a grant.
    pub waits: u64,
    /// Rises of the level on the interrupt pins.
    pub interrupts: u64,
    /// Reads that feed the supervisor.
    pub feeds: u64,
    /// Beats to addresses without a device.
    pub unmapped: u64,
    /// Entries to vertical blank.
    pub fields: u64,
}

/// ROMs as the loader assembles them.
pub struct Media {
    /// Exactly 1 MiB.
    pub program: Box<[u8]>,
    /// At most 1 MiB on PS3-V1, 512 KiB on PS5 and PS5V2 and 2 MiB on PS4.
    /// Empty when the socket is.
    pub auxiliary: Box<[u8]>,
    pub graphics: Box<[u8]>,
    pub samples: Box<[u8]>,
}

/// An access that owns a port and has not been delivered yet.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Slot {
    sequence: u32,
    kind: CycleKind,
    address: u32,
    size: u8,
    width: u8,
    /// Beats that had their effect.
    done: u8,
    /// Inside the SH7604, without external pins.
    local: bool,
    /// Each beat can move an interrupt pin.
    watched: bool,
    data: u32,
    start: u64,
    first: u16,
    rest: u16,
}

pod_struct!(Slot {
    1 => sequence: u32,
    2 => kind: CycleKind,
    3 => address: u32,
    4 => size: u8 => 1..5,
    5 => width: u8 => 1..5,
    6 => done: u8 => 0..5,
    7 => local: bool,
    8 => watched: bool,
    9 => data: u32,
    10 => start: u64,
    11 => first: u16 => 1..13,
    12 => rest: u16 => 0..13,
});

impl Slot {
    const fn beats(self) -> u8 {
        self.size / self.width
    }

    fn beat_end(self, beat: u8) -> u64 {
        self.start + u64::from(self.first) + u64::from(beat) * u64::from(self.rest)
    }

    fn end(self) -> u64 {
        self.beat_end(self.beats() - 1)
    }

    /// Clock at which the board has to look at it.
    pub(crate) fn due(self) -> u64 {
        if self.watched && self.done < self.beats() {
            self.beat_end(self.done)
        } else {
            self.end()
        }
    }

    fn granted(self) -> Access {
        let end = Some(self.end() * LOCAL);
        Access::Granted(top_bus::Timing {
            grant: self.start * LOCAL,
            sample: SampleAt::None,
            effect: end,
            end,
        })
    }

    fn cycle(self) -> Cycle {
        let end = self.end() * LOCAL;
        Cycle {
            grant: self.start * LOCAL,
            sample: SampleAt::None,
            effect: end,
            end,
            data: self.data,
            status: CycleStatus::Ok,
        }
    }

    /// Whether this is what the board keeps at a cut for a request that it
    /// granted.
    fn valid(self, r: &ProcessorRequest, next: u64, cut: u64, map: &Map) -> bool {
        let widths = self.width.is_power_of_two()
            && self.size.is_power_of_two()
            && self.width <= self.size
            && self.done <= self.beats();
        if !widths || self.start > cut + AHEAD {
            return false;
        }
        let end = self.end();
        let same = self.sequence == r.seq
            && self.kind == r.kind
            && self.address == r.addr
            && self.size == r.size as u8
            && self.local == internal(r.kind)
            && self.start * LOCAL >= r.request.edge;
        if !same || end < cut || end * LOCAL != next {
            return false;
        }
        if self.local {
            return !self.watched
                && self.width == self.size
                && (self.done, self.rest) == (0, 0)
                && self.first == register_clocks(r.addr, r.data, r.kind)
                && self.data == r.data;
        }
        let settled = (0..self.beats()).filter(|&beat| self.beat_end(beat) < cut);
        // A read holds the lanes that it has seen and nothing else.
        let seen = {
            let all = u32::MAX >> (32 - 8 * u32::from(self.size));
            let missing = 8 * u32::from(self.size - self.done * self.width);
            all & u32::MAX.checked_shl(missing).unwrap_or(0)
        };
        self.rest != 0
            && settled.count() == usize::from(self.done)
            && self.watched == map.watched(physical(r.addr))
            && if r.kind.is_write() {
                self.data == r.data
            } else {
                self.data & !seen == 0
            }
    }
}

/// Registers of the board outside its chips.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Registers {
    /// Where the last call stopped. Everything there is still pending.
    pub tick: u64,
    /// Accesses in progress of the CPU and the DMAC.
    pub slots: [Option<Slot>; 2],
    /// Requests of both that found the bus taken.
    pub waiting: [bool; 2],
    /// The CPU keeps the bus for the next beat of a fill or of TAS.
    pub hold: bool,
    /// Clock from which the external bus is free.
    pub free: u64,
    /// Area and direction of the last access, for the idle clocks.
    area: u8,
    read: bool,
    pub bsc: Bsc,
    pub pending: Pending,
    /// Level on the pins, when it changed and how many times.
    level: u8,
    pub level_since: u64,
    level_id: u64,
    /// Presses of the reset button and the clock of the last one.
    reset_id: u64,
    reset_since: u64,
    pub contacts: Contacts,
    /// Page of each sample window and the columns of the Mahjong panels that
    /// the board drives. Only PS4 can change them.
    pub pages: [u8; 4],
    pub select: u8,
}

pod_struct!(Registers {
    1 => tick: u64,
    2 => slots: [Option<Slot>; 2],
    3 => waiting: [bool; 2],
    4 => hold: bool,
    5 => free: u64,
    6 => area: u8 => 0..5,
    7 => read: bool,
    8 => bsc: Bsc,
    9 => pending: Pending,
    10 => level: u8,
    11 => level_since: u64,
    12 => level_id: u64,
    13 => reset_id: u64,
    14 => reset_since: u64,
    15 => contacts: Contacts,
    16 => pages: [u8; 4],
    17 => select: u8,
});

/// Everything on the far side of the CPU pins.
pub(crate) struct Io {
    pub clock: Clock,
    beam: Beam,
    lines: u64,
    /// Next start of the beam, its clock and the clock of the next blank.
    /// All three follow from the tick.
    line: u64,
    line_at: u64,
    pub blank_at: u64,
    map: Map,
    harness: Harness,
    region: Region,
    pub media: Media,
    pub work: MemBlock,
    pub video: Display,
    pub sound: Sound,
    pub eeprom: Eeprom93c56,
    pub regs: Registers,
    pub counters: Counters,
    pub trace: Option<Vec<(u64, Event)>>,
    /// Clock of the visit in progress and the first one that it may not
    /// reach. Rebuilt by each visit.
    pub now: u64,
    pub until: u64,
}

/// Big-endian load. Bytes past the end read 0.
pub(crate) fn load(bytes: &[u8], index: usize, width: u8) -> u32 {
    let Some(bytes) = bytes.get(index..index + usize::from(width)) else {
        return 0;
    };
    match *bytes {
        [a, b, c, d] => u32::from_be_bytes([a, b, c, d]),
        [a, b] => u32::from(u16::from_be_bytes([a, b])),
        [a] => u32::from(a),
        _ => 0,
    }
}

pub(crate) fn store(block: &mut MemBlock, index: usize, width: u8, value: u32) {
    let bytes = value.to_be_bytes();
    let written = block.write(index, &bytes[4 - usize::from(width)..]);
    debug_assert!(written);
}

/// Lanes of a register of 32 bits that a beat reads.
fn lanes(register: u32, address: u32, width: u8) -> u32 {
    load(&register.to_be_bytes(), (address & 3) as usize, width)
}

/// Byte `lane` of a register of 32 bits, if a beat writes it.
fn lane(address: u32, width: u8, value: u32, lane: u32) -> Option<u8> {
    let last = (address & 3) + u32::from(width) - 1;
    (address & 3..=last)
        .contains(&lane)
        .then(|| (value >> (8 * (last - lane))).to_le_bytes()[0])
}

const fn internal(kind: CycleKind) -> bool {
    matches!(kind, CycleKind::IoRead | CycleKind::IoWrite)
}

/// Clocks of an on-chip register. Official \[2].
fn register_clocks(address: u32, data: u32, kind: CycleKind) -> u16 {
    match address {
        0xffff_fe00..=0xffff_fe19 | 0xffff_fe80..=0xffff_fe83 => 11,
        0xffff_fe92 if kind.is_write() && data & 16 != 0 => 5,
        0xffff_fe60..=0xffff_fe68 | 0xffff_fe91..=0xffff_fe92 | 0xffff_fee0..=0xffff_fee4 => 4,
        _ => 3,
    }
}

/// Whether an on-chip write can move a deadline that the board plans with.
/// The division unit and the cache control cannot.
const fn replans(address: u32) -> bool {
    !matches!(address, 0xffff_ff00..=0xffff_ff3f | 0xffff_fe92)
}

impl Registers {
    const fn power() -> Self {
        Self {
            tick: 0,
            slots: [None; 2],
            waiting: [false; 2],
            hold: false,
            free: 0,
            area: NO_AREA,
            read: false,
            bsc: Bsc::POWER,
            pending: Pending::NONE,
            level: 0,
            level_since: 0,
            level_id: 0,
            reset_id: 0,
            reset_since: 0,
            contacts: Contacts::NONE,
            pages: PAGES,
            select: 0,
        }
    }

    pub(crate) const fn contacts(&self) -> Contacts {
        self.contacts
    }

    /// Whether a board can have these selectors.
    pub(crate) fn selects(&self, board: BoardKind) -> bool {
        match board {
            BoardKind::Ps4 => self.pages.iter().all(|&page| page < 16),
            _ => (self.pages, self.select) == (PAGES, 0),
        }
    }

    /// Whether these can be the registers at a cut of this CPU. The contacts
    /// depend on the harness, which the caller knows.
    pub(crate) fn valid(&self, cpu: &Scalars, cut: u64, map: &Map) -> bool {
        let mut external = 0;
        for (master, pending) in cpu.pending_transfers().into_iter().enumerate() {
            let waiting = self.waiting[master];
            let Some(p) = pending else {
                if waiting || self.slots[master].is_some() {
                    return false;
                }
                continue;
            };
            let r = &p.req;
            let kind = match r.kind {
                CycleKind::Read | CycleKind::Write => true,
                CycleKind::Fetch
                | CycleKind::RmwRead
                | CycleKind::RmwWrite
                | CycleKind::IoRead
                | CycleKind::IoWrite => master == CPU,
                CycleKind::Iack | CycleKind::Pin => false,
            };
            if !kind
                || usize::from(r.master) != master
                || r.addr % r.size as u32 != 0
                || r.request.edge % LOCAL != 0
                || waiting && p.granted
                || self.slots[master].is_some() != p.granted
            {
                return false;
            }
            if let Some(slot) = self.slots[master] {
                if !slot.valid(r, p.next, cut, map) || (master == DMA && slot.local) {
                    return false;
                }
                if !slot.local {
                    external += 1;
                    if self.free != slot.end() {
                        return false;
                    }
                }
            }
        }
        let since = self.level_since.max(self.reset_since);
        external < 2
            && self.free <= cut + AHEAD
            && (!self.read || self.area != NO_AREA)
            && self.level == self.pending.level()
            && since <= cut
            && (self.reset_id != 0 || self.reset_since == 0)
    }
}

impl Io {
    pub(crate) fn new(
        profile: Profile,
        map: Map,
        region: Region,
        media: Media,
        work: MemBlock,
        eeprom: Eeprom93c56,
    ) -> Self {
        let raster = profile.raster();
        let (clock, beam) = (Clock::new(raster), Beam::new(raster));
        let lines = u64::from(raster.lines());
        let mut io = Self {
            clock,
            beam,
            lines,
            line: 0,
            line_at: 0,
            blank_at: 0,
            map,
            harness: profile.harness(),
            region,
            media,
            work,
            video: Display::new(profile.board(), raster),
            sound: Sound::new(clock, raster.screens() == 2),
            eeprom,
            regs: Registers::power(),
            counters: Counters::default(),
            trace: None,
            now: 0,
            until: 0,
        };
        io.resume();
        io
    }

    /// Rebuild what follows from the registers and the memories.
    pub(crate) fn resume(&mut self) {
        let cut = self.clock.clock_from(self.regs.tick);
        let past = cut
            .checked_sub(1)
            .map_or(0, |last| self.clock.tick_of_clock(last) + 1);
        // Power-on is the start of line 0.
        self.line = self.beam.pending(past).max(1);
        let at = |line| self.clock.clock_from(self.beam.start(line));
        self.line_at = at(self.line);
        self.blank_at = at(self.line.next_multiple_of(self.lines));
        let passed = self.passed(self.regs.tick);
        self.video.resume(passed);
    }

    pub(crate) fn set_contacts(&mut self, contacts: Contacts) {
        self.regs.contacts = contacts;
    }

    pub(crate) fn press_reset(&mut self, clock: u64) {
        self.regs.reset_id += 1;
        self.regs.reset_since = clock;
    }

    /// Pins that the CPU reads from this visit on.
    pub(crate) fn pins(&self) -> Inputs {
        let regs = &self.regs;
        let reset = regs.reset_since * LOCAL;
        Inputs {
            external_break: Inputs::BREAK_LOW,
            reset: AsyncIn {
                level: 0,
                edge_id: regs.reset_id,
                since: reset,
                released: (regs.reset_id != 0).then_some(reset),
            },
            nmi: Inputs::NMI_HIGH,
            irl: Received {
                level: 15 ^ regs.level,
                since: regs.level_since * LOCAL,
                edge_id: regs.level_id,
            },
        }
    }

    fn emit(&mut self, clock: u64, event: Event) {
        if let Some(trace) = &mut self.trace {
            trace.push((self.clock.tick_of_clock(clock), event));
        }
    }

    /// Settle everything up to a clock, that clock included, in the order
    /// of `Owner`.
    pub(crate) fn settle(&mut self, clock: u64) {
        for master in [CPU, DMA] {
            let Some(mut slot) = self.regs.slots[master] else {
                continue;
            };
            while !slot.local && slot.done < slot.beats() && slot.beat_end(slot.done) <= clock {
                self.beat(master, &mut slot);
            }
            self.regs.slots[master] = Some(slot);
        }
        self.settle_serial(clock + 1);
        if self.sound.irq_at() <= clock {
            self.run_sound(clock);
        }
        self.settle_beam(clock + 1);
        let level = self.regs.pending.level();
        if level != self.regs.level {
            self.counters.interrupts += u64::from(level > self.regs.level);
            self.regs.level = level;
            self.regs.level_since = clock;
            self.regs.level_id += 1;
            self.emit(clock, Event::Level(level));
        }
    }

    /// Settle the sound chip through a clock with the pages of now.
    fn run_sound(&mut self, clock: u64) {
        let rom = Rom::new(&self.media.samples, self.regs.pages);
        self.sound.run(clock, rom);
        self.take_sound_level();
    }

    /// Settle the output before the tick of a cut.
    pub(crate) fn cut_sound(&mut self, tick: u64) {
        let rom = Rom::new(&self.media.samples, self.regs.pages);
        self.sound.cut(tick, rom);
    }

    fn take_sound_level(&mut self) {
        self.regs.pending = self.regs.pending.with(Irq::Sound, self.sound.irq());
    }

    /// Finish a program cycle that ends before a clock. The EEPROM cannot
    /// move anything else, so it waits until somebody looks at it.
    fn settle_serial(&mut self, clock: u64) {
        if let Some(end) = self.eeprom.busy_until().filter(|&end| end < clock) {
            self.eeprom.advance(end);
            self.emit(end, Event::SerialCommit);
        }
    }

    /// Process the starts of the beam before a clock.
    pub(crate) fn settle_beam(&mut self, clock: u64) {
        while self.line_at < clock {
            let (line, at) = (self.line, self.line_at);
            if self.beam.enters_blank(line) {
                self.video.capture(&self.media.graphics);
                self.regs.pending = self.regs.pending.with(Irq::VerticalBlank, true);
                self.blank_at = self.clock.clock_from(self.beam.start(line + self.lines));
                self.counters.fields += 1;
                self.emit(at, Event::VerticalBlank);
            } else if let Some(row) = self.beam.row(line) {
                self.emit(at, Event::Row(row));
            }
            self.line = line + 1;
            self.line_at = self.clock.clock_from(self.beam.start(line + 1));
        }
    }

    /// Visible dots of this field before a board tick. The starts of the beam
    /// before it are settled. A line begins on a clock, but a dot can begin
    /// between two, so the tick of a cut is not rounded.
    fn passed(&self, tick: u64) -> usize {
        let line = self.line - 1;
        let Some(row) = self.beam.row(line) else {
            return 0;
        };
        let start = self.clock.clock_from(self.beam.start(line));
        let dots = self.beam.dots(tick - self.clock.tick_of_clock(start));
        usize::from(row) * WIDTH + usize::try_from(dots).unwrap_or(WIDTH).min(WIDTH)
    }

    /// Draw what the beam has passed at the tick of a cut. The starts before
    /// it are settled.
    pub(crate) fn draw(&mut self, tick: u64) {
        let passed = self.passed(tick);
        self.video.draw(&self.media.graphics, passed);
    }

    fn beat(&mut self, master: usize, slot: &mut Slot) {
        let at = slot.beat_end(slot.done);
        let offset = slot.done * slot.width;
        let address = physical(slot.address.wrapping_add(u32::from(offset)));
        let shift = 8 * u32::from(slot.size - offset - slot.width);
        let value = if slot.kind.is_write() {
            let value = (slot.data >> shift) & (u32::MAX >> (32 - 8 * u32::from(slot.width)));
            self.write(at, address, slot.width, value);
            value
        } else {
            let value = self.read(at, address, slot.width);
            slot.data |= value << shift;
            value
        };
        slot.done += 1;
        self.counters.beats += 1;
        if self.trace.is_some() {
            let event = Event::Strobe {
                master: u8::from(master == DMA),
                kind: slot.kind,
                address,
                size: match slot.width {
                    1 => top_bus::Size::Byte,
                    2 => top_bus::Size::Word,
                    _ => top_bus::Size::Long,
                },
                data: value,
            };
            self.emit(at, event);
        }
    }

    fn read(&mut self, at: u64, address: u32, width: u8) -> u32 {
        let index = (address & 0xf_ffff) as usize;
        match self.map.decode(address) {
            Target::Program => return load(&self.media.program, index, width),
            Target::Work => return load(self.work.bytes(), index, width),
            Target::Auxiliary => {
                let index = (address & 0x1f_ffff) as usize;
                return load(&self.media.auxiliary, index, width);
            }
            Target::Interrupts => {
                self.counters.feeds += u64::from(self.map.feeds);
                return 0;
            }
            Target::Window => {
                return self.video.window(&self.media.graphics, address, width);
            }
            Target::Video => {
                if let Some(value) = self.video.read(address & 0x7_ffff, width) {
                    return value;
                }
            }
            Target::Sound => {
                let mut value = 0;
                let rom = Rom::new(&self.media.samples, self.regs.pages);
                for port in (address.to_le_bytes()[0]..).take(usize::from(width)) {
                    let data = self.sound.read(at, port, rom);
                    value = value << 8 | u32::from(data);
                }
                self.take_sound_level();
                return value;
            }
            Target::Contacts => {
                let port = self.regs.contacts.port(self.harness, self.regs.select);
                return lanes(port[(address >> 2 & 1) as usize], address, width);
            }
            Target::Pads => {
                self.settle_serial(at);
                let serial = u32::from(self.eeprom.data_out()) << 28;
                let port = (self.region.port() | serial) >> (8 * self.map.pads_lane);
                return lanes(port, address, width);
            }
            Target::Banks | Target::Nothing => {}
        }
        self.counters.unmapped += 1;
        0
    }

    fn write(&mut self, at: u64, address: u32, width: u8, value: u32) {
        match self.map.decode(address) {
            Target::Work => {
                let index = (address & 0xf_ffff) as usize;
                store(&mut self.work, index, width, value);
            }
            Target::Interrupts => {
                if lane(address, width, value, 1).is_some_and(|byte| byte & 0xc0 == 0) {
                    self.regs.pending = self.regs.pending.with(Irq::VerticalBlank, false);
                }
            }
            Target::Video => {
                let offset = address & 0x7_ffff;
                self.settle_beam(at);
                if self.video.shows(offset, width, value) {
                    let passed = self.passed(self.clock.tick_of_clock(at));
                    self.video.flush(&self.media.graphics, passed);
                }
                if !self.video.write(offset, width, value) {
                    self.counters.unmapped += 1;
                }
            }
            Target::Sound => {
                let bytes = &value.to_be_bytes()[4 - usize::from(width)..];
                let rom = Rom::new(&self.media.samples, self.regs.pages);
                for (port, &data) in (address.to_le_bytes()[0]..).zip(bytes) {
                    self.sound.write(at, port, data, rom);
                }
                self.take_sound_level();
            }
            Target::Pads => {
                if let Some(pins) = lane(address, width, value, self.map.pads_lane) {
                    // The chip takes a command at the very end of a program.
                    self.settle_serial(at + 1);
                    let [select, clock, data] = [0x80, 0x40, 0x20].map(|pin| pins & pin != 0);
                    self.eeprom.drive(at, select, clock, data);
                }
            }
            Target::Banks => {
                self.run_sound(at);
                let fitted = self.media.samples.len().div_ceil(1 << 20);
                for pair in 0..2 {
                    let Some(pages) = lane(address, width, value, pair) else {
                        continue;
                    };
                    let high = 3 - 2 * pair as usize;
                    for (window, page) in [(high, pages >> 4), (high - 1, pages & 15)] {
                        if usize::from(page) < fitted {
                            self.regs.pages[window] = page;
                        }
                    }
                }
                if let Some(select) = lane(address, width, value, 2) {
                    self.regs.select = select;
                }
            }
            Target::Program
            | Target::Auxiliary
            | Target::Window
            | Target::Contacts
            | Target::Nothing => self.counters.unmapped += 1,
        }
    }

    /// Place an external access in time, or `None` while the bus is taken.
    fn place(&mut self, r: &ProcessorRequest, at: u64, fill: Option<u8>) -> Option<Slot> {
        let master = usize::from(r.master);
        if self.regs.free > at || (master == DMA && self.regs.hold) {
            self.regs.waiting[master] = true;
            return None;
        }
        self.regs.waiting[master] = false;
        let regs = &mut self.regs;
        let address = physical(r.addr);
        let area = (address >> 25).to_le_bytes()[0];
        let writes = r.kind.is_write();
        let idle = if regs.read && (regs.area != area || writes) {
            regs.bsc.idle(regs.area)
        } else {
            0
        };
        let size = r.size as u8;
        let shape = regs
            .bsc
            .shape(area, size, fill.is_some_and(|beat| beat != 0));
        let slot = Slot {
            sequence: r.seq,
            kind: r.kind,
            address: r.addr,
            size,
            width: shape.width,
            done: 0,
            local: false,
            watched: self.map.watched(address),
            data: if writes { r.data } else { 0 },
            start: at.max(regs.free + u64::from(idle)),
            first: shape.first,
            rest: shape.rest,
        };
        regs.area = area;
        regs.read = !writes;
        regs.free = slot.end();
        if master == CPU {
            regs.hold = r.kind == CycleKind::RmwRead || fill.is_some_and(|beat| beat < 3);
            self.counters.waits += slot.start - r.request.edge / LOCAL;
        } else {
            self.counters.dma += 1;
        }
        Some(slot)
    }

    fn request(&mut self, r: &ProcessorRequest, fill: Option<u8>) -> Access {
        let master = usize::from(r.master);
        if let Some(slot) = self.regs.slots[master] {
            debug_assert_eq!(slot.sequence, r.seq);
            return slot.granted();
        }
        debug_assert_eq!(r.request.edge % LOCAL, 0);
        let at = self.now.max(r.request.edge / LOCAL);
        if internal(r.kind) {
            let size = r.size as u8;
            let slot = Slot {
                sequence: r.seq,
                kind: r.kind,
                address: r.addr,
                size,
                width: size,
                done: 0,
                local: true,
                watched: false,
                data: r.data,
                start: at,
                first: register_clocks(r.addr, r.data, r.kind),
                rest: 0,
            };
            let replans = r.kind == CycleKind::IoWrite && replans(r.addr);
            if !replans && slot.end() < self.until {
                return Access::Done(slot.cycle());
            }
            self.regs.slots[master] = Some(slot);
            return slot.granted();
        }
        let Some(mut slot) = self.place(r, at, fill) else {
            return Access::Posted;
        };
        // A waiting DMAC takes the bus at the end of this access, so the
        // board has to stop there.
        if master == CPU {
            if !slot.watched && !self.regs.waiting[DMA] && slot.end() < self.until {
                self.counters.inline += 1;
                while slot.done < slot.beats() {
                    self.beat(master, &mut slot);
                }
                return Access::Done(slot.cycle());
            }
            self.counters.deferred += 1;
        }
        self.regs.slots[master] = Some(slot);
        slot.granted()
    }
}

impl Bus<ProcessorTime> for Io {
    fn cycle(&mut self, r: &ProcessorRequest) -> Access {
        self.request(r, None)
    }

    fn fill_cycle(&mut self, r: &ProcessorRequest, beat: Option<u8>) -> Access {
        self.request(r, beat)
    }

    fn finish(&mut self, master: u8, sequence: u32) -> Finish {
        let entry = &mut self.regs.slots[usize::from(master)];
        let Some(slot) = *entry else {
            return Finish::Pending;
        };
        let complete = if slot.local {
            slot.end() <= self.now
        } else {
            slot.done == slot.beats()
        };
        if slot.sequence != sequence || !complete {
            return Finish::Pending;
        }
        *entry = None;
        if slot.kind == CycleKind::IoWrite {
            // The core applies the write when this returns. Stop it there,
            // since the next deadline can be another one.
            self.regs.bsc.write(slot.address, slot.data);
            self.until = self.until.min(slot.end());
        }
        Finish::Done(slot.cycle())
    }

    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        let master = usize::from(master);
        self.regs.slots[master] = None;
        self.regs.waiting[master] = false;
        if master == CPU {
            self.regs.hold = false;
            self.regs.bsc = Bsc::POWER;
        }
        at.max(self.regs.free * LOCAL)
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, master: u8, sequence: u32) -> bool {
        self.regs.slots[usize::from(master)].is_some_and(|slot| slot.sequence == sequence)
    }

    fn until(&self) -> u64 {
        self.until * LOCAL
    }

    /// The CPU alone writes the work RAM, apart from its DMAC. The core checks
    /// that no transfer starts, and one in progress is refused here. Nothing
    /// writes the ROMs. Everything else can change or count its reads.
    ///
    /// The model has no refresh, and the waits of an access depend on its area
    /// and on the access before it, so equal passes take equal times.
    fn holds_until(&self, at: u64, addr: u32, _: Size, hold: Hold) -> u64 {
        let regs = &self.regs;
        let taken = regs.hold || regs.waiting[DMA] || regs.slots[DMA].is_some();
        let idle = if regs.read {
            regs.bsc.idle(regs.area)
        } else {
            0
        };
        let free = (regs.free + u64::from(idle)) * LOCAL;
        if taken || free > at || self.trace.is_some() {
            return 0;
        }
        // An address past the cache gets no promise.
        if physical(addr) != addr {
            return 0;
        }
        match (self.map.decode(addr), hold) {
            (Target::Work, _) | (Target::Program | Target::Auxiliary, Hold::Read) => u64::MAX,
            _ => 0,
        }
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
}
