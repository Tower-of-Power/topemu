// SPDX-License-Identifier: MPL-2.0
//! Map Tom blitter slots to the shared arbiter and its effect edges.
use top_bus::CycleKind;
use top_state::Pod;
use top_tom::blitter::{Action, Blitter as Engine, BurstRefusal, Image, Transfer, Unsupported};

use super::{
    bus::{Arbiter, Beat, BusState, arbiter::Request, deadline},
    debug::{Capture, DebugEvent},
    device::{Device, Signals},
    machine::BLITTER,
};
use crate::profile::{Hooks, Stage};

#[cfg(feature = "jag-play-stats")]
use super::play::stats::BlitterStats;

pub(super) const VERSION: u16 = 3;
pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JBLT", [3, 3, 0, 0]);

#[derive(Default)]
pub(super) struct Blitter {
    engine: Engine,
    next_local: Option<u64>,
    posted_at: Option<u64>,
    seq: u32,
    #[cfg(feature = "jag-play-stats")]
    pub stats: Option<BlitterStats>,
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
        self.replace(Self::default());
    }

    fn deadline(&self) -> Option<u64> {
        self.next_local
    }

    fn effects(&mut self, at: u64, signals: &mut Signals) {
        if self.local_tick_due(at) {
            self.next_local = None;
            if self.engine.active() {
                #[cfg(feature = "jag-play-stats")]
                if let Some(stats) = &mut self.stats {
                    stats.charge(1);
                }
                self.complete(0, signals);
            } else {
                signals.gpu |= 1 << 4;
            }
        }
    }

    // Keep request construction out of the per-clock loop even when the
    // plain Play specialization erases the timing hooks.
    #[inline(never)]
    fn post(&mut self, at: u64, bus: &mut Arbiter, hooks: impl Hooks) {
        if self.posted_at.is_some() || self.next_local.is_some_and(|due| at < due) {
            return;
        }
        if let Some(req) = self.request(at) {
            let _blitter = hooks.scope(Stage::JagBlitter);
            self.next_local = None;
            bus.post(req);
            self.posted_at = Some(at);
        } else if self.next_local.is_none() && self.engine.action() == Action::Tick {
            let _blitter = hooks.scope(Stage::JagBlitter);
            self.next_local = Some(deadline(at, 1, bus.period));
        }
    }
}

impl Blitter {
    pub const MASTER: u8 = BLITTER;

    /// A transfer fence is consumed by posting the pending slot, not a local tick.
    pub fn local_tick_due(&self, at: u64) -> bool {
        self.next_local == Some(at) && !matches!(self.engine.action(), Action::Transfer(_))
    }

