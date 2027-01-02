// SPDX-License-Identifier: MPL-2.0
//! The four SH7604 masters in the X island. The pair owns its RAM, bus records and device time.
//! It posts COMM selects to the shared resolver and receives grants at the pair bus edge.
use super::map::{CartridgeSlot, Comm};
#[cfg(feature = "serial-measurement")]
use crate::measurement::{Bound, Mark};

use alloc::boxed::Box;
use core::num::NonZeroU8;

use top_bus::{
    Access, AsyncIn, Bus, Class, Cycle, CycleKind, CycleReq, CycleStatus, Event, Finish, Limit,
    Master, ProbeEvent, Received, RecordPhase, SampleAt, Size, StampedCycle, Stop, Timing,
    Transaction,
};
use top_sh7604::{
    Config, Inputs, ProcessorRequest, ProcessorTime, Scalars, Sh7604, StretchEngine,
    isa::{IsaHypotheses, Registers},
};
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_struct};
use top_time::{DomainId, SH2_TICKS};

use crate::{Exec, Execution, MasterSlot, Resource, Storage, exec::Pass};

// Test instrumentation uses the same Play instantiation and branch decisions.
macro_rules! pair_hit {
    ($exec:expr, $path:ident) => {
        #[cfg(test)]
        $exec.path_hit(crate::exec::SchedulerPath::$path);
        #[cfg(not(test))]
        let _ = &$exec;
    };
}

#[allow(dead_code)] // B0 carries kernels; B1 supplies their cell driver.
#[path = "play.rs"]
mod play;
pub(super) use play::PLAY_LEAD;
mod direct;
pub(super) use direct::PEER;
mod peer;
mod provenance;
pub(super) use provenance::transfers;

const TICK: u64 = SH2_TICKS as u64;
// crates/top-sh7604/src/lib.rs, “Board bus and BSC”: TB #32 minimum (single-source, U-0043).
const SCI_ACCESS_CLOCKS: u64 = 11;
const NEVER: u64 = u64::MAX;
const CHIP: usize = 2;
const SLOTS: usize = 4;
pub(super) const SDRAM_BASE: u32 = 0x0600_0000;
const SDRAM_LEN: u32 = 256 * 1024;
pub(super) const CHIP_PATHS: [[u8; 4]; CHIP] = [*b"XSH0", *b"XSH1"];

const CONFIG: Config = Config {
    master: MasterSlot::MasterSh2 as u8,
    divide_floor: false,
    divide_partial: [0; 2],
    stopped_mac_reads: true,
    io_bus_wait: true,
    frt_access_clocks: [11; 4],
    standby_wake_clocks: [0; 8],
    load_source_stalls: false,
    early_mac: false,
    rte_id_stall: false,
    isa: IsaHypotheses {
        reverse_mac_bus: false,
        macw_overflow_flag: false,
        untaken_slot: false,
    },
    purge_resets_lru: false,
    purge_read: None,
    array_mirrors: false,
    prefetch: false,
    rte_overrun: false,
    no_branch_overrun: false,
    split_slot: false,
    squash_redirect_fetch: false,
    external_vectors: false,
    odd_vectors: [64, 65, 66, 67, 68, 69, 70, 71],
    manual_reset: false,
    warm_restart_vectors: false,
    watchdog_pin: true,
    external_break: false,
    serial_link: true,
    resample_vector: false,
    irl_samples: NonZeroU8::MIN,
};

// The 32X bus counts one Mega Drive tick per seventh of an SH-2 clock.
// Only the bus record has a board stamp. The CPU keeps its local retry.
#[inline]
fn board_request(req: ProcessorRequest) -> CycleReq {
    req.map_time(|at| top_time::Time::md(at.edge))
}

#[inline]
fn processor_request(req: CycleReq) -> ProcessorRequest {
    debug_assert_eq!(req.request.domain, DomainId::Md);
    req.map_time(|at| ProcessorTime { edge: at.edge })
}

const QUIET: Inputs = Inputs {
    reset: AsyncIn {
        level: 0,
        edge_id: 0,
        since: 0,
        released: None,
    },
    nmi: Inputs::NMI_HIGH,
    irl: Received {
        level: 15,
        since: 0,
        edge_id: 0,
    },
    external_break: Inputs::BREAK_LOW,
};

const fn master(slot: usize) -> u8 {
    // All four slots are part of the composed master ID mask.
    MasterSlot::MasterSh2 as u8 + slot.to_le_bytes()[0]
}

const fn config(chip: usize) -> Config {
    Config {
        master: master(chip),
        ..CONFIG
    }
}

#[derive(Clone, Copy)]
pub(super) struct Lines {
    reset: AsyncIn,
    irl: Received,
    nmi: Received,
}

pod_struct!(Lines { 1 => reset: AsyncIn, 3 => irl: Received, 4 => nmi: Received });

impl From<Inputs> for Lines {
    fn from(pins: Inputs) -> Self {
        debug_assert_eq!(pins.external_break, Inputs::BREAK_LOW);
        Self {
            reset: pins.reset,
            irl: pins.irl,
            nmi: pins.nmi,
        }
    }
}

impl Lines {
    const QUIET: Self = Self {
        reset: QUIET.reset,
        nmi: QUIET.nmi,
        irl: QUIET.irl,
    };

    const fn inputs(self) -> Inputs {
        Inputs {
            reset: self.reset,
            nmi: self.nmi,
            irl: self.irl,
            ..QUIET
        }
    }
}

#[derive(Clone, Copy)]
struct InputChange {
    at: u64,
    lines: Lines,
}
impl Default for InputChange {
    fn default() -> Self {
        Self {
            at: 0,
            lines: Lines::QUIET,
        }
    }
}
pod_struct!(InputChange {1 => at:u64,2=>lines:Lines});
#[derive(Clone, Copy)]
pub(super) struct PairState {
    cpu: [Scalars; CHIP],
    records: [Transaction; SLOTS],
    lines: [Lines; CHIP],
    inputs: [Option<InputChange>; CHIP],
    dormant: [bool; CHIP],
    wake: [Option<u64>; CHIP],
    edge: u64,
    released: bool,
    fixture: bool,
    pub(super) sci_link: bool,
    pub(super) comm: Comm,
    boot_len: [u32; CHIP],
}

pod_struct!(PairState {
    1 => cpu: [Scalars; CHIP],
    2 => records: [Transaction; SLOTS],
    3 => lines: [Lines; CHIP],
    4 => dormant: [bool; CHIP],
    5 => edge: u64,
    6 => released: bool,
    7 => fixture: bool,
    8 => sci_link: bool,
    9 => wake: [Option<u64>; CHIP],
    10 => comm: Comm, 11 => boot_len: [u32; CHIP], 12 => inputs: [Option<InputChange>;CHIP],
});

#[derive(Clone, Copy)]
pub(super) struct BoardState {
    records: [Transaction; SLOTS],
    lines: [Lines; CHIP],
    inputs: [Option<InputChange>; CHIP],
    dormant: [bool; CHIP],
    wake: [Option<u64>; CHIP],
    edge: u64,
    released: bool,
    fixture: bool,
    pub(super) sci_link: bool,
    pub(super) comm: Comm,
    boot_len: [u32; CHIP],
}

pod_struct!(BoardState {
    2 => records: [Transaction; SLOTS],
    3 => lines: [Lines; CHIP],
    4 => dormant: [bool; CHIP],
    5 => edge: u64,
    6 => released: bool,
    7 => fixture: bool,
    8 => sci_link: bool,
    9 => wake: [Option<u64>; CHIP],
    10 => comm: Comm, 11 => boot_len: [u32; CHIP], 12 => inputs: [Option<InputChange>;CHIP],
});

impl PairState {
    fn validate_cpu(&self, chip: usize) -> Result<(), StateError> {
        let cpu = &self.cpu[chip];
        // Both 32X NMI pins stay high from power-on. Only reset and IRL
        // can change on this board, including in a queued input update.
        if cpu.nmi_seen() != 0
            || self.lines[chip].nmi != Inputs::NMI_HIGH
            || self.inputs[chip].is_some_and(|change| change.lines.nmi != Inputs::NMI_HIGH)
        {
            return Err(StateError::InvalidScalar);
        }
        Sh7604::validate(cpu, &config(chip))
    }

    /// Direct 32X CD turns sample the board pins inline. No serial
    /// request, receiver update or sleep dependency can survive a cut.
    pub(super) fn idle_serial_links(&self) -> bool {
        self.records == [Transaction::default(); SLOTS]
            && self.inputs.iter().all(Option::is_none)
            && self.wake == [None; CHIP]
            && self.dormant == [false; CHIP]
    }

    pub(super) fn visit_file<V: top_state::file::Visitor>(
        &mut self,
        v: &mut V,
    ) -> Result<(), top_state::file::Error> {
        for (cpu, path) in self.cpu.iter_mut().zip(CHIP_PATHS) {
            // The SH core persists stable stage enums, not generated-table
            // indices. Sh7604::validate pins instruction/transfer/DMAC revisions.
            v.instance(
                path,
                &top_state::file::Schema {
                    tag: Sh7604::CHUNK,
                    version: Sh7604::VERSION,
                    previous: None,
                },
                cpu,
            )?;
        }
        let mut board = BoardState {
            records: self.records,
            lines: self.lines,
            inputs: self.inputs,
            dormant: self.dormant,
            wake: self.wake,
            edge: self.edge,
            released: self.released,
            fixture: self.fixture,
            sci_link: self.sci_link,
            comm: self.comm,
            boot_len: self.boot_len,
        };
        v.instance(
            *b"XBUS",
            &top_state::file::Schema {
                tag: *b"XBUS",
                version: 2,
                previous: None,
            },
            &mut board,
        )?;
        self.records = board.records;
        self.lines = board.lines;
        self.inputs = board.inputs;
        self.dormant = board.dormant;
        self.wake = board.wake;
        self.edge = board.edge;
        self.released = board.released;
        self.fixture = board.fixture;
        self.sci_link = board.sci_link;
        self.comm = board.comm;
        self.boot_len = board.boot_len;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Retry {
    master: u8,
    seq: u32,
    at: u64,
}

impl Retry {
    fn new<T>(req: &StampedCycle<T>, at: u64) -> Self {
        Self {
            master: req.master,
            seq: req.seq,
            at,
        }
    }

    fn slot(self) -> usize {
        usize::from(self.master) - super::M_MASTERS
    }
}

/// Earliest raw line edge consistent with the pair's committed private work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum LineError {
    Past { earliest: u64 },
}

#[derive(Clone, Copy)]
enum Receipt {
    Private(CycleReq, Cycle),
    Grant(Retry, Timing),
    Effect(Retry, Cycle),
}

/// Due owner-local responses only; a missing certificate preserves the seam.
pub(super) trait LocalTargets<X: Exec> {
    const ENABLED: bool;
    fn milestone(&self, _at: u64) -> u64 {
        NEVER
    }
    fn service(&mut self, _at: u64, _exec: &mut Execution<'_, X>) -> Option<(CycleReq, u64)> {
        None
    }
    fn limit(
        &mut self,
        offered: u64,
        watchdog: [u64; CHIP],
        _exec: &Execution<'_, X>,
        _from: u64,
    ) -> u64 {
        let _ = watchdog;
        offered
    }
    fn refresh(&mut self, _watchdog: [u64; CHIP]) {}
    fn grant(
        &mut self,
        req: CycleReq,
        target: Storage,
        at: u64,
        exec: &Execution<'_, X>,
    ) -> Option<Timing>;
    fn can_effect(&self, req: &CycleReq, target: Storage, at: u64, exec: &Execution<'_, X>)
    -> bool;
    fn effect(
        &mut self,
        req: CycleReq,
        target: Storage,
        at: u64,
        comm: &mut Comm,
        exec: &mut Execution<'_, X>,
    ) -> (u32, CycleStatus);
}
impl<X: Exec> LocalTargets<X> for () {
    const ENABLED: bool = false;
    fn grant(&mut self, _: CycleReq, _: Storage, _: u64, _: &Execution<'_, X>) -> Option<Timing> {
        None
    }
    fn can_effect(&self, _: &CycleReq, _: Storage, _: u64, _: &Execution<'_, X>) -> bool {
        false
    }
    fn effect(
        &mut self,
        _: CycleReq,
        _: Storage,
        _: u64,
        _: &mut Comm,
        _: &mut Execution<'_, X>,
    ) -> (u32, CycleStatus) {
        unreachable!()
    }
}

/// Host code for the Master and the Slave. An SH-2 without an engine interprets.
pub type Sh2Engines = [Option<Box<dyn StretchEngine>>; CHIP];

#[allow(clippy::struct_excessive_bools)] // Independent wiring, media, timing profile and reset state.
pub(super) struct Sh2Pair {
    pub(super) cartridge_slot: CartridgeSlot,
    pub(super) cooperative: bool,
    pub(super) fast_cartridge_rom: bool,
    pub(super) peer_cap: u64,
    pub(super) turns: super::peer::Turns,
    pub(super) debug_lead: super::debugger::PeerLead,
    cpu: [Sh7604; CHIP],
    records: [Transaction; SLOTS],
    sdram: MemBlock,
    // Expand the board wiring once on delivery or restore. CPU runs and
    // retries borrow the same pins until the next input change.
    lines: [Inputs; CHIP],
    inputs: [Option<InputChange>; CHIP],
    dormant: [bool; CHIP],
    wake: [Option<u64>; CHIP],
    edge: u64,
    released: bool,
    // The test profile aliases reset vectors to separate SDRAM locations
    // and may wire the SCI pins. Retail adapter release and BIOS are 4e.
    fixture: bool,
    sci_link: bool,
    pub(super) comm: Comm,
    boot: [Box<[u8]>; CHIP],
    boot_len: [u32; CHIP],
    // Exchange slots exist only inside an edge group. A canonical cut
    // keeps the granted pair record and the matching target record.
    outward: Option<CycleReq>,
    returned: Option<(CycleReq, u32, CycleStatus)>,
    // Observer/policy epoch is derived, never part of PairState.
    calendar_policy: Option<(core::any::TypeId, bool, usize)>,
    calendar_epoch: u64,
}

#[cfg(feature = "x32-bench")]
fn count_sdram_effect<X: Exec, T>(
    exec: &Execution<'_, X>,
    req: &StampedCycle<T>,
    fill: Option<u8>,
    abandoned: bool,
) {
    use crate::structural::Record;
    if !abandoned {
        use crate::structural::{BoundaryEvent, ORIGINS};
        exec.structural(Record::Boundary(
            BoundaryEvent::PrivateWords,
            ORIGINS[usize::from(req.master)],
            "sdram",
            u64::from(req.size as u8).div_ceil(2),
        ));
    }
    // Reset may already have discarded the SH's memory phase at this point.
    let key = if abandoned {
        "peer.sdram.abandoned"
    } else if fill.is_some() {
        "peer.sdram.fill_beats"
    } else {
        "peer.sdram.direct"
    };
    exec.structural(Record::Count(key, 1));
    if !abandoned && fill == Some(3) {
        exec.structural(Record::Count("peer.sdram.fills", 1));
    }
}

#[cfg(feature = "x32-bench")]
fn count_private_completion<X: Exec>(exec: &Execution<'_, X>, target: Storage) {
    if X::STRUCTURAL
        && matches!(
            target,
            Storage::X32Sdram
                | Storage::X32Sh2Io
                | Storage::X32BootRom
                | Storage::X32OpenBus
                | Storage::X32DrawPage
                | Storage::X32Cram
                | Storage::X32VdpRegisters
        )
    {
        exec.structural(crate::structural::Record::Count(
            "pair.private.completed",
            1,
        ));
    }
}

fn cart_cycle(records: &[Transaction; SLOTS]) -> Option<Transaction> {
    records
        .iter()
        .copied()
        .find(|r| r.phase() == RecordPhase::Granted && r.target() == Storage::X32Cartridge as u16)
}

impl PairState {
    pub(super) fn cart_cycle(&self) -> Option<Transaction> {
        cart_cycle(&self.records)
    }

