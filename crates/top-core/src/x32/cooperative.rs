// SPDX-License-Identifier: MPL-2.0
//! Cartridge 32X Play. The MD waits while the two SHs take turns on one board.
use super::turn::Turns;
use super::{
    S32xMachine, XIsland,
    map::{CartridgeSlot, Comm, Map},
    pwm::Pwm,
    video::Video,
};
use crate::{
    Exec, Execution,
    profile::{Hooks, Stage},
};
use top_bus::{CycleReq, Size};
use top_state::pod_struct;
const MD_PERIOD: u64 = 14 * top_time::M68000_TICKS as u64;

/// Keep instruction stops live when the debugger attaches after power-on.
/// Silent execution compiles out the SH probe sites.
pub(crate) trait Probes {
    const ENABLED: bool;
    fn probe(&mut self, event: &top_bus::ProbeEvent);
}
impl<X: Exec> Probes for Execution<'_, X> {
    const ENABLED: bool = X::OBSERVED;
    fn probe(&mut self, event: &top_bus::ProbeEvent) {
        Execution::probe(self, event);
    }
}
#[cfg(test)]
impl Probes for () {
    const ENABLED: bool = false;
    fn probe(&mut self, _: &top_bus::ProbeEvent) {}
}

pub(crate) trait Host {
    const CARTRIDGE_SLOT: CartridgeSlot = CartridgeSlot::Inserted;
    fn cart(&self, req: &CycleReq, offset: u32, at: u64) -> u32;
    fn pwm_config(&mut self, at: u64, period: u16, source: [i16; 2], next: Option<u64>);
    fn pwm_sample(&mut self, at: u64, period: u16, source: [i16; 2]);
}
#[derive(Clone, Copy, Default)]
pub(super) struct State {
    pub active: bool,
    pub turns: Turns,
    next_md: u64,
    pub(super) devices: Devices,
}

#[derive(Clone, Copy, Default)]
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
impl State {
    pub fn valid(&self, cut: u64) -> bool {
        let d = &self.devices;
        self.turns.valid(cut)
            && self.next_md <= cut.saturating_add(MD_PERIOD)
            && d.head < 8
            && d.used <= 8
            && d.metadata[0] <= 0xff
            && d.metadata[2] <= 0xff
            && (d.metadata[1] | d.metadata[3]) & 1 == 0
            && d.cursor == cut
            && d.next >= cut
            && d.next_raster >= d.next
    }
}

impl Devices {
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
            let v = self.pwm.access(q, at, None).0;
            if q.kind.is_write() && q.addr & 15 < 4 {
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
            self.fifo(q)
        } else if sh && super::map::Encoder::register(q) {
            self.map
                .irq
                .access_with_slot(q, self.map.aden, H::CARTRIDGE_SLOT)
                .0
        } else {
            0
        }
    }
    pub fn dreq(&self, chip: usize) -> [bool; 2] {
        [self.dev.used != 0, self.dev.dreq1[chip]]
    }
}
impl XIsland {
    pub(crate) fn next_md_check(&self) -> u64 {
        self.cooperative.next_md
    }
    pub(crate) fn offer(
        &mut self,
        map: &mut Map,
        host: &mut impl Host,
        at: u64,
        exec: &mut Execution<'_, impl Exec>,
    ) {
        self.cooperative.next_md = at + MD_PERIOD;
        self.catch_up(map, host, at, exec.exec.hooks(), exec);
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
        let _pair = hooks.scope(Stage::XPair);
        let mut board = Board {
            hooks,
            host,
            map,
            pwm: &mut self.pwm,
            video: &mut self.video,
            dev: &mut self.cooperative.devices,
        };
        self.cooperative
            .turns
            .catch_up(at, |chip, state, start, end| {
                board.dev.turn_cursor = start;
                board.clock(start);
                let outcome = self
                    .pair
                    .direct_turn(chip, state, start, end, &mut board, probes);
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
        if (map.aden || q.kind.is_write())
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
impl<const SCI: bool, const GRID: bool, const PEER: bool> S32xMachine<SCI, GRID, PEER> {
    pub(super) fn run_cooperative<X: Exec>(&mut self, exec: &mut Execution<'_, X>, mut from: u64) {
        let hooks = exec.exec.hooks();
        let _driver = hooks.scope(Stage::XDriver);
        while from < exec.target {
            for (edge, source) in self.irq_edges.iter_mut().zip([1, 4, 8]) {
                if *edge == Some(from) {
                    self.map.irq.raise(source);
                    *edge = None;
                }
            }
            let limit = self
                .irq_edges
                .iter()
                .flatten()
                .copied()
                .fold(exec.target, u64::min);
            let mut window = crate::md::AdapterWindow {
                boot_policy: self.config.boot_policy,
                watchdog: false,
                command_sample: (u64::MAX, 0),
                command_written: None,
                fm_written: None,
                comm: self.x.pair.comm,
                cooperative: Some(&mut self.x),
                map: &mut self.map,
                overlay: &self.overlay,
                post: None,
                ready: None,
                video_ready: None,
                map_changed: None,
                timing_changed: false,
                reset: None,
                grant: None,
                effect: None,
            };
            exec.md_window(from, limit, |exec, start| {
                let _md = hooks.scope(Stage::Scheduler);
                from = self
                    .m
                    .board
                    .run_adapter::<_, true>(exec, start, &mut window);
            });
            let timing_changed = window.timing_changed;
            if let Some((released, at)) = window.reset {
                // A lagging SH must see the previous reset level before the
                // MD write, even if discovery ran the MD past that write.
                self.map.released = !released;
                self.m
                    .board
                    .cooperative_tail(&mut self.x, &mut self.map, at, exec);
                self.map.released = released;
            }
            if timing_changed {
                let _video = hooks.scope(Stage::Video);
                let (at, phase) = self.m.board.adapter_raster();
                let next = self
                    .x
                    .video
                    .raster_phase()
                    .rephase(at, phase, self.x.video.lines());
                self.x.video.capture_until(from);
                self.x.video.adopt_phase(next);
                self.x.cooperative.devices.next_raster = self.x.video.calendar_raster_edge(from);
                self.x.cooperative.devices.next = self
                    .x
                    .cooperative
                    .devices
                    .next
                    .min(self.x.cooperative.devices.next_raster);
            }
            self.m
                .board
                .cooperative_tail(&mut self.x, &mut self.map, from, exec);
            if exec.device_stop.is_some() {
                break;
            }
        }
    }
}
