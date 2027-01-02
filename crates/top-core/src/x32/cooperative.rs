// SPDX-License-Identifier: MPL-2.0
//! Cooperative 32X board. The MD waits while the two SHs take turns.
//!
//! **Accepted cadence** (ADR-0012, cartridge Play amendments, ares recompiler).
//! `run_cooperative` replaces `driver::Serial::run_adapter` on an unwired
//! contract B/3 firmware boot with strict mode and the development peer
//! profile off. Synthetic endpoints bypass this dispatch. At cold power a
//! global table (Exact or Audit) or a failed guard selects the serial model.
//! After that, even inspection resumes the saved board. To compare with the
//! model, cold boot the same inputs under global Exact.
//!
//! One SH runs for up to [`PEER`] clocks before it lets the other run. Three
//! rules keep what the two CPUs and Main can see of each other in order:
//!
//! 1. **Shared registers.** A CPU that reaches `$4000–$43FF` (interrupt and
//!    DREQ registers, COMM, PWM, VDP registers, palette) pays for the access,
//!    then gives up the turn, and only then does the access. Both CPUs
//!    therefore see these registers in the order of their clocks.
//! 2. **Device events.** A turn ends just after the next raster, latch, switch
//!    or PWM edge, so no CPU samples its interrupts behind an edge that the
//!    other has passed. An event that a CPU programs inside its own turn can
//!    take effect up to one turn early for the other.
//! 3. **Main.** At the first eligible bus wait, Main lets the SHs catch up
//!    when its request is for `$A15100–$A153FF` and they are
//!    [`MainService::near`] clocks behind, and for any other request when they
//!    are [`MainService::far`] clocks behind. Writes to `$A15100–$A15107`, RV
//!    retries, blocked palette accesses and the end of a run always do it.
//!
//! **The end of a run is part of the schedule.** Both SHs reach it before it
//! returns, and the turns after it start there. The same input therefore gives
//! the same result only with the same run ends. Every host runs to the end of
//! the field, so a save, a load or a rewind between fields changes nothing. An
//! armed debugger on a cartridge (breakpoint, trace, code and data log) ends a
//! run on every line and at each stop, so a race below can have another winner
//! than without it. See `a_field_end_is_the_only_cut_of_a_race`.
//!
//! What stays approximate: two CPUs that race for the same word of SDRAM or of
//! the frame buffer without a shared register can see each other up to one
//! turn late, and the sound CPU can see COMM and PWM up to `far` clocks late.
//! CD selects its own service in `x32cd::driver`. See
//! `cartridge_comm_round_trip_matches_serial` for the shared guest result and
//! `cartridge_schedule_survives_policy_and_restore` for continuation
//! ownership.
//!
//! **Approximate board rules.** The legacy demand interpreter completes
//! direct SDRAM operands without the serial pair's wait or arbitration.
//! Both halves of an SDRAM TAS can finish in one turn before the peer reads
//! (U-0599). With MD ownership the board also drops draw-page writes during
//! autofill (U-0050, U-0055). These guest-visible differences block Play
//! qualification under ADR-0076. The three `legacy_cooperative_*` tests in
//! `tests/support/x32_qualification.rs` compare both schedules on cartridge
//! and both CD boot modes. Hardware behaviour remains open.
use super::turn::Turns;
use super::{
    S32xMachine, XIsland, XLink,
    map::{CartridgeSlot, Comm, Map},
    pair::PEER,
    pwm::Pwm,
    video::Video,
};
use crate::{
    Exec, Execution, MdMachine,
    md::{AdapterWindow, ExpansionSide, NoExpansion},
    profile::{Hooks, Stage},
};
use top_bus::{CycleReq, Observer, Size, observe::Sh2TraceEvent};
use top_state::pod_struct;

/// Schedule available to cartridge Play. The active choice lives in
/// `State::active` so a change of execution policy cannot switch boards.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CartridgeSchedule {
    Serial,
    Cooperative,
}

impl CartridgeSchedule {
    pub(super) fn for_play<const LINK: bool, const GRID: bool, const PEER: bool>(
        boot: &super::SerialBoot,
        strict: bool,
    ) -> Self {
        use super::SerialBoot;

        match boot {
            SerialBoot::Firmware(_) | SerialBoot::ProFirmware(..)
                if GRID && !LINK && !PEER && !strict =>
            {
                Self::Cooperative
            }
            _ => Self::Serial,
        }
    }

    pub(super) fn select(self, from: u64, global: bool, state: &mut State) -> Self {
        if from == 0 {
            state.active = self == Self::Cooperative && !global;
        }
        if state.active {
            Self::Cooperative
        } else {
            Self::Serial
        }
    }
}

/// Main wait service cadence fixed by the machine composition, in Main clocks
/// since the last service.
#[derive(Clone, Copy)]
pub(crate) struct MainService {
    /// Before a request for the registers that Main shares with the SHs.
    near: u8,
    /// Before any other request. 66 Main clocks are one SH turn.
    far: u8,
}

impl MainService {
    pub(crate) const CARTRIDGE: Self = Self { near: 14, far: 66 };
    pub(crate) const CD: Self = Self { near: 10, far: 66 };

    fn ticks(clocks: u8) -> u64 {
        u64::from(clocks) * u64::from(top_time::M68000_TICKS)
    }

    /// How long after the saved deadline, which is the near one, a request
    /// waits for the service.
    fn slack(self, address: Option<u32>) -> u64 {
        match address {
            Some(address) if (0xa1_5100..=0xa1_53ff).contains(&(address & 0xff_ffff)) => 0,
            _ => Self::ticks(self.far - self.near),
        }
    }

    pub(crate) fn play_identity(self, fast_cartridge_rom: bool) -> alloc::string::String {
        let suffix = if fast_cartridge_rom {
            ";cart-rom=fast"
        } else {
            ""
        };
        alloc::format!(
            "cooperative/4;sh=scalar;md={}/{};peer={PEER};fifo=8{suffix}",
            self.near,
            self.far
        )
    }
}

