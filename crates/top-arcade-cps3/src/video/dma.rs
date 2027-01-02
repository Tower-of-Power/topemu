// SPDX-License-Identifier: MPL-2.0
//! DL-3429 character and colour transfers.
//!
//! # Register / port map
//! PPU +96/98 character list low/high (bit 6 starts). +A0/A4 source
//! word and destination entry, +A8 adjustments, +AC/AE count and start.
//!
//! # Behaviour and quirks
//! 1. Character commands are three longs. Stop on bit 24. Bits 23..21
//!    choose raw (0), six-bit (2), eight-bit (3) or table base (4).
//!    Each table lookup expands before the repeat decoder sees the byte.
//! 2. Mode 2 repeats the last six bits. Mode 3 treats the token after
//!    equal pens as a count. Keep the second byte of an expansion pending.
//! 3. Palette source and destination independently exchange adjacent
//!    words. Darken or flash each channel separately, retaining bit 15.
//! 4. A grant covers one list word, stream byte, repeat output or palette
//!    entry. Alternate eligible clients. List capture has its own timer.
//! 5. `quiet_until` reads the list ahead to tell how long no beat can end a
//!    transfer. Pens that the list writes over itself stop the search.
//!
//! # Known unknowns
//! U-5691/5694/5695. Rates and priority are provisional. Stop malformed
//! lists at the array boundary, clip overlong runs and ignore busy starts.
//!
//! # References
//! - `docs/research/cps3/README.md:409–477` (single-source),
//!   MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps3.cpp:1339–1406,1793–1836,1845–2107.
//! - `docs/research/cps3/plan.md:108–130` (saved continuations).

use super::{Transfer, Video, long};
use crate::{CLOCK, Event, Timing, flash::Storage};
use top_state::{MemBlock, Pod};

const CAPACITY: u32 = 0x80_0000;

#[derive(Clone, Copy, Pod)]
struct Character {
    #[id(1)]
    active: bool,
    #[id(2)]
    cursor: u32,
    #[id(3)]
    words: [u32; 3],
    #[id(4)]
    stage: u8,
    #[id(5)]
    table: u32,
    #[id(6)]
    source: u32,
    #[id(7)]
    destination: u32,
    #[id(8)]
    left: u32,
    #[id(9)]
    pair: u32,
    #[id(10)]
    pending: u8,
    #[id(11)]
    control: u8,
    #[id(12)]
    bits: u8,
    #[id(13)]
    pen: u8,
    #[id(14)]
    history: u8,
    #[id(15)]
    repeats: u8,
}

impl Character {
    const IDLE: Self = Self {
        active: false,
        cursor: 0,
        words: [0; 3],
        stage: 0,
        table: 0,
        source: 0,
        destination: 0,
        left: 0,
        pair: 0,
        pending: 0,
        control: 0,
        bits: 0,
        pen: 0,
        history: 0,
        repeats: 0,
    };

    fn valid(&self) -> bool {
        self.stage <= 3
            && self.cursor % 4 == 0
            && self.cursor <= 0xff_fffc
            && self.pending <= 2
            && self.bits <= 8
            && self.history <= 2
            && self.destination <= CAPACITY
            && self.left <= CAPACITY - self.destination
            && (self.stage == 3) == (self.left != 0)
            && (self.stage != 3 || (self.active && matches!(self.mode(), 0 | 2 | 3)))
    }

    fn mode(&self) -> u32 {
        (self.words[0] >> 21) & 7
    }

    /// The pen that the next beat can write.
    fn target(&self) -> Option<usize> {
        (self.stage == 3).then_some(self.destination as usize)
    }

    fn command(&mut self, ram: &MemBlock) {
        if self.cursor >= CAPACITY {
            self.active = false;
            return;
        }
        let word = long(ram.bytes(), self.cursor as usize);
        self.cursor += 4;
        if self.stage == 0 && word & (1 << 24) != 0 {
            self.active = false;
            return;
        }
        self.words[usize::from(self.stage)] = word;
        self.stage += 1;
        if self.stage != 3 {
            return;
        }
        self.stage = 0;
        self.source = self.words[2].saturating_mul(2);
        if self.mode() == 4 {
            self.table = self.source;
            return;
        }
        if !matches!(self.mode(), 0 | 2 | 3) || self.words[1] >= CAPACITY / 8 {
            self.active = false;
            return;
        }
        self.destination = self.words[1] * 8;
        self.left = (((self.words[0] & 0x1f_ffff) + 1) * 8).min(CAPACITY - self.destination);
        self.pending = 0;
        self.bits = 0;
        self.history = 0;
        self.repeats = 0;
        self.pen = 0;
        self.stage = 3;
    }

