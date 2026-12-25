// SPDX-License-Identifier: MPL-2.0
//! BSTR cursors and word buffers (spec §6).

use crate::{
    Bus, Core, Event, Op, Phase, Profile, Space, Width, WordBus,
    bus::{Transfer, Use},
    psw,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Cursor {
    address: u32,
    bit: u8,
}

impl Cursor {
    fn new(address: u32, bit: u32) -> Self {
        Self {
            address: address & !3,
            bit: (bit & 31) as u8,
        }
    }

    /// Return true on crossing a word boundary.
    fn step(&mut self, down: bool) -> bool {
        if down {
            if self.bit == 0 {
                self.address = self.address.wrapping_sub(4);
                self.bit = 31;
                return true;
            }
            self.bit -= 1;
        } else {
            if self.bit == 31 {
                self.address = self.address.wrapping_add(4);
                self.bit = 0;
                return true;
            }
            self.bit += 1;
        }
        false
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StringWork {
    source: Cursor,
    destination: Cursor,
    source_word: Option<u32>,
    destination_word: Option<u32>,
    remaining: u32,
    skipped: u32,
}

impl StringWork {
    /// No bit string in progress: no word is buffered and nothing remains.
    /// `start_string` loads the cursors and counts before the first beat.
    pub(crate) const EMPTY: Self = Self {
        source: Cursor { address: 0, bit: 0 },
        destination: Cursor { address: 0, bit: 0 },
        source_word: None,
        destination_word: None,
        remaining: 0,
        skipped: 0,
    };

    pub(crate) fn valid(self, phase: Phase, transfer: Option<Transfer>, path: crate::Path) -> bool {
        let search = path == crate::Path::Search;
        if !search && path != crate::Path::String
            || (self.source.address | self.destination.address) & 3 != 0
        {
            return false;
        }
        match (phase, transfer) {
            (Phase::StringBoundary, None) => {
                self.remaining != 0
                    && self.destination_word.is_none()
                    && (!search || self.source_word.is_none())
            }
            (Phase::StringSearch, None) => {
                search
                    && self.remaining != 0
                    && self.source_word.is_some()
                    && self.destination_word.is_none()
            }
            (Phase::String, Some(t)) => match t.use_ {
                Use::StringSource => {
                    self.remaining != 0
                        && t.address == self.source.address
                        && self.source_word.is_none()
                }
                Use::StringDestination => {
                    !search
                        && self.remaining != 0
                        && t.address == self.destination.address
                        && self.source_word.is_some()
                        && self.destination_word.is_none()
                }
                Use::StringWrite => {
                    !search
                        && self.destination_word.is_none()
                        && (self.remaining == 0 || self.destination.bit == 0)
                        && t.address
                            == if self.destination.bit == 0 {
                                self.destination.address.wrapping_sub(4)
                            } else {
                                self.destination.address
                            }
                }
                _ => false,
            },
            _ => false,
        }
    }
}

impl<P: Profile> Core<P> {
    pub(crate) fn start_string(&mut self) {
        let r = &self.s.gpr;
        self.s.string = StringWork {
            source: Cursor::new(r[30], r[27]),
            destination: Cursor::new(r[29], r[26]),
            remaining: r[28],
            skipped: r[29],
            ..StringWork::EMPTY
        };
        let search = self.is_search();
        if self.s.string.remaining != 0 {
            self.s.phase = Phase::String;
        } else {
            if search {
                self.flags(psw::Z, psw::Z);
            } else {
                self.publish_string(false);
            }
            self.finish(self.next_pc());
        }
    }

    fn is_search(&self) -> bool {
        self.instruction().op.form().path == crate::Path::Search
    }

    pub(crate) fn advance_string(&mut self, bus: &impl Bus) {
        let op = self.instruction().op;
        let work = &mut self.s.string;
        let Some(source) = work.source_word else {
            let address = work.source.address;
            self.string_bus(bus, Use::StringSource, address, 0);
            return;
        };
        let mut destination = if let Some(word) = work.destination_word {
            word
        } else if work.destination.bit == 0
            && work.remaining >= 32
            && matches!(op, Op::Movbsu | Op::Notbsu)
        {
            0
        } else {
            let address = work.destination.address;
            self.string_bus(bus, Use::StringDestination, address, 0);
            return;
        };
        let address = work.destination.address;
        loop {
            let src = source >> work.source.bit & 1;
            let old = destination >> work.destination.bit & 1;
            let bit = match op {
                Op::Orbsu => old | src,
                Op::Andbsu => old & src,
                Op::Xorbsu => old ^ src,
                Op::Movbsu => src,
                Op::Ornbsu => old | (src ^ 1),
                Op::Andnbsu => old & (src ^ 1),
                Op::Xornbsu => old ^ (src ^ 1),
                Op::Notbsu => src ^ 1,
                _ => unreachable!("search uses a dedicated read/compare phase"),
            };
            let mask = 1 << work.destination.bit;
            destination = (destination & !mask) | (bit << work.destination.bit);
            work.remaining -= 1;
            let next_source = work.source.step(false);
            let next_destination = work.destination.step(false);
            if next_source {
                work.source_word = None;
            }
            if next_destination || work.remaining == 0 {
                work.destination_word = None;
                self.string_bus(bus, Use::StringWrite, address, destination);
                return;
            }
            if next_source {
                work.destination_word = Some(destination);
                return;
            }
        }
    }

    fn string_bus(&mut self, bus: &impl Bus, use_: Use, address: u32, word: u32) {
        let split = bus.word_bus(Space::Memory, address, use_.write()) == WordBus::Split16;
        self.transfer(Transfer::new(use_, address, Width::Word, split, 2, 2, word));
    }

    pub(crate) fn string_transferred(&mut self, use_: Use, value: u32) -> Option<Event> {
        match use_ {
            Use::StringSource => {
                self.s.string.source_word = Some(value);
                if self.is_search() {
                    self.s.phase = Phase::StringSearch;
                    self.s.clocks = 1;
                }
            }
            Use::StringDestination => self.s.string.destination_word = Some(value),
            Use::StringWrite => {
                self.publish_string(false);
                self.string_boundary();
                return Some(Event::StringProgress);
            }
            _ => unreachable!("a bit-string transfer has a string role"),
        }
        None
    }

    pub(crate) fn finish_search(&mut self) -> Event {
        let op = self.instruction().op;
        let down = matches!(op, Op::Sch0bsd | Op::Sch1bsd);
        let wanted = u32::from(matches!(op, Op::Sch1bsu | Op::Sch1bsd));
        let work = &mut self.s.string;
        let source_bits = work
            .source_word
            .take()
            .expect("search starts after a source read");
        let hit = loop {
            let bit = source_bits >> work.source.bit & 1;
            work.remaining -= 1;
            let edge = work.source.step(down);
            if bit == wanted {
                break true;
            }
            work.skipped = work.skipped.wrapping_add(1);
            if edge || work.remaining == 0 {
                break false;
            }
        };
        let exhausted = work.remaining == 0;
        self.publish_string(true);
        if hit || exhausted {
            self.flags(psw::Z, if hit { 0 } else { psw::Z });
            self.finish(self.next_pc());
        } else {
            self.s.phase = Phase::StringBoundary;
        }
        Event::StringProgress
    }

    fn string_boundary(&mut self) {
        if self.s.string.remaining == 0 {
            self.finish(self.next_pc());
        } else {
            self.s.phase = Phase::StringBoundary;
        }
    }

    fn publish_string(&mut self, search: bool) {
        let work = self.s.string;
        self.write(30, work.source.address);
        self.write(27, u32::from(work.source.bit));
        self.write(28, work.remaining);
        if search {
            self.write(29, work.skipped);
        } else {
            self.write(29, work.destination.address);
            self.write(26, u32::from(work.destination.bit));
        }
    }
}

top_state::pod_struct!(Cursor { 1 => address: u32, 2 => bit: u8 => 0..32 });
top_state::pod_struct!(StringWork {
    1 => source: Cursor, 2 => destination: Cursor, 3 => source_word: Option<u32>,
    4 => destination_word: Option<u32>, 5 => remaining: u32, 6 => skipped: u32,
});
