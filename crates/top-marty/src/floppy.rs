// SPDX-License-Identifier: MPL-2.0
//! Floppy drive and the board logic of its controller at ports
//! `0200h`-`020Eh` (quirks 76-80).
//!
//! The console has one drive. The owner holds the place for its disk, a
//! [`FloppyDisk`], which keeps what the controller writes beside the image.

use top_floppy::{Cell, FloppyDisk, FloppyImage, Head, Kind};
use top_mb8877::{Direction, DriveInputs, Mb8877, Register, TrackByte};
use top_state::{Pod, StateError, pod_enum};

use crate::clock::{GRID_HZ, MICROSECOND};

/// Bits of port `0208h`, write.
const INTERRUPT_ENABLE: u8 = 0x01;
const DOUBLE_DENSITY: u8 = 0x02;
const SIDE: u8 = 0x04;
const MOTOR: u8 = 0x10;
const SLOW_CLOCK: u8 = 0x20;
/// Bits of port `0208h`, read.
const CHANGED: u8 = 0x01;
const READY: u8 = 0x02;
/// Bits of port `020Ch`.
const DRIVES: u8 = 0x0f;
const HIGH_SPEED: u8 = 0x40;
/// Bit of port `020Eh`.
const EXCHANGE: u8 = 0x01;

/// From the start of the motor until the drive is ready.
const SPIN_UP_TIME: u64 = 363_000 * MICROSECOND;
/// From a new disk until the drive is ready.
const INSERT_TIME: u64 = 480_000 * MICROSECOND;
/// From the load of the head until it reads.
const HEAD_TIME: u64 = 55_000 * MICROSECOND;
/// Clocks of the controller in a byte at double density.
const DOUBLE_DENSITY_CLOCKS: u32 = 32;
/// The head goes no further in.
const LAST_CYLINDER: u8 = 82;

/// Kind of the disk in the drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Medium {
    /// The drive is empty.
    None = 1,
    /// 2DD.
    DoubleDensity = 2,
    /// 2HD.
    HighDensity = 3,
}
pod_enum!(Medium: u8 { None = 1, DoubleDensity = 2, HighDensity = 3 });

impl From<Kind> for Medium {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::DoubleDensity => Self::DoubleDensity,
            Kind::HighDensity => Self::HighDensity,
        }
    }
}

/// Drive signals and write-only latches behind the status ports.
pub struct DrivePeek<'a> {
    pub chip: &'a Mb8877,
    pub control: u8,
    pub select: u8,
    pub selected: bool,
    pub protected: bool,
    /// Tick at which the loaded head can read, absent while lifted.
    pub head_at: Option<u64>,
    /// Speed of a turning disk, absent with no disk or the motor off.
    pub rpm: Option<u16>,
}

/// Controller, drive and disk. Times are grid ticks since power-on.
///
/// The owner calls [`Self::advance`] before each access, DMA step and save,
/// then copies [`Self::interrupt`] and [`Self::dma_request`] to their lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Floppy {
    #[id(1)]
    chip: Mb8877,
    #[id(2)]
    now: u64,
    /// Last write to port `0208h`.
    #[id(3)]
    control: u8,
    /// Last write to port `020Ch`.
    #[id(4)]
    select: u8,
    /// Bit 0 of port `020Eh`.
    #[id(5)]
    exchange: u8,
    /// Speed that the selection took.
    #[id(6)]
    high_speed: bool,
    #[id(7)]
    cylinder: u8,
    #[id(8)]
    medium: Medium,
    #[id(9)]
    protected: bool,
    /// No head step since the disk changed.
    #[id(10)]
    changed: bool,
    /// A disk that turns is ready from this time on.
    #[id(11)]
    ready_at: u64,
    /// The controller loads the head, which reads from `head_at` on.
    #[id(12)]
    head_loaded: bool,
    #[id(13)]
    head_at: u64,
}

