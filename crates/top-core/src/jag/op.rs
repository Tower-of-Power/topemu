// SPDX-License-Identifier: MPL-2.0
//! Connect the Tom Object Processor to HDB, the phrase arbiter and IRQs.

use top_bus::CycleKind;
use top_state::Pod;
use top_tom::{
    op::{Interrupt, ObjectProcessor as Engine, Stage},
    raster::Raster,
};

use super::{
    bus::{Arbiter, Beat, BusState, arbiter::Request},
    debug::{Capture, DebugEvent},
    device::{Device, Signals},
    machine::OP,
};
use crate::profile::{Hooks, Stage as ProfileStage};

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JOPR", [3, 2, 0, 0]);
pub(super) const VERSION: u16 = 2;

#[derive(Clone, Copy, Pod)]
pub(super) struct ObjectProcessor {
    #[id(1)]
    pub engine: Engine,
    #[id(2)]
    posted_at: Option<u64>,
    #[id(3)]
    seq: u32,
}

impl ObjectProcessor {
    pub(super) const RESET: Self = Self {
        engine: Engine::RESET,
        // No bus request is waiting for a grant.
        posted_at: None,
        // Number of the first bus request.
        seq: 0,
    };
}

impl Device for ObjectProcessor {
    fn reset(&mut self) {
        *self = Self::RESET;
    }

    fn mmio(&mut self, beat: Beat, write: bool, _: u64) -> Option<u64> {
        let [_, _, hi, lo] = beat.addr.to_be_bytes();
        let word = u16::from_be_bytes([hi, lo]) & !1;
        if write {
            let (data, mask) = beat.word();
            self.engine.write(word, data, mask);
            None
        } else {
            self.engine.read(word).map(|data| beat.select_word(data))
        }
    }

    // As with the blitter, keep the DMA post out of the plain scheduler loop.
    #[inline(never)]
    fn post(&mut self, at: u64, bus: &mut Arbiter, hooks: impl Hooks) {
        if self.posted_at.is_none()
            && let Some(req) = self.request(at)
        {
            let _objects = hooks.scope(ProfileStage::JagObjects);
            bus.post(req);
            self.posted_at = Some(at);
        }
    }
}

impl ObjectProcessor {
    pub const MASTER: u8 = OP;

    pub fn idle(&self) -> bool {
        self.engine.idle()
    }

    /// Whether a phrase is posted and not collected yet.
    pub fn waits_for_bus(&self) -> bool {
        self.posted_at.is_some()
    }

    /// Number of the next bus request, one more for each collected phrase.
    pub fn sequence(&self) -> u32 {
        self.seq
    }

    pub fn can_skip_clocks(&self, raster: &Raster, at: u64) -> bool {
        let pass = raster.pass();
        self.idle()
            && self.posted_at.is_none()
            && pass.is_none_or(|pass| pass.start < at)
            && (self.engine.pass().is_none() || self.engine.pass() == pass)
    }

    pub fn can_draw_inline(&self, at: u64) -> bool {
        self.posted_at.is_none() && self.engine.pass().is_some_and(|pass| pass.start == at)
    }

    /// The rank ceiling during a pass gap with RELEASE clear.
    pub fn held_rank(&self) -> Option<u8> {
        self.engine.holds_bus().then_some(6)
    }

    pub fn sample_video<D: Capture>(
        &mut self,
        at: u64,
        raster: &Raster,
        bus: &mut Arbiter,
        debug: &mut D,
    ) {
        let pass = raster.pass();
        if self.engine.pass().is_some() && self.engine.pass() != pass {
            if D::ENABLED {
                debug.push(DebugEvent::OpPassEnd { cut_off: true });
            }
            self.engine.stop();
            if bus.drop_pending_op() {
                self.posted_at = None;
                self.seq = self.seq.wrapping_add(1);
            }
        }
        if let Some(pass) = pass.filter(|pass| pass.start == at) {
            let vc = raster.read(6).unwrap_or_default();
            self.engine.begin(pass, vc);
            if D::ENABLED {
                debug.push(DebugEvent::OpPass {
                    vc: vc & 0x7ff,
                    hc: raster.read(4).unwrap_or_default(),
                    olp: self.engine.olp(),
                    vmode: raster.register(0x28).unwrap_or_default(),
                });
                if self.engine.pass().is_none() {
                    debug.push(DebugEvent::OpPassEnd { cut_off: false });
                }
            }
        }
    }