    pub fn access(&mut self, beat: Beat, write: bool) -> Option<u64> {
        let offset = beat.addr - 0xf0_2200;
        if write {
            let (data, mask) = beat.word();
            if self.play_busy() {
                self.engine.write_while_busy(offset & !1, data, mask);
            } else {
                self.engine.write_word(offset & !1, data, mask);
            }
            #[cfg(feature = "jag-play-stats")]
            if let Some(stats) = &mut self.stats
                && !self.engine.active()
            {
                stats.cause = None;
            }
            None
        } else {
            let value = self.engine.read_word(offset & !1);
            let low_command = offset & !1 == 0x3a;
            Some(beat.select_word(if low_command && self.play_busy() {
                value & !1
            } else {
                value
            }))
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

    /// A running command keeps requesting through its internal ticks, so only
    /// higher ranks can enter. A collision stop releases the bus.
    pub fn held_rank(&self) -> Option<u8> {
        (self.active() && self.engine.action() != Action::Stopped)
            .then(|| if self.bushi() { 5 } else { 10 })
    }

    pub fn status(&self) -> u32 {
        self.engine.status() & !u32::from(self.play_busy())
    }

    /// `B_CMD` stays busy until a burst's scheduled completion edge.
    pub fn stable_play_status(&self) -> bool {
        self.play_busy()
    }

    fn play_busy(&self) -> bool {
        self.next_local.is_some() && !self.engine.active()
    }

    pub fn can_burst(&self) -> bool {
        self.engine.active()
            && self.next_local.is_none()
            && self.posted_at.is_none()
            && self.engine.action() != Action::Stopped
    }

    pub fn burst(
        &mut self,
        at: u64,
        period: u64,
        transfer: impl FnMut(Transfer) -> Option<(u64, u64)>,
    ) {
        let result = self.engine.play_burst(transfer);
        if let Ok(clocks) = result {
            self.next_local = Some(deadline(at, clocks, period));
            #[cfg(feature = "jag-play-stats")]
            if let Some(stats) = &mut self.stats {
                stats.cause = None;
            }
        } else if let Err(BurstRefusal::BusTarget { prefix_clocks }) = result
            && prefix_clocks != 0
        {
            self.next_local = Some(deadline(at, prefix_clocks, period));
        }
        #[cfg(feature = "jag-play-stats")]
        if let Err(reason) = result
            && let Some(stats) = &mut self.stats
        {
            stats.refused(reason);
        }
    }

    pub fn unsupported(&self) -> Option<Unsupported> {
        self.engine.unsupported()
    }

    pub fn finish_bus(&mut self, bus: &mut Arbiter, signals: &mut Signals) {
        if self.posted_at.is_some() {
            #[cfg(feature = "jag-play-stats")]
            if let Some(stats) = self.stats.as_mut().filter(|stats| stats.cause.is_some())
                && let Some(ticks) = bus.dma_service_ticks(BLITTER, self.seq)
            {
                stats.charge(ticks);
            }
            if let Some(data) = bus.take_dma_result(BLITTER, self.seq) {
                self.posted_at = None;
                self.seq = self.seq.wrapping_add(1);
                self.complete(data, signals);
            }
        }
    }

    fn complete(&mut self, data: u64, signals: &mut Signals) {
        if self.engine.complete(data) {
            #[cfg(feature = "jag-play-stats")]
            if let Some(stats) = &mut self.stats {
                stats.cause = None;
            }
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

    pub fn active(&self) -> bool {
        self.engine.active() || self.play_busy()
    }

    /// Whether a bus transfer is posted and not collected yet.
    pub fn waits_for_bus(&self) -> bool {
        self.posted_at.is_some()
    }

    /// Number of the next bus request, one more for each collected transfer.
    pub fn sequence(&self) -> u32 {
        self.seq
    }

    pub fn can_skip_clocks(&self) -> bool {
        !self.active() && self.posted_at.is_none()
    }

    /// The posted transfer with its sequence, read by a debugger before the
    /// bus may retire it.
    pub fn posted(&self) -> Option<(u32, Transfer)> {
        match self.engine.action() {
            Action::Transfer(transfer) if self.posted_at.is_some() => Some((self.seq, transfer)),
            _ => None,
        }
    }

    /// Report `posted` as retired when its sequence has moved on.
    pub fn observe_transfer(&self, posted: Option<(u32, Transfer)>, debug: &mut impl Capture) {
        if let Some((seq, transfer)) = posted
            && seq != self.seq
        {
            debug.push(DebugEvent::BlitTransfer {
                slot: transfer.slot,
                address: transfer.address,
                width: transfer.width,
            });
        }
    }

    /// Report a launch or an end since `was` was sampled. `by_write` marks a
    /// phase where only an MMIO write can end the command, which is ABORT.
    pub fn observe_edge(
        &self,
        was: bool,
        by_write: bool,
        raster: &top_tom::raster::Raster,
        debug: &mut impl Capture,
    ) {
        match (was, self.active()) {
            (false, true) => {
                debug.push(DebugEvent::BlitStart {
                    vc: raster.read(6).unwrap_or_default(),
                    hc: raster.read(4).unwrap_or_default(),
                });
                for (index, &value) in (0_u8..).zip(self.engine.programmed()) {
                    debug.push(DebugEvent::BlitRegister { index, value });
                }
            }
            (true, false) => debug.push(DebugEvent::BlitEnd { aborted: by_write }),
            _ => {}
        }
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
            Action::Idle => state.posted_at.is_none(),
            Action::Stopped => state.next_local.is_none() && state.posted_at.is_none(),
            Action::Transfer(_) => state.next_local.is_some() != state.posted_at.is_some(),
            Action::Tick => state.next_local.is_some() && state.posted_at.is_none(),
        };
        valid.then_some(Self {
            engine,
            next_local: state.next_local,
            posted_at: state.posted_at,
            seq: state.seq,
            #[cfg(feature = "jag-play-stats")]
            stats: None,
        })
    }

    /// Keep diagnostic totals across hardware reset or restore, but clear
    /// attribution for an operation from an earlier execution interval.
    pub fn replace(&mut self, replacement: Self) {
        #[cfg(feature = "jag-play-stats")]
        let replacement = {
            let mut replacement = replacement;
            replacement.stats = self.stats.take();
            if let Some(stats) = &mut replacement.stats {
                stats.cause = None;
            }
            replacement
        };
        *self = replacement;
    }

    pub fn valid_at(&self, bus: &BusState, cut: u64, period: u64, play: bool) -> bool {
        let play_delay = self.next_local.is_some() && self.engine.action() != Action::Tick;
        (!play_delay || play)
            && self
                .next_local
                .is_none_or(|t| t >= cut && t % period == 0 && (play_delay || t - cut < period))
            && self.posted_at.is_none_or(|t| t < cut && t % period == 0)
            && bus.matches_dma(BLITTER, self.posted_at.and_then(|t| self.request(t)))
    }
}