/// Keep instruction stops live when the debugger attaches after power-on.
/// Silent execution compiles out the SH probe sites.
pub(crate) trait Probes {
    const ENABLED: bool;
    /// Whether the observer wants the data accesses of the turn interpreter.
    const DATA: bool = false;
    const SH2_TRACE: bool = false;
    fn sh2_trace(&mut self, _master: u8, _build: impl FnOnce() -> Sh2TraceEvent) {}
    fn retain_interrupt(&mut self, _master: u8, _accepted: Option<u64>) {}
    fn probe(&mut self, event: &top_bus::ProbeEvent);
    fn probe_committed(&mut self, event: &top_bus::ProbeEvent, _commit: u64) {
        self.probe(event);
    }
}
impl<X: Exec> Probes for Execution<'_, X> {
    const ENABLED: bool = X::OBSERVED;
    const DATA: bool = X::OBSERVED && <X::Obs as top_bus::Observer>::SH2_DATA;
    const SH2_TRACE: bool = X::OBSERVED && X::Obs::ENABLED && X::Obs::SH2_TRACE;
    fn sh2_trace(&mut self, master: u8, build: impl FnOnce() -> Sh2TraceEvent) {
        if Self::SH2_TRACE {
            self.observe(|obs| {
                if obs.wants_sh2_trace(master) {
                    obs.sh2_trace(build());
                }
            });
        }
    }
    fn retain_interrupt(&mut self, master: u8, accepted: Option<u64>) {
        self.set_interrupt_acceptance(master, accepted);
    }
    fn probe(&mut self, event: &top_bus::ProbeEvent) {
        Execution::probe(self, event);
    }
    fn probe_committed(&mut self, event: &top_bus::ProbeEvent, commit: u64) {
        Execution::probe_committed(self, event, Some(commit));
    }
}
impl Probes for () {
    const ENABLED: bool = false;
    fn probe(&mut self, _: &top_bus::ProbeEvent) {}
}

pub(crate) trait Host {
    const CARTRIDGE_SLOT: CartridgeSlot = CartridgeSlot::Inserted;
    fn cart(&mut self, req: &CycleReq, offset: u32, at: u64) -> u32;
    /// A cache line that is plain cartridge ROM, equal to its eight `cart` words.
    fn cart_line(&self, _offset: u32) -> Option<[u8; 16]> {
        None
    }
    fn pro_cart(&mut self, req: &CycleReq, offset: u32, at: u64) -> u32 {
        self.cart(req, offset, at)
    }
    fn pro_bootable(&self) -> bool {
        false
    }
    fn pwm_config(&mut self, at: u64, period: u16, source: [i16; 2], next: Option<u64>);
    fn pwm_sample(&mut self, at: u64, period: u16, source: [i16; 2]);
}
/// Disc boot deasserts `CART_IN` even with a non-bootable PCB mounted.
struct DiscSlot<'a, H, const SLOT: u8>(&'a mut H);
impl<H: Host, const SLOT: u8> Host for DiscSlot<'_, H, SLOT> {
    const CARTRIDGE_SLOT: CartridgeSlot = match SLOT {
        1 => CartridgeSlot::PagedRam,
        2 => CartridgeSlot::Pro,
        _ => CartridgeSlot::Empty,
    };
    fn pro_bootable(&self) -> bool {
        self.0.pro_bootable()
    }
    fn cart(&mut self, req: &CycleReq, offset: u32, at: u64) -> u32 {
        debug_assert_ne!(SLOT, 0);
        if SLOT == 2 {
            self.0.pro_cart(req, offset, at)
        } else {
            self.0.cart(req, offset, at)
        }
    }
    fn pwm_config(&mut self, at: u64, period: u16, source: [i16; 2], next: Option<u64>) {
        self.0.pwm_config(at, period, source, next);
    }
    fn pwm_sample(&mut self, at: u64, period: u16, source: [i16; 2]) {
        self.0.pwm_sample(at, period, source);
    }
}

#[derive(Clone, Copy)]
pub(super) struct State {
    pub active: bool,
    pub turns: Turns,
    next_md: u64,
    pub(super) devices: Devices,
}

#[derive(Clone, Copy)]
pub(super) struct Devices {
    cursor: u64,
    next: u64,
    next_raster: u64,
    pub dreq1: [bool; 2],
    busy_ticks: u64,
    turn_cursor: u64,
    fifo: [u16; 8],
    head: u8,
    used: u8,
    armed: bool,
    metadata: [u16; 5],
    programmed: bool,
}
pod_struct!(State { 1 => active: bool, 2 => turns: Turns, 3 => next_md: u64, 4 => devices: Devices });
pod_struct!(Devices {
    1 => cursor: u64, 2 => next: u64, 3 => next_raster: u64, 4 => dreq1: [bool;2],
    5 => busy_ticks: u64, 6 => turn_cursor: u64, 10 => fifo: [u16;8], 11 => head: u8,
    12 => used: u8, 13 => armed: bool, 14 => metadata: [u16;5], 19 => programmed: bool,
});

impl Default for State {
    fn default() -> Self {
        // Cold boot has not selected cooperative Play or serviced an MD wait.
        Self {
            active: false,
            turns: Turns::default(),
            next_md: 0,
            devices: Devices::POWER_ON,
        }
    }
}

impl Default for Devices {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl State {
    #[inline]
    fn reload_on_wait(&mut self, at: u64, address: Option<u32>, service: MainService) -> bool {
        if at < self.next_md || at < self.next_md + service.slack(address) {
            return false;
        }
        // Reload from this wait, discarding overshoot.
        self.next_md = at + MainService::ticks(service.near);
        true
    }

    pub fn valid(&self, cut: u64, service: MainService) -> bool {
        let d = &self.devices;
        self.turns.valid(cut)
            && cut
                .checked_add(MainService::ticks(service.near))
                .is_some_and(|latest| self.next_md <= latest)
            && d.head < 8
            && d.used <= 8
            && d.metadata[0] <= 0xff
            && d.metadata[2] <= 0xff
            && (d.metadata[1] | d.metadata[3]) & 1 == 0
            && d.cursor == cut
            && d.turn_cursor == cut
            && d.next >= cut
            && d.next_raster >= d.next
    }
}

impl Devices {
    // Service starts at tick zero with no DREQ transfer programmed or queued.
    const POWER_ON: Self = Self {
        cursor: 0,
        next: 0,
        next_raster: 0,
        dreq1: [false; 2],
        busy_ticks: 0,
        turn_cursor: 0,
        fifo: [0; 8],
        head: 0,
        used: 0,
        armed: false,
        metadata: [0; 5],
        programmed: false,
    };

