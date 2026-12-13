// SPDX-License-Identifier: MPL-2.0
//! Contract B/3 board receiver. The absolute grid belongs to the powered machine.
use super::{map, pwm, video};
use core::{
    cell::Cell,
    ops::{Deref, DerefMut},
};
use top_bus::CycleReq;
use top_state::pod_struct;

pub(super) const QUANTUM: u64 = 350;
pub(super) const IDENTITY: &[u8] = b"SH-input/B/3;origin=0;Q=350";
pub(super) const COMMAND: u8 = 0;
pub(super) const RESET: u8 = 1;
pub(super) const ENCODER: u8 = 2;
pub(super) const PWM: u8 = 3;
pub(super) const RASTER: u8 = 4;
pub(super) const DREQ: u8 = 5;
const OWNERSHIP: u8 = 6;
const PHASE: u8 = 7;
const INTERVAL: u8 = 8;
const BOTH: u8 = 3;

pub(super) fn boundary(at: u64) -> u64 {
    (at / QUANTUM + 1).saturating_mul(QUANTUM)
}
/// A DMAC belongs to the same input view as its SH.
fn issuer(master: u8) -> Option<usize> {
    (super::M_MASTERS..super::MASTERS)
        .contains(&usize::from(master))
        .then(|| (usize::from(master) - super::M_MASTERS) % 2)
}
fn party(master: u8) -> usize {
    issuer(master).map_or(0, |chip| chip + 1)
}

#[derive(Clone, Copy, Default)]
pub(super) struct Change {
    pub at: u64,
    pub due: u64,
    pub kind: u8,
    pub level: u8,
    pub req: Option<CycleReq>,
    pub pwm: Option<pwm::Programming>,
    pub raster: Option<video::IrqRaster>,
    pub targets: u8,
    phase: Option<video::RasterPhase>,
}
pod_struct!(Change {1 => at: u64, 2 => due: u64, 3 => kind: u8, 4 => level: u8,
    5 => req: Option<CycleReq>, 6 => pwm: Option<pwm::Programming>, 7 => raster: Option<video::IrqRaster>,
    8 => targets: u8, 9 => phase: Option<video::RasterPhase>});