    pub(super) const fn edge(&self) -> u64 {
        self.edge
    }

    pub(super) fn boot_len(&self) -> [u32; CHIP] {
        self.boot_len
    }
    pub(super) fn matches_comm(&self, external: &Transaction) -> bool {
        if !external.is_valid() {
            return false;
        }
        let local = self.records.iter().find(|r| {
            r.phase() == RecordPhase::Granted
                && outward_register(r.req()).is_some_and(|s| s as u16 == r.target())
        });
        if external.phase() == RecordPhase::Idle {
            return local.is_none();
        }
        external.phase() == RecordPhase::Granted
            && local.is_some_and(|r| r.target() == external.target())
            // The target always delivers to the pair. Only the initiating
            // pair record owns the decision to discard a CPU result.
            && !external.is_abandoned()
            && external.charged() == 1
            && local.is_some_and(|r| r.req() == external.req() && r.timing() == external.timing())
    }
}

pub(super) fn private_prefix_decode_classes_supported() -> bool {
    (0..CHIP).all(|chip| Sh7604::private_prefix_decode_classes_supported(&config(chip)))
}

impl Sh2Pair {
    pub(super) fn new(sci_link: bool, cartridge_slot: CartridgeSlot) -> Self {
        Self::with_vectors(sci_link, cartridge_slot, false)
    }

    pub(super) fn with_vectors(
        sci_link: bool,
        cartridge_slot: CartridgeSlot,
        warm_restart_vectors: bool,
    ) -> Self {
        Self {
            cartridge_slot,
            cooperative: false,
            fast_cartridge_rom: false,
            peer_cap: NEVER,
            turns: super::peer::Turns::default(),
            debug_lead: super::debugger::PeerLead::default(),
            cpu: core::array::from_fn(|i| {
                Sh7604::new(
                    Config {
                        warm_restart_vectors,
                        ..config(i)
                    },
                    CHIP_PATHS[i],
                    Registers {
                        r: [0; 16],
                        pc: 0,
                        sr: 0,
                        pr: 0,
                        gbr: 0,
                        vbr: 0,
                        mach: 0,
                        macl: 0,
                    },
                )
            }),
            records: [Transaction::default(); SLOTS],
            sdram: MemBlock::new(
                MemId {
                    path: *b"X32 ",
                    key: 1,
                },
                MemClass::Volatile,
                SDRAM_LEN as usize,
            ),
            lines: [QUIET; CHIP],
            inputs: [None; CHIP],
            dormant: [false; CHIP],
            wake: [None; CHIP],
            edge: 0,
            released: false,
            fixture: false,
            sci_link,
            comm: Comm::EMPTY,
            boot: Default::default(),
            boot_len: [0; CHIP],
            outward: None,
            returned: None,
            calendar_policy: None,
            calendar_epoch: 0,
        }
    }

    pub(super) fn boot_media(&self) -> [top_state::file::Medium; CHIP] {
        use sha2::{Digest, Sha256};
        self.boot.each_ref().map(|bytes| top_state::file::Medium {
            hash: Sha256::digest(bytes).into(),
            len: bytes.len() as u64,
        })
    }

    pub(super) fn boot_len(&self) -> [u32; CHIP] {
        self.boot_len
    }

    pub(super) fn cold_boot(&mut self, boot: [Box<[u8]>; 2]) {
        self.install_media(boot);
        for lines in &mut self.lines {
            lines.reset.level = 1;
            lines.reset.edge_id = 1;
        }
    }

    pub(super) fn install(
        &mut self,
        boot: [Box<[u8]>; 2],
        vectors: [&[u8]; 2],
        payload: [&[u8]; 2],
    ) {
        self.install_media(boot);
        for i in 0..2 {
            assert!(self.sdram.write(i * 0x400, vectors[i]));
            assert!(self.sdram.write((i + 1) * 0x1000, payload[i]));
        }
    }

    fn install_media(&mut self, boot: [Box<[u8]>; 2]) {
        self.boot_len = boot
            .each_ref()
            .map(|bytes| u32::try_from(bytes.len()).unwrap());
        self.boot = boot;
        self.released = true;
    }

    fn input_frontier(&self) -> u64 {
        self.inputs
            .iter()
            .flatten()
            .map(|change| change.at)
            .min()
            .unwrap_or(NEVER)
    }

    fn next_lines(&self, chip: usize) -> Lines {
        self.inputs[chip].map_or_else(|| self.lines[chip].into(), |change| change.lines)
    }

    fn schedule_lines(&mut self, chip: usize, at: u64, lines: Lines) {
        assert!(at >= self.edge && self.inputs[chip].is_none_or(|pending| pending.at == at));
        self.inputs[chip] = Some(InputChange { at, lines });
    }

    fn admit_line(&self, edge: u64) -> Result<(), LineError> {
        let earliest = if self.cooperative {
            self.turns.clocks[0]
                .max(self.turns.clocks[1])
                .max(self.edge)
        } else {
            self.edge
        };
        if edge < earliest {
            Err(LineError::Past { earliest })
        } else {
            Ok(())
        }
    }

    pub(super) fn drive_irq(&mut self, levels: [u8; CHIP], at: u64) -> Result<(), LineError> {
        if self.cooperative {
            self.admit_line(at)?;
        }
        self.drive_irq_at(levels, (at / TICK + 1).saturating_mul(TICK))
    }

    pub(super) fn deliver_irq(&mut self, levels: [u8; CHIP], at: u64) {
        let edge = at.div_ceil(TICK).saturating_mul(TICK);
        // An issuer's register write can change its own input immediately.
        // The peer keeps its old input until its B/3 receiver adopts the write.
        for (chip, &level) in levels.iter().enumerate() {
            let pins = self.next_lines(chip);
            if self.cooperative && pins.irl.level != 15 - level {
                assert!(
                    edge >= self.turns.clocks[chip],
                    "IRQ delivery passed its receiver"
                );
            }
        }
        self.set_irq_levels(levels, edge);
        if edge == at {
            for chip in 0..CHIP {
                if let Some(change) = self.inputs[chip].filter(|c| c.at == at) {
                    self.cpu[chip].observe_pins_at(&change.lines.inputs(), at);
                }
            }
        }
    }

    pub(super) fn drive_irq_at(&mut self, levels: [u8; CHIP], edge: u64) -> Result<(), LineError> {
        self.admit_line(edge)?;
        self.set_irq_levels(levels, edge);
        Ok(())
    }

