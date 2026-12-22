// SPDX-License-Identifier: MPL-2.0
//! Map Tom blitter slots to the shared arbiter and its effect edges.
use top_bus::CycleKind;
use top_state::Pod;
use top_tom::blitter::{Action, Blitter as Engine, Image, Unsupported};

use super::{
    bus::{Arbiter, Beat, BusState, arbiter::Request, deadline},
    device::{Device, Signals},
    machine::BLITTER,
};

pub(super) const VERSION: u16 = 3;
pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JBLT", [3, 3, 0, 0]);

#[derive(Default)]
pub(super) struct Blitter {
    engine: Engine,
    next_local: Option<u64>,
    posted_at: Option<u64>,
    seq: u32,
}

#[derive(Clone, Copy, Pod)]
pub(super) struct State {
    #[id(1)]
    image: Image,
    #[id(2)]
    next_local: Option<u64>,
    #[id(3)]
    posted_at: Option<u64>,
    #[id(4)]
    seq: u32,
}

impl Device for Blitter {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn deadline(&self) -> Option<u64> {
        self.next_local
    }

    fn effects(&mut self, at: u64, signals: &mut Signals) {
        if self.next_local == Some(at) {
            self.next_local = None;
            self.complete(0, signals);
        }
    }

    fn post(&mut self, at: u64, bus: &mut Arbiter) {
        if self.posted_at.is_some() {
            return;
        }
        if let Some(req) = self.request(at) {
            bus.post(req);
            self.posted_at = Some(at);
        } else if self.next_local.is_none() && self.engine.action() == Action::Tick {
            self.next_local = Some(deadline(at, 1, bus.period));
        }
    }
}

impl Blitter {
    pub const MASTER: u8 = BLITTER;

    pub fn access(&mut self, beat: Beat, write: bool) -> Option<u64> {
        let offset = beat.addr - 0xf0_2200;
        if write {
            let (data, mask) = beat.word();
            self.engine.write_word(offset & !1, data, mask);
            None
        } else {
            Some(beat.select_word(self.engine.read_word(offset & !1)))
        }
    }

    pub fn debug_active_write(&self, beat: Beat) -> bool {
        let (data, mask) = beat.word();
        self.engine
            .debug_active_write((beat.addr - 0xf0_2200) & !1, data, mask)
    }

    pub fn bushi(&self) -> bool {
        self.engine.bushi()
    }

    pub fn status(&self) -> u32 {
        self.engine.status()
    }

    pub fn unsupported(&self) -> Option<Unsupported> {
        self.engine.unsupported()
    }

    pub fn finish_bus(&mut self, bus: &mut Arbiter, signals: &mut Signals) {
        if self.posted_at.is_some() {
            if let Some(data) = bus.take_dma_result(BLITTER, self.seq) {
                self.posted_at = None;
                self.seq = self.seq.wrapping_add(1);
                self.complete(data, signals);
            }
        }
    }

    fn complete(&mut self, data: u64, signals: &mut Signals) {
        if self.engine.complete(data) {
            signals.gpu |= 1 << 4;
        }
    }

    fn request(&self, ready: u64) -> Option<Request> {
        let Action::Transfer(slot) = self.engine.action() else {
            return None;
        };
        Some(Request {
            owner: Self::MASTER,
            seq: self.seq,
            addr: slot.address,
            width: slot.width,
            kind: if slot.write.is_some() {
                CycleKind::Write
            } else {
                CycleKind::Read
            },
            data: slot.write.unwrap_or(0),
            ready,
            byte_enable: u8::MAX,
            ..Request::default()
        })
    }

    pub fn state(&self) -> State {
        State {
            image: self.engine.image(),
            next_local: self.next_local,
            posted_at: self.posted_at,
            seq: self.seq,
        }
    }

    pub fn from_state(state: &State) -> Option<Self> {
        let engine = Engine::from_image(&state.image)?;
        let valid = match engine.action() {
            Action::Idle | Action::Stopped => {
                state.next_local.is_none() && state.posted_at.is_none()
            }
            Action::Transfer(_) => state.next_local.is_none() && state.posted_at.is_some(),
            Action::Tick => state.next_local.is_some() && state.posted_at.is_none(),
        };
        valid.then_some(Self {
            engine,
            next_local: state.next_local,
            posted_at: state.posted_at,
            seq: state.seq,
        })
    }

    pub fn valid_at(&self, bus: &BusState, cut: u64, period: u64) -> bool {
        self.next_local
            .is_none_or(|t| t >= cut && t % period == 0 && t - cut < period)
            && self.posted_at.is_none_or(|t| t < cut && t % period == 0)
            && bus.matches_dma(BLITTER, self.posted_at.and_then(|t| self.request(t)))
    }
}
