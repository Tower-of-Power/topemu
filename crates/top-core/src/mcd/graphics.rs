// SPDX-License-Identifier: MPL-2.0
//! Stamp engine comparison model, from docs/specs/mcd/graphics.md (G1–G10).
use super::{CLOCK, CdPlayView, WordRamProfile, cd, gate::Unknown};
use crate::{Composition, Exec, Execution};
use core::num::NonZeroU32;
use top_bus::{CycleReq, Size};
use top_state::{MemBlock, pod_enum, pod_struct};
use top_time::{DomainTimebase, Time, Timebase};

pub(super) const MASTER: u8 = 5;
const MASK: u32 = 0x3ffff;
// G8/G9 comparison budget, three Sub clocks per Word RAM operation.
const BEAT: u64 = 12;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Vector,
    Map,
    Art,
    Store,
}
pod_enum!(Phase: u8 { Vector = 0, Map = 1, Art = 2, Store = 3 });

#[derive(Clone, Copy, Default)]
struct Job {
    next: u64,
    granted: bool,
    phase: Phase,
    trace: u32,
    vector_word: u8,
    vector: [u16; 4],
    x: u32,
    y: u32,
    map: u16,
    dot: u16,
    row: u16,
    packed: u16,
    mask: u16,
}
pod_struct!(Job {
    1 => next: u64, 2 => granted: bool, 3 => phase: Phase, 4 => trace: u32 => 0..0x40000,
    5 => vector_word: u8 => 0..4, 6 => vector: [u16;4], 7 => x: u32 => 0..0x0100_0000,
    8 => y: u32 => 0..0x0100_0000, 9 => map: u16, 10 => dot: u16 => 0..512,
    11 => row: u16 => 0..255, 12 => packed: u16, 13 => mask: u16,
});

#[derive(Clone, Copy)]
pub(super) struct Graphics {
    size: u16,
    map_base: u16,
    cells: u16,
    image_base: u16,
    offset: u16,
    width: u16,
    remaining: u16,
    job: Option<Job>,
}
pod_struct!(Graphics {
    1 => size: u16 => 0..8, 2 => map_base: u16, 3 => cells: u16 => 0..32,
    4 => image_base: u16, 5 => offset: u16 => 0..64, 6 => width: u16 => 0..512,
    7 => remaining: u16 => 0..256, 8 => job: Option<Job>,
});

pub(super) struct Effect {
    pub address: Option<u32>,
    pub stored: Option<u16>,
    pub sampled: u16,
    pub dot: bool,
    pub finished: bool,
}

impl Graphics {
    pub const POWER: Self = Self {
        size: 0,
        map_base: 0,
        cells: 0,
        image_base: 0,
        offset: 0,
        width: 0,
        remaining: 0,
        job: None,
    };

    pub const fn active(self) -> bool {
        self.job.is_some()
    }

    pub fn deadline(self, owns_2m: bool, profile: WordRamProfile) -> Option<u64> {
        let job = self.job?;
        if job.granted {
            Some(job.next)
        } else {
            owns_2m.then(|| profile.select(job.next))
        }
    }

    pub fn occupied_until(self) -> Option<u64> {
        self.job.filter(|j| j.granted).map(|j| j.next)
    }

    pub fn release(&mut self, edge: u64) {
        if let Some(job) = &mut self.job
            && !job.granted
        {
            job.next = job.next.max(edge);
        }
    }

    pub fn valid(self) -> bool {
        self.image_base.trailing_zeros() >= 3
            && self.job.is_none_or(|j| {
                (!j.granted || j.next >= BEAT)
                    && self.width != 0
                    && self.remaining != 0
                    && j.row + self.remaining <= 255
                    && j.trace.trailing_zeros() >= 3
                    && self.shape_valid(j)
            })
    }

    fn shape_valid(self, j: Job) -> bool {
        let x = self.offset % 8 + j.dot;
        let pixels = match j.phase {
            Phase::Vector if j.dot == 0 => 0,
            Phase::Map | Phase::Art if j.dot < self.width && j.vector_word == 0 => j.dot.min(x % 4),
            Phase::Store if j.dot < self.width && j.vector_word == 0 => (j.dot + 1).min(x % 4 + 1),
            _ => return false,
        };
        let end = if j.phase == Phase::Store {
            x % 4 + 1
        } else {
            x % 4
        };
        let mask = (end - pixels..end).fold(0, |mask, nibble| mask | (15 << (12 - 4 * nibble)));
        j.mask == mask && j.packed & !mask == 0
    }