impl Floppy {
    /// At power-on, with an empty drive.
    pub const POWER_ON: Self = Self {
        chip: Mb8877::new(),
        now: 0,
        control: 0,
        select: 0,
        exchange: 0,
        high_speed: false,
        cylinder: 0,
        medium: Medium::None,
        protected: false,
        changed: true,
        ready_at: 0,
        head_loaded: false,
        head_at: 0,
    };

    /// Reset of the board. The head and the disk stay where they are.
    pub fn reset(&mut self) {
        *self = Self {
            now: self.now,
            cylinder: self.cylinder,
            medium: self.medium,
            protected: self.protected,
            changed: self.medium == Medium::None,
            ready_at: self.ready_at,
            ..Self::POWER_ON
        };
        self.apply_inputs();
    }

    /// The owner put another disk in the drive, or took it out. From then on
    /// [`Self::advance`] takes that disk. It is protected if its image or the
    /// player says so.
    pub fn insert(&mut self, disk: &FloppyDisk, protected: bool) {
        match disk.image() {
            Some(image) => self.change_disk(image.kind().into(), protected || image.protected()),
            None => self.change_disk(Medium::None, false),
        }
    }

    fn change_disk(&mut self, medium: Medium, protected: bool) {
        self.medium = medium;
        self.protected = medium != Medium::None && protected;
        self.changed = true;
        self.ready_at = self.ready_at.max(self.now.saturating_add(INSERT_TIME));
        self.apply_inputs();
    }

    /// Whether [`Self::insert`] was called with that disk last.
    #[must_use]
    pub fn holds(&self, disk: &FloppyDisk) -> bool {
        let image = disk.image();
        self.medium == image.map_or(Medium::None, |image| image.kind().into())
            && (self.protected || !image.is_some_and(FloppyImage::protected))
    }

    /// Kind of the disk in the drive.
    #[must_use]
    pub const fn medium(&self) -> Medium {
        self.medium
    }