    fn token(&mut self, flash: &Storage) -> Option<u8> {
        if self.pending != 0 {
            let b = flash.data(self.pair);
            self.pair = self.pair.saturating_add(1);
            self.pending -= 1;
            return Some(b);
        }
        let b = flash.data(self.source);
        self.source = self.source.saturating_add(1);
        let index = match self.mode() {
            2 if b & 128 != 0 => b & 127,
            3 if self.bits == 0 => {
                self.control = b;
                self.bits = 8;
                return None;
            }
            3 => {
                let expanded = self.control & 128 != 0;
                self.control <<= 1;
                self.bits -= 1;
                if !expanded {
                    return Some(b);
                }
                b
            }
            _ => return Some(b),
        };
        self.pair = self.table.saturating_add(u32::from(index) * 2);
        self.pending = 2;
        None
    }

    /// Beats that pass before the one that can end the list. Each pen takes
    /// one or more, so this is a lower limit. The search stops at `enough`.
    fn ahead(&self, ram: &MemBlock, enough: u64) -> u64 {
        let mut list = *self;
        let mut beats = 0;
        // The pens written on the way, from the first to after the last.
        let (mut first, mut end) = (u32::MAX, 0);
        loop {
            if list.stage == 3 {
                first = first.min(list.destination);
                end = end.max(list.destination + list.left);
                beats += u64::from(list.left);
                list.stage = 0;
            }
            if beats >= enough || (list.cursor + 4 > first && list.cursor < end) {
                return beats;
            }
            list.command(ram);
            if !list.active {
                return beats;
            }
            beats += 1;
        }
    }

    fn beat(&mut self, ram: &mut MemBlock, flash: &Storage) {
        if self.stage < 3 {
            self.command(ram);
            return;
        }
        if self.repeats != 0 {
            self.repeats -= 1;
        } else {
            let Some(token) = self.token(flash) else {
                return;
            };
            match self.mode() {
                2 if token & 64 != 0 => self.repeats = token & 63,
                2 => self.pen = token & 63,
                3 if self.history == 2 => {
                    self.history = 0;
                    let count = token.wrapping_add(1);
                    if count == 0 {
                        return;
                    }
                    self.repeats = count - 1;
                }
                3 => {
                    self.history = if self.history == 1 && self.pen == token {
                        2
                    } else {
                        1
                    };
                    self.pen = token;
                }
                _ => self.pen = token,
            }
        }
        assert!(ram.set(self.destination as usize, self.pen));
        self.destination += 1;
        self.left -= 1;
        if self.left == 0 {
            self.stage = 0;
        }
    }
}

#[derive(Clone, Copy, Pod)]
struct Palette {
    #[id(1)]
    source: u32,
    #[id(2)]
    destination: u32,
    #[id(3)]
    left: u32,
    #[id(4)]
    controls: [u8; 4],
}

impl Palette {
    const IDLE: Self = Self {
        source: 0,
        destination: 0,
        left: 0,
        controls: [0; 4],
    };