    fn set_irq_levels(&mut self, levels: [u8; CHIP], edge: u64) {
        for (chip, level) in levels.into_iter().enumerate() {
            let mut lines = self.next_lines(chip);
            if lines.irl.level != 15 - level {
                lines.irl = Received {
                    level: 15 - level,
                    since: edge,
                    edge_id: lines.irl.edge_id.wrapping_add(1),
                };
                self.schedule_lines(chip, edge, lines);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn irq_levels(&self) -> [u8; 2] {
        self.lines.map(|line| 15 - line.irl.level)
    }

    pub(super) fn sample_dreq(&mut self, channel: usize, level: bool, at: u64) {
        self.sample_dreq_to(3, channel, level, at);
    }

    pub(super) fn sample_dreq_to(&mut self, targets: u8, channel: usize, level: bool, at: u64) {
        for (chip, cpu) in self.cpu.iter_mut().enumerate() {
            if targets & (1 << chip) != 0 {
                cpu.sample_dreq(channel, level, at);
            }
        }
    }

    pub(super) fn master_watchdog(&self) -> bool {
        self.cpu[0].watchdog_pin()
    }

    pub(super) fn drive_reset(&mut self, released: bool, at: u64) -> Result<(), LineError> {
        let edge = at.div_euclid(TICK).saturating_add(1).saturating_mul(TICK);
        self.admit_line(if self.cooperative { at } else { edge })?;
        for chip in 0..CHIP {
            let mut lines = self.next_lines(chip);
            if released {
                lines.reset.level = 0;
                lines.reset.released = Some(edge);
            } else {
                lines.reset = AsyncIn {
                    level: 1,
                    edge_id: lines.reset.edge_id + 1,
                    since: edge,
                    released: None,
                };
            }
            self.schedule_lines(chip, edge, lines);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn play_clock(&self, chip: usize) -> u64 {
        self.cpu[chip].now()
    }

    #[cfg(test)]
    pub(super) fn reset_edges(&self) -> [u64; CHIP] {
        self.lines.map(|line| line.reset.edge_id)
    }

    pub(super) fn deliver_reset(&mut self, released: bool, at: u64) -> Result<(), LineError> {
        self.admit_line(at)?;
        for chip in 0..CHIP {
            let mut lines = self.next_lines(chip);
            if released {
                lines.reset.level = 0;
                lines.reset.released = Some(at);
            } else {
                lines.reset = AsyncIn {
                    level: 1,
                    edge_id: lines.reset.edge_id.wrapping_add(1),
                    since: at,
                    released: None,
                };
            }
            // Observe each transition before merging the final pins. A short
            // assert/release pulse must retain its asynchronous reset latch.
            self.cpu[chip].observe_pins_at(&lines.inputs(), at);
            self.schedule_lines(chip, at, lines);
        }
        Ok(())
    }

    fn ready_retry_counted<X: Exec>(&self, exec: &Execution<'_, X>) -> Option<Retry> {
        let value = self.ready_retry();
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "pair.ready_retry",
                value.map_or([u64::MAX, 0, 0, 0], |r| {
                    [r.at, u64::from(r.master), u64::from(r.seq), 1]
                }),
            ));
        }
        let _ = exec;
        value
    }
    fn first_select_counted<X: Exec>(&self, exec: &Execution<'_, X>) -> u64 {
        let value = self.first_select();
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "pair.first_select",
                [value, 0, 0, 0],
            ));
        }
        let _ = exec;
        value
    }
    fn input_frontier_counted<X: Exec>(&self, exec: &Execution<'_, X>) -> u64 {
        let value = self.input_frontier();
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "pair.input_frontier",
                [value, 0, 0, 0],
            ));
        }
        let _ = exec;
        value
    }

    pub(super) fn enter_calendar<X: Exec>(&mut self, exec: &Execution<'_, X>) -> bool {
        let policy = exec
            .exec
            .calendar_policy_id()
            .map(|id| (id, exec.exact(), core::ptr::from_ref(exec.table) as usize));
        if policy.is_some() && self.calendar_policy == policy {
            return false;
        }
        self.calendar_policy = policy;
        self.calendar_epoch = self.calendar_epoch.wrapping_add(1);
        for cpu in &mut self.cpu {
            cpu.set_fast_paths(!exec.exact());
            cpu.invalidate_calendar();
        }
        true
    }

    pub(super) fn md_reset_deadline<X: Exec>(&self, exec: &Execution<'_, X>) -> u64 {
        self.watchdog_deadlines_counted(exec)[0]
    }

    /// S(X, outward): local private phases retain their ordinary frontier.
    /// All four slots and every independently scheduled invalidator participate.
    pub(super) fn certified_frontiers<X: Exec>(
        &self,
        exec: &Execution<'_, X>,
        from: u64,
    ) -> (u64, u64) {
        if !self.released {
            return (NEVER, NEVER);
        }
        if X::OBSERVED || X::STEPPED || exec.exact() {
            let local = self.frontier_counted(exec);
            return (local, local);
        }
        let mut cpus = self.cpu_frontiers_counted(exec);
        let local = cpus;
        for (i, floor) in cpus.iter_mut().enumerate() {
            if self.records[i].phase() == RecordPhase::Idle
                && !self.dormant[i]
                && let Some(prefix) = self.cpu[i].private_outward_prefix(&self.lines[i])
            {
                *floor = prefix.until;
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    exec.structural(crate::structural::Record::InstanceQuery(
                        "certificate.sh.private",
                        u8::try_from(i).unwrap(),
                        [
                            prefix.at,
                            prefix.until,
                            u64::from(prefix.pc),
                            u64::from(prefix.retiring) | (u64::from(prefix.idle) << 1),
                        ],
                    ));
                }
            }
        }
        let boundary = self
            .dma_frontiers_counted(self.edge, exec)
            .into_iter()
            .chain(self.sci_deadlines_counted(exec))
            .chain(self.watchdog_deadlines_counted(exec))
            .fold(
                self.ready_retry_counted(exec)
                    .map_or_else(|| self.first_select_counted(exec), |r| r.at),
                u64::min,
            )
            .min(self.input_frontier());
        let local = local.into_iter().fold(boundary, u64::min);
        // An open granted phase depends on the external resolver. It has no
        // independently established expiry and cannot certify a private span.
        let open = self
            .records
            .iter()
            .any(|r| r.phase() == RecordPhase::Granted && r.pending_effect().is_none());
        let outward = if open {
            from
        } else {
            cpus.into_iter().fold(boundary, u64::min).max(from)
        };
        #[cfg(test)]
        assert_eq!(local, self.frontier());
        (local, outward)
    }

    #[cfg(test)]
    pub(super) fn outward_floor<X: Exec>(&self, exec: &Execution<'_, X>, from: u64) -> u64 {
        self.certified_frontiers(exec, from).1
    }

    #[cfg(test)]
    pub(super) fn frontier(&self) -> u64 {
        if !self.released {
            return NEVER;
        }
        self.cpu_frontiers()
            .into_iter()
            .chain(self.dma_frontiers(self.edge))
            .chain(self.sci_deadlines())
            .chain(self.watchdog_deadlines())
            .fold(
                self.ready_retry()
                    .map_or_else(|| self.first_select(), |r| r.at),
                u64::min,
            )
            .min(self.input_frontier())
    }

    pub(super) fn frontier_counted<X: Exec>(&self, exec: &Execution<'_, X>) -> u64 {
        if !self.released {
            return NEVER;
        }
        let value = self
            .cpu_frontiers_counted(exec)
            .into_iter()
            .chain(self.dma_frontiers_counted(self.edge, exec))
            .chain(self.sci_deadlines_counted(exec))
            .chain(self.watchdog_deadlines_counted(exec))
            .fold(
                self.ready_retry_counted(exec)
                    .map_or_else(|| self.first_select_counted(exec), |r| r.at),
                u64::min,
            )
            .min(self.input_frontier_counted(exec));
        #[cfg(test)]
        assert_eq!(value, self.frontier());
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "pair.frontier",
                [value, 0, 0, 0],
            ));
        }
        value
    }

    #[cfg(feature = "serial-measurement")]
    pub(super) fn outward_bound(&self, certified: bool) -> Bound {
        let mut bound = Bound::UNBOUNDED;
        if self.released {
            let mut cpus = self.cpu_frontiers();
            if certified {
                for (i, floor) in cpus.iter_mut().enumerate() {
                    if self.records[i].phase() == RecordPhase::Idle
                        && !self.dormant[i]
                        && let Some(prefix) = self.cpu[i].private_outward_prefix(&self.lines[i])
                    {
                        *floor = prefix.until;
                    }
                }
            }
            for (slot, edge) in cpus
                .into_iter()
                .chain(self.dma_frontiers(self.edge))
                .enumerate()
            {
                bound.include(edge, 1 << master(slot));
            }
            for edge in self
                .sci_deadlines()
                .into_iter()
                .chain(self.watchdog_deadlines())
                .chain([self.input_frontier()])
            {
                bound.include(edge, Bound::DEVICE);
            }
            if let Some(retry) = self.ready_retry() {
                bound.include(retry.at, Bound::PAIR | (1 << retry.master));
            } else if self.first_select() != NEVER {
                for record in &self.records {
                    if record.phase() == RecordPhase::Posted {
                        bound.include(
                            record.req().request.edge,
                            Bound::PAIR | (1 << record.req().master),
                        );
                    }
                }
            }
        }
        bound
    }

    pub(super) fn chip_regs(&self, chip: usize) -> Registers {
        self.cpu[chip].state().regs
    }
    pub(super) fn owner_entry_covered(&self, from: u64) -> bool {
        self.edge >= from
    }

    /// Includes all four producers and retained selects, even while their CPU
    /// is blocked. Equality is a possible select, not an empty-cart promise.
    pub(super) fn cart_floor<X: Exec>(&self, exec: &Execution<'_, X>, from: u64) -> u64 {
        if !self.released {
            return NEVER;
        }
        let local = self
            .cpu_frontiers_counted(exec)
            .into_iter()
            .chain(self.dma_frontiers_counted(from, exec))
            .chain(self.sci_deadlines_counted(exec))
            .chain(self.watchdog_deadlines_counted(exec))
            .fold(
                self.input_frontier_counted(exec).min(
                    self.ready_retry_counted(exec)
                        .map_or_else(|| self.first_select_counted(exec), |r| r.at),
                ),
                u64::min,
            );
        let floor = self
            .records
            .iter()
            .filter(|r| {
                r.phase() != RecordPhase::Idle
                    && cart_offset(r.req().addr, self.cartridge_slot).is_some()
            })
            .fold(local, |f, r| {
                f.min(match r.phase() {
                    RecordPhase::Posted => r.req().request.edge,
                    RecordPhase::Granted if r.timing().end.is_none() => r.timing().grant,
                    _ => r.pending_effect().unwrap_or(NEVER),
                })
            });
        #[cfg(any(debug_assertions, feature = "calendar-verify"))]
        {
            // Independent enumeration of the chip state, bypassing both the
            // counted fold and its calendar-backed frontier helpers.
            let mut reference = self
                .inputs
                .iter()
                .flatten()
                .map(|c| c.at)
                .min()
                .unwrap_or(NEVER);
            let ready = self.records.iter().find_map(Transaction::pending_effect);
            let posted = if self
                .records
                .iter()
                .any(|r| r.phase() == RecordPhase::Granted)
            {
                NEVER
            } else {
                self.records
                    .iter()
                    .filter(|r| r.phase() == RecordPhase::Posted)
                    .map(|r| r.req().request.edge)
                    .min()
                    .unwrap_or(NEVER)
            };
            reference = reference.min(ready.unwrap_or(posted));
            for i in 0..CHIP {
                let cpu = &self.cpu[i];
                if self.records[i].phase() == RecordPhase::Idle {
                    reference = reference.min(if self.dormant[i] {
                        cpu.dormant_deadline()
                            .min(self.wake[i].unwrap_or(NEVER))
                            .max(cpu.now())
                    } else {
                        cpu.now()
                    });
                }
                if self.records[i + CHIP].phase() == RecordPhase::Idle {
                    reference = reference.min(cpu.next_dma_start(from).unwrap_or(NEVER));
                }
                if self.sci_link {
                    reference = reference.min(cpu.next_sci_edge().unwrap_or(NEVER));
                }
                reference = reference.min(cpu.next_watchdog_event().unwrap_or(NEVER));
            }
            for record in &self.records {
                if record.phase() != RecordPhase::Idle
                    && cart_offset(record.req().addr, self.cartridge_slot).is_some()
                {
                    let at = if record.phase() == RecordPhase::Posted {
                        record.req().request.edge
                    } else if record.phase() == RecordPhase::Granted
                        && record.timing().end.is_none()
                    {
                        record.timing().grant
                    } else {
                        record.pending_effect().unwrap_or(NEVER)
                    };
                    reference = reference.min(at);
                }
            }
            assert_eq!(floor, reference, "aggregate X cart floor before use");
        }
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "certificate.x.cart_floor",
                [from, floor, self.edge, 0],
            ));
        }
        floor
    }

    pub(super) fn holds_adapter_grant(&self, req: &CycleReq) -> bool {
        self.records[usize::from(req.master) - super::M_MASTERS].granted(req.master, req.seq)
    }

    pub(super) fn take_post(&mut self) -> Option<CycleReq> {
        self.outward.take()
    }

    #[cfg(feature = "serial-measurement")]
    pub(super) fn post_master(&self) -> Option<u8> {
        self.outward.map(|req| req.master)
    }

    pub(super) fn accept_grant<X: Exec>(
        &mut self,
        req: CycleReq,
        timing: Timing,
        exec: &mut Execution<'_, X>,
    ) {
        let slot = usize::from(req.master) - super::M_MASTERS;
        let record = &mut self.records[slot];
        assert_eq!(*record.req(), req);
        assert!(record.grant(
            storage(&req, slot, self.fixture, self.boot_len, self.cartridge_slot) as u16,
            timing,
            1
        ));
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Count("pair.grants", 1));
            exec.structural(crate::structural::Record::Count("x.peer_grants", 1));
            exec.structural(crate::structural::Record::Grant(record.target()));
        }
        super::driver::reserve(
            exec,
            1 << crate::ArbiterId::Pair as u8,
            req,
            timing.grant,
            timing.end,
        );
        self.run_slot(
            slot,
            Some(Receipt::Grant(Retry::new(&req, timing.grant), timing)),
            timing.grant,
            timing.grant + 1,
            exec,
        );
    }

    pub(super) fn accept_effect(&mut self, req: CycleReq, data: u32, status: CycleStatus) {
        let slot = usize::from(req.master) - super::M_MASTERS;
        assert_eq!(*self.records[slot].req(), req);
        assert!(self.returned.replace((req, data, status)).is_none());
    }

    pub(super) fn cart_cycle(&self) -> Option<Transaction> {
        cart_cycle(&self.records)
    }

    pub(super) fn ready_cart<X: Exec>(
        &mut self,
        req: CycleReq,
        at: u64,
        end: u64,
        exec: &mut Execution<'_, X>,
    ) {
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Count("x.peer_ready_receipts", 1));
        }
        let slot = usize::from(req.master) - super::M_MASTERS;
        let record = &mut self.records[slot];
        assert_eq!(*record.req(), req);
        assert!(record.resolve_open(end, end, SampleAt::None));
        let mut port = Port {
            cooperative: self.cooperative,
            debug_lead: &mut self.debug_lead,
            #[cfg(feature = "x32-bench")]
            calls: 0,
            #[cfg(feature = "serial-measurement")]
            slot,
            records: &mut self.records,
            inline: None,
            receipt: None,
            at,
            bound: at + 1,
            exec,
        };
        self.cpu[slot % CHIP].synchronize_external(&mut port, &processor_request(req));
    }

    pub(super) fn state(&self) -> PairState {
        let cpu = self.cpu.each_ref().map(|cpu| {
            let mut s = *cpu.state();
            cpu.save_scalars(&mut s);
            s
        });
        PairState {
            cpu,
            records: self.records,
            lines: self.lines.map(Lines::from),
            inputs: self.inputs,
            dormant: self.dormant,
            wake: self.wake,
            edge: self.edge,
            released: self.released,
            fixture: self.fixture,
            sci_link: self.sci_link,
            comm: self.comm,
            boot_len: self.boot_len(),
        }
    }

    pub(super) fn load(&mut self, s: &PairState) {
        self.peer_cap = NEVER;
        self.debug_lead = super::debugger::PeerLead::default();
        self.calendar_policy = None;
        for (cpu, src) in self.cpu.iter_mut().zip(&s.cpu) {
            cpu.load_scalars(src);
        }
        self.records = s.records;
        self.lines = s.lines.map(Lines::inputs);
        self.inputs = s.inputs;
        self.dormant = s.dormant;
        self.wake = s.wake;
        self.edge = s.edge;
        self.released = s.released;
        self.fixture = s.fixture;
        debug_assert_eq!(self.sci_link, s.sci_link);
        self.comm = s.comm;
    }

    #[cfg(test)]
    pub(super) fn validate(s: &PairState) -> Result<(), StateError> {
        Self::validate_profile(s, None, CartridgeSlot::Inserted)
    }

    #[allow(clippy::too_many_lines)] // Validate one snapshot across CPU, DMAC and board records.
    pub(super) fn validate_profile(
        s: &PairState,
        peer: Option<&super::peer::Turns>,
        cartridge_slot: CartridgeSlot,
    ) -> Result<(), StateError> {
        if s.inputs
            .iter()
            .flatten()
            .any(|change| change.at < s.edge || change.at % TICK != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        if s.wake
            .iter()
            .zip(s.dormant)
            .any(|(wake, dormant)| wake.is_some_and(|at| !dormant || at < s.edge))
        {
            return Err(StateError::InvalidScalar);
        }
        let mut occupied = false;
        for (chip, cpu) in s.cpu.iter().enumerate() {
            s.validate_cpu(chip)?;
            let private_cut = peer.map_or(s.edge, |p| p.clocks[chip]);
            if let Some(turns) = peer {
                if let Some(captured) = turns.fills[chip] {
                    let record = &s.records[chip];
                    if record.phase() != RecordPhase::Granted
                        || record.target() != Storage::X32Sdram as u16
                        || record.pending_effect() != Some(captured.ready)
                        || (!record.is_abandoned() && cpu.fill_beat() != Some(0))
                    {
                        return Err(StateError::InvalidScalar);
                    }
                }
                if turns.tas_owner.map(usize::from) == Some(chip) && !cpu.tas_between_transfers() {
                    return Err(StateError::InvalidScalar);
                }
            }
            for (slot, pending) in [chip, chip + CHIP].into_iter().zip(cpu.pending_transfers()) {
                let record = &s.records[slot];
                if !record.is_valid() {
                    return Err(StateError::InvalidScalar);
                }
                if record.phase() == RecordPhase::Idle {
                    // A CPU can prepare a request before the exclusive cut
                    // without calling cycle. A DMA request is prepared at post.
                    if pending.is_some_and(|p| {
                        p.granted || slot >= CHIP || p.req.request.edge < private_cut
                    }) {
                        return Err(StateError::InvalidScalar);
                    }
                    continue;
                }
                let req = record.req();
                if !s.released
                    || if record.is_abandoned() {
                        pending.is_some()
                    } else {
                        Some(*req) != pending.map(|p| board_request(p.req))
                    }
                    || req.master != master(slot)
                    || req.request.domain != DomainId::Md
                    || if peer.is_some() {
                        req.request.edge > private_cut
                    } else {
                        req.request.edge >= s.edge
                    }
                {
                    return Err(StateError::InvalidScalar);
                }
                let timing = record.timing();
                let fill = (slot < CHIP).then(|| cpu.fill_beat()).flatten();
                let target = storage(req, slot, s.fixture, s.boot_len, cartridge_slot);
                let private = peer.is_some() && peer::private_target(req, target, s.sci_link);
                let cut = if private { private_cut } else { s.edge };
                let cart = target == Storage::X32Cartridge;
                let video = super::video::selects(req.addr, true);
                let captured = peer.and_then(|turns| turns.fills[chip]);
                let nominal = if private && target == Storage::X32Sdram {
                    slot < CHIP
                        && (record.is_abandoned() || fill == Some(0))
                        && captured.is_some_and(|line| {
                            line.base == sdram_offset(slot, req, s.fixture) & !15
                                && line.ready
                                    == timing.grant.saturating_add(super::peer::FILL_CLOCKS * TICK)
                                && timing.effect == Some(line.ready)
                                && timing.end == timing.effect
                        })
                } else {
                    (video
                        && timing.effect == timing.end
                        && timing.end.is_none_or(|end| {
                            end >= timing
                                .grant
                                .saturating_add(super::video::sh_clocks(req) * TICK)
                        }))
                        || (cart && timing.effect == timing.end)
                        || timing
                            == target_timing(
                                req,
                                fill,
                                timing.grant,
                                storage(req, slot, s.fixture, s.boot_len, cartridge_slot),
                            )
                        || (record.is_abandoned()
                            && slot < CHIP
                            && req.size == Size::Long
                            && timing == pair_timing(req, Some(0), timing.grant))
                };
                match record.phase() {
                    RecordPhase::Posted if pending.is_some_and(|p| !p.granted) => {}
                    RecordPhase::Granted
                        if (!occupied || private)
                            && (record.is_abandoned()
                                || pending.is_some_and(|p| {
                                    p.granted
                                        && (Some(p.next) == timing.effect
                                            || (cart || video)
                                                && timing.effect.is_none()
                                                && p.next == timing.grant)
                                }))
                            && timing.grant < cut
                            && timing.end.map_or(cart || video, |end| end >= cut)
                            && nominal
                            && record.charged() == 1
                            && record.target()
                                == storage(req, slot, s.fixture, s.boot_len, cartridge_slot)
                                    as u16 =>
                    {
                        occupied |= !private;
                    }
                    _ => return Err(StateError::InvalidScalar),
                }
            }
        }
        // All pre-cut selects on an idle bus were eligible for arbitration.
        if !occupied
            && s.records.iter().enumerate().any(|(slot, r)| {
                r.phase() == RecordPhase::Posted
                    && r.req().request.edge < s.edge
                    && !(peer.is_some()
                        && peer::private_target(
                            r.req(),
                            storage(r.req(), slot, s.fixture, s.boot_len, cartridge_slot),
                            s.sci_link,
                        ))
            })
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    pub(super) fn set_engines(&mut self, engines: Sh2Engines) {
        for (cpu, engine) in self.cpu.iter_mut().zip(engines) {
            cpu.set_stretch_engine(engine);
        }
    }

    pub(super) fn benchmark_retirements(&self) -> [u64; 2] {
        self.cpu.each_ref().map(Sh7604::retired)
    }

    pub(super) fn blocks(&self, mut f: impl FnMut(&MemBlock)) {
        f(&self.sdram);
        for cpu in &self.cpu {
            cpu.blocks(&mut f);
        }
    }

    pub(super) fn blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        f(&mut self.sdram);
        for cpu in &mut self.cpu {
            cpu.blocks_mut(&mut f);
        }
    }

    pub(super) fn run<X: Exec>(&mut self, exec: &mut Execution<'_, X>, limit: u64) {
        if self.cooperative && self.released {
            let end = limit.min(exec.target);
            while self.edge < end {
                self.edge = self.cooperative_frontier(self.edge).min(end);
                if self.edge == end {
                    break;
                }
                self.run_cooperative(
                    self.edge,
                    self.peer_cap.min(super::input::boundary(self.edge)),
                    exec,
                );
                self.edge += 1;
            }
            return;
        }
        if self.released {
            #[cfg(feature = "serial-measurement")]
            if X::MEASURE && self.edge < limit {
                exec.measure(self.edge, Mark::Entry { x: true });
            }
            #[cfg(feature = "x32-bench")]
            let start = self.edge;
            let _ = self.run_live(exec, limit, &mut ());
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                exec.structural(crate::structural::Record::Window(
                    "x",
                    limit.saturating_sub(start),
                    limit.min(exec.target).saturating_sub(start),
                ));
            }
        }
        self.edge = self.edge.max(limit.min(exec.target));
        if self.cooperative && !self.released {
            self.turns.clocks.fill(self.edge);
        }
    }

    pub(super) fn run_owned<X: Exec, T: LocalTargets<X>>(
        &mut self,
        exec: &mut Execution<'_, X>,
        limit: u64,
        targets: &mut T,
    ) -> u64 {
        let start = self.edge;
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE && self.released && start < limit {
            exec.measure(start, Mark::Entry { x: true });
        }
        let end = if self.released {
            self.run_live(exec, limit, targets)
        } else {
            // Reset holds the CPUs, not X-local devices. The live loop normally
            // services their milestones; return to the driver at the next one
            // while that loop is bypassed, so its equality group still runs.
            limit.min(exec.target).min(targets.milestone(start))
        };
        self.edge = self.edge.max(end);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL && end > start {
            exec.structural(crate::structural::Record::Window(
                "x",
                limit.saturating_sub(start),
                end.saturating_sub(start),
            ));
        }
        let _ = start;
        end
    }

    fn receive_inputs<X: Exec>(
        &mut self,
        at: u64,
        cpu: &mut [u64; CHIP],
        exec: &Execution<'_, X>,
    ) -> [bool; CHIP] {
        let mut input_due = [false; CHIP];
        for (chip, due) in input_due.iter_mut().enumerate() {
            if let Some(change) = self.inputs[chip].filter(|c| c.at == at) {
                pair_hit!(exec, X32ExternalInput);
                self.inputs[chip] = None;
                self.lines[chip] = change.lines.inputs();
                self.cpu[chip].observe_pins_at(&self.lines[chip], at);
                *due = true;
                cpu[chip] = at;
            }
        }
        input_due
    }
    #[allow(clippy::too_many_lines)] // Keep the equality-edge phase order visible together.
    fn run_live<X: Exec, T: LocalTargets<X>>(
        &mut self,
        exec: &mut Execution<'_, X>,
        limit: u64,
        targets: &mut T,
    ) -> u64 {
        let _pair_scope =
            crate::profile::Hooks::scope(exec.exec.hooks(), crate::profile::Stage::XPair);

        let mut floor = self.edge;
        // An inline SDRAM beat can finish while the bus-free peer still
        // has private phases before its release. The outer cut always
        // follows the effect, so this reservation is local to this run.
        let mut bus_release = floor;
        self.enter_calendar(exec);
        loop {
            let offered_cut = limit.min(exec.target);
            let scan_hooks = exec.exec.hooks();
            let scan_scope =
                crate::profile::calendar_sample(scan_hooks, crate::profile::Stage::XScan, floor);
            let mut cpu = self.cpu_frontiers_counted(exec);
            let dma = self.dma_frontiers_counted(floor, exec);
            let sci = self.sci_deadlines_counted(exec);
            let watchdog = self.watchdog_deadlines_counted(exec);
            let mut cut = targets.limit(offered_cut, watchdog, exec, floor);
            let (ready, select, bus_idle) = self.bus_frontiers();
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                use crate::structural::Record;
                exec.structural(Record::Query(
                    "pair.bus_frontiers",
                    [
                        ready.map_or(u64::MAX, |r| r.at),
                        ready.map_or(0, |r| u64::from(r.master) | (u64::from(r.seq) << 8)),
                        select,
                        u64::from(bus_idle),
                    ],
                ));
            }
            let posted = select.max(bus_release);
            let input_at = self.input_frontier_counted(exec);
            let milestone = targets.milestone(floor);
            let mut device_bound = dma
                .into_iter()
                .chain(sci)
                .chain(watchdog)
                .fold(cut.min(input_at).min(milestone), u64::min);
            let at = cpu[0]
                .min(milestone)
                .min(cpu[1])
                .min(device_bound)
                .min(ready.map_or(posted, |retry| retry.at));
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                exec.structural(crate::structural::Record::PeerScan {
                    device: dma
                        .into_iter()
                        .chain(sci)
                        .chain(watchdog)
                        .fold(input_at.min(milestone), u64::min),
                });
                exec.structural(crate::structural::Record::Count(
                    "pair.selections",
                    u64::from(at < cut),
                ));
            }
            drop(scan_scope);
            if at >= cut {
                self.advance_dormant(cut);
                return cut;
            }
            debug_assert!(at >= floor);
            floor = at;
            if milestone == at {
                if let Some((req, end)) = targets.service(at, exec) {
                    self.ready_cart(req, at, end, exec);
                }
                continue;
            }
            let bound = at + 1;
            let input_due = if at == input_at {
                self.receive_inputs(at, &mut cpu, exec)
            } else {
                [false; CHIP]
            };
            // The peer may have run privately after this select was posted.
            // If that proves the select uncontested, resume its original bus
            // call with the same window as a freshly discovered request.
            let resume = if !X::OBSERVED
                && !exec.exact()
                && posted == at
                && input_at > at
                && self.records[CHIP..]
                    .iter()
                    .all(|r| r.phase() == RecordPhase::Idle)
            {
                (0..CHIP).find(|&slot| {
                    let r = &self.records[slot];
                    r.phase() == RecordPhase::Posted
                        && r.req().request.edge == at
                        && self.records[slot ^ 1].phase() == RecordPhase::Idle
                        && cpu[slot ^ 1] > at
                        && inline_sdram_offset(r.req(), self.cpu[slot].state().cache.ccr & 1 != 0)
                            .is_some()
                })
            } else {
                None
            };
            if !exec.exact()
                && input_at > at
                && (posted > at || resume.is_some())
                && let Some(chip) =
                    resume.or_else(|| cpu.iter().position(|&frontier| frontier == at))
            {
                let competitor = if resume.is_some() { NEVER } else { posted };
                let private = self.private_limit(exec, chip, cpu[chip ^ 1], ready, competitor, cut);
                let next = private.min(device_bound);
                if next > bound {
                    assert!(!exec.exact(), "Exact cannot batch SH-2 phases");
                    pair_hit!(exec, X32PairBatch);
                    // An outward grant with unresolved readiness has neither
                    // a pending effect nor a selectable request.
                    if resume.is_some() {
                        self.records[chip] = Transaction::default();
                    }
                    let bus_free = at >= bus_release && (bus_idle || resume.is_some());
                    let release = self.run_cpu_window(
                        chip,
                        None,
                        at,
                        next,
                        if bus_free { cpu[chip ^ 1] } else { 0 },
                        exec,
                    );
                    bus_release = bus_release.max(release);
                    if let Some(select) = self
                        .uncontested_select_counted(
                            chip,
                            ready,
                            cpu[chip ^ 1].min(competitor),
                            exec,
                        )
                        .filter(|&s| s >= bus_release)
                    {
                        self.grant_with_targets(select, None, exec, targets);
                        if self.outward.is_some() {
                            return select + 1;
                        }
                    }
                    continue;
                }
            }
            if T::ENABLED
                && self.returned.is_none()
                && let Some(retry) = ready.filter(|r| r.at == at)
            {
                let record = &self.records[retry.slot()];
                let req = record.req();
                let target = storage(
                    req,
                    retry.slot(),
                    self.fixture,
                    self.boot_len,
                    self.cartridge_slot,
                );
                if (target == Storage::X32Cartridge || outward_register(req).is_some())
                    && !targets.can_effect(req, target, at, exec)
                {
                    return at;
                }
            }
            self.service_serial(at, sci, &mut cpu, exec);
            let retired = ready
                .filter(|retry| retry.at == at)
                .and_then(|retry| self.settle_with_targets(retry, exec, targets));
            // A due device write can create a nearer drain, sample or input
            // horizon. Clip the receipt's CPU continuation before it resumes.
            if T::ENABLED && retired.is_some() {
                cut = targets.limit(cut, watchdog, exec, at.saturating_add(1));
                device_bound = device_bound.min(cut).min(targets.milestone(at));
            }
            let resets = self.service_watchdogs(at, watchdog, exec);
            let retired = retired.filter(|(slot, _, _)| !resets[*slot % CHIP]);
            // Deliver the end receipt before scanning starts on this edge.
            // A fill's next beat and a DMA unit's write can post here.
            let mut retained = None;
            if let Some((slot, req, cycle)) = retired.filter(|(slot, _, _)| *slot < CHIP) {
                let receipt = Some(Receipt::Effect(Retry::new(&req, at), cycle));
                #[cfg(feature = "x32-bench")]
                let bounded_receipt = (PLAY_LEAD || X::STRUCTURAL)
                    && !matches!(
                        storage(&req, slot, self.fixture, self.boot_len, self.cartridge_slot),
                        Storage::X32Sdram
                            | Storage::X32Sh2Io
                            | Storage::X32BootRom
                            | Storage::X32OpenBus
                    );
                #[cfg(not(feature = "x32-bench"))]
                let bounded_receipt = PLAY_LEAD
                    && !matches!(
                        storage(&req, slot, self.fixture, self.boot_len, self.cartridge_slot),
                        Storage::X32Sdram
                            | Storage::X32Sh2Io
                            | Storage::X32BootRom
                            | Storage::X32OpenBus
                    );
                // No I/O result can enter this window: the register strobe
                // can change DMA, watchdog or SCI deadlines on this edge.
                if !X::OBSERVED
                    && !exec.exact()
                    && !io(&req)
                    && !bounded_receipt
                    && self.records[slot ^ 1].phase() == RecordPhase::Idle
                    && input_at > at
                    && self.cpu[slot].state().fill_beat().is_none()
                    && self.records[CHIP..]
                        .iter()
                        .all(|r| r.phase() == RecordPhase::Idle)
                {
                    let peer = cpu[slot ^ 1];
                    let private = self.private_limit(exec, slot, peer, None, NEVER, cut);
                    let next = private.min(device_bound);
                    if next > bound {
                        bus_release = self.run_cpu_window(slot, receipt, at, next, peer, exec);
                        if let Some(select) = self
                            .uncontested_select_counted(slot, None, peer, exec)
                            .filter(|&s| s >= bus_release)
                        {
                            self.grant_with_targets(select, None, exec, targets);
                            if self.outward.is_some() {
                                return select + 1;
                            }
                        }
                        continue;
                    }
                }
                #[cfg(feature = "x32-bench")]
                let before = self.cpu[slot].retired();
                self.run_slot(slot, receipt, at, bound, exec);
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL && bounded_receipt {
                    exec.structural(crate::structural::Record::Count(
                        if matches!(
                            storage(&req, slot, self.fixture, self.boot_len, self.cartridge_slot),
                            Storage::X32DrawPage | Storage::X32Cram | Storage::X32VdpRegisters
                        ) {
                            "serial.receipt.video"
                        } else {
                            "serial.receipt.outward"
                        },
                        1,
                    ));
                    exec.structural(crate::structural::Record::Count(
                        "serial.receipt.retired",
                        self.cpu[slot].retired() - before,
                    ));
                }
                if self.cpu[slot]
                    .state()
                    .fill_beat()
                    .is_some_and(|beat| beat != 0)
                    && self.records[slot].phase() == RecordPhase::Posted
                {
                    retained = Some(slot);
                }
            }
            for (chip, ready) in cpu.into_iter().enumerate() {
                if ready == at
                    && !resets[chip]
                    && (input_due[chip] || self.records[chip].phase() == RecordPhase::Idle)
                {
                    self.run_slot(chip, None, at, bound, exec);
                }
            }
            // A CPU ID sample at this edge still sees the previous DMA IRQ.
            // The CPU can accept RES above and revoke its DMAC's result
            // after settle applied the beat, before the DMAC re-enters.
            if let Some((slot, req, cycle)) = retired.filter(|(slot, _, _)| {
                *slot >= CHIP && self.cpu[*slot - CHIP].state().pending_transfers()[1].is_some()
            }) {
                self.run_slot(
                    slot,
                    Some(Receipt::Effect(Retry::new(&req, at), cycle)),
                    at,
                    bound,
                    exec,
                );
                if self.cpu[slot - CHIP].dma_retains_bus() {
                    retained = Some(slot);
                }
                self.wake_after(slot - CHIP, at);
            }
            self.collect_dma(at, bound, exec);
            if at >= bus_release {
                self.grant_with_targets(at, retained, exec, targets);
            }
            if self.outward.is_some() {
                return at + 1;
            }
        }
    }

    // DMA and peripheral edges already bound this private window. A newly
    // posted select needs no second collection pass if the bus was free and
    // it strictly precedes every other CPU or previously posted select.
    fn uncontested_select_counted<X: Exec>(
        &self,
        chip: usize,
        ready: Option<Retry>,
        competitor: u64,
        exec: &Execution<'_, X>,
    ) -> Option<u64> {
        let value = self.uncontested_select(chip, ready, competitor);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::InstanceQuery(
                "pair.uncontested_select",
                u8::try_from(chip).unwrap(),
                [value.unwrap_or(NEVER), u64::from(value.is_some()), 0, 0],
            ));
        }
        let _ = exec;
        value
    }

    fn uncontested_select(
        &self,
        chip: usize,
        ready: Option<Retry>,
        competitor: u64,
    ) -> Option<u64> {
        let record = &self.records[chip];
        let at = record.req().request.edge;
        (ready.is_none() && record.phase() == RecordPhase::Posted && at < competitor).then_some(at)
    }

    // A grant suppresses arbitration, including an open grant without a
    // pending effect. Otherwise find the oldest posted select and whether
    // all four slots can be offered to the CPU port for inline completion.
    fn bus_frontiers(&self) -> (Option<Retry>, u64, bool) {
        let mut select = NEVER;
        let mut idle = true;
        for r in &self.records {
            match r.phase() {
                RecordPhase::Idle => continue,
                RecordPhase::Granted => {
                    return (
                        r.pending_effect().map(|at| Retry::new(r.req(), at)),
                        NEVER,
                        false,
                    );
                }
                RecordPhase::Posted => select = select.min(r.req().request.edge),
                RecordPhase::Effected => {}
            }
            idle = false;
        }
        (None, select, idle)
    }

    // A private run may already have discovered a select in the future.
    // It participates in arbitration only on its own edge.
    fn first_select(&self) -> u64 {
        let mut first = NEVER;
        for record in &self.records {
            match record.phase() {
                RecordPhase::Granted => return NEVER,
                RecordPhase::Posted => first = first.min(record.req().request.edge),
                _ => {}
            }
        }
        first
    }

    fn private_limit<X: Exec>(
        &self,
        exec: &Execution<'_, X>,
        chip: usize,
        peer: u64,
        ready: Option<Retry>,
        posted: u64,
        private: u64,
    ) -> u64 {
        let value = self.private_limit_uncounted(exec, chip, peer, ready, posted, private);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::InstanceQuery(
                "pair.private_limit",
                u8::try_from(chip).unwrap(),
                [value, 0, 0, 0],
            ));
        }
        value
    }
    fn private_limit_uncounted<X: Exec>(
        &self,
        exec: &Execution<'_, X>,
        chip: usize,
        peer: u64,
        ready: Option<Retry>,
        posted: u64,
        mut private: u64,
    ) -> u64 {
        let resource = [Resource::MasterSh2Private, Resource::SlaveSh2Private][chip];
        let mask = exec.table.touchers(resource);
        // A new peer SCI write cannot land before select + the register
        // access time. A non-I/O CPU beat in flight delays that select
        // until release. I/O may arm a device and DMA may wake its CPU.
        let peer_touches = mask & (1 << master(chip ^ 1)) != 0;
        if X::OBSERVED {
            private = private.min(peer).min(posted);
        } else if peer_touches {
            private = private.min(peer.saturating_add(SCI_ACCESS_CLOCKS * TICK));
        }
        if ready.is_none() && posted == NEVER {
            return private;
        }
        if !X::OBSERVED && peer_touches && posted != NEVER {
            let peer_record = &self.records[chip ^ 1];
            let posted_bound = if peer_record.phase() == RecordPhase::Posted
                && peer_record.req().request.edge == posted
                && storage(
                    peer_record.req(),
                    chip ^ 1,
                    self.fixture,
                    self.boot_len,
                    self.cartridge_slot,
                ) == Storage::X32Sdram
            {
                let fill = self.cpu[chip ^ 1].state().fill_beat();
                let end = pair_timing(peer_record.req(), fill, posted).end.unwrap();
                end.saturating_add(SCI_ACCESS_CLOCKS * TICK)
            } else {
                posted
            };
            private = private.min(posted_bound);
        }
        if let Some(retry) = ready
            && (X::OBSERVED || peer_touches || mask & (1 << retry.master) != 0)
        {
            let deadline = if !X::OBSERVED
                && retry.master == master(chip ^ 1)
                && self.records[chip ^ 1].target() == Storage::X32Sdram as u16
            {
                retry.at.saturating_add(SCI_ACCESS_CLOCKS * TICK)
            } else {
                retry.at
            };
            private = private.min(deadline);
        }
        // A waiting DMA select has no effect deadline until granted.
        // Its future grant cannot precede the current bus release.
        for slot in CHIP..SLOTS {
            if mask & (1 << master(slot)) != 0 && self.records[slot].phase() == RecordPhase::Posted
            {
                private = private.min(ready.map_or(posted, |r| r.at));
            }
        }
        private
    }

    fn collect_dma<X: Exec>(&mut self, at: u64, bound: u64, exec: &mut Execution<'_, X>) {
        // Discover DMA only after CPU register writes and device edges
        // have settled. The two independent DMA slots may both post.
        for (chip, ready) in self.dma_frontiers_counted(at, exec).into_iter().enumerate() {
            let slot = CHIP + chip;
            if ready == at {
                self.run_slot(slot, None, at, bound, exec);
            }
        }
    }

    fn advance_dormant(&mut self, cut: u64) {
        if let Some(last) = cut.checked_sub(1) {
            for (i, cpu) in self.cpu.iter_mut().enumerate() {
                if self.dormant[i] {
                    cpu.skip_to((last / TICK * TICK).min(self.wake[i].unwrap_or(NEVER)));
                }
            }
        }
    }

    fn cpu_frontiers_counted<X: Exec>(&self, exec: &Execution<'_, X>) -> [u64; CHIP] {
        // Equality proof for this duplicate query body: tools/top-bench/src/x32.rs::native_counter_and_exact_replays_match.
        #[cfg(feature = "x32-bench")]
        let value = if X::STRUCTURAL {
            core::array::from_fn(|i| {
                if self.records[i].phase() != RecordPhase::Idle {
                    NEVER
                } else if self.dormant[i] {
                    self.cpu[i]
                        .dormant_deadline_with_queries(exec.query_hook(u8::try_from(i).unwrap()))
                        .min(self.wake[i].unwrap_or(NEVER))
                        .max(self.cpu[i].now())
                } else {
                    self.cpu[i].now()
                }
            })
        } else {
            self.cpu_frontiers()
        };
        #[cfg(not(feature = "x32-bench"))]
        let value = self.cpu_frontiers();
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "pair.cpu_frontiers",
                [value[0], value[1], 0, 0],
            ));
        }
        let _ = exec;
        value
    }

    fn cpu_frontiers(&self) -> [u64; CHIP] {
        core::array::from_fn(|i| {
            if self.records[i].phase() != RecordPhase::Idle {
                NEVER
            } else if self.dormant[i] {
                self.cpu[i]
                    .dormant_deadline()
                    .min(self.wake[i].unwrap_or(NEVER))
                    .max(self.cpu[i].now())
            } else {
                self.cpu[i].now()
            }
        })
    }

    fn wake_after(&mut self, chip: usize, at: u64) {
        if self.dormant[chip] {
            let next_sample = (at / TICK + 1).saturating_mul(TICK);
            self.wake[chip] =
                Some(self.wake[chip].map_or(next_sample, |wake| wake.min(next_sample)));
        }
    }

    fn dma_frontiers_counted<X: Exec>(&self, at: u64, exec: &Execution<'_, X>) -> [u64; CHIP] {
        // Equality proof for this duplicate query body: tools/top-bench/src/x32.rs::native_counter_and_exact_replays_match.
        #[cfg(feature = "x32-bench")]
        let value = if X::STRUCTURAL {
            core::array::from_fn(|i| {
                if self.records[i + CHIP].phase() == RecordPhase::Idle {
                    self.cpu[i]
                        .calendar_dma_start(at, exec.query_hook(u8::try_from(i).unwrap()))
                        .unwrap_or(NEVER)
                } else {
                    NEVER
                }
            })
        } else {
            self.dma_frontiers(at)
        };
        #[cfg(not(feature = "x32-bench"))]
        let value = self.dma_frontiers(at);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "pair.dma_frontiers",
                [value[0], value[1], 0, 0],
            ));
        }
        let _ = exec;
        value
    }

    fn dma_frontiers(&self, at: u64) -> [u64; CHIP] {
        core::array::from_fn(|i| {
            if self.records[i + CHIP].phase() == RecordPhase::Idle {
                self.cpu[i].calendar_dma_start(at, ()).unwrap_or(NEVER)
            } else {
                NEVER
            }
        })
    }

    fn sci_deadlines_counted<X: Exec>(&self, exec: &Execution<'_, X>) -> [u64; CHIP] {
        // Equality proof for this duplicate query body: tools/top-bench/src/x32.rs::native_counter_and_exact_replays_match.
        #[cfg(feature = "x32-bench")]
        let value = if X::STRUCTURAL {
            if self.sci_link {
                core::array::from_fn(|i| {
                    self.cpu[i]
                        .calendar_sci_edge(exec.query_hook(u8::try_from(i).unwrap()))
                        .unwrap_or(NEVER)
                })
            } else {
                [NEVER; CHIP]
            }
        } else {
            self.sci_deadlines()
        };
        #[cfg(not(feature = "x32-bench"))]
        let value = self.sci_deadlines();
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "pair.sci_deadlines",
                [value[0], value[1], 0, 0],
            ));
        }
        let _ = exec;
        value
    }

    fn sci_deadlines(&self) -> [u64; CHIP] {
        if self.sci_link {
            self.cpu
                .each_ref()
                .map(|cpu| cpu.calendar_sci_edge(()).unwrap_or(NEVER))
        } else {
            [NEVER; CHIP]
        }
    }

    fn service_serial<X: Exec>(
        &mut self,
        at: u64,
        sci: [u64; CHIP],
        cpu_ready: &mut [u64; CHIP],
        exec: &Execution<'_, X>,
    ) {
        if sci.contains(&at) {
            // Both receivers sample the pre-edge TXD. Advance the internal
            // clocks only after taking both samples.
            let tx = self.cpu.each_ref().map(Sh7604::serial_txd);
            for (i, edge) in sci.into_iter().enumerate() {
                if edge == at {
                    pair_hit!(exec, X32PairSerial);
                    self.cpu[i ^ 1].serial_clock(tx[i]);
                    self.cpu[i].serial_receive_bit(tx[i ^ 1]);
                    // The externally clocked chip cannot predict this edge.
                    // U-0331: let it sample SCI before CPU work on this edge.
                    let peer = i ^ 1;
                    if self.dormant[peer] {
                        let sample = at.max(self.cpu[peer].now());
                        self.wake[peer] =
                            Some(self.wake[peer].map_or(sample, |wake| wake.min(sample)));
                        cpu_ready[peer] = cpu_ready[peer].min(sample);
                    }
                }
            }
            for cpu in &mut self.cpu {
                cpu.service_peripherals(at);
            }
        }
    }

    fn watchdog_deadlines_counted<X: Exec>(&self, exec: &Execution<'_, X>) -> [u64; CHIP] {
        // Equality proof for this duplicate query body: tools/top-bench/src/x32.rs::native_counter_and_exact_replays_match.
        #[cfg(feature = "x32-bench")]
        let value = if X::STRUCTURAL {
            core::array::from_fn(|i| {
                self.cpu[i]
                    .calendar_watchdog_event(exec.query_hook(u8::try_from(i).unwrap()))
                    .unwrap_or(NEVER)
            })
        } else {
            self.watchdog_deadlines()
        };
        #[cfg(not(feature = "x32-bench"))]
        let value = self.watchdog_deadlines();
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "pair.watchdog_deadlines",
                [value[0], value[1], 0, 0],
            ));
        }
        let _ = exec;
        value
    }

    fn watchdog_deadlines(&self) -> [u64; CHIP] {
        self.cpu
            .each_ref()
            .map(|cpu| cpu.calendar_watchdog_event(()).unwrap_or(NEVER))
    }

    fn service_watchdogs<X: Exec>(
        &mut self,
        at: u64,
        deadlines: [u64; CHIP],
        exec: &mut Execution<'_, X>,
    ) -> [bool; CHIP] {
        core::array::from_fn(|i| {
            if deadlines[i] != at {
                return false;
            }
            pair_hit!(exec, X32PairWatchdog);
            let mut bus = Port {
                cooperative: self.cooperative,
                debug_lead: &mut self.debug_lead,
                #[cfg(feature = "x32-bench")]
                calls: 0,
                #[cfg(feature = "serial-measurement")]
                slot: i,
                records: &mut self.records,
                inline: None,
                receipt: None,
                at,
                bound: at + 1,
                exec,
            };
            let reset = self.cpu[i].service_watchdog(&mut bus, &self.lines[i], at);
            if reset {
                self.dormant[i] = false;
                self.wake[i] = None;
            }
            reset
        })
    }

    fn run_slot<X: Exec>(
        &mut self,
        slot: usize,
        receipt: Option<Receipt>,
        at: u64,
        bound: u64,
        exec: &mut Execution<'_, X>,
    ) {
        self.run_cpu_window(slot, receipt, at, bound, 0, exec);
    }

    #[allow(clippy::too_many_lines)] // Keep the receipt and CPU phase order together with diagnostic hooks.
    fn run_cpu_window<X: Exec>(
        &mut self,
        slot: usize,
        receipt: Option<Receipt>,
        at: u64,
        bound: u64,
        bus_free_until: u64,
        exec: &mut Execution<'_, X>,
    ) -> u64 {
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL && slot < CHIP {
            self.census_start(slot, at, receipt, exec);
        }
        #[cfg(feature = "x32-bench")]
        let previous_post = (X::STRUCTURAL && self.records[slot].phase() == RecordPhase::Posted)
            .then(|| self.records[slot].req().seq);
        let mut port = Port {
            cooperative: self.cooperative,
            debug_lead: &mut self.debug_lead,
            #[cfg(feature = "x32-bench")]
            calls: 0,
            records: &mut self.records,
            #[cfg(feature = "serial-measurement")]
            slot,
            inline: if bus_free_until > at && !X::OBSERVED {
                Some(InlineSdram {
                    ram: &mut self.sdram,
                    until: bus_free_until.min(bound),
                    release: 0,
                    cache_enabled: self.cpu[slot].state().cache.ccr & 1 != 0,
                })
            } else {
                None
            },
            receipt,
            at,
            bound,
            exec,
        };
        #[cfg(feature = "x32-bench")]
        let structural_retired = if X::STRUCTURAL && slot < CHIP {
            self.cpu[slot].retired()
        } else {
            0
        };
        #[cfg(feature = "x32-bench")]
        let entry = if X::STRUCTURAL && slot < CHIP {
            (
                self.cpu[slot].state().regs.pc,
                self.cpu[slot].state().cache.ccr & 1 != 0,
            )
        } else {
            (0, false)
        };
        #[cfg(feature = "x32-bench")]
        let mut structural_bound = false;
        if slot >= CHIP {
            pair_hit!(port.exec, X32PairDma);
            let chip_scope =
                crate::profile::Hooks::scope(port.exec.exec.hooks(), crate::profile::Stage::XChip);
            self.cpu[slot - CHIP].run_dma_at(
                &mut port,
                master(slot),
                Limit {
                    until: bound,
                    steps: 1,
                },
                at,
            );
            drop(chip_scope);
        } else {
            let cpu = &mut self.cpu[slot];
            if X::OBSERVED
                && self.cooperative
                && at >= port.exec.stop_at
                && matches!(port.exec.pass, Pass::Scan | Pass::Retain)
            {
                port.debug_lead.registers[slot].push((at, cpu.state().regs));
            }

            #[cfg(feature = "serial-measurement")]
            let before = if X::MEASURE { cpu.retired() } else { 0 };
            if self.dormant[slot] {
                self.wake[slot] = None;
                pair_hit!(port.exec, X32PairWake);
                cpu.skip_to(at);
            }
            // On-chip I/O commits in the chip when it takes the receipt.
            // Observe the actual returned register value before another
            // phase can change the chip's data latch.
            if X::OBSERVED
                && let Some(Receipt::Effect(_, mut cycle)) = receipt
                && let Some(pending) = cpu.state().pending_transfers()[0]
                && io(&pending.req)
            {
                let _ = cpu.run(
                    &mut port,
                    &self.lines[slot],
                    Limit {
                        until: bound,
                        steps: 1,
                    },
                );
                cycle.data = cpu.last_external_data();
                record_cycle(
                    port.exec,
                    board_request(pending.req),
                    cycle,
                    Storage::X32Sh2Io,
                );
            }
            // Exact spends one stop point per call. Continue at the same
            // edge until that CPU has exhausted its eligible phases.
            loop {
                let steps = port.exec.steps();
                let chip_scope = crate::profile::Hooks::scope(
                    port.exec.exec.hooks(),
                    crate::profile::Stage::XChip,
                );
                let stop = cpu.run(
                    &mut port,
                    &self.lines[slot],
                    Limit {
                        until: bound,
                        steps,
                    },
                );
                drop(chip_scope);
                #[cfg(feature = "serial-measurement")]
                if X::MEASURE && self.dormant[slot] != (stop == Stop::Dormant) {
                    port.exec.measure(
                        at,
                        if stop == Stop::Dormant {
                            Mark::Dormant(master(slot))
                        } else {
                            Mark::Wake(master(slot))
                        },
                    );
                }
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    structural_bound = stop == Stop::Bound;
                    port.exec.structural(crate::structural::Record::Count(
                        match stop {
                            Stop::Bound => "sh.return.bound",
                            Stop::Dormant => "sh.return.dormant",
                            Stop::Blocked => "sh.return.blocked",
                        },
                        1,
                    ));
                }
                self.dormant[slot] = stop == Stop::Dormant;
                if self.dormant[slot] {
                    pair_hit!(port.exec, X32PairDormant);
                }
                if stop != Stop::Bound || cpu.now() >= port.until() {
                    break;
                }
            }
            #[cfg(feature = "serial-measurement")]
            if X::MEASURE && cpu.retired() != before {
                port.exec.measure(
                    at,
                    Mark::Retired {
                        master: master(slot),
                        count: cpu.retired().wrapping_sub(before),
                    },
                );
            }
        }
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            use crate::structural::{PeerStop, Record};
            port.exec.structural(Record::Count(
                if slot < CHIP { "sh.calls" } else { "dma.calls" },
                1,
            ));
            if slot < CHIP {
                let record = &port.records[slot];
                let outward_select = record.phase() == RecordPhase::Posted
                    && previous_post != Some(record.req().seq)
                    && {
                        let req = record.req();
                        match storage(req, slot, self.fixture, self.boot_len, self.cartridge_slot) {
                            Storage::X32BootRom | Storage::X32Sdram => false,
                            Storage::X32Sh2Io => {
                                self.sci_link
                                    && req.kind.is_write()
                                    && ((0xffff_fe00..=0xffff_fe04).contains(&req.addr)
                                        || req.addr == 0xffff_fe91 && req.data & 1 != 0)
                            }
                            _ => true,
                        }
                    };
                if !self.cooperative {
                    port.exec.structural(Record::PeerWindow {
                        slot,
                        at,
                        now: self.cpu[slot].now(),
                        stop: if outward_select {
                            PeerStop::OutwardSelect
                        } else if self.dormant[slot] {
                            PeerStop::Dormant
                        } else if structural_bound {
                            PeerStop::Bound(bound)
                        } else {
                            PeerStop::Blocked
                        },
                    });
                }
                let retired = self.cpu[slot].retired().wrapping_sub(structural_retired);
                if port.records[slot].phase() == RecordPhase::Posted {
                    let req = port.records[slot].req();
                    port.exec.structural(Record::LeadPost {
                        slot,
                        seq: req.seq,
                        target: census_target(storage(
                            req,
                            slot,
                            self.fixture,
                            self.boot_len,
                            self.cartridge_slot,
                        )),
                    });
                }
                port.exec.structural(Record::LeadEnd {
                    slot,
                    at,
                    now: self.cpu[slot].now(),
                    retired,
                    direct: {
                        let r = &port.records[slot];
                        (receipt.is_none()
                            && r.phase() != RecordPhase::Idle
                            && r.req().request.edge >= at
                            && port.records.iter().enumerate().all(|(i, other)| {
                                i == slot
                                    || other.phase() == RecordPhase::Idle
                                    || other.phase() == RecordPhase::Posted
                                        && other.req().request.edge > r.req().request.edge
                            })
                            && inline_sdram_offset(r.req(), entry.1).is_some())
                        .then(|| {
                            (
                                r.req().request.edge,
                                pair_timing(r.req(), None, r.req().request.edge)
                                    .end
                                    .unwrap(),
                            )
                        })
                    },
                    resumed: if let Some(Receipt::Grant(_, timing)) = receipt {
                        let r = &port.records[slot];
                        (inline_sdram_offset(r.req(), entry.1).is_some()
                            && port.records.iter().enumerate().all(|(i, other)| {
                                i == slot
                                    || other.phase() == RecordPhase::Idle
                                    || other.phase() == RecordPhase::Posted
                                        && other.req().request.edge > timing.grant
                            }))
                        .then(|| (timing.grant, timing.end.expect("single-beat SDRAM")))
                    } else {
                        None
                    },
                    blocked: !structural_bound,
                    stop: if self.dormant[slot] {
                        Some("dormant")
                    } else if port.records[slot].phase() == RecordPhase::Posted {
                        let req = port.records[slot].req();
                        Some(if super::dreq::Fifo::sh(req) {
                            "post.fifo"
                        } else if super::pwm::Pwm::sh(req) {
                            "post.pwm"
                        } else {
                            census_target(storage(
                                req,
                                slot,
                                self.fixture,
                                self.boot_len,
                                self.cartridge_slot,
                            ))
                        })
                    } else {
                        None
                    },
                });
                port.exec.structural(Record::CpuTurn {
                    slot,
                    pc: entry.0,
                    retired,
                    eligible: entry.1 && structural_bound && port.calls == 0,
                });
                port.exec.structural(Record::Window(
                    if slot == 0 {
                        "master.turn"
                    } else {
                        "slave.turn"
                    },
                    bound - at,
                    self.cpu[slot].now().saturating_sub(at),
                ));
                port.exec.structural(Record::Count(
                    if slot == 0 {
                        "master.retired"
                    } else {
                        "slave.retired"
                    },
                    retired,
                ));
                port.exec
                    .structural(Record::Count("sh.zero_retirement", u64::from(retired == 0)));
            }
        }
        if self.cooperative
            && self.turns.tas_owner.map(usize::from) == Some(slot)
            && !self.cpu[slot].state().tas_between_transfers()
        {
            self.turns.tas_owner = None;
        }
        assert!(port.receipt.is_none());
        port.inline.map_or(0, |inline| inline.release)
    }

    #[cfg(feature = "x32-bench")]
    fn census_start<X: Exec>(
        &self,
        slot: usize,
        at: u64,
        receipt: Option<Receipt>,
        exec: &Execution<'_, X>,
    ) {
        let calendar = self
            .dma_frontiers(at)
            .into_iter()
            .map(|t| (t, "dma-start"))
            .chain(self.watchdog_deadlines().map(|t| (t, "watchdog")))
            .chain([
                (self.input_frontier(), "line-input"),
                (super::input::boundary(at), "grid"),
            ])
            .min_by_key(|&(t, _)| t)
            .unwrap();
        let decline = if !self.released || self.fixture || self.sci_link {
            Some("profile")
        } else if self.records[CHIP..]
            .iter()
            .any(|r| r.phase() != RecordPhase::Idle)
        {
            Some("dmac")
        } else if self.outward.is_some() || self.returned.is_some() {
            Some("exchange")
        } else if self.records[..CHIP]
            .iter()
            .any(|r| r.is_abandoned() || r.phase() == RecordPhase::Effected)
        {
            Some("abandoned")
        } else if self.dormant[slot] {
            Some("dormant")
        } else {
            None
        };
        exec.structural(crate::structural::Record::LeadStart {
            slot,
            at,
            calendar,
            decline,
            receipt: receipt.and_then(|r| {
                self.cpu[slot].state().pending_transfers()[0].map(|p| {
                    (
                        p.req.seq,
                        census_target(storage(
                            &board_request(p.req),
                            slot,
                            self.fixture,
                            self.boot_len,
                            self.cartridge_slot,
                        )),
                        matches!(r, Receipt::Grant(..)),
                    )
                })
            }),
        });
    }

    /// Closed X routes retry at the effect edge. Open readiness for
    /// outward routes has a separate synchronization edge in 4e.
    fn ready_retry(&self) -> Option<Retry> {
        self.records.iter().find_map(|record| {
            record
                .pending_effect()
                .map(|at| Retry::new(record.req(), at))
        })
    }

    #[cfg(test)]
    fn settle<X: Exec>(
        &mut self,
        retry: Retry,
        exec: &mut Execution<'_, X>,
    ) -> Option<(usize, CycleReq, Cycle)> {
        self.settle_with_targets(retry, exec, &mut ())
    }

    #[allow(clippy::too_many_lines)] // Observe each target at its single effect, before receipt delivery.
    fn settle_with_targets<X: Exec, T: LocalTargets<X>>(
        &mut self,
        retry: Retry,
        exec: &mut Execution<'_, X>,
        targets: &mut T,
    ) -> Option<(usize, CycleReq, Cycle)> {
        let slot = retry.slot();
        if T::ENABLED && self.returned.is_none() {
            let req = *self.records[slot].req();
            let target = storage(&req, slot, self.fixture, self.boot_len, self.cartridge_slot);
            if target == Storage::X32Cartridge || outward_register(&req).is_some() {
                let (data, status) = targets.effect(req, target, retry.at, &mut self.comm, exec);
                self.returned = Some((req, data, status));
                pair_hit!(exec, X32OwnerReceipt);
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    exec.structural(crate::structural::Record::Count("x.owner_receipts", 1));
                }
            }
        }
        let record = &mut self.records[slot];
        let req = *record.req();
        debug_assert_eq!(retry, Retry::new(&req, record.timing().effect.unwrap()));
        let (target, data, status) = match record.target() {
            id if id == Storage::X32Sdram as u16 => {
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    let fill = self.cpu.get(slot).and_then(|cpu| cpu.state().fill_beat());
                    count_sdram_effect(exec, &req, fill, record.is_abandoned());
                }
                let offset = sdram_offset(slot, &req, self.fixture);
                let data = if self.cooperative
                    && let Some(fill) = self.turns.fills.get(slot).copied().flatten()
                {
                    fill.data[((offset & 15) / 4) as usize]
                } else {
                    sdram_effect(&mut self.sdram, req, offset as usize, exec)
                };
                provenance::sdram(exec, &self.cpu[slot % CHIP], &req, retry.at, offset, data);
                (Storage::X32Sdram, data, CycleStatus::Ok)
            }
            id if id == Storage::X32BootRom as u16 => {
                pair_hit!(exec, X32BootRead);
                let offset = (req.addr & !0x2000_0000) as usize;
                let data = self.boot[slot % CHIP][offset..offset + req.size as usize]
                    .iter()
                    .fold(0, |v, b| (v << 8) | u32::from(*b));
                (Storage::X32BootRom, data, CycleStatus::Ok)
            }
            id if id == Storage::X32Cartridge as u16
                || outward_register(&req).is_some_and(|s| s as u16 == id) =>
            {
                let (posted, data, status) = self
                    .returned
                    .take()
                    .expect("driver delivered the outward effect");
                assert_eq!(posted, req);
                (
                    outward_register(&req).unwrap_or(Storage::X32Cartridge),
                    data,
                    status,
                )
            }
            id if id == Storage::X32Sh2Io as u16 => {
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    exec.structural(crate::structural::Record::Count("sh.register_effects", 1));
                }
                let data = if record.is_abandoned() {
                    self.cpu[slot % CHIP].io_effect(
                        processor_request(req),
                        req.data,
                        retry.at,
                        record.timing().end.expect("closed pair timing"),
                    )
                } else {
                    pair_hit!(exec, X32PairIo);
                    req.data
                };
                (Storage::X32Sh2Io, data, CycleStatus::Ok)
            }
            id if id == Storage::X32OpenBus as u16 => {
                pair_hit!(exec, X32PairOpen);
                (
                    Storage::X32OpenBus,
                    u32::MAX >> ((4 - req.size as u32) * 8),
                    CycleStatus::OpenBus,
                )
            }
            _ => unreachable!("invalid granted pair target"),
        };
        let abandoned = record.is_abandoned();
        let timing = record.timing();
        assert!(record.apply_effect(data, status));
        if abandoned {
            // apply_effect drops an abandoned bus record after the target
            // has seen its irrevocable strobe. The chip has no retry.
            record_cycle(
                exec,
                req,
                Cycle {
                    grant: timing.grant,
                    effect: retry.at,
                    end: timing.end.expect("closed pair timing"),
                    sample: timing.sample,
                    data,
                    status,
                },
                target,
            );
            return None;
        }
        let cycle = record.retire().expect("settled pair beat");
        #[cfg(feature = "x32-bench")]
        count_private_completion(exec, target);
        if target != Storage::X32Sh2Io {
            record_cycle(exec, req, cycle, target);
        }
        Some((slot, req, cycle))
    }

    fn grant_frontier(&self, at: u64, retained: Option<usize>) -> Option<Retry> {
        if self.records.iter().enumerate().any(|(slot, r)| {
            r.phase() == RecordPhase::Granted && (!self.cooperative || !self.peer_private(slot))
        }) {
            return None;
        }
        // The wired master has priority at simultaneous idle-bus selects.
        // Oldest select first after a hold avoids dispatch-order starvation.
        let posted = |slot: usize| {
            let r = &self.records[slot];
            r.phase() == RecordPhase::Posted
                && r.req().request.edge <= at
                && (!self.cooperative || !self.peer_private(slot))
        };
        let winner = retained.filter(|&slot| posted(slot)).or_else(|| {
            [0, 2, 1, 3]
                .into_iter()
                .filter(|&slot| posted(slot))
                .min_by_key(|&slot| self.records[slot].req().request.edge)
        })?;
        Some(Retry::new(self.records[winner].req(), at))
    }

    #[cfg(test)]
    fn grant<X: Exec>(&mut self, at: u64, retained: Option<usize>, exec: &mut Execution<'_, X>) {
        self.grant_with_targets(at, retained, exec, &mut ());
    }

    #[allow(clippy::too_many_lines)] // Keep collection, owner admission and keyed receipt in grant order.
    fn grant_with_targets<X: Exec, T: LocalTargets<X>>(
        &mut self,
        at: u64,
        retained: Option<usize>,
        exec: &mut Execution<'_, X>,
        targets: &mut T,
    ) {
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Count("pair.grant_attempts", 1));
        }
        if T::ENABLED {
            let watchdog = self.watchdog_deadlines_counted(exec);
            targets.refresh(watchdog);
            // A same-edge I/O rewrite can expose an earlier reset source.
            // Leave this select pending and return to the outer equality group.
            if targets.limit(at + 1, watchdog, exec, at) <= at {
                return;
            }
        }
        let next = self.grant_frontier(at, retained);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "pair.grant_frontier",
                next.map_or([u64::MAX, 0, 0, 0], |r| {
                    [r.at, u64::from(r.master), u64::from(r.seq), 1]
                }),
            ));
        }
        let Some(retry) = next else {
            return;
        };
        let slot = retry.slot();
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            use crate::structural::Record;
            exec.structural(Record::Count("pair.grant_decisions", 1));
            exec.structural(Record::Count(
                if self
                    .records
                    .iter()
                    .filter(|r| r.phase() == RecordPhase::Posted)
                    .count()
                    > 1
                {
                    "pair.multiple_post_grants"
                } else {
                    "pair.single_post_grants"
                },
                1,
            ));
        }
        #[cfg(test)]
        {
            if self
                .records
                .iter()
                .filter(|r| r.phase() == RecordPhase::Posted)
                .count()
                > 1
            {
                pair_hit!(exec, X32PairContend);
            }
            if retained == Some(slot) {
                pair_hit!(exec, X32PairRetain);
            }
        }
        let sole = self
            .records
            .iter()
            .filter(|r| r.phase() == RecordPhase::Posted)
            .count()
            == 1;
        let record = &mut self.records[slot];
        let req = *record.req();
        let fill = if slot < CHIP {
            self.cpu[slot].state().fill_beat()
        } else {
            None
        };
        let target = storage(&req, slot, self.fixture, self.boot_len, self.cartridge_slot);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Query(
                "pair.grant_target",
                [target as u64, 0, 0, 0],
            ));
        }
        #[cfg(feature = "serial-measurement")]
        if !io(&req) {
            exec.measure(at, Mark::External(req.master));
        }
        if matches!(
            target,
            Storage::X32VdpRegisters
                | Storage::X32DrawPage
                | Storage::X32Cram
                | Storage::X32AdapterControl
                | Storage::X32Comm
                | Storage::X32Cartridge
        ) {
            if T::ENABLED
                && sole
                && let Some(timing) = targets.grant(req, target, at, exec)
            {
                assert!(record.grant(target as u16, timing, 1));
                pair_hit!(exec, X32OwnerGrant);
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    exec.structural(crate::structural::Record::Count("x.owner_grants", 1));
                    exec.structural(crate::structural::Record::Count("x.owner_posts", 1));
                    exec.structural(crate::structural::Record::Count("pair.grants", 1));
                    exec.structural(crate::structural::Record::Grant(record.target()));
                }
                super::driver::reserve(
                    exec,
                    1 << crate::ArbiterId::Pair as u8,
                    req,
                    at,
                    timing.end,
                );
                self.run_slot(slot, Some(Receipt::Grant(retry, timing)), at, at + 1, exec);
                return;
            }
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                exec.structural(crate::structural::Record::Count("x.outward_posts", 1));
                exec.structural(crate::structural::Record::Count("x.peer_crossings", 1));
            }
            assert!(self.outward.replace(req).is_none());
            return;
        }
        let timing = target_timing(&req, fill, at, target);
        assert!(record.grant(target as u16, timing, 1));
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            exec.structural(crate::structural::Record::Count("pair.grants", 1));
            exec.structural(crate::structural::Record::Count("pair.local_grants", 1));
            exec.structural(crate::structural::Record::Grant(record.target()));
        }
        super::driver::reserve(exec, 1 << crate::ArbiterId::Pair as u8, req, at, timing.end);
        // ADR-0013 §5. Run the winner at this edge. The port gives the
        // timing back only on its own keyed Bus::cycle retry.
        self.run_slot(slot, Some(Receipt::Grant(retry, timing)), at, at + 1, exec);
    }
}

