// SPDX-License-Identifier: MPL-2.0
//! Single master PIO target and optional KI2 cable interposer (crate note 2).
//! Single-source \[4]. The generic 10 µs command, 400 ns sector gap and
//! 100 µs write delays are comparison values in 100 MHz clocks (U-6311).
//! BSY excludes data transfers. A write becomes durable only after its
//! final word and media delay. A zero count wraps through 255 to zero.
//! The kit captures two nibbles on slave writes, counting the second
//! kind modulo 16. Its response is stable until the next select \[2].

use alloc::sync::Arc;
use top_overlay::{Error, SectorPool};

const COMMAND: u16 = 1000;
const GAP: u16 = 40;
const WRITE: u16 = 10_000;
const ABORT: u8 = 0x04;
const BAD_ADDRESS: u8 = 0x10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Geometry {
    pub cylinders: u16,
    pub heads: u8,
    pub sectors: u8,
}

impl Geometry {
    pub const KI: Self = Self {
        cylinders: 419,
        heads: 13,
        sectors: 47,
    };
    pub const KI2: Self = Self {
        cylinders: 988,
        heads: 16,
        sectors: 52,
    };

    fn count(self) -> u32 {
        u32::from(self.cylinders) * u32::from(self.heads) * u32::from(self.sectors)
    }
}

/// A decoded disk. Identification is the drive's unmodified ATA word stream.
#[derive(Clone, PartialEq, Eq)]
pub struct Disk {
    bytes: Arc<[u8]>,
    geometry: Geometry,
    identify: Option<Arc<[u16; 256]>>,
    pool: top_overlay::Geometry,
}

impl Disk {
    /// # Errors
    /// Rejects inconsistent CHS, incomplete sectors or an invalid overlay budget.
    pub fn new(
        bytes: Arc<[u8]>,
        geometry: Geometry,
        identify: Option<Arc<[u16; 256]>>,
        slots: u32,
    ) -> Result<Self, Error> {
        if !(1..=16).contains(&geometry.heads)
            || u64::from(geometry.count()) * 512 != bytes.len() as u64
        {
            return Err(Error::Geometry);
        }
        let pool = top_overlay::Geometry::new(bytes.len() as u64, 512, slots)?;
        Ok(Self {
            bytes,
            geometry,
            identify,
            pool,
        })
    }

    fn sector(&self, index: u64) -> Option<&[u8]> {
        let start = usize::try_from(index).ok()?.checked_mul(512)?;
        self.bytes.get(start..)?.get(..512)
    }
}

#[derive(Clone, Copy, Default)]
struct Kit {
    first: u8,
    second: u8,
    count: u8,
    prefix: u8,
}

impl Kit {
    fn select(&mut self, head: u8) {
        self.prefix = match head & 0x50 {
            0x50 => {
                self.first = head & 0x0f;
                0x50
            }
            0x10 => {
                self.second = head & 0x0f;
                self.count = (self.count + 1) & 0x0f;
                0x10
            }
            _ => 0,
        };
    }

    fn response(self) -> Option<u8> {
        (self.prefix != 0).then_some(self.prefix | (self.first ^ self.second ^ self.count))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Reset,
    Execute(u8),
    Identify,
    Read,
    Write,
    NextWrite,
    Commit,
}

#[derive(Clone)]
pub(crate) struct Task {
    phase: Phase,
    delay: u16,
    control: u8,
    pending: bool,
    error: u8,
    count: u8,
    address: [u8; 3],
    head: u8,
    heads: u8,
    sectors: u8,
    cursor: usize,
    buffer: [u8; 512],
    kit: Option<Kit>,
}

impl Task {
    fn new(geometry: Geometry, kit: Option<Kit>) -> Self {
        Self {
            phase: Phase::Idle,
            delay: 0,
            control: 0,
            pending: false,
            error: 0,
            count: 1,
            address: [1, 0, 0],
            head: 0xa0,
            heads: geometry.heads,
            sectors: geometry.sectors,
            cursor: 0,
            buffer: [0; 512],
            kit,
        }
    }

    fn lba(&self) -> Option<u32> {
        let [sector, low, high] = self.address;
        let head = self.head & 0x0f;
        if self.head & 0x40 != 0 {
            return Some(u32::from_le_bytes([sector, low, high, head]));
        }
        if head >= self.heads || !(1..=self.sectors).contains(&sector) {
            return None;
        }
        let track =
            u32::from(u16::from_le_bytes([low, high])) * u32::from(self.heads) + u32::from(head);
        Some(track * u32::from(self.sectors) + u32::from(sector - 1))
    }

    fn advance(&mut self) -> bool {
        self.count = self.count.wrapping_sub(1);
        if self.count == 0 {
            return false;
        }
        let Some(next) = self.lba().map(|n| n + 1) else {
            return false;
        };
        let [sector, low, high, head] = if self.head & 0x40 != 0 {
            next.to_le_bytes()
        } else {
            let track = next / u32::from(self.sectors);
            let Ok(cylinder) = u16::try_from(track / u32::from(self.heads)) else {
                // A translated geometry can exhaust the cylinder field
                // before the end of the image. Never wrap onto sector zero.
                self.address[0] = 0;
                return true;
            };
            let [low, high] = cylinder.to_le_bytes();
            [
                (next % u32::from(self.sectors) + 1).to_le_bytes()[0],
                low,
                high,
                (track % u32::from(self.heads)).to_le_bytes()[0],
            ]
        };
        self.address = [sector, low, high];
        self.head = (self.head & 0xf0) | head;
        true
    }

    fn status(&self) -> u8 {
        match self.phase {
            Phase::Execute(_) | Phase::Reset | Phase::Commit | Phase::NextWrite => 0x80,
            Phase::Idle => 0x40 | u8::from(self.error != 0),
            Phase::Identify | Phase::Read | Phase::Write => 0x48,
        }
    }