    /// Inspect the mounted disk and controller without touching a track cell.
    #[must_use]
    pub fn drive(&self) -> DrivePeek<'_> {
        DrivePeek {
            chip: &self.chip,
            control: self.control,
            select: self.select,
            selected: self.selected(),
            protected: self.protected,
            head_at: self.head_loaded.then_some(self.head_at),
            rpm: self.turns().then(|| self.rpm()),
        }
    }

    /// Run up to `now` with the disk in the drive.
    pub fn advance(&mut self, now: u64, disk: &mut FloppyDisk) {
        while let Some(time) = self.next_event().filter(|time| *time <= now) {
            self.run(time);
            if self.chip.cell_due() {
                self.pass_byte(disk);
            }
        }
        self.run(now);
    }

    /// Time of the next change that no access causes.
    #[must_use]
    pub fn next_event(&self) -> Option<u64> {
        let period = self.clock_period();
        let chip = self
            .chip
            .next_event()
            .and_then(|clocks| (self.now / period + u64::from(clocks)).checked_mul(period));
        let starts = self.turns() && self.ready_at > self.now;
        let engages = self.head_loaded && self.head_at > self.now;
        [
            chip,
            starts.then_some(self.ready_at),
            engages.then_some(self.head_at),
            self.index_edge(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Let the time pass up to the next event or less.
    fn run(&mut self, time: u64) {
        let period = self.clock_period();
        // The edges of either clock are at the multiples of its period. An
        // event is at most 30000 clocks away, but an idle time can be long.
        let mut clocks = time / period - self.now / period;
        self.now = time;
        while clocks > 0 {
            let part = u32::try_from(clocks).unwrap_or(u32::MAX);
            clocks -= u64::from(part);
            if let Some(steps) = self.chip.clock(part) {
                self.step(steps.direction);
            }
        }
        self.apply_inputs();
    }

    /// The head follows a step pulse. The events part the pulses.
    fn step(&mut self, direction: Direction) {
        if !self.selected() {
            return;
        }
        self.cylinder = match direction {
            Direction::In => (self.cylinder + 1).min(LAST_CYLINDER),
            Direction::Out => self.cylinder.saturating_sub(1),
        };
        self.changed &= self.medium == Medium::None;
    }

    /// Ticks in one clock of the controller.
    const fn clock_period(&self) -> u64 {
        if self.control & SLOW_CLOCK == 0 {
            MICROSECOND / 2
        } else {
            MICROSECOND
        }
    }

    /// Whether the console's drive is the selected one. The lowest select bit
    /// that is set counts.
    const fn selected(&self) -> bool {
        let drives = self.select & DRIVES;
        drives != 0 && drives.trailing_zeros() == self.exchange as u32 * 2
    }

    /// The motor turns a disk in the selected drive.
    fn turns(&self) -> bool {
        self.selected() && self.medium != Medium::None && self.control & MOTOR != 0
    }

    fn ready(&self) -> bool {
        self.turns() && self.now >= self.ready_at
    }

    /// Turns per minute.
    fn rpm(&self) -> u16 {
        if self.medium == Medium::HighDensity || self.high_speed {
            360
        } else {
            300
        }
    }

    /// Time of one turn.
    fn turn(&self) -> u64 {
        GRID_HZ * 60 / u64::from(self.rpm())
    }

    /// How long the index hole takes to pass the sensor, 2.9% of a turn.
    fn index_width(&self) -> u64 {
        self.turn() * 29 / 1000
    }

    fn index(&self) -> bool {
        self.ready() && self.now % self.turn() < self.index_width()
    }

    /// The next edge of the index pulse.
    fn index_edge(&self) -> Option<u64> {
        let offset = if self.index() {
            self.index_width()
        } else {
            self.turn()
        };
        let start = self.now - self.now % self.turn();
        self.ready().then(|| start.checked_add(offset)).flatten()
    }

    /// The controller reads or writes the byte under the head.
    fn pass_byte(&mut self, disk: &mut FloppyDisk) {
        let kind = disk.image().map(FloppyImage::kind);
        let Some((head, at)) = kind.and_then(|kind| self.head(kind)) else {
            self.chip.track_cell(None);
            return;
        };
        let cell = disk.cell(head, at);
        let written = self.chip.track_cell(Some(TrackByte {
            value: cell.value,
            missing_clock: cell.missing_clock,
        }));
        // The controller looks at the write protection at the start only.
        if let Some(byte) = written.filter(|_| !self.protected) {
            let cell = Cell {
                value: byte.value,
                missing_clock: byte.missing_clock,
            };
            disk.write(head, at, cell);
        }
    }

    /// Setting of the head and number of the last byte that has passed it at
    /// the end of the current clock of the controller.
    fn head(&self, kind: Kind) -> Option<(Head, usize)> {
        if !self.ready() || self.medium != kind.into() {
            return None;
        }
        let clocks = self.chip.byte_clocks();
        let period = self.clock_period();
        let time = u64::from(clocks) * period;
        let turn = self.turn();
        // A turn is no whole number of clocks, so a byte can end inside a
        // clock. It counts from the start of that clock, up to one clock early.
        let place = self.now % turn + period - 1;
        let at = (place + turn - time) % turn / time;
        let head = Head {
            cylinder: self.cylinder,
            side: self.side(),
            double_density: clocks == DOUBLE_DENSITY_CLOCKS,
            high_rate: self.control & SLOW_CLOCK == 0,
            rpm: self.rpm(),
        };
        Some((head, at as usize))
    }

    /// Give the controller the levels of the drive.
    fn apply_inputs(&mut self) {
        if self.chip.head_load() && !self.head_loaded {
            self.head_at = self.now.saturating_add(HEAD_TIME);
        }
        self.head_loaded = self.chip.head_load();
        self.chip.set_inputs(self.inputs());
    }

    fn inputs(&self) -> DriveInputs {
        DriveInputs {
            ready: self.ready(),
            index: self.index(),
            track_zero: self.selected() && self.cylinder == 0,
            write_protect: self.selected() && (self.medium == Medium::None || self.protected),
            head_engaged: self.head_loaded && self.now >= self.head_at,
            double_density: self.control & DOUBLE_DENSITY != 0,
            write_fault: false,
        }
    }

    /// Level of interrupt line 6.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.chip.intrq() && self.control & INTERRUPT_ENABLE != 0
    }

    /// Level of the request line of the DMA channel.
    #[must_use]
    pub const fn dma_request(&self) -> bool {
        self.chip.drq()
    }

    /// A DMA cycle takes a byte. A word has it in its low half. Software can
    /// start the channel without a request: then nothing drives the bus.
    pub fn dma_read(&mut self) -> u16 {
        if self.chip.drq() {
            self.chip.read(Register::Data).into()
        } else {
            0xffff
        }
    }

    /// A DMA cycle gives a byte, the low half of a word. Without a request it
    /// is lost.
    pub fn dma_write(&mut self, value: u16) {
        if self.chip.drq() {
            self.chip.write(Register::Data, value as u8);
        }
    }

    /// Side of the disk that the head uses. `choice`, U-4703.
    #[must_use]
    pub const fn side(&self) -> u8 {
        (self.control & SIDE != 0) as u8
    }

    /// Cylinder under the head.
    #[must_use]
    pub const fn cylinder(&self) -> u8 {
        self.cylinder
    }

    /// Read a port.
    pub fn read(&mut self, port: u16) -> u8 {
        match register(port) {
            Some(register) => self.chip.read(register),
            None => self.board_port(port),
        }
    }

    /// Read a port without an effect.
    #[must_use]
    pub fn peek(&self, port: u16) -> u8 {
        match register(port) {
            Some(Register::StatusCommand) => self.chip.status(),
            Some(register) => {
                let mut chip = self.chip;
                chip.read(register)
            }
            None => self.board_port(port),
        }
    }

    fn board_port(&self, port: u16) -> u8 {
        match port {
            0x0208 if self.selected() => {
                let ready = if self.ready() { READY } else { 0 };
                ready | if self.changed { CHANGED } else { 0 }
            }
            0x0208 => 0,
            0x020e => self.exchange,
            _ => 0xff,
        }
    }

    /// Write a port.
    pub fn write(&mut self, port: u16, value: u8) {
        match port {
            0x0208 => {
                if value & !self.control & MOTOR != 0 {
                    self.ready_at = self.ready_at.max(self.now.saturating_add(SPIN_UP_TIME));
                }
                self.control = value;
            }
            0x020c => {
                if self.select & DRIVES == 0 && value & DRIVES != 0 {
                    self.high_speed = value & HIGH_SPEED != 0;
                }
                self.select = value;
            }
            0x020e => self.exchange = value & EXCHANGE,
            _ => {
                if let Some(register) = register(port) {
                    self.chip.write(register, value);
                }
            }
        }
        self.apply_inputs();
    }

    /// Check a loaded state against the present time.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self, now: u64) -> Result<(), StateError> {
        let mut settled = *self;
        settled.apply_inputs();
        let latest = |time: u64, limit| time.saturating_sub(now) <= limit;
        if self.now == now
            && self.chip.valid()
            && settled == *self
            && self.next_event().is_none_or(|time| time > now)
            && self.exchange <= EXCHANGE
            && self.cylinder <= LAST_CYLINDER
            && !(self.protected && self.medium == Medium::None)
            && (self.changed || self.medium != Medium::None)
            && latest(self.ready_at, INSERT_TIME)
            && latest(self.head_at, HEAD_TIME)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// Register of the controller at a port.
const fn register(port: u16) -> Option<Register> {
    match port {
        0x0200 => Some(Register::StatusCommand),
        0x0202 => Some(Register::Track),
        0x0204 => Some(Register::Sector),
        0x0206 => Some(Register::Data),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