/// Exclusive select horizon for a free pair bus and the release of the
/// last inline beat. The CPU window separately bounds its effect.
struct InlineSdram<'a> {
    ram: &'a mut MemBlock,
    until: u64,
    release: u64,
    cache_enabled: bool,
}

struct Port<'a, 'e, X: Exec> {
    debug_lead: &'a mut super::debugger::PeerLead,
    #[cfg(feature = "x32-bench")]
    calls: u64,
    #[cfg(feature = "serial-measurement")]
    slot: usize,
    records: &'a mut [Transaction; SLOTS],
    inline: Option<InlineSdram<'a>>,
    receipt: Option<Receipt>,
    at: u64,
    bound: u64,
    cooperative: bool,
    exec: &'a mut Execution<'e, X>,
}

impl<X: Exec> Bus<ProcessorTime> for Port<'_, '_, X> {
    const OBSERVED: bool = X::OBSERVED;
    const CACHED_READS: bool = X::OBSERVED && <X::Obs as top_bus::Observer>::SH2_DATA;

    const SH2_TRACE: bool = <Execution<'_, X> as super::cooperative::Probes>::SH2_TRACE;
    fn sh2_origin(&mut self, master: u8, build: impl FnOnce() -> top_bus::observe::Sh2Origin) {
        origin(self.exec, master, build);
    }
    fn sh2_trace(&mut self, master: u8, build: impl FnOnce() -> top_bus::observe::Sh2TraceEvent) {
        super::cooperative::Probes::sh2_trace(self.exec, master, build);
    }
    fn cached_read(&mut self, event: &ProbeEvent) {
        self.exec.probe(event);
    }