    pub(super) fn inspect(&self) -> super::dreq::DreqView {
        // The debugger uses two groups of four words. A group is readable
        // as soon as any of its lanes is occupied in the Play queue.
        let ready = (0..self.used).fold(0, |mask, i| mask | 1 << (((self.head + i) % 8) / 4));
        super::dreq::DreqView {
            metadata: core::array::from_fn(|i| self.metadata[i]),
            count: self.metadata[4],
            programmed: self.programmed,
            armed: self.armed,
            blocks: core::array::from_fn(|i| core::array::from_fn(|j| self.fifo[4 * i + j])),
            ready,
            write: (self.head + self.used) % 8,
            read: self.head,
            pin: self.used != 0,
            sample: None,
        }
    }
}

pub(super) struct Board<'a, H, P> {
    pub hooks: P,
    pub host: &'a mut H,
    pub map: &'a mut Map,
    pub video: &'a mut Video,
    pub pwm: &'a mut Pwm,
    pub dev: &'a mut Devices,
}
impl<H: Host, P: Hooks> Board<'_, H, P> {
    fn refresh(&mut self, at: u64) {
        self.dev.next = self
            .dev
            .next_raster
            .min(self.video.calendar_latch_edge(at))
            .min(self.video.calendar_switch_edge(at))
            .min(self.pwm.deadline());
    }
    #[inline]
    pub fn clock(&mut self, to: u64) {
        if self.dev.next < to {
            self.dispatch(to);
        }
        self.dev.cursor = self.dev.cursor.max(to);
    }
    /// No event is due before this edge, and [`Self::clock`] up to it is idle.
    #[inline]
    pub fn quiet_until(&self) -> u64 {
        self.dev.next
    }
    #[inline(never)]
    fn dispatch(&mut self, to: u64) {
        let _devices = self.hooks.scope(Stage::XDevices);
        while self.dev.next < to {
            let at = self.dev.next;
            if self.dev.next_raster == at {
                if let Some(source) = self.video.raster_irq(at, &mut self.map.irq) {
                    self.map.irq.raise(source);
                }
                self.dev.next_raster = self.video.calendar_raster_edge(at + 1);
            }

            if self.video.calendar_latch_edge(at) == at {
                let _video = self.hooks.scope(Stage::Video);
                self.video.capture_until(at);
                self.video.latch();
            }
            if self.video.calendar_switch_edge(at) == at {
                let _video = self.hooks.scope(Stage::Video);
                self.video.capture_until(at);
                self.video.vblank();
            }
            if self.pwm.sample_request(at) == Some(true) {
                self.dev.dreq1 = [true; 2];
            }
            if self.pwm.period_due(at) {
                let _pwm = self.hooks.scope(Stage::Mix);
                if self.pwm.tick(at) {
                    self.map.irq.raise(1);
                }
                self.host
                    .pwm_sample(at, self.pwm.audio_period(), self.pwm.audio_source());
            }
            self.refresh(at + 1);
        }
    }
    pub fn fifo(&mut self, q: &CycleReq) -> u32 {
        let write = q.kind.is_write();
        let md = q.master < 3;
        let addr = q.addr & 31;
        let data = u16::try_from(q.data & 0xffff).unwrap();
        let d = &mut *self.dev;
        let mut word = match addr & !1 {
            6 => {
                if md && write && (q.size == Size::Word || addr & 1 != 0) {
                    self.map.rv = q.data & 1 != 0;
                    if d.armed && q.data & 4 == 0 {
                        d.head = 0;
                        d.used = 0;
                    }
                    d.armed = q.data & 4 != 0;
                }
                u16::from(d.used == 8) << 7 | u16::from(d.armed) << 2 | u16::from(self.map.rv)
            }
            8 | 10 | 12 | 14 | 16 => {
                let i = ((addr - 8) / 2) as usize;
                if md && write {
                    d.programmed |= i == 4;
                    d.metadata[i] = data & [0xff, 0xfffe, 0xff, 0xfffe, 0xfffc][i];
                }
                d.metadata[i]
            }
            18 if md && write && d.armed && d.used < 8 => {
                d.fifo[usize::from((d.head + d.used) % 8)] = data;
                d.used += 1;
                d.metadata[4] = d.metadata[4].wrapping_sub(1);
                d.armed = d.metadata[4] != 0;
                0
            }
            18 if !md && !write && d.used > 0 => {
                let w = d.fifo[usize::from(d.head)];
                d.head = (d.head + 1) % 8;
                d.used -= 1;
                if q.master >= crate::MasterSlot::MasterDmac as u8 {
                    self.hooks.work(Stage::XDevices, 2);
                }
                // Both CPUs sample the remaining level on their next DMA scan.
                w
            }
            _ => 0,
        };
        if q.size == Size::Byte {
            word = if addr & 1 == 0 { word >> 8 } else { word & 255 };
        }
        if write { q.data } else { word.into() }
    }
    pub fn debit(&mut self, at: u64) {
        if self.dev.busy_ticks != 0 {
            self.dev.busy_ticks = self
                .dev
                .busy_ticks
                .saturating_sub(at.saturating_sub(self.dev.turn_cursor));
            if self.dev.busy_ticks == 0 {
                self.video.cooperative_finish_fill();
            }
        }
        self.dev.turn_cursor = self.dev.turn_cursor.max(at);
    }
    pub fn access(&mut self, q: &CycleReq, at: u64) -> u32 {
        if q.master >= 3 {
            self.debit(at);
        }
        #[cfg(test)]
        let local = at;
        // Device time follows the presentation sequence across a lagging turn.
        let at = at.max(self.dev.cursor);
        self.clock(at);
        let sh = q.master >= 3;
        if super::video::selects(q.addr, sh) {
            let _device = self.hooks.scope(Stage::XDevices);
            let v = self.video.cooperative_access(q, self.map.irq.fm, at);
            if self.dev.busy_ticks == 0 && self.video.fill_edge() != u64::MAX {
                self.dev.busy_ticks = self.video.fill_edge().saturating_sub(at);
            }
            if q.kind.is_write()
                && !matches!(
                    super::video::storage(q.addr, sh),
                    Some(crate::Storage::X32DrawPage | crate::Storage::X32Cram)
                )
            {
                self.refresh(at);
            }
            v
        } else if Pwm::md(q) || Pwm::sh(q) {
            let _pwm = self.hooks.scope(Stage::Mix);
            let logging = self.video.diagnostics.enabled();
            let was_running = logging && self.pwm.running();
            let v = self.pwm.access(q, at, None).0;
            if q.kind.is_write() && q.addr & 15 < 4 {
                if logging && was_running != self.pwm.running() {
                    self.video.diagnostics.push(crate::DiagnosticEvent::Pwm {
                        running: !was_running,
                    });
                }
                self.host.pwm_config(
                    at,
                    self.pwm.audio_period(),
                    self.pwm.audio_source(),
                    self.pwm.audio_next(),
                );
                self.refresh(at);
            }
            v
        } else if super::dreq::Fifo::md(q) || super::dreq::Fifo::sh(q) {
            let value = self.fifo(q);
            #[cfg(test)]
            if q.addr & 31 == 18 {
                crate::x32cd::differential::record(
                    if sh { "pop" } else { "push" },
                    local,
                    u32::from(self.dev.used),
                    value,
                );
            }
            value
        } else if sh && super::map::Encoder::register(q) {
            let slot = if H::CARTRIDGE_SLOT == CartridgeSlot::Pro && self.host.pro_bootable() {
                CartridgeSlot::Inserted
            } else {
                H::CARTRIDGE_SLOT
            };
            self.map.irq.access_with_slot(q, self.map.aden, slot).0
        } else {
            0
        }
    }
    pub fn dreq(&self, chip: usize) -> [bool; 2] {
        [self.dev.used != 0, self.dev.dreq1[chip]]
    }
}
impl XIsland {
    #[inline]
    pub(crate) fn sh_work_before<H: Hooks>(&self, _hooks: H) -> [u64; 2] {
        if H::SPLIT_SH {
            self.retirements()
        } else {
            [0; 2]
        }
    }