    pub fn register(
        &mut self,
        offset: u32,
        req: &CycleReq,
        edge: u64,
        can_start: bool,
        strict: bool,
    ) -> Result<u16, Unknown> {
        if !req.kind.is_write() {
            // V decrements at an unsettled point within each line, and the
            // G7 bulletin warns that it can read 0 during the last one.
            if strict && (matches!(offset, 0x5a | 0x66) || offset == 0x64 && self.active()) {
                return Err(Unknown::GraphicsLatches);
            }
            return Ok(match offset {
                0x58 => self.size | (u16::from(self.active()) << 15),
                0x5a => self.map_base & self.map_mask(),
                0x5c => self.cells,
                0x5e => self.image_base,
                0x60 => self.offset,
                0x62 => self.width,
                0x64 => self.remaining,
                _ => 0, // TVBA is write-only in G1.
            });
        }
        let [_, _, hi, lo] = req.data.to_be_bytes();
        let value = u16::from_be_bytes([hi, lo]);
        if req.size != Size::Word {
            if !matches!(offset, 0x58 | 0x5c | 0x60) {
                return Err(Unknown::GraphicsLatches);
            }
            if !req.strobes().1 {
                return Ok(0);
            }
        }
        if self.active() {
            // No in-flight register latch or re-trigger rule is established.
            return Err(Unknown::GraphicsLatches);
        }
        match offset {
            0x58 => self.size = value & 7,
            0x5a => self.map_base = value,
            0x5c => self.cells = value & 31,
            0x5e => self.image_base = value & 0xfff8,
            0x60 => self.offset = value & 63,
            0x62 => self.width = value & 511,
            0x64 => self.remaining = value & 255,
            0x66 => {
                if self.width == 0 || self.remaining == 0 {
                    return Err(Unknown::GraphicsLatches);
                }
                if !can_start {
                    return Err(Unknown::WordRam);
                }
                self.job = Some(Job {
                    next: edge,
                    trace: u32::from(value & 0xfffe) * 4,
                    ..Job::default()
                });
            }
            _ => unreachable!("stamp register decode"),
        }
        Ok(0)
    }

    pub fn grant(
        &mut self,
        edge: u64,
        holder_end: Option<u64>,
        strict: bool,
    ) -> Result<(), Unknown> {
        let job = self.job.as_mut().expect("pending stamp beat");
        if strict && holder_end.is_some() {
            return Err(Unknown::WordRam);
        }
        if strict && job.next != edge {
            return Err(Unknown::Refresh);
        }
        if let Some(end) = holder_end {
            job.next = end;
        } else {
            job.granted = true;
            job.next = edge.saturating_add(BEAT);
        }
        Ok(())
    }

    pub(super) fn effect_diagnostic(
        &mut self,
        ram: &mut MemBlock,
        pm: u8,
        strict: bool,
        diagnostics: &mut crate::diagnostics::Ring,
    ) -> Result<Effect, Unknown> {
        let first = diagnostics.enabled()
            && self
                .job
                .is_some_and(|j| j.row == 0 && j.phase == Phase::Vector && j.vector_word == 0);
        let effect = self.effect(ram, pm, strict)?;
        if first {
            diagnostics.push(crate::DiagnosticEvent::Stamp { active: true });
        }
        if effect.finished {
            diagnostics.push(crate::DiagnosticEvent::Stamp { active: false });
        }
        Ok(effect)
    }