    fn beat(&mut self, ram: &mut MemBlock, flash: &Storage) {
        let a = (self.source ^ 1).saturating_mul(2);
        let raw = u16::from_be_bytes([flash.data(a), flash.data(a.saturating_add(1))]);
        let mut colour = raw & 0x8000;
        for (shift, index) in [(0, 0), (5, 1), (10, 3)] {
            let c = u16::from(self.controls[index]);
            let level = (raw >> shift) & 31;
            let gain = c & 31;
            let value = match c & 0x60 {
                0x40 => level * gain / 32,
                0x60 => 31 - (31 - level) * (31 - gain) / 32,
                _ => level,
            };
            colour |= value << shift;
        }
        assert!(ram.set16w((self.destination ^ 1) as usize, colour));
        self.destination = (self.destination + 1) & 0x1_ffff;
        self.source = self.source.saturating_add(1);
        self.left -= 1;
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Engine {
    #[id(1)]
    list: u64,
    #[id(2)]
    due: u64,
    #[id(3)]
    palette_turn: bool,
    #[id(4)]
    character: Character,
    #[id(5)]
    palette: Palette,
}

impl Engine {
    pub(super) const IDLE: Self = Self {
        list: 0,
        due: 0,
        palette_turn: false,
        character: Character::IDLE,
        palette: Palette::IDLE,
    };

    pub(super) fn valid(&self, tick: u64, timing: Timing) -> bool {
        let valid = |time: u64, period: u16| {
            time == 0
                || (time >= tick && time % CLOCK == 0 && time - tick < CLOCK * u64::from(period))
        };
        valid(self.list, timing.list_cycles)
            && valid(self.due, timing.dma_cycles)
            && self.character.valid()
            && self.palette.left <= 0x1_ffff
            && self.palette.destination <= 0x1_ffff
            && (self.due == 0
                || if self.palette_turn {
                    self.palette.left != 0
                } else {
                    self.character.active
                })
    }

    pub(super) fn status(&self) -> u8 {
        u8::from(self.list != 0)
            | (u8::from(self.character.active) << 1)
            | (u8::from(self.palette.left != 0) << 2)
    }

    pub(super) fn occupied(&self) -> bool {
        self.due != 0
    }
}

impl Video {
    pub(super) fn trigger(&mut self, offset: usize, old: u8, at: u64, list_cycles: u16) {
        let io = &self.regs.io;
        let byte = io[offset];
        let dma = &mut self.regs.dma;
        match offset {
            0x83 if old & 9 == 9 && byte & 9 == 8 && dma.list == 0 => {
                assert!(self.captured.write(0, self.sprite.bytes()));
                self.regs.offsets.copy_from_slice(&io[..32]);
                self.scan.unsort();
                dma.list = at + CLOCK * u64::from(list_cycles);
            }
            0x99 if byte & 64 != 0 && !dma.character.active => {
                let lo = u16::from_be_bytes([io[0x96], io[0x97]]);
                let index = (u32::from(byte & 63) << 16) | u32::from(lo);
                dma.character = Character {
                    active: true,
                    cursor: index * 4,
                    table: dma.character.table,
                    ..Character::IDLE
                };
            }
            0xaf if byte & 2 != 0 && dma.palette.left == 0 => {
                dma.palette = Palette {
                    source: long(io, 0xa0),
                    destination: long(io, 0xa4) & 0x1_ffff,
                    left: (u32::from(byte & 1) << 16) | (long(io, 0xac) >> 16),
                    controls: long(io, 0xa8).to_be_bytes(),
                };
            }
            _ => (),
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.regs.dma.occupied()
    }

    /// End of the list capture.
    pub(crate) fn capture_end(&self) -> Option<u64> {
        let list = self.regs.dma.list;
        (list != 0).then_some(list)
    }

    /// Whether an engine wants the port for its next beat.
    pub(crate) fn waiting(&self) -> bool {
        let dma = &self.regs.dma;
        dma.due == 0 && (dma.character.active || dma.palette.left != 0)
    }

    /// End of the open beat.
    pub(crate) fn beat_end(&self) -> Option<u64> {
        self.busy().then_some(self.regs.dma.due)
    }

    /// Edge up to which no beat can end a transfer. The list capture can
    /// end before it. `from` is the first edge where a beat can start, and
    /// `until` is where the answer stops to matter.
    pub(crate) fn quiet_until(&self, from: u64, until: u64, clocks: u16) -> u64 {
        let dma = &self.regs.dma;
        let period = CLOCK * u64::from(clocks);
        let first = match self.beat_end() {
            Some(due) => due,
            None if self.waiting() => from + period,
            None => return u64::MAX,
        };
        let mut beats = until.saturating_sub(first) / period + 1;
        if dma.palette.left != 0 {
            beats = beats.min(u64::from(dma.palette.left) - 1);
        }
        if dma.character.active {
            beats = beats.min(dma.character.ahead(&self.chars, beats));
        }
        first + beats * period
    }

    /// Start a beat at a free port, unless an access of the CPU waited for
    /// the beat that ends at this edge (quirk 1 of `bus.rs`).
    pub(crate) fn arbitrate(&mut self, at: u64, free: u64, cpu_first: bool, clocks: u16) {
        if !self.busy() && free <= at && !cpu_first {
            self.grant(at, clocks);
        }
    }

    pub(super) fn grant(&mut self, at: u64, clocks: u16) {
        let dma = &mut self.regs.dma;
        if dma.character.active || dma.palette.left != 0 {
            dma.palette_turn = !dma.character.active || (dma.palette.left != 0 && dma.palette_turn);
            dma.due = at + CLOCK * u64::from(clocks);
        }
    }

    /// End what is due at this edge. The saved beam is `ahead` crystal
    /// periods behind it.
    pub(crate) fn complete(
        &mut self,
        at: u64,
        ahead: u32,
        flash: &Storage,
        emit: &mut impl FnMut(u64, Event),
    ) -> [Option<Transfer>; 2] {
        if self.regs.dma.due != 0 && self.regs.dma.due == at {
            self.regs.beam += ahead;
            if self.regs.dma.palette_turn {
                self.draw();
            } else if let Some(pen) = self.regs.dma.character.target() {
                self.disturb_cell(pen);
            }
            self.regs.beam -= ahead;
        }
        let dma = &mut self.regs.dma;
        let mut done = [None; 2];
        if dma.list != 0 && dma.list == at {
            dma.list = 0;
            done[0] = Some(Transfer::List);
        }
        if dma.due != 0 && dma.due == at {
            dma.due = 0;
            if dma.palette_turn {
                dma.palette.beat(&mut self.palette, flash);
                done[1] = (dma.palette.left == 0).then_some(Transfer::Palette);
            } else {
                let decoding = dma.character.stage == 2 && dma.character.cursor < CAPACITY;
                dma.character.beat(&mut self.chars, flash);
                if decoding && !matches!(dma.character.mode(), 0 | 2 | 3 | 4) {
                    emit(
                        at,
                        Event::UnsupportedCharacterCommand(dma.character.mode().to_le_bytes()[0]),
                    );
                }
                done[1] = (!dma.character.active).then_some(Transfer::Character);
            }
            dma.palette_turn = !dma.palette_turn;
        }
        done
    }
}
