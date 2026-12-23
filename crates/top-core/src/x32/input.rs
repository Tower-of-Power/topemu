// SPDX-License-Identifier: MPL-2.0
//! Contract B/3 board receiver: CPU-caused SH input visibility and the
//! SH-visible video-device hand-over on the Q = 350 reference-tick grid.
//!
//! The absolute grid belongs to the powered machine. Register and data
//! effects keep exact bus order; only what the other CPU's interrupt and
//! DREQ pins (and the video device's ownership/phase) see is delayed.
//!
//! #### CPU-caused SH input visibility (contract B)
//!
//! | Evidence and confidence | Adopted cartridge profile rule |
//! |---|---|
//! | **single-source (ares)** for the 50-SH-clock SH-to-68000 cadence. ares reloads a relative countdown and names Brutal and Chaotix timing regressions. [Pinned reference](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/md/m32x/sh7604.cpp#L61-L96) | Tower chooses a deterministic absolute grid, Q = 350 MD reference ticks. Register/data effects retain their bus timestamps. A 68000/Z80-caused change to an SH input from CMD, reset, DREQ control or IRQ-source reprogramming in kQ,(k+1)Q) reaches the receiver at (k+1)Q. This includes a 68000/Z80 FIFO access that changes the DREQ level. Independently scheduled timer, raster, PWM and device edges keep their exact timestamps. The absolute phase and physical latency are unverified. Implementation contract · [hardware question |
//! | **single-source (ares)** for a bounded SH-to-SH cadence. ares checks the other SH after 10 SH clocks when stepping instructions and lets a recompiled run reach a 200-clock block target before the check. It states no maximum skew. Same pinned reference and the sync model's summary. | **Rule B/2 (orchestrator, 2026-12-10).** A change that one SH or its DMAC causes on the **other** SH's inputs uses the same grid: an effect in [kQ,(k+1)Q) reaches the other SH at (k+1)Q. Its effect on the issuing SH's own inputs stays at the bus effect. Tower uses Q for both rules. The value 350 lies between ares's two figures and equals its SH-to-68000 check. No hardware evidence favours 70, 350 or any other value. Choice and cost |
//!
//! **Who waits for the grid.** For an input of receiver SH r (IRL level, DREQ0, DREQ1, reset) changed by a bus effect of initiator c at time w:
//!
//! | Cause c | Visible to r |
//! |---|---|
//! | r itself, or r's own DMAC | At w. Mask, clear, H-interval, PWM, VDP and FIFO accesses act directly on the issuer |
//! | 68000 or Z80 | At the next boundary after w |
//! | The other SH, or the other SH's DMAC | At the next boundary after w (B/2) |
//! | No CPU cause: a timer, raster, PWM or FIFO edge, or a host pin | At its exact time, generated from the programming r currently sees |
//!
//! **Each SH has its own view** of the SH-facing generators: H interval and H enable, the raster mode that places H and V edges, the PWM timer programming, and the FIFO request level. An SH's own write updates its view at once. A write by any other CPU updates it at the boundary. Until then the view keeps producing edges from its previous programming, and no edge is produced retroactively at adoption. The mask and pending latches are already per SH and are written only by their owner and by source edges.
//!
//! **What does not wait.** The registers themselves, their readback, COMM, FIFO data, SDRAM, the frame buffer, the PWM audio output and the scanout all change at the bus effect and are read in exact bus order by every CPU. Only what the *other* CPU's interrupt and DREQ pins see is delayed. An SH that polls a register sees the peer's write at once. An SH that waits for the interrupt sees it at the boundary.
//!
//! Within one view, newer immediate programming supersedes older pending snapshots of the same kind. At delivery, DREQ0 takes the current FIFO level, so an intervening pop cannot revive an obsolete request. Changes due at one boundary are applied in bus-effect order across all causes.
//!
//! The rule version is `B/3`. It contains B/2 and the video-device rule below. No build carries a `B/2` identity. Version, origin and Q are part of machine identity and of the execution-table fingerprint. Global Exact and Play implement the same receiver. `B/1` images are refused on load before release, as older images already are.
//!
//! Wired SCI between the two SHs and every on-chip peripheral keep their SH7604 timing. They are not board-driven adapter inputs and this rule does not touch them.
//!
//! #### Changes to the SH-visible video device (rule B/3)
//!
//! | Evidence and confidence | Adopted cartridge profile rule |
//! |---|---|
//! | \[1] pp. 16, 18, 21, 28 state that FM gates the VDP interface and that an FM write changes authorization immediately. \[1] pp. 74–75 describe the software hand-over with "wait" language (`official`, see the FM divergence row above). **single-source (ares)**: the 68000's adapter-control write changes ownership directly while each SH runs up to its synchronization skew behind or ahead, so the SH side meets the change with a bounded delay. No reference measures the hand-over latency. | **Rule B/3 (orchestrator, 2026-12-10).** A CPU-caused change to what the SH side sees of the 32X video device reaches the device at the next contract B boundary, Q = 350. Two things are covered: who owns the device (FM), and the raster phase the device takes from the Mega Drive VDP. Stored data is not covered and keeps exact bus order. The boundary is Tower's choice. The physical latency is unverified. Hardware question |
//!
//! **Why the device needs it.** Under B/1 and B/2 an SH can run ahead of the 68000 inside one grid cell. Its video accesses are valid only if no 68000 write inside that cell can change whether the access is authorized, when it becomes ready, or what status it reads.
//!
//! **What moves to the boundary, and what does not.**
//!
//! | State the SH side sees | Written by | B/3 |
//! |---|---|---|
//! | Access authorization (FM ownership) | 68000 or Z80 at `$A15100`, either SH at `$4000` | Hand-over at the boundary, rules below |
//! | HBLK, VBLK and PEN in the status register | Derived from the raster phase | The device keeps its previous phase until the boundary |
//! | The PEN wait on a palette access | Raster phase and the latched line mode | Same phase rule |
//! | Per-line latch of bitmap mode and screen shift | Raster phase | Same phase rule |
//! | Frame-buffer swap at V blank, the FS status bit and which page is the draw page | Raster phase and the FS request | Same phase rule |
//! | Position of the 32X scanout | Raster phase | Same phase rule. One raster serves the device and its scanout |
//! | FEN (autofill busy) and the fill wait | Started by the owner's own write. Ends at an absolute time | Not delayed. Only the owner starts a fill |
//! | Write-buffer occupancy and its waits | The SH's own frame-buffer writes. Drains at absolute times | Not delayed. Only an SH fills it |
//! | Bitmap mode, shift, fill length, address and data, FS request, palette words, frame-buffer words | The current owner | Data. Exact bus order, never delayed |
//! | FM bit readback at `$A15100` and `$4000` | Any CPU | Data. Reads back at once on both sides |
//! | H and V interrupt edges | The SH-facing raster views | Already on the grid under B/1 and B/2 |
//!
//! **Ownership hand-over.** The three parties are the Mega Drive side (68000 and Z80), the master SH and the slave SH. Each has its own view of who owns the device. An access is performed only when the issuing party's view says its side owns the device. For an FM write with bus effect at w:
//!
//! | FM write | Issuer's view | Every other party's view |
//! |---|---|---|
//! | Gives the issuer's side the device | Changes at the next boundary | Changes at the next boundary |
//! | Takes the device from the issuer's side | Changes at w | Changes at the next boundary |
//!
//! - **A side never gains the device inside a cell.** At every instant at most one side is authorized. This is what keeps frame-buffer, palette and register data in exact order.
//! - **The previous owner keeps working to the boundary**, unless it issued the write itself.
//! - **The gaining side waits.** An access by a party whose view is not yet owner, whose readiness check finds that the queued hand-overs leave its side as owner at the boundary, is held on the bus and becomes ready at the first native clock edge at or after that boundary. It is not dropped. Without a pending gain a non-owner access keeps today's behaviour: the write is ignored and the read is undefined.
//! - **The hold is decided at readiness.** Pending gains are checked when the access's readiness is evaluated, not latched at select. A gain cancelled within the same cell before that check does not hold the access. Conversely, a gain queued while a non-owner access is already in flight can hold it when readiness is checked. A later check uses the then-current queue and authorization view. This is the adopted B/3 rule (orchestrator decision, 2026-12-10); physical hand-over latency remains unverified.
//! - **Register and authorization can disagree for up to one cell.** A CPU can read FM = 1 and still wait.
//!
//! | Write | The 68000 side | The SH side |
//! |---|---|---|
//! | 68000 sets FM = 0 (takes the device) | Reads FM = 0 at once. Its video accesses wait for the boundary and then their native readiness edge | Both SHs remain authorized to the boundary. Then they are not |
//! | 68000 sets FM = 1 (gives it away) | Reads FM = 1 at once. Its video accesses are ignored from w | Both SHs read FM = 1 at once. Their accesses wait to the boundary |
//! | An SH sets FM = 0 | Reads FM = 0 at once. Its accesses wait to the boundary | The issuer is unauthorized from w. The other SH remains authorized to the boundary |
//! | An SH sets FM = 1 | Remains authorized to the boundary | Both SHs wait to the boundary |
//! | 68000 rewrites MD VDP timing so the raster phase moves | Its own VDP changes at once. 32X status it reads as owner keeps the old phase to the boundary | Status, PEN waits, the line latch and the swap keep the old phase to the boundary |
//! | The owner writes video registers, palette or frame buffer | Exact | Exact |
//!
//! An SH's FM write follows the same table as the 68000's. B/2 alone would not be enough here: the other SH may already have written the frame buffer later in the cell, so neither its loss nor the Mega Drive side's gain can take effect before the boundary.
//!
//! **Raster phase.** A 68000 or Z80 write that re-phases the Mega Drive raster is queued with the origin it computes at the write. At the boundary the device first completes its scanout to the boundary on the old phase, then adopts the new origin. Adoption does not re-anchor. A write that leaves the phase unchanged queues nothing. The 32X layer can therefore sit on the old phase for up to 350 ticks after a real re-phase, under 15 H40 dots, once per change.
//!
//! **Boundary, tie and cut rules.**
//!
//! - A change with effect exactly at boundary b belongs to the next interval.
//! - At b, apply queued hand-overs and phase adoptions in bus-effect order across all causes, together with the B/1 and B/2 deliveries, before any access or status sample at b.
//! - A held access becomes ready at the first native clock edge at or after b and then follows the existing same-tick order: buffered drain, Mega Drive readiness, SH readiness and first word, fill completion.
//! - Several FM writes in one cell are applied in order at b. A side that gives the device away and takes it back inside one cell is unauthorized from its first write and authorized again at b.
//! - A cut at b leaves the queued changes pending and a held access as an ordinary open granted record. Resuming applies each once.
//! - Soft reset, host cuts and restore keep the grid phase. Power-on ownership is the Mega Drive side with nothing queued.
//!
//! **Divergence from \[1].** \[1] says authorization changes immediately. Tower delays it by at most one cell and never drops the gaining side's access. The difference is observable only to software that accesses the device within 350 ticks of an FM write.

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
    deliver_board::<crate::md::NoExpansion>(receiver, fifo, at, sources)
}

/// Deliver causes before exact generator edges. No edge is generated retroactively.
pub(super) fn deliver_board<E: crate::md::ExpansionSide>(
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
                if E::SLICES_TIME && c.level == 0 {
                    for view in &mut receiver.views {
                        view.irq.reset_sh_irqs();
                    }
                }
                out.push(Pin::Reset(c.level != 0));
                if E::SLICES_TIME && c.level != 0 {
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