    const BOUNDARY_RECEIPTS: bool = X::STEPPED;

    #[cfg(feature = "serial-measurement")]
    fn phase_step(&mut self, edge: u64) {
        self.exec.measure(
            edge.max(self.at).min(self.bound - 1),
            Mark::Step(master(self.slot)),
        );
    }

    #[allow(clippy::too_many_lines)] // Match the exact bus receipt before considering a new request.
    fn cycle(&mut self, req: &ProcessorRequest) -> Access {
        let _bus_scope =
            crate::profile::Hooks::scope(self.exec.exec.hooks(), crate::profile::Stage::XPair);

        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.calls += 1;
        }
        // A grant retry needs only the key. Stamp the request for the
        // board only when comparing, publishing or posting a full record.
        if let Some(Receipt::Private(expected, cycle)) = self.receipt
            && expected == board_request(*req)
        {
            self.receipt = None;
            return Access::Done(cycle);
        }
        if let Some(Receipt::Grant(retry, timing)) = self.receipt
            && retry == Retry::new(req, timing.grant)
        {
            pair_hit!(self.exec, X32PairGrant);
            self.receipt = None;
            return Access::Granted(timing);
        }
        if let Some(inline) = &mut self.inline {
            if req.request.edge < inline.until
                && let Some(offset) = inline_sdram_offset(req, inline.cache_enabled)
            {
                let at = req.request.edge;
                let timing = pair_timing(req, None, at);
                let end = timing.end.expect("closed SDRAM beat");
                super::driver::reserve(
                    self.exec,
                    1 << crate::ArbiterId::Pair as u8,
                    board_request(*req),
                    at,
                    Some(end),
                );
                #[cfg(feature = "serial-measurement")]
                self.exec.measure(at, Mark::External(req.master));
                if end < self.bound {
                    inline.release = end;
                    pair_hit!(self.exec, X32PairInline);
                    #[cfg(feature = "x32-bench")]
                    if X::STRUCTURAL {
                        self.exec
                            .structural(crate::structural::Record::Count("pair.inline_grants", 1));
                        self.exec
                            .structural(crate::structural::Record::Grant(Storage::X32Sdram as u16));
                    }

                    // The chip counts its bus call at select. Exact also
                    // spends a phase taking the end receipt at release.
                    #[cfg(feature = "serial-measurement")]
                    self.exec.measure(end, Mark::Step(req.master));
                    #[cfg(feature = "x32-bench")]
                    if X::STRUCTURAL {
                        count_sdram_effect(self.exec, req, None, false);
                        self.exec.structural(crate::structural::Record::Count(
                            "pair.private.completed",
                            1,
                        ));
                    }
                    let data = sdram_effect(inline.ram, *req, offset as usize, self.exec);
                    return Access::Done(Cycle {
                        grant: at,
                        effect: end,
                        end,
                        sample: timing.sample,
                        data,
                        status: CycleStatus::Ok,
                    });
                }
                // Only the select is inside the uncontested interval.
                // Keep the granted record for cuts and peer arbitration.
                let record = &mut self.records[usize::from(req.master) - super::M_MASTERS];
                *record = Transaction::posted(board_request(*req));
                assert!(record.grant(Storage::X32Sdram as u16, timing, 1));
                pair_hit!(self.exec, X32PairGrant);
                #[cfg(feature = "x32-bench")]
                if X::STRUCTURAL {
                    self.exec
                        .structural(crate::structural::Record::Count("pair.inline_grants", 1));
                    self.exec
                        .structural(crate::structural::Record::Grant(Storage::X32Sdram as u16));
                }
                return Access::Granted(timing);
            }
        }
        let record = &mut self.records[usize::from(req.master) - super::M_MASTERS];
        if record.granted(req.master, req.seq) {
            return Access::Granted(record.timing());
        }
        let board = board_request(*req);
        if record.phase() == RecordPhase::Posted && *record.req() == board {
            return Access::Posted;
        }
        assert_eq!(record.phase(), RecordPhase::Idle);
        if X::OBSERVED {
            self.exec.probe(&ProbeEvent::Before {
                master: req.master,
                addr: req.addr,
                kind: req.kind,
                at: req.request.edge,
            });
        }
        #[cfg(feature = "serial-measurement")]
        self.exec
            .measure(req.request.edge.max(self.at), Mark::Wait(req.master));
        *record = Transaction::posted(board);
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.exec
                .structural(crate::structural::Record::Count("pair.waits", 1));
        }
        pair_hit!(self.exec, X32PairPost);
        Access::Posted
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        let _bus_scope =
            crate::profile::Hooks::scope(self.exec.exec.hooks(), crate::profile::Stage::XPair);

        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            self.calls += 1;
        }
        if let Some(Receipt::Effect(retry, cycle)) = self.receipt
            && retry.master == master
            && retry.seq == seq
            && retry.at < self.until()
        {
            pair_hit!(self.exec, X32PairReceipt);
            self.receipt = None;
            if X::OBSERVED {
                self.exec.last_commit[usize::from(master)] = cycle.effect;
            }
            Finish::Done(cycle)
        } else {
            Finish::Pending
        }
    }

    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        let _bus_scope =
            crate::profile::Hooks::scope(self.exec.exec.hooks(), crate::profile::Stage::XPair);

        let record = &mut self.records[usize::from(master) - super::M_MASTERS];
        // A settled result is in the port during its keyed retry. Reset
        // can accept on this edge before the chip calls finish.
        if let Some(Receipt::Effect(key, cycle)) = self.receipt
            && key.master == master
        {
            self.receipt = None;
            return at.max(cycle.end);
        }
        record.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, master: u8, seq: u32) -> bool {
        let slot = usize::from(master) - super::M_MASTERS;
        self.records[slot].granted(master, seq)
    }

    fn until(&self) -> u64 {
        if self.cooperative {
            return self.bound;
        }
        if X::OBSERVED {
            // Complete the current phase group during discovery. An older
            // delayed probe can request an earlier cut for replay.
            self.bound.min(self.exec.target.max(self.at + 1))
        } else {
            self.bound
        }
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
    fn boundary_horizon(&self) -> u64 {
        self.exec.combined_boundary_horizon().unwrap_or(u64::MAX)
    }
    fn retain_boundary(&mut self, master: u8, at: u64, _: Option<u32>) {
        self.exec.retain_forward_boundary(master, at);
    }
    fn probe(&mut self, event: &ProbeEvent) {
        if Self::OBSERVED {
            if self.cooperative
                && let ProbeEvent::InsnEnd { master, at } = *event
                && (self.at >= self.exec.stop_at || at > self.exec.stop_at)
                && matches!(self.exec.pass, Pass::Scan | Pass::Retain)
            {
                // As in Execution::probe_with_rules, a same-edge commit must
                // be included before the debugger can report the retirement.
                self.debug_lead
                    .ends
                    .push((master, at, at.max(self.at.saturating_add(1))));
            }
            let commit = matches!(event, ProbeEvent::InsnEnd { .. }).then_some(self.at);
            self.exec
                .probe_with_rules(event, commit, super::SH2_PROBE_RULES);
        }
    }
}

