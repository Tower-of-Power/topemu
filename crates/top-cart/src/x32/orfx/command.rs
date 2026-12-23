// SPDX-License-Identifier: MPL-2.0
//! Alternating command-page decoder and checked private RAM transfers.

use alloc::vec::Vec;

use super::render::Scene;

#[derive(Default)]
enum Parameter {
    #[default]
    Opcode,
    Address(usize),
    Data(u16),
    Digest,
    Count(u16),
}

#[derive(Default, PartialEq, Eq)]
enum Failure {
    #[default]
    None,
    Rejected,
    Capacity,
    Gap,
}

#[derive(Default)]
struct Unit {
    next: Parameter,
    sum: u16,
    count: u16,
    first: bool,
    authorized: bool,
    failure: Failure,
    mask: u16,
    page: bool,
}

#[derive(Default)]
pub(super) struct Stream {
    unit: Unit,
    last: u16,
    bank: Option<usize>,
    pointer: usize,
    pending: Vec<(usize, usize, u16)>,
    pub(super) checks: u16,
    pub(super) duplicates: u16,
    pub(super) failures: u16,
    pub(super) accepted: u16,
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Draw(usize, bool),
    Show(usize),
    Load,
    Sum(usize),
}

impl Stream {
    pub(super) fn status(&self) -> u16 {
        match self.unit.failure {
            Failure::None => 0,
            Failure::Rejected | Failure::Capacity => 0x200,
            Failure::Gap => 0x600,
        }
    }

    pub(super) fn sync(&mut self) {
        if matches!(self.unit.next, Parameter::Address(_)) {
            self.bank = None;
        }
        self.pending.clear();
        self.unit = Unit {
            first: true,
            ..Unit::default()
        };
    }

    fn fail(&mut self) {
        self.pending.clear();
        if self.unit.failure == Failure::None {
            self.failures = self.failures.wrapping_add(1);
            self.unit.failure = Failure::Rejected;
        }
        self.unit.authorized = false;
    }

    fn accumulate(&mut self, word: u16) {
        self.unit.authorized = false;
        self.unit.sum = self.unit.sum.wrapping_add(word);
        self.unit.count = self.unit.count.wrapping_add(1);
    }

    fn commit(&mut self, scene: &mut Scene, digest: u16, count: u16) {
        self.checks = self.checks.wrapping_add(1);
        if self.unit.failure == Failure::None && digest == self.unit.sum && count == self.unit.count
        {
            for (bank, address, word) in self.pending.drain(..) {
                scene.memory[bank][address] = word;
            }
            self.unit.authorized = true;
        } else {
            self.fail();
        }
        self.unit.sum = 0;
        self.unit.count = 0;
    }

    fn stage(&mut self, scene: &Scene, word: u16) {
        if let Some(bank) = self.bank.filter(|&b| b < scene.memory.len()) {
            let address = self.pointer & (scene.memory[bank].len() - 1);
            if self.pending.len() == 256 {
                self.fail();
                self.unit.failure = Failure::Capacity;
            } else {
                self.pending.push((bank, address, word));
            }
        }
        self.pointer = (self.pointer + 1) & 0xffff;
    }

    pub(super) fn submit(&mut self, offset: u32, scene: &mut Scene) -> Option<Action> {
        let page = offset & 0x2_0000 != 0;
        let encoded = u16::try_from((offset >> 1) & 0xffff).unwrap();
        if self.unit.page == page && encoded == self.last {
            self.duplicates = self.duplicates.wrapping_add(1);
            return None;
        }
        if self.unit.page == page {
            self.fail();
            self.unit.failure = Failure::Gap;
        }
        self.last = encoded;
        self.unit.page = page;
        self.unit.mask = self.unit.mask.wrapping_add(0x9e37);
        self.accepted = self.accepted.wrapping_add(1);
        let first = core::mem::take(&mut self.unit.first);
        if matches!(self.unit.failure, Failure::Capacity | Failure::Gap) {
            return None;
        }
        let word = encoded ^ self.unit.mask;
        match core::mem::take(&mut self.unit.next) {
            Parameter::Opcode => return self.opcode(word, first),
            Parameter::Address(bank) => {
                self.accumulate(word);
                self.bank = Some(bank);
                self.pointer = usize::from(word);
            }
            Parameter::Data(left) => {
                self.accumulate(word);
                self.stage(scene, word);
                if left > 1 {
                    self.unit.next = Parameter::Data(left - 1);
                }
            }
            Parameter::Digest => self.unit.next = Parameter::Count(word),
            Parameter::Count(digest) => self.commit(scene, digest, word),
        }
        None
    }

    fn opcode(&mut self, word: u16, first: bool) -> Option<Action> {
        let dest = usize::from(word & 1);
        match word >> 12 {
            1 => {
                self.accumulate(word);
                self.unit.next = Parameter::Address(usize::from(word & 7));
            }
            2 => {
                self.accumulate(word);
                if word & 4095 != 0 {
                    self.unit.next = Parameter::Data(word & 4095);
                }
            }
            3 | 7 => {
                if !core::mem::take(&mut self.unit.authorized) {
                    self.fail();
                } else if word >> 12 == 3 {
                    return Some(Action::Draw(dest, word & 2 != 0));
                } else {
                    return Some(Action::Sum(usize::from(word & 31)));
                }
            }
            4 if first => return Some(Action::Show(dest)),
            5 if first => return Some(Action::Load),
            6 => self.unit.next = Parameter::Digest,
            _ => {}
        }
        None
    }
}