    fn finish(&mut self, error: u8) {
        self.phase = Phase::Idle;
        self.error = error;
        self.pending = true;
    }

    fn schedule(&mut self, phase: Phase, delay: u16) {
        self.cursor = 0;
        self.phase = phase;
        self.delay = delay;
    }

    fn receive(&mut self, word: u16) {
        if self.phase == Phase::Write {
            self.buffer[self.cursor..self.cursor + 2].copy_from_slice(&word.to_le_bytes());
            self.cursor += 2;
            if self.cursor == 512 {
                self.schedule(Phase::Commit, WRITE);
            }
        }
    }

    fn transmit(&mut self) -> u16 {
        if !matches!(self.phase, Phase::Identify | Phase::Read) {
            return 0xffff;
        }
        let value = u16::from_le_bytes([self.buffer[self.cursor], self.buffer[self.cursor + 1]]);
        self.cursor += 2;
        if self.cursor == 512 {
            if self.phase == Phase::Read && self.advance() {
                self.schedule(Phase::Execute(0x20), GAP);
            } else {
                self.phase = Phase::Idle;
            }
        }
        value
    }
}

pub(crate) struct Ide {
    pub disk: Disk,
    pub overlay: SectorPool,
    pub task: Task,
}

impl Ide {
    pub fn new(disk: Disk, kit: bool) -> Result<Self, Error> {
        Ok(Self {
            task: Task::new(disk.geometry, kit.then(Kit::default)),
            overlay: SectorPool::new(disk.pool)?,
            disk,
        })
    }

    pub fn reset(&mut self) {
        self.task = Task::new(self.disk.geometry, self.task.kit);
    }

    pub fn irq(&self) -> bool {
        self.task.pending && self.task.control & 0x02 == 0 && self.task.head & 0x10 == 0
    }

    pub fn clock(&mut self) {
        let task = &mut self.task;
        if task.delay == 0 {
            return;
        }
        task.delay -= 1;
        if task.delay != 0 {
            return;
        }
        match task.phase {
            Phase::Execute(0xec) => {
                let Some(words) = &self.disk.identify else {
                    task.finish(ABORT);
                    return;
                };
                for (pair, word) in task.buffer.chunks_exact_mut(2).zip(words.iter()) {
                    pair.copy_from_slice(&word.to_le_bytes());
                }
                task.phase = Phase::Identify;
                task.pending = true;
            }
            Phase::Execute(0x91) if task.count != 0 => {
                task.heads = (task.head & 0x0f) + 1;
                task.sectors = task.count;
                task.finish(0);
            }
            Phase::Execute(0x20 | 0x30) | Phase::Commit | Phase::NextWrite => self.transfer(),
            _ => task.finish(ABORT),
        }
    }

    fn transfer(&mut self) {
        let task = &mut self.task;
        let Some(index) = task.lba().filter(|&n| n < self.disk.geometry.count()) else {
            task.finish(BAD_ADDRESS);
            return;
        };
        let base = |n| self.disk.sector(n);
        if task.phase == Phase::Execute(0x20) {
            if self
                .overlay
                .read(u64::from(index), &mut task.buffer, base)
                .is_err()
            {
                task.finish(BAD_ADDRESS);
            } else {
                task.phase = Phase::Read;
                task.pending = true;
            }
        } else if task.phase == Phase::Commit {
            if self
                .overlay
                .write(u64::from(index), &task.buffer, base)
                .is_err()
            {
                task.finish(ABORT);
            } else if task.advance() {
                task.schedule(Phase::NextWrite, GAP);
            } else {
                task.finish(0);
            }
        } else {
            task.pending = task.phase == Phase::NextWrite;
            task.phase = Phase::Write;
        }
    }

    // Offset is the selected 32-bit word within the ATA aperture.
    pub fn read(&mut self, offset: u64) -> u16 {
        let task = &mut self.task;
        if let (0x30, Some(value)) = (offset, task.kit.and_then(Kit::response)) {
            return u16::from(value);
        }
        if task.head & 0x10 != 0 && offset >> 3 != 6 {
            return 0xffff;
        }
        u16::from(match offset >> 3 {
            0 => return task.transmit(),
            1 => task.error,
            2 => task.count,
            3 => task.address[0],
            4 => task.address[1],
            5 => task.address[2],
            6 => task.head,
            7 => {
                task.pending = false;
                task.status()
            }
            _ => task.status(),
        })
    }

    pub fn write(&mut self, offset: u64, value: u16) {
        let byte = value.to_le_bytes()[0];
        let task = &mut self.task;
        if offset == 0x70 {
            if byte & 0x04 != 0 {
                task.schedule(Phase::Reset, 0);
                task.pending = false;
            } else if task.phase == Phase::Reset {
                *task = Task::new(self.disk.geometry, task.kit);
            }
            task.control = byte;
        } else if offset < 8 {
            task.receive(value);
        } else if task.phase == Phase::Idle {
            if offset >> 3 == 6 {
                task.head = byte;
                if let (0x30, Some(kit)) = (offset, &mut task.kit) {
                    kit.select(byte);
                }
            } else if task.head & 0x10 == 0 {
                match offset >> 3 {
                    // None of the supported commands consumes Features.
                    2 => task.count = byte,
                    3 => task.address[0] = byte,
                    4 => task.address[1] = byte,
                    5 => task.address[2] = byte,
                    7 => {
                        task.pending = false;
                        task.error = 0;
                        task.schedule(Phase::Execute(byte), COMMAND);
                    }
                    _ => {}
                }
            }
        }
    }
}