    #[allow(clippy::too_many_lines)] // One transition per stamp sequencer phase.
    pub fn effect(&mut self, ram: &mut MemBlock, pm: u8, strict: bool) -> Result<Effect, Unknown> {
        let mut job = self.job.expect("granted stamp beat");
        let address = self.address(job);
        let sampled = address.map_or(0, |addr| {
            let at = (addr & !1) as usize;
            u16::from_be_bytes([ram.bytes()[at], ram.bytes()[at + 1]])
        });
        let mut result = Effect {
            address: address.map(|a| a & !1),
            sampled,
            stored: None,
            dot: false,
            finished: false,
        };
        if strict && job.phase != Phase::Store && address.is_some_and(|a| self.written(job, a)) {
            return Err(Unknown::StampSample);
        }
        job.granted = false;
        match job.phase {
            Phase::Vector => {
                job.vector[usize::from(job.vector_word)] = sampled;
                job.vector_word = (job.vector_word + 1) % 4;
                if job.vector_word == 0 {
                    job.x = u32::from(job.vector[0]) << 8;
                    job.y = u32::from(job.vector[1]) << 8;
                    job.phase = Phase::Map;
                }
            }
            Phase::Map => {
                job.map = sampled;
                job.phase = Phase::Art;
            }
            Phase::Art => {
                if strict && self.size & 2 != 0 && matches!(job.map & 0x7ff, 1..=3) {
                    return Err(Unknown::StampSample);
                }
                let colour = address.map_or(0, |addr| {
                    let shift = 12 - 4 * ((addr & 1) * 2 + self.art_coords(job).0 % 2);
                    sampled >> shift & 15
                });
                let x = self.offset % 8 + job.dot;
                let shift = 12 - 4 * (x % 4);
                job.packed |= colour << shift;
                job.mask |= 15 << shift;
                job.x = step(job.x, job.vector[2]);
                job.y = step(job.y, job.vector[3]);
                result.dot = true;
                if x % 4 == 3 || job.dot + 1 == self.width {
                    job.phase = Phase::Store;
                } else {
                    job.dot += 1;
                    job.phase = Phase::Map;
                }
            }
            Phase::Store => {
                if strict && pm == 3 {
                    return Err(Unknown::StampSample);
                }
                let last = job.dot + 1 == self.width;
                if strict && last && self.remaining == 1 {
                    return Err(Unknown::GraphicsLatches);
                }
                let mut mask = job.mask;
                for shift in [0, 4, 8, 12] {
                    let nibble = 15 << shift;
                    if pm == 1 && sampled & nibble != 0
                        || pm == 2 && job.packed & nibble == 0
                        || pm == 3
                    {
                        mask &= !nibble;
                    }
                }
                let value = sampled & !mask | job.packed & mask;
                assert!(ram.set16(address.unwrap() as usize, value));
                result.stored = Some(value);
                job.mask = 0;
                job.packed = 0;
                if last {
                    self.remaining -= 1;
                    result.finished = self.remaining == 0;
                    job.trace = (job.trace + 8) & MASK;
                    job.row += 1;
                    job.dot = 0;
                    job.phase = Phase::Vector;
                } else {
                    job.dot += 1;
                    job.phase = Phase::Map;
                }
            }
        }
        self.job = (!result.finished).then_some(job);
        Ok(result)
    }

    const fn map_mask(self) -> u16 {
        [0xff80, 0xffe0, 0x8000, 0xe000][(self.size >> 1) as usize]
    }

    fn side(self) -> u32 {
        if self.size & 2 == 0 { 16 } else { 32 }
    }

    fn art_coords(self, j: Job) -> (u32, u32) {
        let m = self.side() - 1;
        let mut x = j.x >> 11 & m;
        let y = j.y >> 11 & m;
        if j.map & 0x8000 != 0 {
            x = m - x;
        }
        match (j.map >> 13) & 3 {
            0 => (x, y),
            1 => (m - y, x),
            2 => (m - x, m - y),
            _ => (y, m - x),
        }
    }

    fn address(self, j: Job) -> Option<u32> {
        let addr = match j.phase {
            Phase::Vector => j.trace + u32::from(j.vector_word) * 2,
            Phase::Map => {
                let side = self.side();
                let dim = if self.size & 4 == 0 { 256 } else { 4096 };
                let (x, y) = (j.x >> 11, j.y >> 11);
                if self.size & 1 == 0 && (x >= dim || y >= dim) {
                    return None;
                }
                let stamp = (y % dim / side) * (dim / side) + x % dim / side;
                u32::from(self.map_base & self.map_mask()) * 4 + 2 * stamp
            }
            Phase::Art => {
                let side = self.side();
                let number = u32::from(j.map) & if side == 16 { 0x7ff } else { 0x7fc };
                if number == 0 {
                    return None;
                }
                let (x, y) = self.art_coords(j);
                number * 128 + cell_byte(x, y, side / 8)
            }
            Phase::Store => self.image(j.dot, j.row) & !1,
        };
        Some(addr & MASK)
    }

    fn image(self, dot: u16, row: u16) -> u32 {
        u32::from(self.image_base) * 4
            + cell_byte(
                u32::from(self.offset % 8 + dot),
                u32::from(self.offset / 8 + row),
                u32::from(self.cells + 1),
            )
    }

