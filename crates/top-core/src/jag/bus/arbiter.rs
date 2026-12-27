// SPDX-License-Identifier: MPL-2.0
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Event, Finish, Observer, ProbeEvent,
    SampleAt, Timing, observe::RegisterSample,
};
use top_state::Pod;
use top_time::Time;

use crate::{
    exec::{Exec, Execution, Resource},
    profile::{Hooks, Stage},
};

use super::super::board::{Board, DRAM_MASK, undriven};
use super::super::debug::{Capture, DebugAccess, DebugEvent};
use super::super::draw;
use super::super::machine::{BLITTER, CPU, DSP, GPU, OP, REFRESH};

mod play_dram;

pub(in crate::jag) fn deadline(at: u64, ticks: u64, period: u64) -> u64 {
    ticks
        .checked_mul(period)
        .and_then(|dt| at.checked_add(dt))
        .unwrap_or(u64::MAX)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub(in crate::jag) enum Target {
    #[default]
    Hole = 0,
    Dram0 = 1,
    Dram1 = 2,
    Console = 3,
    Cart = 4,
    Asic = 5,
    Butch = 6,
    Expansion = 7,
    Iack = 8,
    Fault = 9,
    Pin = 10,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(in crate::jag) struct Request {
    #[id(1)]
    pub owner: u8,
    #[id(2)]
    pub seq: u32,
    #[id(3)]
    pub addr: u32,
    #[id(4)]
    pub width: u8,
    #[id(5)]
    pub kind: CycleKind,
    #[id(6)]
    pub data: u64,
    #[id(7)]
    pub ready: u64,
    #[id(8)]
    pub dma: bool,
    #[id(9)]
    pub hog: bool,
    #[id(10)]
    pub cpu: Option<CycleReq>,
    /// Bit 7 is the first requested byte. Ignored for reads.
    #[id(11)]
    pub byte_enable: u8,
}

impl Request {
    pub(in crate::jag) fn cpu(req: CycleReq) -> Self {
        Self {
            owner: CPU,
            seq: req.seq,
            addr: req.addr & 0xff_ffff,
            width: req.size as u8,
            kind: req.kind,
            data: u64::from(req.data),
            ready: req.request.edge,
            dma: false,
            hog: false,
            cpu: Some(req),
            byte_enable: u8::MAX,
        }
    }

    fn rank(self, boost: bool, bushi: bool, dma: [bool; 2]) -> u8 {
        match self.owner {
            DSP if self.kind != CycleKind::Fetch && dma[1] => 3,
            GPU if self.kind != CycleKind::Fetch && dma[0] => 4,
            BLITTER if bushi => 5,
            OP => 6,
            DSP => 7,
            CPU if boost => 8,
            GPU => 9,
            BLITTER => 10,
            _ => 11,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(in crate::jag) struct Beat {
    #[id(1)]
    pub target: Target,
    #[id(2)]
    pub addr: u32,
    #[id(3)]
    pub len: u8,
    #[id(4)]
    pub lanes: u8,
    #[id(5)]
    pub data: [u8; 8],
    #[id(6)]
    pub byte_enable: u8,
}

impl Beat {
    pub fn word(self) -> (u16, u16) {
        let first = u16::from(self.byte_enable & 0x80 != 0) * 0xff;
        let second = u16::from(self.byte_enable & 0x40 != 0) * 0xff;
        if self.len == 1 {
            let shift = (1 - (self.addr & 1)) * 8;
            (
                u16::from(self.data[0] & first.to_le_bytes()[0]) << shift,
                first << shift,
            )
        } else {
            let mask = first << 8 | second;
            (
                u16::from_be_bytes([self.data[0], self.data[1]]) & mask,
                mask,
            )
        }
    }

    pub fn select_word(self, word: u16) -> u64 {
        if self.len == 1 {
            u64::from(word.to_be_bytes()[(self.addr & 1) as usize])
        } else {
            u64::from(word)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
struct Grant {
    #[id(1)]
    req: Request,
    #[id(2)]
    at: u64,
    #[id(3)]
    effect: u64,
    #[id(4)]
    offset: u8,
    #[id(5)]
    beat: Beat,
    #[id(6)]
    data: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
struct Receipt {
    #[id(1)]
    req: Request,
    #[id(2)]
    grant: u64,
    #[id(3)]
    effect: u64,
    #[id(4)]
    sample: u64,
    #[id(5)]
    end: u64,
    #[id(6)]
    data: u64,
    #[id(7)]
    status: CycleStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(in crate::jag) struct BusState {
    #[id(1)]
    pub memcon1: u16,
    #[id(2)]
    pub memcon2: u16,
    #[id(3)]
    pending: [Option<Request>; 5],
    #[id(4)]
    active: Option<Grant>,
    #[id(5)]
    receipts: [Option<Receipt>; 5],
    #[id(6)]
    release: u64,
    #[id(7)]
    tas: bool,
    #[id(8)]
    pub boost: bool,
    #[id(9)]
    refresh_at: Option<u64>,
    #[id(10)]
    refresh_due: u32,
    #[id(11)]
    refresh_batch: u32,
    #[id(12)]
    rows: [Option<u32>; 2],
}

impl Default for BusState {
    fn default() -> Self {
        Self {
            memcon1: 1,
            memcon2: 1 << 12,
            pending: [None; 5],
            active: None,
            receipts: [None; 5],
            release: 0,
            tas: false,
            boost: false,
            refresh_at: None,
            refresh_due: 0,
            refresh_batch: 0,
            rows: [None; 2],
        }
    }
}

pub(in crate::jag) struct Arbiter {
    pub state: BusState,
    pub period: u64,
    pending_mask: u8,
}

impl Arbiter {
    pub fn new(period: u64) -> Self {
        Self {
            state: BusState::default(),
            period,
            pending_mask: 0,
        }
    }

    fn compute_pending_mask(pending: &[Option<Request>; 5]) -> u8 {
        let mut mask = 0_u8;
        for (index, slot) in pending.iter().enumerate() {
            if slot.is_some() {
                mask |= 1_u8 << index;
            }
        }
        mask
    }

    pub fn restore_state(&mut self, state: &BusState) {
        self.state = *state;
        self.pending_mask = Self::compute_pending_mask(&self.state.pending);
    }

    pub fn refresh_config(&mut self, data: u16, at: u64) {
        let old = self.state.memcon2;
        self.state.memcon2 = data;
        if old & 0xff != data & 0xff {
            self.state.rows = [None; 2];
        }
        if old & 0xf00 != data & 0xf00 {
            self.state.refresh_at = self.refresh_next(at);
            self.state.refresh_due = 0;
            self.state.refresh_batch = 0;
        }
    }

    fn refresh_next(&self, at: u64) -> Option<u64> {
        let rate = u64::from((self.state.memcon2 >> 8) & 15);
        (rate != 0).then(|| deadline(at, 64 * (rate + 1), self.period))
    }

    pub fn refresh(&mut self, at: u64, op_idle: bool) {
        if self.state.refresh_at == Some(at) {
            self.state.refresh_due = self.state.refresh_due.saturating_add(1);
            self.state.refresh_at = self.refresh_next(at);
        }
        if self.state.refresh_due >= 8 || op_idle {
            self.state.refresh_batch = self.state.refresh_due;
        }
    }

    pub fn post(&mut self, req: Request) {
        let i = usize::from(req.owner);
        if self.state.active.is_some_and(|g| g.req == req) || self.state.receipts[i].is_some() {
            return;
        }
        debug_assert!(self.state.pending[i].is_none_or(|old| old == req));
        self.state.pending[i] = Some(req);
        self.pending_mask |= 1_u8 << i;
    }

    /// Publish or poll an independent initiator's stable token. Use this
    /// from a device hook to consume a completed result exactly once.
    pub fn dma_access(&mut self, req: Request) -> Option<u64> {
        let i = usize::from(req.owner);
        if let Some(result) = self.state.receipts[i].filter(|r| r.req.seq == req.seq) {
            self.state.receipts[i] = None;
            return Some(result.data);
        }
        if self.state.pending[i].is_none()
            && self.state.active.is_none_or(|g| g.req.owner != req.owner)
        {
            self.post(req);
        }
        None
    }

    pub fn take_dma_result(&mut self, owner: u8, seq: u32) -> Option<u64> {
        let receipt = &mut self.state.receipts[usize::from(owner)];
        if receipt.is_some_and(|r| r.req.seq == seq) {
            receipt.take().map(|r| r.data)
        } else {
            None
        }
    }

    #[cfg(feature = "jag-play-stats")]
    pub fn dma_service_ticks(&self, owner: u8, seq: u32) -> Option<u64> {
        self.state.receipts[usize::from(owner)]
            .filter(|r| r.req.seq == seq)
            .map(|r| (r.end - r.grant) / self.period)
    }

    /// Whether this master has a completed transfer to collect.
    pub fn dma_result_ready(&self, owner: u8) -> bool {
        self.state.receipts[usize::from(owner)].is_some()
    }

    pub fn drop_pending_op(&mut self) -> bool {
        self.pending_mask &= !(1_u8 << OP);
        self.state.pending[usize::from(OP)].take().is_some()
    }

    pub fn can_grant(&self, at: u64) -> bool {
        debug_assert_eq!(
            self.pending_mask,
            Self::compute_pending_mask(&self.state.pending)
        );
        self.state.active.is_none()
            && at >= self.state.release
            && (self.state.refresh_batch != 0 || self.pending_mask != 0)
    }

    /// Conservative first edge at which idle masters could change bus
    /// state, given that the caller already bounds the span by effects and
    /// the next refresh expiry. The OP must remain idle throughout.
    pub fn idle_limit(&self, at: u64, limit: u64) -> u64 {
        debug_assert_eq!(
            self.pending_mask,
            Self::compute_pending_mask(&self.state.pending)
        );
        if self.state.refresh_due != self.state.refresh_batch {
            return at;
        }
        if self.state.active.is_none() && (self.state.refresh_batch != 0 || self.pending_mask != 0)
        {
            return limit.min(at.max(self.state.release));
        }
        limit
    }

    pub fn play_release_edge(&self, at: u64) -> u64 {
        debug_assert_eq!(
            self.pending_mask,
            Self::compute_pending_mask(&self.state.pending)
        );
        if self.state.active.is_none() && (self.state.refresh_batch != 0 || self.pending_mask != 0)
        {
            self.state.release.max(at)
        } else {
            u64::MAX
        }
    }

    /// Inline an OP prefix only on an unreserved bus with no pending grant.
    pub fn can_inline_op(&self, at: u64) -> bool {
        self.state.active.is_none()
            && self.state.release <= at
            && !self.state.tas
            && self.state.refresh_at != Some(at)
            && !self.can_grant(at)
    }

    pub fn charge_play(&mut self, at: u64, clocks: u64) {
        if clocks != 0 {
            debug_assert!(self.state.active.is_none() && self.state.release <= at);
            self.state.release = deadline(at, clocks, self.period);
        }
    }

    pub fn repeat_rows(&self, at: u64) -> Option<[Option<u32>; 2]> {
        (self.state.release <= at).then_some(self.state.rows)
    }

    pub fn play_wait(&self, at: u64, rank: u8) -> u64 {
        if rank > 6 && self.state.release > at {
            (self.state.release - at).div_ceil(self.period).min(64)
        } else {
            0
        }
    }

    pub fn winner(
        &self,
        at: u64,
        bushi: bool,
        dma: [bool; 2],
        held_rank: Option<u8>,
    ) -> Option<u8> {
        if self.state.active.is_some() || at < self.state.release {
            return None;
        }
        if self.state.tas {
            return self.state.pending[usize::from(CPU)]
                .filter(|req| req.kind == CycleKind::RmwWrite && req.ready <= at)
                .map(|_| CPU);
        }
        if self.state.refresh_batch != 0 {
            return Some(REFRESH);
        }
        self.state
            .pending
            .iter()
            .flatten()
            .filter(|r| r.ready <= at)
            .filter(|r| held_rank.is_none_or(|rank| r.rank(self.state.boost, bushi, dma) <= rank))
            .min_by_key(|r| r.rank(self.state.boost, bushi, dma))
            .map(|r| r.owner)
    }

    #[cfg(test)]
    pub fn grant(&mut self, at: u64, owner: u8, board: &Board) {
        self.grant_observed(at, owner, board, &mut ());
    }

    pub(in crate::jag) fn grant_observed(
        &mut self,
        at: u64,
        owner: u8,
        board: &Board,
        debug: &mut impl Capture,
    ) {
        if owner == REFRESH {
            self.state.refresh_batch -= 1;
            self.state.refresh_due -= 1;
            self.state.rows = [None; 2];
            let cost = [5, 4, 4, 3][self.dram_speed()];
            self.state.release = deadline(at, cost, self.period);
            return;
        }
        let Some(req) = self.state.pending[usize::from(owner)].take() else {
            return;
        };
        self.pending_mask &= !(1_u8 << owner);
        let sync = u64::from(owner == CPU && req.kind != CycleKind::Pin) * 2;
        let (beat, effect) = self.beat(req, 0, at, sync, board, debug);
        self.state.tas |= req.kind == CycleKind::RmwRead;
        self.state.active = Some(Grant {
            req,
            at,
            offset: 0,
            beat,
            effect,
            data: 0,
        });
    }

    fn dram_speed(&self) -> usize {
        usize::from((self.state.memcon1 >> 5) & 3)
    }

    fn beat(
        &mut self,
        req: Request,
        offset: u8,
        at: u64,
        extra: u64,
        board: &Board,
        debug: &mut impl Capture,
    ) -> (Beat, u64) {
        let (beat, clocks) = self.beat_clocks::<false>(req, offset, extra, board, debug);
        (beat, deadline(at, clocks, self.period))
    }

    fn beat_clocks<const PLAY: bool>(
        &mut self,
        req: Request,
        offset: u8,
        extra: u64,
        board: &Board,
        debug: &mut impl Capture,
    ) -> (Beat, u64) {
        let addr = req.addr.wrapping_add(u32::from(offset)) & 0xff_ffff;
        let target = board.decode(
            addr,
            req.owner,
            req.kind,
            req.cpu.map_or(0, |cpu| cpu.fc),
            self.state.memcon1,
        );
        let rom_width = 1 << ((self.state.memcon1 >> 1) & 3);
        let mut width = 2;
        let cost = match target {
            Target::Dram0 | Target::Dram1 => {
                let bank = usize::from(target == Target::Dram1);
                let conf = self.state.memcon2 >> (4 * bank);
                let width_shift = (conf >> 2) & 3;
                width = 1 << width_shift;
                let row = addr >> (8 + (conf & 3) + width_shift);
                let hit = self.state.rows[bank].replace(row) == Some(row);
                if !PLAY && !hit && debug.bus_timeline_enabled() {
                    debug.push(DebugEvent::BusPage {
                        bank: u8::from(target == Target::Dram1),
                        row,
                        address: addr & DRAM_MASK,
                    });
                }
                if hit {
                    2
                } else {
                    [9, 9, 7, 5][self.dram_speed()]
                }
            }
            Target::Console | Target::Cart | Target::Expansion => {
                width = rom_width;
                if self.state.memcon1 & 0x80 != 0 {
                    2
                } else {
                    [10, 8, 6, 5][usize::from((self.state.memcon1 >> 3) & 3)]
                }
            }
            Target::Butch => {
                if req.owner == GPU {
                    width = 4;
                }
                [18, 10, 4, 6][usize::from((self.state.memcon1 >> 11) & 3)]
            }
            Target::Asic => {
                width = Board::asic_width(addr, req.kind);
                2
            }
            Target::Iack | Target::Fault | Target::Hole => 2,
            Target::Pin => 1,
        };
        if req.owner == DSP {
            width = width.min(2);
        }
        let len = (req.width - offset).min(width - ((addr.to_le_bytes()[0]) & (width - 1)));
        let write = req.kind.is_write();
        let mut data = [0; 8];
        if !PLAY || write {
            let first = usize::from(8 - req.width + offset);
            data[..usize::from(len)]
                .copy_from_slice(&req.data.to_be_bytes()[first..first + usize::from(len)]);
        }
        let byte_enable = if write {
            req.byte_enable << offset
        } else {
            u8::MAX
        };
        let lanes = if PLAY {
            0
        } else {
            self.beat_lanes(addr, len, byte_enable)
        };
        (
            Beat {
                target,
                addr,
                len,
                lanes,
                data,
                byte_enable,
            },
            extra + cost,
        )
    }

    fn beat_lanes(&self, addr: u32, len: u8, byte_enable: u8) -> u8 {
        let mut lanes = 0;
        let big_endian = self.state.memcon2 & 0x1000 != 0;
        for i in 0..len {
            if byte_enable & (0x80 >> i) == 0 {
                continue;
            }
            let lane = (addr.to_le_bytes()[0].wrapping_add(i)) & 7;
            lanes |= if big_endian { 0x80 >> lane } else { 1 << lane };
        }
        lanes
    }

    pub fn cpu_in_flight(&self) -> bool {
        debug_assert_eq!(
            self.pending_mask,
            Self::compute_pending_mask(&self.state.pending)
        );
        self.pending_mask & (1_u8 << CPU) != 0
            || self
                .state
                .active
                .is_some_and(|grant| grant.req.owner == CPU)
            || self.state.receipts[usize::from(CPU)].is_some()
    }

    /// Complete a bounded, aligned OP phrase. Near the end of the line,
    /// price its beats against temporary row history before committing it.
    pub fn play_op_transfer(
        &mut self,
        req: Request,
        board: &mut Board,
        at: u64,
        limit: u64,
    ) -> Option<(u64, u64)> {
        debug_assert_eq!((req.owner, req.width, req.addr & 7), (OP, 8, 0));
        // A phrase has at most eight beats. The slowest inline target is
        // the one-byte console ROM at ten system clocks per beat.
        if limit < 80 {
            let rows = self.state.rows;
            let (mut offset, mut clocks) = (0, 0);
            while offset < req.width && clocks <= limit {
                let (beat, step) = self.beat_clocks::<true>(req, offset, 0, board, &mut ());
                offset += beat.len;
                clocks += step;
            }
            self.state.rows = rows;
            if clocks > limit {
                return None;
            }
        }
        let (data, _, clocks) = self.play_transfer(req, board, at, None);
        Some((data, clocks))
    }

    /// Perform the same physical beats inline and return their occupancy in
    /// system clocks. Only the exact schedule creates grants and receipts.
    pub fn play_transfer(
        &mut self,
        req: Request,
        board: &mut Board,
        at: u64,
        mut source: Option<&mut top_jrisc::Cpu>,
    ) -> (u64, CycleStatus, u64) {
        let (mut offset, mut data, mut clocks) = (0, 0, 0);
        let mut status = CycleStatus::Ok;
        while offset < req.width {
            let pause = u64::from(offset != 0 && req.owner == DSP);
            let (beat, step) = self.beat_clocks::<true>(req, offset, pause, board, &mut ());
            clocks += step;
            let (part, outcome) =
                board.effect_from(beat, req.owner, req.kind, at, self, source.as_deref_mut());
            data = if beat.len == 8 {
                part
            } else {
                data << (8 * beat.len) | part
            };
            if outcome != CycleStatus::Ok {
                status = outcome;
                if outcome == CycleStatus::BusError {
                    break;
                }
            }
            offset += beat.len;
        }
        (data, status, clocks)
    }

    #[cfg(test)]
    pub fn effect<X: Exec>(&mut self, at: u64, board: &mut Board, run: &mut Execution<'_, X>) {
        self.effect_observed(at, board, run, &mut ());
    }

    pub(in crate::jag) fn effect_observed<X: Exec, D: Capture>(
        &mut self,
        at: u64,
        board: &mut Board,
        run: &mut Execution<'_, X>,
        debug: &mut D,
    ) {
        let Some(mut grant) = self.state.active.filter(|g| g.effect == at) else {
            return;
        };
        let req = grant.req;
        let expired = req.owner == OP && board.op.expired_beat(req.ready);
        if D::ENABLED && debug.faults_enabled() && !expired {
            observe_fault(board, req, grant.beat, at, debug);
        }
        let beat = grant.beat;
        let (data, status) = if expired {
            (0, CycleStatus::OpenBus)
        } else {
            board.effect(beat, req.owner, req.kind, at, self)
        };
        if X::Obs::DRAW_LIST && !expired && req.kind.is_write() && beat.target == Target::Asic {
            run.present(|obs| draw::external(obs, &board.tom.raster, beat.addr, beat.len));
        }
        if D::ENABLED {
            observe_dram_beat(board, grant, status, debug);
        }
        grant.data = ((grant.data << (8 * u32::from(grant.beat.len - 1))) << 8) | data;
        grant.offset += grant.beat.len;
        if grant.offset < req.width && status != CycleStatus::BusError && !expired {
            let pause = u64::from(req.owner == DSP);
            (grant.beat, grant.effect) = self.beat(req, grant.offset, at, pause, board, debug);
            self.state.active = Some(grant);
            return;
        }
        self.state.active = None;
        let (sample, end) = if let Some(cpu) = req.cpu {
            let phase = self.period * 2;
            let start = grant.at.div_ceil(phase).saturating_mul(phase);
            let s4 = deadline(start, 5, self.period);
            let delay = at.saturating_sub(s4).div_ceil(self.period * 2);
            let end_clocks = 8 + delay * 2 + u64::from(cpu.extra_clocks) * 2;
            let sample = deadline(start, 7 + delay * 2, self.period);
            (sample, deadline(start, end_clocks, self.period))
        } else {
            (at, at)
        };
        self.state.release = end;
        if matches!(req.kind, CycleKind::RmwWrite) || status == CycleStatus::BusError {
            self.state.tas = false;
        }
        self.state.receipts[usize::from(req.owner)] = Some(Receipt {
            req,
            grant: grant.at,
            effect: at,
            sample,
            end,
            data: grant.data,
            status,
        });
        if D::ENABLED && matches!(req.owner, CPU | GPU | DSP) {
            let access = DebugAccess {
                master: req.owner,
                address: req.addr,
                width: req.width,
                lanes: req.byte_enable & (u8::MAX << (8 - req.width)),
                kind: req.kind,
                data: if req.kind.is_write() {
                    req.data
                } else {
                    grant.data
                },
                status,
                sequence: Some(req.seq),
                pc: risc_bus_pc(board, req.owner, req.seq),
            };
            debug.push(if matches!(req.owner, GPU | DSP) {
                DebugEvent::RiscAccess(access)
            } else {
                DebugEvent::Access(access)
            });
        }
        if debug.load_enabled() {
            debug.push(DebugEvent::BusRelease { end });
        }
        run.event(
            req.owner,
            &Event::Cycle {
                seq: req.seq,
                target: Resource::Global as u16,
                kind: req.kind,
                addr: req.addr,
                data: if req.kind.is_write() {
                    low_word(req.data)
                } else {
                    low_word(grant.data)
                },
                status,
                request: req.ready,
                grant: grant.at,
                effect: at,
                end,
            },
        );
    }

    pub fn debug_waiting(&self, at: u64) -> u8 {
        let mut mask = u8::from(self.state.refresh_batch != 0) << REFRESH;
        for req in self
            .state
            .pending
            .iter()
            .flatten()
            .filter(|req| req.ready <= at)
        {
            mask |= 1 << req.owner;
        }
        mask
    }

    pub fn active_request_at(&self) -> Option<u64> {
        self.state.active.map(|grant| grant.req.ready)
    }

    pub fn debug_hold(&self, cut: u64) -> (Option<u8>, u64) {
        if let Some(grant) = self.state.active {
            (Some(grant.req.owner), cut)
        } else {
            // A completed transfer can still own the release tail.
            (None, cut.max(self.state.release))
        }
    }

    /// The first tick at which a new grant may start.
    pub fn release(&self) -> u64 {
        self.state.release
    }

    pub fn effect_deadline(&self) -> Option<u64> {
        self.state.active.map(|g| g.effect)
    }

    /// These targets can change a peripheral deadline even on reads, e.g.
    /// cartridge EEPROM clocks and Butch reply acknowledgement.
    pub fn peripheral_effect_at(&self, at: u64) -> bool {
        self.state.active.is_some_and(|grant| {
            grant.effect == at
                && matches!(
                    grant.beat.target,
                    Target::Asic | Target::Butch | Target::Cart
                )
        })
    }

    pub fn refresh_deadline(&self) -> Option<u64> {
        self.state.refresh_at
    }
}

fn observe_fault(board: &Board, req: Request, beat: Beat, at: u64, debug: &mut impl Capture) {
    use super::super::faults::{diagnostic, dsp_dram_store};
    use top_bus::guest::{GuestAccess, GuestCpu, GuestDiagnosticKind as Kind};

    let write = req.kind.is_write();
    let kind =
        match beat.target {
            Target::Dram0 | Target::Dram1
                if req.owner == DSP
                    && dsp_dram_store(req.kind, req.width, board.jerry.dma_enabled()) =>
            {
                Kind::JagDspDmaStore
            }
            // Blitter note 3, with B_STOP controls from note 10.
            Target::Asic
                if write
                    && (0xf0_2200..=0xf0_229f).contains(&beat.addr)
                    && board.blitter.debug_active_write(beat) =>
            {
                Kind::JagActiveBlitterWrite
            }
            // Microwire notes 3 and 4. Match the cartridge's real SK lane.
            Target::Asic if beat.addr & !1 == 0xf1_4800 => {
                let (data, mask) = beat.word();
                if mask & 1 == 0
                    || !board.cart.eeprom.as_ref().is_some_and(|eeprom| {
                        eeprom.debug_protected_clock(write && data & 1 != 0, at)
                    })
                {
                    return;
                }
                Kind::JagEepromProtected
            }
            _ => return,
        };
    let cpu = match req.owner {
        CPU => GuestCpu::M68000,
        GPU => GuestCpu::JagGpu,
        DSP => GuestCpu::JagDsp,
        OP => GuestCpu::JagOp,
        BLITTER => GuestCpu::JagBlitter,
        _ => return,
    };
    let access = if write {
        GuestAccess::Write
    } else {
        GuestAccess::Read
    };
    let pc = risc_bus_pc(board, req.owner, req.seq);
    debug.push(DebugEvent::GuestFault(diagnostic(
        kind, cpu, access, beat.addr, pc,
    )));
}

fn risc_bus_pc(board: &Board, master: u8, sequence: u32) -> Option<u32> {
    match master {
        GPU => board.gpu.debug_bus_pc(sequence),
        DSP => board.jerry.dsp.debug_bus_pc(sequence),
        _ => None,
    }
}

fn observe_dram_beat(board: &Board, grant: Grant, status: CycleStatus, debug: &mut impl Capture) {
    let req = grant.req;
    if status == CycleStatus::Ok
        && req.kind.is_write()
        && matches!(grant.beat.target, Target::Dram0 | Target::Dram1)
    {
        let beat = grant.beat;
        debug.push(DebugEvent::DramWrite {
            access: DebugAccess {
                master: req.owner,
                address: beat.addr & DRAM_MASK,
                width: beat.len,
                lanes: beat.byte_enable & (u8::MAX << (8 - beat.len)),
                kind: req.kind,
                data: u64::from_be_bytes(beat.data) >> (8 * (8 - beat.len)),
                status,
                sequence: Some(req.seq),
                pc: risc_bus_pc(board, req.owner, req.seq),
            },
            lanes: beat.lanes,
        });
    }
}

pub(in crate::jag) struct Port<'a, D, H> {
    pub bus: &'a mut Arbiter,
    pub at: u64,
    pub debug: &'a mut D,
    pub pc: Option<u32>,
    pub hooks: H,
}

impl<D: Capture, H: Hooks> Bus for Port<'_, D, H> {
    const OBSERVED: bool = D::ENABLED;
    const RULE_REGISTERS: bool = D::ENABLED;

    fn wants_pc_registers(&self, _: u8, pc: u32) -> bool {
        self.debug.wants_registers(pc & 0x00ff_ffff)
    }

    fn pc_registers(&mut self, sample: RegisterSample) {
        self.debug.registers(sample);
    }

    fn instruction_retired(&mut self, _: u64) {
        self.hooks.work(Stage::M68000, 1);
    }

    fn fold_start(&self) -> bool {
        true
    }

    fn probe(&mut self, event: &ProbeEvent) {
        if D::ENABLED {
            if let ProbeEvent::Insn { pc, .. } = *event {
                self.pc = Some(pc & 0x00ff_ffff);
            } else if matches!(event, ProbeEvent::Accept { .. }) {
                self.pc = None;
            }
            self.debug.push(DebugEvent::Cpu(*event));
        }
    }

    fn probe_boundary(&mut self, event: &ProbeEvent, commit: u64) {
        let (at, handler) = match *event {
            ProbeEvent::InsnEnd { at, .. } => (at, None),
            ProbeEvent::HandlerEntry { pc, at, .. } => (at, Some(pc & 0x00ff_ffff)),
            _ => return,
        };
        self.pc = None;
        self.debug.push(DebugEvent::CpuBoundary {
            at,
            commit,
            handler,
        });
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        if let Some(grant) = self.bus.state.active.filter(|g| g.req.cpu == Some(*req)) {
            return Access::Granted(Timing {
                grant: grant.at,
                sample: SampleAt::None,
                effect: None,
                end: None,
            });
        }
        if let Some(r) =
            self.bus.state.receipts[usize::from(CPU)].filter(|r| r.req.cpu == Some(*req))
        {
            return Access::Granted(Timing {
                grant: r.grant,
                sample: SampleAt::At(r.sample),
                effect: Some(r.effect),
                end: Some(r.end),
            });
        }
        if D::ENABLED && self.bus.state.pending[usize::from(CPU)].is_none() {
            if req.kind.is_write() {
                self.debug.push(DebugEvent::CpuWriteIssue {
                    sequence: req.seq,
                    pc: self.pc,
                });
            }
            let width = req.size as u8;
            self.debug.push(DebugEvent::AccessStart(DebugAccess {
                master: CPU,
                address: req.addr & 0x00ff_ffff,
                width,
                lanes: u8::MAX << (8 - width),
                kind: req.kind,
                data: u64::from(req.data),
                status: CycleStatus::Ok,
                sequence: Some(req.seq),
                pc: self.pc,
            }));
        }
        self.bus.post(Request::cpu(*req));
        Access::Posted
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        let receipt = &mut self.bus.state.receipts[usize::from(master)];
        let Some(r) = receipt.filter(|r| r.req.seq == seq && r.effect <= self.at) else {
            return Finish::Pending;
        };
        *receipt = None;
        Finish::Done(Cycle {
            grant: r.grant,
            sample: SampleAt::At(r.sample),
            effect: r.effect,
            end: r.end,
            data: low_word(r.data),
            status: r.status,
        })
    }

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.bus
            .state
            .active
            .is_some_and(|g| g.req.owner == master && g.req.seq == seq)
            || self.bus.state.receipts[usize::from(master)].is_some_and(|r| r.req.seq == seq)
    }

    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        let i = usize::from(master);
        if self.bus.state.active.is_some_and(|g| g.req.owner == master) {
            self.bus.state.active = None;
            if self.debug.load_enabled() {
                self.debug.push(DebugEvent::BusRelease { end: self.at });
            }
        }
        self.bus.state.pending[i] = None;
        self.bus.pending_mask &= !(1_u8 << i);
        self.bus.state.receipts[i] = None;
        self.bus.state.tas = false;
        at.max(self.bus.state.release)
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn until(&self) -> u64 {
        self.at.saturating_add(1)
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}

/// [`Port`] that stops the 68000 before the instruction at `ready_pc`.
/// An interrupt or trace taken at that boundary is served first.
pub(in crate::jag) struct ReadyPort<'a, D, H> {
    port: Port<'a, D, H>,
    ready_pc: u32,
    reached: bool,
}

impl<'a, D, H> ReadyPort<'a, D, H> {
    pub fn new(port: Port<'a, D, H>, ready_pc: u32) -> Self {
        Self {
            port,
            ready_pc,
            reached: false,
        }
    }

    pub fn reached(&self) -> bool {
        self.reached
    }
}

impl<D: Capture, H: Hooks> Bus for ReadyPort<'_, D, H> {
    const OBSERVED: bool = true;
    const ACCESS_PROBES: bool = D::ENABLED;
    const RULE_REGISTERS: bool = D::ENABLED;

    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.port.wants_pc_registers(master, pc)
    }

    fn pc_registers(&mut self, sample: RegisterSample) {
        self.port.pc_registers(sample);
    }

    fn instruction_retired(&mut self, at: u64) {
        self.port.instruction_retired(at);
    }

    fn fold_start(&self) -> bool {
        self.port.fold_start()
    }

    fn probe(&mut self, event: &ProbeEvent) {
        if let ProbeEvent::Insn { master, pc, .. } = *event {
            self.reached |= master == CPU && pc & 0x00ff_ffff == self.ready_pc;
        }
        self.port.probe(event);
    }

    fn probe_boundary(&mut self, event: &ProbeEvent, commit: u64) {
        if D::ENABLED {
            self.port.probe_boundary(event, commit);
        }
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        self.port.cycle(req)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        self.port.finish(master, seq)
    }

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.port.granted(master, seq)
    }

    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        self.port.abandon(master, at)
    }

    fn dismiss(&mut self, master: u8, at: u64) {
        self.port.dismiss(master, at);
    }

    fn until(&self) -> u64 {
        if self.reached { 0 } else { self.port.until() }
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        self.port.charge(nominal)
    }
}

pub(in crate::jag) struct RiscPort<'a, F> {
    pub bus: &'a mut Arbiter,
    pub at: u64,
    /// One beat on the core's local device registers, at most 16 bits wide.
    pub device: F,
}

pub(in crate::jag) fn local_beats(
    address: u32,
    width: u8,
    write: bool,
    value: u64,
    mut device: impl FnMut(Beat, bool) -> Option<u64>,
) -> u64 {
    let bytes = value.to_be_bytes();
    let (mut offset, mut value) = (0, 0);
    while offset < width {
        let addr = address + u32::from(offset);
        let len = (width - offset).min(if addr & 1 == 0 { 2 } else { 1 });
        let mut data = [0; 8];
        let from = usize::from(8 - width + offset);
        data[..usize::from(len)].copy_from_slice(&bytes[from..from + usize::from(len)]);
        let beat = Beat {
            target: Target::Asic,
            addr,
            len,
            data,
            byte_enable: u8::MAX,
            ..Beat::default()
        };
        let part = device(beat, write).unwrap_or_else(|| undriven(len));
        value = value << (8 * len) | part;
        offset += len;
    }
    value
}

impl<F: FnMut(Beat, bool) -> Option<u64>> top_jrisc::Bus for RiscPort<'_, F> {
    fn local(&mut self, _: u64, r: top_jrisc::Request) -> u64 {
        local_beats(
            r.address,
            r.width as u8,
            r.kind == top_jrisc::Kind::Write,
            r.data,
            &mut self.device,
        )
    }

    fn access(&mut self, _: u64, r: top_jrisc::Request) -> Option<u64> {
        let owner = match r.master {
            top_jrisc::Variant::Gpu => GPU,
            top_jrisc::Variant::Dsp => DSP,
        };
        self.bus.dma_access(Request {
            owner,
            seq: r.seq,
            addr: r.address,
            width: r.width as u8,
            kind: risc_kind(r.kind),
            data: r.data,
            ready: self.at,
            dma: r.dma,
            hog: r.bus_hog,
            cpu: None,
            byte_enable: u8::MAX,
        })
    }
}

impl BusState {
    pub fn matches_dma(&self, owner: u8, request: Option<Request>) -> bool {
        let master = usize::from(owner);
        let queued = self.pending[master]
            .or_else(|| self.active.filter(|g| g.req.owner == owner).map(|g| g.req));
        self.receipts[master].is_none() && queued == request
    }

    pub fn matches_expired_op(&self, ready: u64, seq: u32) -> bool {
        self.active.is_some_and(|g| {
            g.req.owner == OP && g.req.width == 8 && g.req.seq == seq && g.req.ready == ready
        })
    }

    pub fn matches_risc(self, owner: u8, request: Option<top_jrisc::Request>) -> bool {
        let board = self.pending[usize::from(owner)]
            .or_else(|| self.active.filter(|g| g.req.owner == owner).map(|g| g.req))
            .or_else(|| self.receipts[usize::from(owner)].map(|r| r.req));
        board
            .zip(request)
            .map_or(board.is_none() && request.is_none(), |(b, r)| {
                b.seq == r.seq
                    && b.addr == r.address
                    && b.width == r.width as u8
                    && b.data == r.data
                    && b.dma == r.dma
                    && b.hog == r.bus_hog
                    && b.kind == risc_kind(r.kind)
            })
    }

    pub fn validate_cpu(
        self,
        cpu: &top_m68000::Scalars,
        config: top_m68000::Config,
    ) -> Result<(), top_state::StateError> {
        use top_bus::Transaction;
        let receipt = self.receipts[usize::from(CPU)];
        let active = self.active.filter(|g| g.req.owner == CPU);
        let req = self.pending[usize::from(CPU)]
            .or_else(|| active.map(|g| g.req))
            .or_else(|| receipt.map(|r| r.req));
        let mut record = req
            .and_then(|r| r.cpu)
            .map_or_else(Transaction::default, Transaction::posted);
        if let Some((_, grant, finish)) = cpu.active_grant() {
            if let Some(timing) = receipt
                .map(|r| Timing {
                    grant: r.grant,
                    sample: SampleAt::At(r.sample),
                    effect: Some(r.effect),
                    end: Some(r.end),
                })
                .or_else(|| {
                    active.map(|g| Timing {
                        grant: g.at,
                        sample: SampleAt::None,
                        effect: None,
                        end: None,
                    })
                })
            {
                if grant != timing.grant
                    || finish.is_some() && finish != timing.effect
                    || !record.grant(Resource::Global as u16, timing, 1)
                {
                    return Err(top_state::StateError::InvalidScalar);
                }
            }
        }
        top_m68000::M68000::validate_transaction(cpu, config, &record, 0).map(|_| ())
    }

    pub fn valid_at(self, cut: Time) -> bool {
        let valid_req = |r: Request, i: usize| {
            usize::from(r.owner) == i
                && r.addr <= 0xff_ffff
                && matches!(r.width, 1 | 2 | 4 | 8)
                && r.ready < cut.edge
                && if let Some(cpu) = r.cpu {
                    i == usize::from(CPU)
                        && cpu.request.domain == cut.domain
                        && r == Request::cpu(cpu)
                        && r.width <= 2
                } else {
                    i != usize::from(CPU)
                }
        };
        self.pending
            .iter()
            .zip(self.receipts)
            .enumerate()
            .all(|(i, (p, r))| {
                p.is_none_or(|p| valid_req(p, i) && r.is_none())
                    && r.is_none_or(|r| {
                        valid_req(r.req, i)
                            && r.req.ready <= r.grant
                            && r.grant < r.effect
                            && r.effect < cut.edge
                            && r.effect <= r.sample
                            && r.sample <= r.end
                    })
            })
            && self.active.is_none_or(|g| {
                let i = usize::from(g.req.owner);
                i < self.pending.len()
                    && valid_req(g.req, i)
                    && self.pending[i].is_none()
                    && self.receipts[i].is_none()
                    && g.req.ready <= g.at
                    && g.at < cut.edge
                    && g.effect >= cut.edge
                    && g.offset < g.req.width
                    && g.beat.len != 0
                    && g.beat.len <= g.req.width - g.offset
                    && (g.beat.addr & 7) + u32::from(g.beat.len) <= 8
                    && g.beat.addr == (g.req.addr + u32::from(g.offset)) & 0xff_ffff
            })
            && self.refresh_at.is_none_or(|at| at >= cut.edge)
            && self.refresh_batch <= self.refresh_due
    }
}

pub(in crate::jag) fn risc_kind(kind: top_jrisc::Kind) -> CycleKind {
    match kind {
        top_jrisc::Kind::Fetch => CycleKind::Fetch,
        top_jrisc::Kind::Read => CycleKind::Read,
        top_jrisc::Kind::Write => CycleKind::Write,
    }
}

fn low_word(value: u64) -> u32 {
    let [a, b, c, d, ..] = value.to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}