// Cacheable reads with CE set may be retained fill beats. They keep
// their grant records until the last beat has released.
fn inline_sdram_offset<T>(req: &StampedCycle<T>, cache_enabled: bool) -> Option<u32> {
    let offset = (req.addr & !0x2000_0000).wrapping_sub(SDRAM_BASE);
    (offset <= SDRAM_LEN - req.size as u32
        && (!cache_enabled || req.addr & 0x2000_0000 != 0 || req.kind.is_write()))
    .then_some(offset)
}

const fn io<T>(req: &StampedCycle<T>) -> bool {
    matches!(req.kind, CycleKind::IoRead | CycleKind::IoWrite)
}

pub(super) fn cart_offset(addr: u32, slot: CartridgeSlot) -> Option<u32> {
    if slot == CartridgeSlot::Empty {
        return None;
    }
    (addr & !0x2000_0000)
        .checked_sub(0x0200_0000)
        .filter(|&offset| {
            offset
                < if slot.ram_board() {
                    0x200_0000
                } else {
                    0x40_0000
                }
        })
        .map(|offset| offset & 0x3f_ffff)
}

// All real SDRAM aliases are disjoint from adapter registers and boot ROM.
// Keep the common range check in the grant path as the image decoder grows.
#[allow(clippy::inline_always)] // One range check must stay on the measured SDRAM grant path.
#[inline(always)]
fn storage(
    req: &CycleReq,
    slot: usize,
    fixture: bool,
    boot_len: [u32; CHIP],
    cartridge_slot: CartridgeSlot,
) -> Storage {
    if io(req) {
        return Storage::X32Sh2Io;
    }
    let physical = req.addr & !0x2000_0000;
    if physical.wrapping_sub(SDRAM_BASE) <= SDRAM_LEN - req.size as u32 {
        return Storage::X32Sdram;
    }
    external_storage(req, slot, fixture, boot_len[slot % CHIP], cartridge_slot)
}