    // Only earlier committed words matter to a live fetch. Each output row
    // writes at most two words in each 32-byte cell.
    fn written(self, j: Job, address: u32) -> bool {
        let dx = u32::from(self.offset % 8);
        let stride = 32 * u32::from(self.cells + 1);
        (0..=j.row).any(|row| {
            let width = if row < j.row {
                self.width
            } else {
                // In Map/Art, dot is the current dot. Its group is pending.
                j.dot.saturating_sub((self.offset % 8 + j.dot) % 4)
            };
            let first = self.image(0, row) & !3;
            let within = (address & !1).wrapping_sub(first) & MASK;
            let x = (within / stride) * 8 + (within % stride) * 2;
            within % stride < 4 && width != 0 && x + 3 >= dx && x < dx + u32::from(width)
        })
    }
}

fn cell_byte(x: u32, y: u32, cells: u32) -> u32 {
    32 * ((x / 8) * cells + y / 8) + 4 * (y % 8) + x % 8 / 2
}

fn step(coordinate: u32, delta: u16) -> u32 {
    coordinate.wrapping_add_signed(i32::from(i16::from_be_bytes(delta.to_be_bytes()))) & 0x00ff_ffff
}

pub(super) const OSCILLATOR: top_time::ClockDef = top_time::ClockDef {
    period: NonZeroU32::MIN,
    ..CLOCK
};

impl CdPlayView<'_> {
    pub(super) fn stamp_deadline(&self) -> Option<u64> {
        self.c
            .gate
            .graphics
            .deadline(self.c.gate.word.main_blocked(), self.config.word)
    }

    pub(super) fn stamp_start<const PAC: bool, X: Exec>(
        &mut self,
        #[allow(unused_variables)] exec: &mut Execution<'_, X>,
        time: &DomainTimebase,
        edge: u64,
    ) -> Result<(), Unknown> {
        if self.stamp_deadline() != Some(edge) || self.c.gate.graphics.occupied_until().is_some() {
            return Ok(());
        }
        let sub = &self.c.cycle;
        let sub_end = sub.pending_effect().filter(|&end| {
            end > edge
                && matches!(
                    crate::mld::sub_address::<PAC>(sub.req().addr),
                    0x80000..=0xbffff
                )
        });
        let main_end = self
            .crossings
            .iter()
            .filter(|c| self.config.boot.word_ram(c.address) && !c.word.main_blocked())
            .filter_map(|c| c.cycle.pending_effect())
            .max()
            .map(|end| time.align_up(&OSCILLATOR, Time::md(end)))
            .filter(|&end| end > edge);
        let holder = sub_end.max(main_end);
        self.c
            .gate
            .graphics
            .grant(edge, holder, self.config.strict)?;
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE && holder.is_some() {
            exec.exec
                .cd_measurement(cd(edge), crate::measurement::CdWork::StampWait);
        }
        Ok(())
    }

    pub(super) fn stamp_effect<X: Exec>(
        &mut self,
        md: &crate::MdMachine,
        exec: &mut Execution<'_, X>,
        edge: u64,
    ) -> Result<(), Unknown> {
        let result = self.c.gate.graphics.effect_diagnostic(
            &mut self.c.word,
            self.c.gate.word.stamp_priority(),
            self.config.strict,
            &mut self.c.diagnostics,
        )?;
        if result.finished {
            self.c.gate.stamp_done();
        }
        let mut events = exec.cd_events();
        if result.address.is_some() {
            events.device_beat(MASTER);
        }
        if events.observed()
            && let Some(addr) = result.address
        {
            let req = CycleReq {
                master: MASTER,
                kind: if result.stored.is_some() {
                    top_bus::CycleKind::Write
                } else {
                    top_bus::CycleKind::Read
                },
                addr: 0x80000 + addr,
                size: Size::Word,
                data: u32::from(result.stored.unwrap_or(0)),
                ..CycleReq::default()
            };
            super::observe::<false, _>(
                exec,
                &req,
                cd(edge),
                u32::from(result.sampled),
                crate::Md::master_rank(md, MASTER),
                None,
            );
        }
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            use crate::measurement::CdWork;
            if result.dot {
                exec.exec.cd_measurement(cd(edge), CdWork::StampDot);
            }
            if result.address.is_some() {
                let work = if result.stored.is_some() {
                    CdWork::StampWrite
                } else {
                    CdWork::StampRead
                };
                exec.exec.cd_measurement(cd(edge), work);
            }
        }
        Ok(())
    }
}