    /// A granted beat still owns the bus through its effect edge. An expired
    /// pass publishes no further effects or beats, including writeback.
    pub fn expired_beat(&self, ready: u64) -> bool {
        self.posted_at == Some(ready) && !self.accepts_beat(ready)
    }

    fn accepts_beat(&self, ready: u64) -> bool {
        self.engine.pass().is_some_and(|pass| ready >= pass.start)
    }

    pub fn finish_bus<O: top_bus::Observer, D: Capture>(
        &mut self,
        bus: &mut Arbiter,
        raster: &Raster,
        signals: &mut Signals,
        debug: &mut D,
    ) -> Option<Stage> {
        let mut latch = None;
        if let Some(ready) = self.posted_at {
            if let Some(data) = bus.take_dma_result(OP, self.seq) {
                self.posted_at = None;
                self.seq = self.seq.wrapping_add(1);
                if self.accepts_beat(ready) {
                    if O::DRAW_LIST {
                        latch = self.engine.draw_latch(data);
                    }
                    let beat = D::ENABLED
                        .then(|| self.engine.stage().zip(self.engine.transfer()))
                        .flatten();
                    let was_running = D::ENABLED && self.engine.pass().is_some();
                    let hc = raster.read(4).unwrap_or_default();
                    // Judged before the header moves the list on.
                    let taken = D::ENABLED && self.engine.branch_taken(data, hc);
                    let fault_vc =
                        (D::ENABLED && debug.faults_enabled()).then(|| self.engine.latched_vc());
                    match self.engine.complete(data, hc) {
                        Some(Interrupt::Gpu) => signals.gpu |= 1 << 3,
                        Some(Interrupt::Host) => signals.tom |= 1 << 2,
                        None => {}
                    }
                    if let Some((stage, transfer)) = beat {
                        if let Some(vc) = fault_vc {
                            super::faults::object(
                                debug,
                                stage,
                                transfer.address,
                                data,
                                vc,
                                self.engine.pass().is_none(),
                            );
                        }
                        let next = self
                            .engine
                            .transfer()
                            .filter(|_| self.engine.stage() == Some(Stage::Header));
                        debug.push(DebugEvent::OpPhrase {
                            stage,
                            address: transfer.address,
                            data: transfer.write.unwrap_or(data),
                            next: next.map(|transfer| transfer.address),
                            taken: stage == Stage::Header && data & 7 == 3 && taken,
                        });
                    }
                    if was_running && self.engine.pass().is_none() {
                        debug.push(DebugEvent::OpPassEnd { cut_off: false });
                    }
                }
            }
        }
        latch
    }

    fn request(&self, ready: u64) -> Option<Request> {
        let slot = self.engine.transfer()?;
        Some(Request {
            owner: OP,
            seq: self.seq,
            addr: slot.address,
            width: 8,
            kind: if slot.write.is_some() {
                CycleKind::Write
            } else {
                CycleKind::Read
            },
            data: slot.write.unwrap_or_default(),
            ready,
            byte_enable: u8::MAX,
            ..Request::default()
        })
    }

    pub fn valid_at(&self, bus: &BusState, raster: &Raster, cut: u64, period: u64) -> bool {
        if self.engine.pass().is_some_and(|pass| {
            raster.pass() != Some(pass) || pass.start >= cut || pass.start % period != 0
        }) {
            return false;
        }
        let Some(ready) = self.posted_at else {
            return bus.matches_dma(OP, None);
        };
        ready < cut
            && ready % period == 0
            && if self.accepts_beat(ready) {
                self.request(ready)
                    .is_some_and(|request| bus.matches_dma(OP, Some(request)))
            } else {
                bus.matches_expired_op(ready, self.seq)
            }
    }
}

impl crate::System<super::Jag> {
    /// The latest active bitmap skipped for undefined depth or alignment.
    /// The diagnostic remains available until reset.
    #[must_use]
    pub const fn jag_op_unsupported(&self) -> Option<super::JagOpUnsupported> {
        self.machine.sys.board.op.engine.unsupported()
    }
}