#[cfg(feature = "x32-bench")]
fn census_target(target: Storage) -> &'static str {
    match target {
        Storage::X32Sdram => "post.sdram",
        Storage::X32Sh2Io => "post.io",
        Storage::X32BootRom => "post.boot",
        Storage::X32OpenBus => "post.open",
        Storage::X32Cartridge => "post.cart",
        Storage::X32Comm => "post.comm",
        Storage::X32AdapterControl => "post.control",
        Storage::X32VdpRegisters => "post.vdp",
        Storage::X32DrawPage => "post.page",
        Storage::X32Cram => "post.cram",
        _ => "post.other",
    }
}

pub(super) fn outward_register(req: &CycleReq) -> Option<Storage> {
    if super::map::system_long(req) {
        return word_register_target(&super::map::word_beat(*req, false))
            .or_else(|| word_register_target(&super::map::word_beat(*req, true)));
    }
    word_register_target(req)
}

pub(super) fn word_register_target(req: &CycleReq) -> Option<Storage> {
    if let Some(target) = super::video::storage(req.addr, true) {
        Some(target)
    } else if super::map::Encoder::register(req) || super::sh_stream_port(req) {
        Some(Storage::X32AdapterControl)
    } else {
        Comm::sh_offset(req).map(|_| Storage::X32Comm)
    }
}