    #[inline]
    pub(crate) fn report_sh_work<H: Hooks>(&self, hooks: H, before: [u64; 2]) {
        if H::SPLIT_SH {
            let after = self.retirements();
            for (stage, (after, before)) in [Stage::ShMaster, Stage::ShSlave]
                .into_iter()
                .zip(after.into_iter().zip(before))
            {
                let count = after.wrapping_sub(before);
                if count != 0 {
                    hooks.work(stage, count);
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn next_main_service(&self) -> u64 {
        self.cooperative.next_md
    }

    #[inline]
    pub(crate) fn offer(
        &mut self,
        map: &mut Map,
        host: &mut impl Host,
        at: u64,
        address: Option<u32>,
        service: MainService,
        exec: &mut Execution<'_, impl Exec>,
    ) {
        #[cfg(test)]
        exec.path_hit(crate::exec::SchedulerPath::X32MainWait);
        if self.cooperative.reload_on_wait(at, address, service) {
            #[cfg(test)]
            exec.path_hit(crate::exec::SchedulerPath::X32MainService);
            #[cfg(test)]
            crate::x32cd::differential::record("offer", at, 0, 0);
            self.catch_up(map, host, at, exec.exec.hooks(), exec);
        }
    }
    #[inline(never)]
    pub(crate) fn catch_up(
        &mut self,
        map: &mut Map,
        host: &mut impl Host,
        at: u64,
        hooks: impl Hooks,
        probes: &mut impl Probes,
    ) {
        match self.pair.cartridge_slot {
            CartridgeSlot::Inserted => self.catch_up_slot(map, host, at, hooks, probes),
            CartridgeSlot::Empty => {
                self.catch_up_slot(map, &mut DiscSlot::<_, 0>(host), at, hooks, probes);
            }
            CartridgeSlot::PagedRam => {
                self.catch_up_slot(map, &mut DiscSlot::<_, 1>(host), at, hooks, probes);
            }
            CartridgeSlot::Pro => {
                self.catch_up_slot(map, &mut DiscSlot::<_, 2>(host), at, hooks, probes);
            }
        }
    }

    fn catch_up_slot(
        &mut self,
        map: &mut Map,
        host: &mut impl Host,
        at: u64,
        hooks: impl Hooks,
        probes: &mut impl Probes,
    ) {
        let _pair = hooks.scope(Stage::XPair);
        let mut board = Board {
            hooks,
            host,
            map,
            pwm: &mut self.pwm,
            video: &mut self.video,
            dev: &mut self.cooperative.devices,
        };
        // Only these turns run the two CPUs until this returns, so each keeps
        // its last fetched line from turn to turn, and none outlives the call.
        let mut lines = self.pair.play_lines();
        self.cooperative
            .turns
            .catch_up(at, |chip, state, start, end| {
                board.dev.turn_cursor = start;
                board.clock(start);
                // Both CPUs reach the next event before either runs past it.
                let end = end.min(board.quiet_until().saturating_add(1));
                let outcome = self.pair.direct_turn(
                    chip,
                    state,
                    &mut lines[chip],
                    start,
                    end,
                    &mut board,
                    probes,
                );
                board.debit(outcome);
                outcome
            });
        board.clock(at);
        self.pair.direct_end(at);
    }
    /// One final 68000 wait precedes an explicit active-to-disabled FIFO flush.
    /// Palette accesses stay on the MD bus until the raster admits them.
    pub(crate) fn md_ready(&self, map: &Map, q: &CycleReq, at: u64) -> u64 {
        if (0xa1_5200..=0xa1_53ff).contains(&q.addr) {
            self.video.earliest(q, false, map.irq.fm, at)
        } else if q.master == 0
            && q.kind.is_write()
            && self.cooperative.devices.armed
            && matches!(
                (q.addr, q.size),
                (0xa1_5106, Size::Word) | (0xa1_5107, Size::Byte)
            )
            && q.data & 4 == 0
        {
            at + u64::from(top_time::M68000_TICKS)
        } else {
            at
        }
    }

    pub(crate) fn md_access(
        &mut self,
        hooks: impl Hooks,
        map: &mut Map,
        host: &mut impl Host,
        q: &CycleReq,
        at: u64,
    ) -> Option<u32> {
        if (map.aden || super::map::answers_before_aden(q))
            && let Some(o) = Comm::md_offset(q)
        {
            return Some(self.pair.comm.access(q, o));
        }
        if !map.aden {
            return None;
        }
        if !super::md_stream_port(q) {
            return None;
        }
        Some(
            Board {
                hooks,
                host,
                map,
                pwm: &mut self.pwm,
                video: &mut self.video,
                dev: &mut self.cooperative.devices,
            }
            .access(q, at),
        )
    }
}

/// Consume every submitted source at this edge, preserving source order.
pub(crate) fn take_irqs(edges: &mut [Option<u64>; 3], at: u64) -> u8 {
    let mut due = 0;
    for (edge, source) in edges.iter_mut().zip([1, 4, 8]) {
        if *edge == Some(at) {
            *edge = None;
            due |= source;
        }
    }
    due
}

pub(crate) fn next_irq(edges: &[Option<u64>; 3]) -> u64 {
    edges.iter().flatten().copied().min().unwrap_or(u64::MAX)
}

pub(crate) fn deliver_play_irqs(edges: &mut [Option<u64>; 3], map: &mut Map, at: u64) {
    let due = take_irqs(edges, at);
    for source in [1, 4, 8] {
        if due & source != 0 {
            map.irq.raise(source);
        }
    }
}

impl XIsland {
    pub(crate) fn play_window<'a>(
        &'a mut self,
        map: &'a mut Map,
        overlay: &'a [u8],
        service: MainService,
    ) -> crate::md::AdapterWindow<'a, true> {
        crate::md::AdapterWindow::new(map, overlay, self.pair.comm, service, Some(self))
    }

    /// One Play window of the console with the adapter on its cartridge edge,
    /// then the turn of the two SHs. `run` runs the console with whatever is
    /// on its expansion edge. An expansion that slices time calls this inside
    /// a slice that ends at `slice_end`; without one, `limit` and `slice_end`
    /// are both the target of the run. Returns the edge the console reached.
    #[allow(clippy::inline_always)] // Both drivers had this body inline.
    #[allow(clippy::too_many_arguments)] // The parts are lent from two owners.
    #[inline(always)]
    pub(crate) fn play_step<E: ExpansionSide, X: Exec, const PRO: bool>(
        &mut self,
        md: &mut MdMachine,
        link: &mut XLink,
        overlay: &[u8],
        service: MainService,
        exec: &mut Execution<'_, X>,
        at: u64,
        limit: u64,
        slice_end: u64,
        run: impl FnOnce(
            &mut MdMachine,
            &mut Execution<'_, X>,
            u64,
            &mut AdapterWindow<'_, true>,
        ) -> u64,
    ) -> u64 {
        if !X::OBSERVED
            && !X::STEPPED
            && let Some(out) = &mut self.video.capture
        {
            out.batch_lines = self.video.batch_lines;
        }
        deliver_play_irqs(&mut link.irq_edges, &mut link.map, at);
        let irq = next_irq(&link.irq_edges);
        let mut window = self.play_window(&mut link.map, overlay, service);
        let mut cursor = at;
        exec.fault_window(at, limit.min(irq), |exec, start| {
            cursor = run(md, exec, start, &mut window);
        });
        let changes = window.changes;
        if let Some((released, edge)) = changes.reset {
            self.old_reset_tail::<PRO>(md, &mut link.map, released, edge, exec);
        }
        if changes.timing_changed {
            self.rephase_play(md, cursor, exec.exec.hooks());
        }
        // A post to the expansion or a forced effect alone is not a Main
        // offer. Keep the cadence and the grants of the slice intact.
        if !E::SLICES_TIME
            || cursor == slice_end
            || cursor == irq
            || changes.map_changed.is_some()
            || changes.reset.is_some()
            || changes.timing_changed
            || exec.device_stop.is_some()
        {
            md.cooperative_tail::<PRO>(self, &mut link.map, cursor, exec);
        }
        cursor
    }

    /// A lagging SH must see the previous reset level before the MD write,
    /// even if discovery ran the MD past that write. This is not a Main wait.
    pub(crate) fn old_reset_tail<const PRO: bool>(
        &mut self,
        md: &mut crate::md::MdMachine,
        map: &mut Map,
        released: bool,
        at: u64,
        exec: &mut Execution<'_, impl Exec>,
    ) {
        map.released = !released;
        md.cooperative_tail::<PRO>(self, map, at, exec);
        map.released = released;
    }

    pub(crate) fn rephase_play(
        &mut self,
        md: &crate::md::MdMachine,
        cursor: u64,
        hooks: impl Hooks,
    ) {
        let _video = hooks.scope(Stage::Video);
        let (at, phase) = md.adapter_raster();
        let next = self
            .video
            .raster_phase()
            .rephase(at, phase, self.video.lines());
        self.video.capture_until(cursor);
        self.video.adopt_phase(next);
        let devices = &mut self.cooperative.devices;
        devices.next_raster = self.video.calendar_raster_edge(cursor);
        devices.next = devices.next.min(devices.next_raster);
    }
}

impl<const SCI: bool, const GRID: bool, const PEER: bool> S32xMachine<SCI, GRID, PEER> {
    pub(super) fn run_cooperative<X: Exec, const PRO: bool>(
        &mut self,
        exec: &mut Execution<'_, X>,
        mut from: u64,
    ) {
        let hooks = exec.exec.hooks();
        let sh_before = self.slot.island.sh_work_before(hooks);
        let _driver = hooks.scope(Stage::XDriver);
        while from < exec.target {
            let target = exec.target;
            from = self.slot.island.play_step::<NoExpansion, _, PRO>(
                &mut self.md,
                &mut self.slot.link,
                &self.slot.harness.overlay,
                self.config.main_service,
                exec,
                from,
                target,
                target,
                |md, exec, start, window| {
                    let _md = hooks.scope(Stage::Scheduler);
                    md.run_adapter::<_, true, PRO>(exec, start, window)
                },
            );
            if exec.device_stop.is_some() {
                break;
            }
        }
        let will_rewind = exec.device_stop.is_some()
            && <super::S32xProfile<SCI, GRID, PEER> as crate::exec::Composition>::device_can_stop(
                self,
            );
        if !will_rewind && exec.audit_error.is_none() {
            self.slot.island.report_sh_work(hooks, sh_before);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Board as MdBoard, Inspect, MdOptions, Play, S32x, S32xFirmware, Silent, System, TableKind,
        cartridge::Image,
        exec::SchedulerPath,
        x32::tests::{CountPlay, hash, run},
    };
    use alloc::{boxed::Box, vec};
    use core::num::NonZeroU64;

    #[test]
    fn submitted_irqs_share_an_edge_without_consuming_the_next_one() {
        let mut edges = [Some(21), Some(42), Some(21)];
        assert_eq!(next_irq(&edges), 21);
        assert_eq!(take_irqs(&mut edges, 21), 1 | 8);
        assert_eq!(take_irqs(&mut edges, 21), 0);
        assert_eq!(next_irq(&edges), 42);
        assert_eq!(take_irqs(&mut edges, 42), 4);
        assert_eq!(next_irq(&edges), u64::MAX);
    }

    #[test]
    fn main_service_reloads_at_the_first_eligible_wait() {
        let shared = [0xa1_5100_u32, 0xa1_5120, 0xa1_5130, 0xa1_53ff].map(Some);
        let other = [Some(0xa1_50ff), Some(0xa1_5400), Some(0x84_0000), None];
        for (service, near, far) in [
            (MainService::CARTRIDGE, 294, 1_386),
            (MainService::CD, 210, 1_386),
        ] {
            for (addresses, due) in [(shared, near), (other, far)] {
                for address in addresses {
                    let mut state = State {
                        next_md: near,
                        ..State::default()
                    };
                    assert!(!state.reload_on_wait(due - 1, address, service));
                    assert_eq!(state.next_md, near);
                    for wait in [due, due + 1, due + 84] {
                        let mut late = state;
                        assert!(late.reload_on_wait(wait, address, service));
                        assert_eq!(late.next_md, wait + near);
                    }
                }
            }
        }
    }

    #[test]
    fn main_service_validates_the_saved_deadline_against_its_period() {
        for (service, period) in [(MainService::CARTRIDGE, 294), (MainService::CD, 210)] {
            let mut state = State {
                next_md: period,
                ..State::default()
            };
            assert!(state.valid(0, service));
            state.next_md += 1;
            assert!(!state.valid(0, service));
            state.next_md = 0;
            state.devices.turn_cursor = 1;
            assert!(!state.valid(0, service));
        }
    }

    #[test]
    fn play_identity_names_the_schedule_of_each_board() {
        assert_eq!(
            MainService::CARTRIDGE.play_identity(false).as_bytes(),
            b"cooperative/4;sh=scalar;md=14/66;peer=200;fifo=8"
        );
        assert_eq!(
            MainService::CARTRIDGE.play_identity(true).as_bytes(),
            b"cooperative/4;sh=scalar;md=14/66;peer=200;fifo=8;cart-rom=fast"
        );
        assert_eq!(
            MainService::CD.play_identity(false).as_bytes(),
            b"cooperative/4;sh=scalar;md=10/66;peer=200;fifo=8"
        );
    }

    #[test]
    fn a_state_of_another_schedule_is_refused_in_both_forms() {
        use crate::exec::Composition;
        use top_state::{MachineIdentity, StateError, Synced, file};

        let build = || {
            System::<S32x>::load_cartridge(
                MdBoard::EARLY_NTSC,
                Image::from_raw(vec![0; 0x200].into()),
                Box::default(),
                MdOptions::default(),
                echo_firmware(),
                NonZeroU64::MIN,
            )
            .unwrap()
        };
        let mut live = build();
        run(&mut live, &mut Play, 6_000);
        let before = hash(&mut live);

        // The same cartridge, built by a version with another schedule.
        let mut sys = build().machine.sys;
        sys.config.main_service = MainService { near: 14, far: 50 };
        let fingerprint = sys.config.fingerprint();
        let older = System::<S32x>::new(
            Synced::new(
                sys,
                NonZeroU64::MIN,
                &MachineIdentity {
                    fingerprint,
                    behaviour_epoch: live.behaviour_epoch() - 1,
                    tables: S32x::table(TableKind::Fast).fingerprint(),
                    continuations: &crate::cpu_identity::continuation_identity(),
                    host_event_capacity: crate::md::HOST_CAPACITY,
                },
            )
            .unwrap(),
        );

        let mut tools = older.file_tools(0).unwrap();
        let mut bytes = vec![0; tools.size_bound()];
        let len = older.save_file(&mut bytes, &mut tools).unwrap();
        let mut tools = live.file_tools(0).unwrap();
        assert_eq!(
            live.load_file(&bytes[..len], &mut tools),
            Err(file::Error::Identity("32X Play timing"))
        );

        let mut bytes = vec![0; older.positional_len()];
        older
            .encode(&mut bytes, &mut older.state_scratch())
            .unwrap();
        let mut scratch = live.state_scratch();
        assert_eq!(live.decode(&bytes, &mut scratch), Err(StateError::Layout));
        assert_eq!(hash(&mut live), before);
    }

    #[test]
    fn main_service_waits_out_an_overdue_vdp_dma_gap() {
        let period = |clocks| clocks * u64::from(top_time::M68000_TICKS);
        for (service, near) in [
            (MainService::CARTRIDGE, period(14)),
            (MainService::CD, period(10)),
        ] {
            let mut cart = vec![0; 0x200];
            cart[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
            // Copy 512 words into VRAM with the display enabled.
            for control in [
                0x8154_u16, 0x8f02, 0x9300, 0x9402, 0x9500, 0x9600, 0x9700, 0x4000, 0x0080,
            ] {
                for word in [0x33fc, control, 0x00c0, 0x0004] {
                    cart.extend(word.to_be_bytes());
                }
            }
            cart.extend([0x60, 0xfe]); // BRA .
            let mut system = System::<S32x>::load_cartridge(
                MdBoard::EARLY_NTSC,
                Image::from_raw(cart.into()),
                Box::default(),
                MdOptions::default(),
                S32xFirmware {
                    overlay: Box::new([0; 256]),
                    master: Box::new([0; 2048]),
                    slave: Box::new([0; 1024]),
                },
                NonZeroU64::MIN,
            )
            .unwrap();
            system.machine.sys.config.main_service = service;
            let mut trace = CountPlay::default();
            let clock = u64::from(top_time::M68000_TICKS);
            let first = 6_000;
            run(&mut system, &mut trace, first);
            let (mut services, mut early) = (0, 0);
            for cut in (first + clock..12_000).step_by(usize::try_from(clock).unwrap()) {
                let saved = system.machine.sys.slot.island.cooperative.next_md;
                // An acquired bus presents no address, so it waits for the
                // longer of the two periods.
                let due = saved + period(66) - near;
                trace.0.get_mut().clear();
                run(&mut system, &mut trace, cut);
                let machine = &system.machine.sys;
                assert!(machine.md.vdp_dma_holds_main());
                assert!(machine.slot.island.cooperative.active);
                let next = machine.slot.island.cooperative.next_md;
                let hits = trace.0.get_mut();
                match hits
                    .iter()
                    .filter(|&&path| path == SchedulerPath::X32MainService)
                    .count()
                {
                    0 => {
                        // The end of each run lets the SHs catch up too, but
                        // it is not a Main wait.
                        assert_eq!(next, saved);
                        if hits.contains(&SchedulerPath::X32MainWait) {
                            // A wait is sampled on the Main clock before it.
                            assert!(cut < due + 2 * clock);
                            early += 1;
                        }
                    }
                    1 => {
                        let wait = next - near;
                        assert!(wait >= due && wait < cut && cut <= wait + 2 * clock);
                        services += 1;
                    }
                    n => panic!("{n} services in one Main clock"),
                }
            }
            assert!(services > 1 && early > 0, "{services} {early}");
        }
    }

    #[derive(Clone, Copy)]
    struct SplitWork<'a>(&'a [core::cell::Cell<u64>; Stage::ALL.len()]);
    impl Hooks for SplitWork<'_> {
        type Guard = ();
        const SPLIT_SH: bool = true;
        fn scope(self, _: Stage) {}
        fn work(self, stage: Stage, count: u64) {
            let total = &self.0[stage as usize];
            total.set(total.get() + count);
        }
    }

    fn sh_loop_rom<const N: usize>() -> Box<[u8; N]> {
        let mut rom = Box::new([0_u8; N]);
        for (i, word) in [0x10_u32, 0x0603_f000, 0x40, 0x0603_f000]
            .iter()
            .enumerate()
        {
            rom[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
        }
        rom[0x10..0x14].copy_from_slice(&[0xaf, 0xfe, 0x00, 0x09]);
        rom[0x40..0x44].copy_from_slice(&[0xaf, 0xfe, 0x00, 0x09]);
        rom
    }

    fn push_write_word(program: &mut alloc::vec::Vec<u8>, addr: u32, data: u16) {
        program.extend([0x33, 0xfc]);
        program.extend(data.to_be_bytes());
        program.extend(addr.to_be_bytes());
    }

    fn echo_firmware() -> S32xFirmware {
        fn echo<const N: usize>(address: u32) -> Box<[u8; N]> {
            let mut rom = sh_loop_rom();
            // Read a Main word, echo it into the next COMM word, then sleep.
            // MOV.L @(2,PC),R1 / MOV.W @R1+,R2 / MOV.W R2,@R1 / SLEEP
            rom[0x10..0x18].copy_from_slice(&[0xd1, 2, 0x62, 0x15, 0x21, 0x21, 0, 0x1b]);
            rom[0x1c..0x20].copy_from_slice(&address.to_be_bytes());
            rom
        }
        S32xFirmware {
            overlay: Box::new([0; 256]),
            master: echo(0x2000_4020),
            slave: echo(0x2000_4024),
        }
    }

    fn comm_round_trip(strict_video: bool) -> System<S32x> {
        let mut system = System::<S32x>::load_cartridge(
            MdBoard::EARLY_NTSC,
            Image::from_raw(vec![0; 0x200].into()),
            Box::default(),
            MdOptions {
                strict_video,
                ..MdOptions::default()
            },
            echo_firmware(),
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut main = alloc::vec::Vec::new();
        push_write_word(&mut main, 0xa1_5120, 0x1357);
        push_write_word(&mut main, 0xa1_5124, 0x2468);
        push_write_word(&mut main, 0xa1_5100, 3);
        // Poll both replies in D0/D1 from work RAM.
        for word in [0x3039_u16, 0xa1, 0x5122, 0x3239, 0xa1, 0x5126, 0x60f2] {
            main.extend(word.to_be_bytes());
        }
        system
            .machine
            .sys
            .md
            .seed_writer(&[0, 0xff, 0xff, 0xfc, 0, 0xff, 0x10, 0], &main);
        system
    }

    #[test]
    fn cartridge_comm_round_trip_matches_serial() {
        let signature = |system: &System<S32x>| {
            let view = system.inspect_32x();
            assert!(view.adapter.aden && view.adapter.released);
            let replies = [0, 1].map(|i| view.main.d[i] & 0xffff);
            (view.comm, view.sh.map(|s| s.regs.r[2]), replies)
        };
        let mut model = comm_round_trip(false);
        run(
            &mut model,
            &mut Inspect::trace(Silent, TableKind::Exact),
            20_000,
        );
        assert!(!model.machine.sys.slot.island.cooperative.active);
        let expected = signature(&model);
        assert_eq!(expected.1, [0x1357, 0x2468]);
        assert_eq!(expected.2, expected.1);
        for strict in [false, true] {
            let mut machine = comm_round_trip(strict);
            run(&mut machine, &mut Play, 20_000);
            assert_eq!(machine.machine.sys.slot.island.cooperative.active, !strict);
            assert_eq!(signature(&machine), expected);
        }
    }

    #[test]
    fn line_batching_requires_a_cooperative_play_capture() {
        let capture = |system: &mut System<S32x>, play: bool, cut| {
            let start = system.cut().edge;
            system.machine.sys.slot.island.begin_capture(start);
            if play {
                run(system, &mut Play, cut);
            } else {
                run(system, &mut Inspect::trace(Silent, TableKind::Exact), cut);
            }
            system
                .machine
                .sys
                .slot
                .island
                .replace_capture(None)
                .unwrap()
                .batch_lines
        };
        let mut serial = comm_round_trip(false);
        assert!(!capture(&mut serial, false, 1_009));
        assert!(!capture(&mut serial, true, 2_087));
        let mut cooperative = comm_round_trip(false);
        assert!(capture(&mut cooperative, true, 1_009));
        assert!(!capture(&mut cooperative, false, 2_087));
        let mut anchor = cooperative.slot();
        cooperative.save(&mut anchor).unwrap();
        cooperative.set_32x_line_batching(false);
        cooperative.load(&mut anchor).unwrap();
        assert!(!capture(&mut cooperative, true, 3_013));
        cooperative.set_32x_line_batching(true);
        assert!(capture(&mut cooperative, true, 4_109));
    }

    #[test]
    fn cartridge_schedule_survives_policy_and_restore() {
        let advance = |system: &mut System<S32x>, play: bool, cut| {
            if play {
                run(system, &mut Play, cut);
            } else {
                run(system, &mut Inspect::trace(Silent, TableKind::Exact), cut);
            }
        };
        for cooperative in [false, true] {
            let mut system = comm_round_trip(false);
            let mut cold = system.slot();
            system.save(&mut cold).unwrap();
            advance(&mut system, cooperative, 1_009);
            let mut saved = system.slot();
            system.save(&mut saved).unwrap();
            advance(&mut system, cooperative, 20_000);
            let expected = hash(&mut system);

            // Replace the live board, then resume the saved one under the
            // opposite execution policy. Compare state within each board.
            system.load(&mut cold).unwrap();
            advance(&mut system, !cooperative, 1);
            assert_ne!(
                system.machine.sys.slot.island.cooperative.active,
                cooperative
            );
            system.load(&mut saved).unwrap();
            advance(&mut system, !cooperative, 20_000);
            assert_eq!(
                system.machine.sys.slot.island.cooperative.active,
                cooperative
            );
            assert_eq!(hash(&mut system), expected);
        }
    }

    /// Both SHs add to one SDRAM word with no shared register between them, so
    /// each sum shows the order of the turns.
    fn sdram_race() -> System<S32x> {
        fn add<const N: usize>(step: u8) -> Box<[u8; N]> {
            let mut rom = sh_loop_rom();
            // MOV.L @(3,PC),R1 / loop: MOV.L @R1,R0 / ADD #step,R0 /
            // MOV.L R0,@R1 / BRA loop / ADD R0,R2
            rom[0x10..0x1c].copy_from_slice(&[
                0xd1, 3, 0x60, 0x12, 0x70, step, 0x21, 0x02, 0xaf, 0xfb, 0x32, 0x0c,
            ]);
            rom[0x20..0x24].copy_from_slice(&0x2600_0100_u32.to_be_bytes());
            rom
        }
        let mut system = System::<S32x>::load_cartridge(
            MdBoard::EARLY_NTSC,
            Image::from_raw(vec![0; 0x200].into()),
            Box::default(),
            MdOptions::default(),
            S32xFirmware {
                overlay: Box::new([0; 256]),
                master: add::<2048>(1),
                slave: add::<1024>(3),
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut main = alloc::vec::Vec::new();
        push_write_word(&mut main, 0xa1_5100, 3);
        main.extend([0x60, 0xfe, 0x4e, 0x71]); // BRA .; NOP
        system
            .machine
            .sys
            .md
            .seed_writer(&[0, 0xff, 0xff, 0xfc, 0, 0xff, 0x10, 0], &main);
        system
    }

    #[test]
    fn a_field_end_is_the_only_cut_of_a_race() {
        const FIELDS: usize = 4;
        let field_end = |system: &System<S32x>| system.predict_field().unwrap().end;
        let sums = |system: &System<S32x>| system.inspect_32x().sh.map(|s| s.regs.r[2]);

        let mut whole = sdram_race();
        let mut hashes = alloc::vec::Vec::new();
        for _ in 0..FIELDS {
            let end = field_end(&whole);
            run(&mut whole, &mut Play, end);
            hashes.push(hash(&mut whole));
        }
        assert!(whole.machine.sys.slot.island.cooperative.active);
        assert!(sums(&whole).iter().all(|&sum| sum != 0));

        // Save at each field end, leave that timeline and come back.
        let mut saved = sdram_race();
        let mut slot = saved.slot();
        for expected in &hashes {
            let end = field_end(&saved);
            run(&mut saved, &mut Play, end);
            saved.save(&mut slot).unwrap();
            run(&mut saved, &mut Play, end + 50_021);
            saved.load(&mut slot).unwrap();
            assert_eq!(hash(&mut saved), *expected);
        }

        // More run ends inside the fields are another schedule.
        let mut cut = sdram_race();
        for _ in 0..FIELDS {
            let end = field_end(&cut);
            while cut.cut().edge < end {
                let next = end.min(cut.cut().edge + 10_007);
                run(&mut cut, &mut Play, next);
            }
        }
        assert_eq!(cut.cut(), whole.cut());
        assert_ne!(sums(&cut), sums(&whole));
    }

    #[test]
    fn only_unwired_grid_firmware_admits_the_cooperative_schedule() {
        use super::super::SerialBoot;
        use CartridgeSchedule::{Cooperative, Serial};

        let firmware = SerialBoot::Firmware(echo_firmware());
        let ordinary = CartridgeSchedule::for_play::<false, true, false>;
        assert_eq!(ordinary(&firmware, false), Cooperative);
        assert_eq!(ordinary(&firmware, true), Serial);
        assert_eq!(ordinary(&SerialBoot::Empty, false), Serial);
        for excluded in [
            CartridgeSchedule::for_play::<true, true, false>,
            CartridgeSchedule::for_play::<false, false, false>,
            CartridgeSchedule::for_play::<false, true, true>,
        ] {
            assert_eq!(excluded(&firmware, false), Serial);
        }
    }

    #[test]
    fn profiled_sh_work_excludes_turns_rolled_back_by_recovery_rewind() {
        use crate::{ProfiledPlay, RunOutcome, Time};
        use core::cell::Cell;

        let mut system = System::<S32x>::load_cartridge(
            MdBoard::EARLY_NTSC,
            Image::from_raw(vec![0; 0x200].into()),
            Box::default(),
            MdOptions::default(),
            S32xFirmware {
                overlay: Box::new([0; 256]),
                master: sh_loop_rom::<2048>(),
                slave: sh_loop_rom::<1024>(),
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut main = alloc::vec::Vec::new();
        // Release both SH-2s (ADEN=1, RES=1), delay across several lines, then
        // trigger a VDP debug-register device stop that forces a recovery rewind.
        push_write_word(&mut main, 0xa1_5100, 3);
        main.extend([0x30, 0x3c, 0x01, 0x2c]); // MOVE.W #300,D0
        main.extend([0x4e, 0x71, 0x51, 0xc8, 0xff, 0xfc]); // NOP; DBRA D0,-4
        push_write_word(&mut main, 0xc0_0018, 0x0100);
        push_write_word(&mut main, 0xc0_001c, 0x0001);
        main.extend([0x60, 0xfe, 0x4e, 0x71]); // BRA .; NOP
        system
            .machine
            .sys
            .md
            .seed_writer(&[0, 0xff, 0xff, 0xfc, 0, 0xff, 0x10, 0], &main);

        let mut recovery = system.slot();
        let mut before = system.slot();
        let start = Time::md(10_260);
        assert_eq!(
            system.run_until(&mut Play, start, &mut recovery),
            RunOutcome::Reached(start)
        );
        system.save(&mut before).unwrap();

        let target = Time::md(20 * 10_260);
        let sh_before = system.machine.sys.slot.island.retirements();
        let rewound_totals = core::array::from_fn(|_| Cell::new(0));
        let cut = match system.run_until(
            &mut ProfiledPlay(SplitWork(&rewound_totals)),
            target,
            &mut recovery,
        ) {
            RunOutcome::DeviceStopped { cut, .. } => cut,
            other => panic!("expected VDP device stop, got {other:?}"),
        };
        assert!(cut.edge > start.edge && cut.edge < target.edge);
        let sh_after_rewind = system.machine.sys.slot.island.retirements();
        let rewound_sh =
            [Stage::ShMaster, Stage::ShSlave].map(|s| rewound_totals[s as usize].get());

        system.load(&mut before).unwrap();
        let clean_before = system.machine.sys.slot.island.retirements();
        let clean_totals = core::array::from_fn(|_| Cell::new(0));
        assert_eq!(
            system.run_until(
                &mut ProfiledPlay(SplitWork(&clean_totals)),
                cut,
                &mut recovery,
            ),
            RunOutcome::Reached(cut)
        );
        let clean_after = system.machine.sys.slot.island.retirements();
        let clean_sh = [Stage::ShMaster, Stage::ShSlave].map(|s| clean_totals[s as usize].get());

        assert!(clean_sh[0] > 0 && clean_sh[1] > 0);
        assert_eq!(
            clean_sh,
            [
                clean_after[0].wrapping_sub(clean_before[0]),
                clean_after[1].wrapping_sub(clean_before[1]),
            ]
        );
        assert_eq!(rewound_sh, clean_sh);
        for (i, ((after, before), reported)) in sh_after_rewind
            .into_iter()
            .zip(sh_before)
            .zip(rewound_sh)
            .enumerate()
        {
            assert!(
                after.wrapping_sub(before) > reported,
                "chip {i} should have rolled back and replayed turns"
            );
        }
    }
}