impl Change {
    pub fn new(at: u64, kind: u8, level: u8) -> Self {
        Self {
            at,
            due: boundary(at),
            kind,
            level,
            targets: BOTH,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct View {
    pub irq: map::Encoder,
    pub pwm: pwm::Pwm,
    pub raster: video::IrqRaster,
}
pod_struct!(View {1 => irq: map::Encoder, 2 => pwm: pwm::Pwm, 3 => raster: video::IrqRaster});
#[derive(Clone, Copy, Default)]
pub(super) struct Cause {
    pub at: u64,
    pub master: u8,
}
pod_struct!(Cause {1 => at: u64, 2 => master: u8});

// Exhaustion is a strict device stop; it never silently drops a cause.
const CAPACITY: usize = 64;
#[derive(Clone, Copy)]
pub(super) struct State {
    pub views: [View; 2],
    pending: [Option<Change>; CAPACITY],
    len: u16,
    pub fifo_cause: Option<Cause>,
    ownership: [bool; 3],
    phase: video::RasterPhase,
}
pod_struct!(State {1 => views: [View; 2], 2 => pending: [Option<Change>; CAPACITY],
    3 => len: u16, 4 => fifo_cause: Option<Cause>, 5 => ownership: [bool;3], 6 => phase: video::RasterPhase});
/// Derived calendar state is rebuilt after restore and never serialized.
#[derive(Clone, Copy)]
struct Calendar {
    pwm_same: bool,
    raster_same: bool,
    h_same: bool,
    pwm_edge: u64,
    raster_edge: Option<u64>,
    raster_from: u64,
}
#[derive(Clone)]
pub(super) struct Receiver {
    state: State,
    calendar: Cell<Option<Calendar>>,
}
impl Deref for Receiver {
    type Target = State;
    fn deref(&self) -> &State {
        &self.state
    }
}
impl DerefMut for Receiver {
    fn deref_mut(&mut self) -> &mut State {
        self.calendar.set(None);
        &mut self.state
    }
}
impl Receiver {
    pub fn from_state(state: &State) -> Self {
        Self {
            state: *state,
            calendar: Cell::new(None),
        }
    }
    pub fn snapshot(&self) -> State {
        self.state
    }
    fn calendar(&self) -> Calendar {
        if let Some(calendar) = self.calendar.get() {
            return calendar;
        }
        let [a, b] = &self.state.views;
        let pwm_same = a.pwm == b.pwm;
        let calendar = Calendar {
            pwm_same,
            raster_same: a.raster == b.raster,
            h_same: a.irq.same_h_timing(b.irq),
            pwm_edge: if pwm_same {
                a.pwm.deadline()
            } else {
                a.pwm.deadline().min(b.pwm.deadline())
            },
            raster_edge: None,
            raster_from: 0,
        };
        self.calendar.set(Some(calendar));
        calendar
    }

    pub fn new(irq: map::Encoder, raster: video::IrqRaster, phase: video::RasterPhase) -> Self {
        Self::from_state(&State {
            views: [View {
                irq,
                pwm: pwm::Pwm::POWER,
                raster,
            }; 2],
            pending: [None; CAPACITY],
            len: 0,
            fifo_cause: None,
            ownership: [false; 3],
            phase,
        })
    }
    pub fn levels(&self) -> [u8; 2] {
        core::array::from_fn(|chip| self.views[chip].irq.levels()[chip])
    }
    pub fn raise(&mut self, source: u8) {
        for view in &mut self.views {
            view.irq.raise(source);
        }
    }
    pub fn pwm_deadline(&self) -> u64 {
        self.calendar().pwm_edge
    }
    pub fn raster_edge(&self, at: u64) -> u64 {
        let mut calendar = self.calendar();
        if let Some(edge) = calendar
            .raster_edge
            .filter(|edge| calendar.raster_from <= at && at <= *edge)
        {
            return edge;
        }
        let edge = if calendar.raster_same {
            self.state.views[0].raster.edge(at)
        } else {
            self.state.views[0]
                .raster
                .edge(at)
                .min(self.state.views[1].raster.edge(at))
        };
        calendar.raster_edge = Some(edge);
        calendar.raster_from = at;
        self.calendar.set(Some(calendar));
        edge
    }
    pub fn sh_owners(&self) -> [bool; 2] {
        [self.ownership[1], self.ownership[2]]
    }
    pub fn fm(&self, req: &CycleReq) -> bool {
        self.ownership[party(req.master)]
    }
    /// A currently unauthorized party waits only for an actual pending gain.
    pub fn gain(&self, req: &CycleReq) -> Option<u64> {
        let sh = issuer(req.master).is_some();
        if self.fm(req) == sh {
            return None;
        }
        let mut gain = None;
        let mut due = None;
        for c in self
            .pending
            .iter()
            .flatten()
            .filter(|c| c.kind == OWNERSHIP)
        {
            if due != Some(c.due) && gain.is_some() {
                break;
            }
            due = Some(c.due);
            gain = ((c.level != 0) == sh).then_some(c.due);
        }
        gain
    }
    pub fn ownership_write(&mut self, master: u8, fm: bool, at: u64) {
        let side = issuer(master).is_some();
        if side != fm {
            self.ownership[party(master)] = fm;
        }
        self.push(Change::new(at, OWNERSHIP, u8::from(fm)));
    }
    pub fn phase(&self) -> video::RasterPhase {
        self.phase
    }
    pub fn phase_write(&mut self, at: u64, phase: video::RasterPhase) {
        if self.phase != phase {
            self.phase = phase;
            let mut c = Change::new(at, PHASE, 0);
            c.phase = Some(phase);
            self.push(c);
        }
    }
    pub fn push(&mut self, change: Change) {
        let len = usize::from(self.len);
        if len >= CAPACITY {
            self.len = u16::MAX;
            self.pending[0] = None;
            return;
        }
        let index = self.pending[..len].partition_point(|c| c.unwrap().at <= change.at);
        self.pending[index..=len].rotate_right(1);
        self.pending[index] = Some(change);
        self.len += 1;
    }
    pub fn failed(&self) -> bool {
        usize::from(self.len) > CAPACITY
    }
    /// Immediate programming cancels older snapshots only for that view/kind.
    fn discard(&mut self, kind: u8, targets: u8) {
        if self.failed() {
            return;
        }
        let mut keep = 0;
        for i in 0..usize::from(self.len) {
            let mut c = self.pending[i].unwrap();
            if c.kind == kind {
                c.targets &= !targets;
            }
            if c.targets != 0 {
                self.pending[keep] = Some(c);
                keep += 1;
            }
        }
        self.pending[keep..].fill(None);
        self.len = u16::try_from(keep).unwrap();
    }
    pub fn encoder_write(&mut self, req: &CycleReq, aden: bool, at: u64) {
        if !req.kind.is_write() {
            return;
        }
        let chip = issuer(req.master).expect("SH encoder writer");
        self.views[chip].irq.access(req, aden);
        let addr = req.addr & !0x2000_0000;
        if addr == 0x4000 {
            self.ownership_write(req.master, self.views[chip].irq.fm, at);
        }
        let kind = match (addr, req.size) {
            (0x4000, top_bus::Size::Word) | (0x4001, _) => Some(ENCODER),
            (0x4004, top_bus::Size::Word) | (0x4005, _) => Some(INTERVAL),
            _ => None,
        };
        if let Some(kind) = kind {
            self.discard(kind, 1 << chip);
            let mut c = Change::new(at, kind, 0);
            c.req = Some(*req);
            c.targets = 1 << (chip ^ 1);
            self.push(c);
        }
    }
    pub fn command(&mut self, at: u64, level: u8) {
        self.push(Change::new(at, COMMAND, level));
    }
    pub fn reset(&mut self, at: u64, released: bool) {
        self.push(Change::new(at, RESET, u8::from(released)));
    }
    pub fn raster_write(&mut self, at: u64, raster: video::IrqRaster, master: u8) {
        let mut c = Change::new(at, RASTER, 0);
        c.raster = Some(raster);
        if let Some(chip) = issuer(master) {
            self.discard(RASTER, 1 << chip);
            self.views[chip].raster.adopt_mode(raster);
            c.targets &= !(1 << chip);
        }
        self.push(c);
    }
    pub fn pwm_write(&mut self, at: u64, programming: pwm::Programming, master: u8) {
        let mut c = Change::new(at, PWM, 0);
        c.pwm = Some(programming);
        if let Some(chip) = issuer(master) {
            self.discard(PWM, 1 << chip);
            self.views[chip].pwm.adopt(programming, at);
            c.targets &= !(1 << chip);
        }
        self.push(c);
    }
    pub fn deadline(&self) -> u64 {
        self.pending[0].map_or(u64::MAX, |c| c.due)
    }
    pub fn pop(&mut self, at: u64) -> Option<Change> {
        if self.deadline() != at {
            return None;
        }
        let change = self.pending[0].take();
        let len = usize::from(self.len);
        self.pending[..len].rotate_left(1);
        self.len -= 1;
        change
    }
}
impl State {
    pub fn idle(&self, raster: video::IrqRaster, phase: video::RasterPhase) -> bool {
        self.len == 0
            && self.pending.iter().all(Option::is_none)
            && self.fifo_cause.is_none()
            && self.ownership == [false; 3]
            && self.phase == phase
            && self.views.iter().all(|v| {
                v.irq == map::Map::POWER.irq && v.pwm == pwm::Pwm::POWER && v.raster == raster
            })
    }

    pub fn valid(&self, cut: u64, video_phase: video::RasterPhase, raw_fm: bool) -> bool {
        let len = usize::from(self.len);
        len <= CAPACITY
            && self.pending[..len].iter().all(|c| {
                c.is_some_and(|c| {
                    c.at < cut
                        && c.due >= cut
                        && c.due == boundary(c.at)
                        && c.kind <= INTERVAL
                        && c.targets != 0
                        && c.targets <= BOTH
                        && matches!(c.kind, ENCODER | INTERVAL) == c.req.is_some()
                        && (c.kind == PWM) == c.pwm.is_some()
                        && (c.kind == RASTER) == c.raster.is_some()
                        && (c.kind == PHASE) == c.phase.is_some()
                        && (!matches!(c.kind, COMMAND | RESET | OWNERSHIP | PHASE)
                            || c.targets == BOTH)
                        && match c.kind {
                            COMMAND => c.level < 4,
                            RESET | DREQ | OWNERSHIP => c.level < 2,
                            ENCODER | INTERVAL => c.req.is_some_and(|r| {
                                issuer(r.master).is_some_and(|chip| c.targets == 1 << (chip ^ 1))
                                    && r.kind.is_write()
                                    && matches!(
                                        (c.kind, r.addr & !0x2000_0000, r.size),
                                        (ENCODER, 0x4000, top_bus::Size::Word)
                                            | (ENCODER, 0x4001, top_bus::Size::Byte)
                                            | (INTERVAL, 0x4004, top_bus::Size::Word)
                                            | (INTERVAL, 0x4005, top_bus::Size::Byte)
                                    )
                            }),
                            PWM => c.pwm.is_some_and(|p| p.valid(c.at)),
                            RASTER => c.raster.is_some_and(video::IrqRaster::valid),
                            PHASE => c.phase.is_some_and(video::RasterPhase::valid),
                            _ => false,
                        }
                })
            })
            && self.pending[len..].iter().all(Option::is_none)
            && self.pending[..len]
                .windows(2)
                .all(|p| p[0].unwrap().at <= p[1].unwrap().at)
            && self
                .views
                .iter()
                .all(|v| v.pwm.valid(cut) && v.raster.valid() && v.irq.valid())
            && (self.ownership[0] || self.ownership[1..].iter().all(|v| !v))
            && self.phase.valid()
            && (self.pending[..len]
                .iter()
                .flatten()
                .any(|c| c.kind == PHASE)
                || self.phase == video_phase)
            && (self.pending[..len]
                .iter()
                .flatten()
                .any(|c| c.kind == OWNERSHIP)
                || self.ownership.iter().all(|fm| *fm == raw_fm))
            && self
                .fifo_cause
                .is_none_or(|c| c.at < cut && usize::from(c.master) < super::MASTERS)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Pin {
    Reset(bool),
    Dreq(top_bus::DreqChannel, bool, u8),
}
pub(super) struct Delivery {
    pins: [u8; CAPACITY * 2 + 8],
    len: usize,
    pub levels: [u8; 2],
    pub phase: Option<video::RasterPhase>,
}
impl Delivery {
    fn push(&mut self, pin: Pin) {
        use top_bus::DreqChannel::{Dreq0, Dreq1};
        self.pins[self.len] = match pin {
            Pin::Reset(false) => 1,
            Pin::Reset(true) => 2,
            Pin::Dreq(channel, level, targets) => {
                let code = match (channel, level) {
                    (Dreq0, false) => 3,
                    (Dreq0, true) => 4,
                    (Dreq1, false) => 5,
                    (Dreq1, true) => 6,
                };
                code | targets << 3
            }
        };
        self.len += 1;
    }
    pub fn pins(&self) -> impl Iterator<Item = Pin> + '_ {
        use top_bus::DreqChannel::{Dreq0, Dreq1};
        self.pins[..self.len].iter().map(|&code| match code & 7 {
            1 => Pin::Reset(false),
            2 => Pin::Reset(true),
            3 => Pin::Dreq(Dreq0, false, code >> 3),
            4 => Pin::Dreq(Dreq0, true, code >> 3),
            5 => Pin::Dreq(Dreq1, false, code >> 3),
            6 => Pin::Dreq(Dreq1, true, code >> 3),
            _ => unreachable!("receiver pin effect"),
        })
    }
}

#[cfg(test)]
pub(super) fn deliver(
    receiver: &mut Receiver,
    fifo: &mut super::dreq::Fifo,
    at: u64,
    sources: u8,
) -> Option<Delivery> {
    deliver_board::<false>(receiver, fifo, at, sources)
}

/// Deliver causes before exact generator edges. No edge is generated retroactively.
pub(super) fn deliver_board<const CD: bool>(
    receiver: &mut Receiver,
    fifo: &mut super::dreq::Fifo,
    at: u64,
    sources: u8,
) -> Option<Delivery> {
    use top_bus::DreqChannel::Dreq0;
    if sources == 0
        && receiver.deadline() != at
        && fifo.deadline() != Some(at)
        && receiver.pwm_deadline() != at
        && receiver.raster_edge(at) != at
    {
        return None;
    }
    let mut out = Delivery {
        pins: [0; CAPACITY * 2 + 8],
        len: 0,
        levels: [0; 2],
        phase: None,
    };
    if fifo.deadline() == Some(at) {
        let level = fifo.sample(at);
        if let Some(Cause { at: cause, master }) = receiver.fifo_cause {
            let mut c = Change::new(cause, DREQ, u8::from(level));
            if let Some(chip) = issuer(master) {
                receiver.discard(DREQ, 1 << chip);
                out.push(Pin::Dreq(Dreq0, level, 1 << chip));
                c.targets &= !(1 << chip);
            }
            receiver.push(c);
            if fifo.deadline().is_none() || boundary(cause) <= at {
                receiver.fifo_cause = None;
            }
        } else {
            out.push(Pin::Dreq(Dreq0, level, BOTH));
        }
    }
    while let Some(c) = receiver.pop(at) {
        match c.kind {
            RESET => {
                if CD && c.level == 0 {
                    for view in &mut receiver.views {
                        view.irq.reset_sh_irqs();
                    }
                }
                out.push(Pin::Reset(c.level != 0));
                if CD && c.level != 0 {
                    // RES revoked the DMAC continuation, not the board FIFO.
                    // Reconnect both inputs at release, retaining any low gap.
                    out.push(Pin::Dreq(Dreq0, fifo.level(), BOTH));
                }
            }
            DREQ => out.push(Pin::Dreq(Dreq0, fifo.level(), c.targets)),
            OWNERSHIP => {
                receiver.ownership.fill(c.level != 0);
            }
            PHASE => {
                let phase = c.phase.unwrap();
                out.phase = Some(phase);
                for view in &mut receiver.views {
                    view.raster.adopt_phase(phase);
                }
            }
            _ => {
                for (chip, view) in receiver.views.iter_mut().enumerate() {
                    if c.targets & (1 << chip) == 0 {
                        continue;
                    }
                    match c.kind {
                        COMMAND => view.irq.set_command(c.level),
                        ENCODER | INTERVAL => {
                            view.irq.access(&c.req.unwrap(), true);
                        }
                        PWM => view.pwm.adopt(c.pwm.unwrap(), at),
                        RASTER => view.raster.adopt_mode(c.raster.unwrap()),
                        _ => unreachable!("validated receiver cause"),
                    }
                }
            }
        }
    }
    generate(receiver, &mut out, at, sources);
    Some(out)
}

/// Advance equal generator views once, retaining independent pending/mask latches.
fn generate(receiver: &mut Receiver, out: &mut Delivery, at: u64, sources: u8) {
    use top_bus::DreqChannel::Dreq1;
    let calendar = receiver.calendar();
    let raster_due = receiver.raster_edge(at) == at;
    let (a, b) = receiver.views.split_at_mut(1);
    let (a, b) = (&mut a[0], &mut b[0]);
    for source in [1, 4, 8, map::Encoder::VRES] {
        if sources & source != 0 {
            a.irq.raise(source);
            b.irq.raise(source);
        }
    }
    let first_source = if raster_due && a.raster.edge(at) == at {
        a.raster.irq(at, &mut a.irq)
    } else {
        None
    };
    let second_source = if calendar.raster_same && calendar.h_same {
        b.irq.copy_h_timing(a.irq);
        first_source
    } else if raster_due && b.raster.edge(at) == at {
        b.raster.irq(at, &mut b.irq)
    } else {
        None
    };
    if let Some(source) = first_source {
        a.irq.raise(source);
    }
    if let Some(source) = second_source {
        b.irq.raise(source);
    }
    let request = a.pwm.sample_request(at);
    let timer = a.pwm.period_due(at) && a.pwm.tick(at);
    if let Some(level) = request {
        out.push(Pin::Dreq(Dreq1, level, 1));
    }
    if timer {
        a.irq.raise(1);
    }
    if calendar.pwm_same {
        b.pwm = a.pwm;
        if let Some(level) = request {
            out.push(Pin::Dreq(Dreq1, level, 2));
        }
        if timer {
            b.irq.raise(1);
        }
    } else {
        if let Some(level) = b.pwm.sample_request(at) {
            out.push(Pin::Dreq(Dreq1, level, 2));
        }
        if b.pwm.period_due(at) && b.pwm.tick(at) {
            b.irq.raise(1);
        }
    }
    out.levels = receiver.levels();
}

#[cfg(test)]
#[path = "../../tests/support/x32_receiver.rs"]
mod tests;