fn external_storage(
    req: &CycleReq,
    slot: usize,
    fixture: bool,
    len: u32,
    cartridge_slot: CartridgeSlot,
) -> Storage {
    if len != 0 {
        if let Some(target) = outward_register(req) {
            return target;
        }
        if !req.kind.is_write()
            && (req.addr & !0x2000_0000)
                .checked_add(req.size as u32)
                .is_some_and(|end| end <= len)
        {
            return Storage::X32BootRom;
        }
    }
    if fixture && slot < CHIP && req.addr < 8 && req.kind == CycleKind::Read {
        Storage::X32Sdram
    } else if (!cartridge_slot.ram_board() || !req.kind.is_write())
        && cart_offset(req.addr, cartridge_slot).is_some()
    {
        Storage::X32Cartridge
    } else {
        Storage::X32OpenBus
    }
}

#[cfg(test)]
#[test]
fn serial_sh_rom_responder_requires_an_inserted_cartridge() {
    for master in 0..SLOTS {
        for addr in [0x0200_0000, 0x223f_fffe] {
            let req = CycleReq {
                master: self::master(master),
                addr,
                size: Size::Word,
                ..CycleReq::default()
            };
            assert_eq!(
                storage(&req, master, false, [0; CHIP], CartridgeSlot::Empty),
                Storage::X32OpenBus
            );
            assert_eq!(
                storage(&req, master, false, [0; CHIP], CartridgeSlot::Inserted),
                Storage::X32Cartridge
            );
            assert_eq!(cart_offset(addr, CartridgeSlot::Empty), None);
        }
    }
}

pub(super) fn cart_timing(grant: u64, select: u64) -> Timing {
    // R4 pp. 77–78 nominal minimum for the SH-side beat. The precise
    // grant-to-effect edge belongs to U-0049.
    let end = super::cart_ready_edge(select, TICK).saturating_add(8 * TICK);
    Timing {
        grant,
        effect: Some(end),
        end: Some(end),
        sample: SampleAt::None,
    }
}

fn target_timing(req: &CycleReq, fill: Option<u8>, at: u64, target: Storage) -> Timing {
    if target == Storage::X32Cartridge {
        cart_timing(at, at)
    } else if matches!(
        target,
        Storage::X32VdpRegisters
            | Storage::X32DrawPage
            | Storage::X32Cram
            | Storage::X32AdapterControl
            | Storage::X32Comm
            | Storage::X32BootRom
    ) {
        let end = at.saturating_add(super::video::sh_clocks(req) * TICK);
        Timing {
            grant: at,
            effect: Some(end),
            end: Some(end),
            sample: SampleAt::None,
        }
    } else {
        pair_timing(req, fill, at)
    }
}

fn pair_timing<T>(req: &StampedCycle<T>, fill: Option<u8>, at: u64) -> Timing {
    let clocks = if io(req) {
        // Bulletin #32 minimums, crates/top-sh7604/src/lib.rs / U-0043.
        match req.addr {
            0xffff_fe00..=0xffff_fe05 => SCI_ACCESS_CLOCKS,
            0xffff_fe06..=0xffff_fe19 | 0xffff_fe80..=0xffff_fe83 => 11,
            0xffff_fe60..=0xffff_fe68 | 0xffff_fe91..=0xffff_fe92 | 0xffff_fee0..=0xffff_fee4 => {
                4 + u64::from(req.addr == 0xffff_fe92 && req.kind.is_write() && req.data & 16 != 0)
            }
            _ => 3,
        }
    } else if req.kind.is_write() {
        // Two S clocks per 16-bit word, crates/top-core/src/x32/mod.rs / R4 pp. 77–78.
        if req.size == Size::Long { 4 } else { 2 }
    } else if fill.is_some() {
        // Four rotated longword beats, one 12-clock SDRAM transfer.
        // Even beat spacing is the U-0037 integration profile.
        3
    } else {
        12
    };
    let end = at.saturating_add(clocks * TICK);
    Timing {
        grant: at,
        effect: Some(end),
        end: Some(end),
        sample: SampleAt::None,
    }
}

/// Describe the live routes and clock profile alongside the existing
/// synthetic seam's swept decoder (ADR-0008 V5/V6, ADR-0009 W2).
pub(super) fn describe_wired(seed: u64) -> u64 {
    top_state::xxh64(
        super::decode::describe(seed),
        &SCI_ACCESS_CLOCKS.to_le_bytes(),
    )
}

pub(super) fn describe(mut seed: u64) -> u64 {
    seed = top_state::xxh64(seed, top_sh7604::peripherals::WATCHDOG_PROFILE.as_bytes());
    seed = top_state::xxh64(seed, b"U-0331/1");
    for slot in 0..SLOTS {
        for addr in [
            0,
            4,
            8,
            0x4006,
            0x4010,
            0x2000_4012,
            0x4020,
            0x402f,
            0x2000_4020,
            0x410a,
            0x2000_4200,
            0x0400_0000,
            0x2402_0000,
            SDRAM_BASE - 1,
            SDRAM_BASE,
            SDRAM_BASE + SDRAM_LEN - 1,
            SDRAM_BASE + SDRAM_LEN,
            SDRAM_BASE | 0x2000_0000,
            0x0200_0000,
            0x2200_0000,
            0xffff_fe92,
        ] {
            for size in [Size::Byte, Size::Word, Size::Long] {
                for kind in [
                    CycleKind::Read,
                    CycleKind::Write,
                    CycleKind::Fetch,
                    CycleKind::IoRead,
                    CycleKind::IoWrite,
                ] {
                    let req = CycleReq {
                        master: master(slot),
                        addr,
                        size,
                        kind,
                        ..CycleReq::default()
                    };
                    for (fixture, fill, boot) in [
                        (false, None, [0; CHIP]),
                        (true, Some(0), [0; CHIP]),
                        (false, None, [36; CHIP]),
                    ] {
                        let target = storage(&req, slot, fixture, boot, CartridgeSlot::Inserted);
                        seed = top_state::xxh64(seed, &(target as u16).to_le_bytes());
                        let end = target_timing(&req, fill, 0, target)
                            .end
                            .expect("nominal pair timing");
                        seed = top_state::xxh64(seed, &end.to_le_bytes());
                    }
                }
            }
        }
    }
    seed
}

fn sdram_offset(slot: usize, req: &CycleReq, fixture: bool) -> u32 {
    if fixture && slot < CHIP && req.addr < 8 && req.kind == CycleKind::Read {
        return u32::try_from(slot).unwrap() * 8 + req.addr;
    }
    (req.addr & !0x2000_0000).wrapping_sub(SDRAM_BASE)
}

fn sdram_effect<X: Exec, T: Copy>(
    ram: &mut MemBlock,
    req: StampedCycle<T>,
    offset: usize,
    exec: &Execution<'_, X>,
) -> u32 {
    if req.kind.is_write() {
        pair_hit!(exec, X32PairWrite);
    } else {
        pair_hit!(exec, X32PairRead);
    }
    sdram_data(ram, req, offset)
}

#[inline]
fn sdram_data<T: Copy>(ram: &mut MemBlock, req: StampedCycle<T>, offset: usize) -> u32 {
    if req.kind.is_write() {
        let data = req.data.to_be_bytes();
        let first = 4 - req.size as usize;
        assert!(ram.write(offset, &data[first..]));
        return req.data & (u32::MAX >> (first * 8));
    }
    let bytes = &ram.bytes()[offset..];
    match req.size {
        Size::Byte => u32::from(bytes[0]),
        Size::Word => u32::from(u16::from_be_bytes([bytes[0], bytes[1]])),
        Size::Long => u32::from_be_bytes(bytes[..4].try_into().unwrap()),
    }
}

/// Only the two CPU slots produce CDL. DMA shares these bus completion paths.
pub(super) fn origin<X: Exec>(
    exec: &mut Execution<'_, X>,
    master: u8,
    build: impl FnOnce() -> top_bus::observe::Sh2Origin,
) {
    use top_bus::Observer;
    if X::OBSERVED
        && X::Obs::ENABLED
        && X::Obs::MARS_ORIGINS
        && X::Obs::PHYSICAL_EVIDENCE
        && matches!(master, 3 | 4)
    {
        exec.observe(|obs| {
            if obs.wants_physical_evidence() {
                obs.sh2_origin(master, build());
            }
        });
    }
}

fn record_cycle<X: Exec>(
    exec: &mut Execution<'_, X>,
    req: CycleReq,
    cycle: Cycle,
    target: Storage,
) {
    if X::OBSERVED {
        if matches!(target, Storage::X32Sdram | Storage::X32BootRom) {
            origin(exec, req.master, || {
                use top_bus::observe::{MdCartByte, Sh2Origin, mars};
                let (store, offset) = if target == Storage::X32Sdram {
                    (mars::SDRAM, req.addr & 0x3_ffff)
                } else {
                    (
                        mars::BOOT[usize::from(req.master - 3)],
                        req.addr & !0x2000_0000,
                    )
                };
                Sh2Origin::cycle(
                    &req,
                    cycle.effect,
                    cycle.data,
                    [0, 1, 2, 3].map(|i| MdCartByte::Storage(store, offset + i)),
                )
            });
        }
        // A system longword publishes the individual register effects in the board driver.
        if !super::map::system_long(&req) || target == Storage::X32OpenBus {
            exec.storage(
                target,
                &req,
                if req.kind.is_write() {
                    Class::Change
                } else {
                    Class::Sample
                },
                cycle.effect,
                if matches!(
                    target,
                    Storage::X32Comm
                        | Storage::X32AdapterControl
                        | Storage::X32VdpRegisters
                        | Storage::X32Cram
                        | Storage::X32DrawPage
                ) {
                    super::ALL
                } else {
                    super::X_MASK
                },
                (cycle.data, cycle.status),
            );
        }
        exec.probe(&ProbeEvent::After {
            master: req.master,
            addr: req.addr,
            size: req.size,
            pc: None,
            data: if req.kind.is_write() {
                req.data
            } else {
                cycle.data
            },
            kind: req.kind,
            at: cycle.effect,
        });
        exec.event(
            req.master,
            &Event::Cycle {
                seq: req.seq,
                target: target as u16,
                kind: req.kind,
                addr: req.addr,
                data: cycle.data,
                status: cycle.status,
                request: req.request.edge,
                grant: cycle.grant,
                effect: cycle.effect,
                end: cycle.end,
            },
        );
    }
}

#[cfg(test)]
#[path = "../../tests/support/x32_pair.rs"]
mod tests;

impl Sh2Pair {
    pub(super) fn debug_private(&self, chip: usize, boot: bool) -> &[u8] {
        if boot {
            &self.boot[chip]
        } else {
            self.cpu[chip].cache_data()
        }
    }

    pub(super) fn sdram(&self) -> &[u8] {
        self.sdram.bytes()
    }

    pub(super) fn cached_byte(&self, chip: usize, address: u32) -> Option<u8> {
        self.cpu.get(chip)?.debug_cached_byte(address)
    }

    pub(super) fn storage_byte(&self, chip: usize, address: u32) -> Option<u8> {
        let address = address & !0x2000_0000;
        if let Some(offset) = address.checked_sub(SDRAM_BASE) {
            (offset < 0x0200_0000).then(|| self.sdram.bytes()[(offset & (SDRAM_LEN - 1)) as usize])
        } else {
            self.boot.get(chip)?.get(address as usize).copied()
        }
    }

    pub(super) fn inspect(&self) -> [top_sh7604::Scalars; 2] {
        self.state().cpu
    }
    /// Instructions each SH-2 has retired since power-on. A load does not
    /// change the counts, so they are not part of the saved state.
    pub(super) fn retired(&self) -> [u64; 2] {
        self.cpu.each_ref().map(Sh7604::retired)
    }
    pub(super) fn debug_records(&self) -> [Transaction; 4] {
        self.records
    }
}
