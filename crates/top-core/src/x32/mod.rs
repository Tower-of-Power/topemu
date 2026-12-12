// SPDX-License-Identifier: MPL-2.0
//! Serial cartridge 32X composition (ADR-0012). The X owner runs the
//! SH-2 pair and local SDRAM. Live boot connects both boards through COMM and adapter control.
//! Scripted endpoints exercise the other inter-island routes in tests.
use crate::profile::{Hooks, Stage};
use alloc::boxed::Box;
use core::num::NonZeroU64;

use top_bus::{Access, CycleReq, RecordPhase};
use top_state::{MachineIdentity, MemBlock, Pod, Put, StateError, Stateful, Synced, pod_struct};

use crate::{
    Board, Composition, Exec, Execution, HackId, MasterSlot, MdExt, MdLoadError, MdMachine,
    MdOptions, MdScalars, RenderError, Resource, ResourceTable, System, TableKind, VideoHacks,
    cartridge::Image, md,
};

mod debugger;
pub use debugger::{
    AdapterView as S32xAdapterView, DreqView as S32xDreqView, EncoderView as S32xEncoderView,
    PwmView as S32xPwmView, S32xDebugView, VdpView as S32xVdpView,
};
pub use video::{BufferedView as S32xBufferedView, FillView as S32xFillView};
pub(crate) mod cooperative;
pub(crate) mod decode;
mod devices;
pub(crate) mod dreq;
mod driver;
mod file;
mod input;
mod turn;
#[cfg(feature = "x32-bench")]
pub(crate) const CENSUS_QUANTUM: u64 = input::QUANTUM;
pub use file::S32xFileTools;
pub(crate) mod map;
mod pair;
mod peer;
pub(crate) mod pwm;
pub(crate) mod video;
pub(crate) fn md_stream_port(req: &CycleReq) -> bool {
    dreq::Fifo::md(req) || pwm::Pwm::md(req) || video::selects(req.addr, false)
}
fn sh_stream_port(req: &CycleReq) -> bool {
    dreq::Fifo::sh(req) || pwm::Pwm::sh(req) || video::selects(req.addr, true)
}

const M_MASTERS: usize = MasterSlot::MasterSh2 as usize;
const MASTERS: usize = MasterSlot::SlaveDmac as usize + 1;
const X_MASTERS: usize = MASTERS - M_MASTERS;
pub(crate) const M_MASK: u8 = (1 << M_MASTERS) - 1;
pub(crate) const ALL: u8 = (1 << MASTERS) - 1;
const X_MASK: u8 = ALL & !M_MASK;

const fn fast_rows(wired: bool) -> [u8; Resource::COUNT] {
    let mut rows = [0; Resource::COUNT];
    rows[Resource::Main as usize] = M_MASK;
    rows[Resource::Sound as usize] = 0b011;
    rows[Resource::Bridge as usize] = 0b011;
    rows[Resource::Board as usize] = 0b011;
    rows[Resource::Vdp as usize] = 0b011;
    rows[Resource::PairBus as usize] = X_MASK;
    rows[Resource::Sdram as usize] = X_MASK;
    rows[Resource::Cartridge as usize] = ALL;
    rows[Resource::CartridgeSave as usize] = M_MASK;
    rows[Resource::Comm as usize] = ALL;
    rows[Resource::X32VdpRegisters as usize] = ALL;
    rows[Resource::X32DrawPage as usize] = ALL;
    rows[Resource::X32Cram as usize] = ALL;
    rows[Resource::AdapterControl as usize] = ALL;
    // A bus-free CPU phase samples its own on-chip state, including
    // the interrupt raised by completion of its own DMAC unit.
    rows[Resource::MasterSh2Private as usize] =
        (1 << MasterSlot::MasterSh2 as u8) | (1 << MasterSlot::MasterDmac as u8);
    rows[Resource::SlaveSh2Private as usize] =
        (1 << MasterSlot::SlaveSh2 as u8) | (1 << MasterSlot::SlaveDmac as u8);
    if wired {
        rows[Resource::MasterSh2Private as usize] |= 1 << MasterSlot::SlaveSh2 as u8;
        rows[Resource::SlaveSh2Private as usize] |= 1 << MasterSlot::MasterSh2 as u8;
    }
    rows
}
pub(crate) const FAST: ResourceTable = ResourceTable {
    touchers: &fast_rows(false),
    influencers: [ALL; 8],
    global: false,
    x32_cart_trace: true,
    audit: false,
    describe: decode::describe,
};
const EXACT: ResourceTable = ResourceTable {
    x32_cart_trace: true,
    ..ResourceTable::exact::<MASTERS, { Resource::COUNT }>(decode::describe)
};
const AUDIT: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    ..FAST
};

const WIRED_FAST: ResourceTable = ResourceTable {
    touchers: &fast_rows(true),
    describe: pair::describe_wired,
    ..FAST
};
const WIRED_AUDIT: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    ..WIRED_FAST
};
const WIRED_EXACT: ResourceTable = ResourceTable {
    describe: pair::describe_wired,
    ..EXACT
};

fn describe_grid<const WIRED: bool>(seed: u64) -> u64 {
    let seed = if WIRED {
        pair::describe_wired(seed)
    } else {
        decode::describe(seed)
    };
    top_state::xxh64(seed, input::IDENTITY)
}
const GRID_FAST: ResourceTable = ResourceTable {
    describe: describe_grid::<false>,
    ..FAST
};
const GRID_EXACT: ResourceTable = ResourceTable {
    describe: describe_grid::<false>,
    ..EXACT
};
const GRID_AUDIT: ResourceTable = ResourceTable {
    describe: describe_grid::<false>,
    ..AUDIT
};
const GRID_WIRED_FAST: ResourceTable = ResourceTable {
    describe: describe_grid::<true>,
    ..WIRED_FAST
};
const GRID_WIRED_EXACT: ResourceTable = ResourceTable {
    describe: describe_grid::<true>,
    ..WIRED_EXACT
};
const GRID_WIRED_AUDIT: ResourceTable = ResourceTable {
    describe: describe_grid::<true>,
    ..WIRED_AUDIT
};

// Keep the two owners ordinary movable values, including their queued
// continuations. The transfer records are owned by the serial driver.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<MIsland>();
    assert_send::<XIsland>();
    assert_send::<driver::Transfers>();
};

/// Cartridge 32X composition marker.
/// `SCI_LINK` selects the SCI cross-connection (U-0057). `GRID=false`
/// retains the pre-contract-B identity and receiver for legacy File replay.
pub struct S32xProfile<const SCI_LINK: bool, const GRID: bool = true, const PEER: bool = false>;

/// Original 4d composition with the two SH-2 serial ports disconnected.
pub type S32x = S32xProfile<false>;

/// Opt-in serial peer contract on the cartridge B/3 board.
pub type S32xPeer<const SCI_LINK: bool = false> = S32xProfile<SCI_LINK, true, true>;

fn describe_peer<const LINK: bool>(seed: u64) -> u64 {
    top_state::xxh64(describe_grid::<LINK>(seed), peer::IDENTITY)
}
const PEER_EXACT: ResourceTable = ResourceTable {
    describe: describe_peer::<false>,
    ..GRID_EXACT
};
const PEER_AUDIT: ResourceTable = ResourceTable {
    describe: describe_peer::<false>,
    ..GRID_AUDIT
};
const PEER_WIRED_EXACT: ResourceTable = ResourceTable {
    describe: describe_peer::<true>,
    ..GRID_WIRED_EXACT
};
const PEER_WIRED_AUDIT: ResourceTable = ResourceTable {
    describe: describe_peer::<true>,
    ..GRID_WIRED_AUDIT
};

impl<const SCI_LINK: bool, const GRID: bool, const PEER: bool> Composition
    for S32xProfile<SCI_LINK, GRID, PEER>
{
    type Machine = S32xMachine<SCI_LINK, GRID, PEER>;
    const SINGLE_STEP: bool = PEER;

    fn table(kind: TableKind) -> &'static ResourceTable {
        if PEER {
            return match (SCI_LINK, kind) {
                (false, TableKind::Audit) => &PEER_AUDIT,
                (true, TableKind::Audit) => &PEER_WIRED_AUDIT,
                (false, _) => &PEER_EXACT,
                (true, _) => &PEER_WIRED_EXACT,
            };
        }
        if GRID {
            return match (SCI_LINK, kind) {
                (false, TableKind::Fast) => &GRID_FAST,
                (false, TableKind::Exact) => &GRID_EXACT,
                (false, TableKind::Audit) => &GRID_AUDIT,
                (true, TableKind::Fast) => &GRID_WIRED_FAST,
                (true, TableKind::Exact) => &GRID_WIRED_EXACT,
                (true, TableKind::Audit) => &GRID_WIRED_AUDIT,
            };
        }
        if SCI_LINK {
            return match kind {
                TableKind::Fast => &WIRED_FAST,
                TableKind::Exact => &WIRED_EXACT,
                TableKind::Audit => &WIRED_AUDIT,
            };
        }
        match kind {
            TableKind::Fast => &FAST,
            TableKind::Exact => &EXACT,
            TableKind::Audit => &AUDIT,
        }
    }

    fn scalar_seed(machine: &Self::Machine) -> peer::ProfileScalars<PEER> {
        peer::ProfileScalars {
            turns: machine.x.pair.turns,
            board: S32xScalars {
                cooperative: machine.x.cooperative,
                receiver: machine.x.receiver.snapshot(),
                md: machine.m.board.seed(),
                fifo: machine.x.fifo,
                pwm: machine.x.pwm,
                video: machine.x.video.regs,
                integration: machine.m.board.pwm_integration(),
                map: machine.map,
                comm_cycle: machine.comm_cycle,
                pair_comm_cycle: machine.pair_comm_cycle,
                irq_edges: machine.irq_edges,
                sound_cart_end: machine.sound_cart_end,
                m: machine.m.port,
                x: machine.x.port,
                pair: machine.x.pair.state(),
                sdram_fixture: machine.x.sdram_fixture,
                transfers: machine.transfers,
            },
        }
    }

    fn master_rank(machine: &Self::Machine, master: u8) -> u8 {
        if machine.m.board.reverse_rank() {
            u8::MAX - master
        } else {
            master
        }
    }

    fn device_can_stop(_machine: &Self::Machine) -> bool {
        true
    }

    fn run<X: Exec>(machine: &mut Self::Machine, exec: &mut Execution<'_, X>, from: u64) {
        if exec.exact() && machine.x.pair.fast_cartridge_rom {
            exec.stop_device(
                from,
                RenderError::DisabledHacks(
                    VideoHacks::STRICT.with(HackId::X32FastCartridgeRom, true),
                ),
            );
            return;
        }
        machine.m.board.settle_guest_diagnostics(from);
        System::<Self>::run_serial(machine, exec, from);
    }
}

struct MIsland {
    board: MdMachine,
    port: Endpoint<M_MASTERS>,
}

pub(crate) struct XIsland {
    cooperative: cooperative::State,
    receiver: input::Receiver,
    video: video::Video,
    pwm: pwm::Pwm,
    fifo: dreq::Fifo,
    port: Endpoint<X_MASTERS>,
    sdram_fixture: u32,
    pair: pair::Sh2Pair,
}

/// Independent board event inputs. CMD and VRES have dedicated MD sources.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum S32xIrq {
    Pwm,
    Horizontal,
    Vertical,
}

/// Owned composite state. Its expansion slots are dormant at power-on.
pub struct S32xMachine<
    const SCI_LINK: bool = false,
    const GRID: bool = true,
    const PEER: bool = false,
> {
    config: S32xConfig,
    // Only the isolated seam harness enables the synthetic endpoint arbiter.
    fixture_endpoints: bool,
    map: map::Map,
    comm_cycle: top_bus::Transaction,
    pair_comm_cycle: top_bus::Transaction,
    irq_edges: [Option<u64>; 3],
    sound_cart_end: Option<u64>,
    overlay: Box<[u8]>,
    m: MIsland,
    x: XIsland,
    transfers: driver::Transfers,
}

#[derive(Clone, Copy)]
pub struct S32xScalars {
    cooperative: cooperative::State,
    receiver: input::State,
    integration: Option<pwm::Integration>,
    video: video::Registers,
    pwm: pwm::Pwm,
    fifo: dreq::Fifo,
    map: map::Map,
    comm_cycle: top_bus::Transaction,
    pair_comm_cycle: top_bus::Transaction,
    irq_edges: [Option<u64>; 3],
    sound_cart_end: Option<u64>,
    md: MdScalars,
    m: Endpoint<M_MASTERS>,
    x: Endpoint<X_MASTERS>,
    transfers: driver::Transfers,
    sdram_fixture: u32,
    pair: pair::PairState,
}

pod_struct!(S32xScalars {
    1 => md: MdScalars, 2 => m: Endpoint<M_MASTERS>, 3 => x: Endpoint<X_MASTERS>,
    4 => transfers: driver::Transfers, 5 => sdram_fixture: u32, 6 => pair: pair::PairState, 7 => map: map::Map, 8 => comm_cycle: top_bus::Transaction, 9 => pair_comm_cycle: top_bus::Transaction, 10 => sound_cart_end: Option<u64>, 11 => irq_edges: [Option<u64>;3], 12 => fifo: dreq::Fifo, 13 => pwm: pwm::Pwm, 14 => integration: Option<pwm::Integration>, 15 => video: video::Registers, 16 => receiver: input::State, 17 => cooperative: cooperative::State,
});

impl S32xScalars {
    fn valid_pwm(&self, config: &S32xConfig) -> bool {
        let cut = self.pair.edge();
        let r = &self.pair_comm_cycle;
        let mid_read = !r.req().kind.is_write()
            && map::system_long(r.req())
            && r.pending_effect()
                .is_some_and(|end| end >= cut && end.saturating_sub(map::SYSTEM_WORD_TICKS) < cut);
        self.pwm.valid(cut)
            && self.map.sh_read_high.is_some() == mid_read
            && self
                .integration
                .is_none_or(|p| self.md.valid_pwm_audio(&p, &config.md))
    }
    fn valid_cart(&self) -> bool {
        let Some(end) = self.sound_cart_end else {
            return true;
        };
        // The cartridge hold survives data consumption and the shorter
        // MD main-bus overlap, until the Z80 sound cycle retires.
        end >= self.pair.edge()
            && end != u64::MAX
            && self.md.sound_holds_cart_through(end, self.pair.edge())
            && self
                .md
                .cart_cycle()
                .and_then(|r| r.timing().end)
                .is_none_or(|md| md == end)
            && self
                .pair
                .cart_cycle()
                .and_then(|r| r.timing().end)
                .is_none()
    }
}

#[derive(Clone)]
pub struct S32xConfig {
    file: alloc::sync::Arc<file::Configuration>,
    initial_raster: video::IrqRaster,
    initial_phase: video::RasterPhase,
    cooperative: bool,
    fast_cartridge_rom: bool,
    corrected_wdt: bool,
    boot_policy: map::BootPolicy,
    md: <MdMachine as Stateful>::Config,
    boot_len: [u32; 2],
}

impl<const SCI_LINK: bool, const GRID: bool, const PEER: bool> Stateful
    for S32xMachine<SCI_LINK, GRID, PEER>
{
    type Scalars = peer::ProfileScalars<PEER>;
    type Config = S32xConfig;
    const CHUNK: [u8; 4] = *b"SERX";
    const VERSION: u16 = if PEER {
        17
    } else if GRID {
        19
    } else {
        14
    };

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = S32xProfile::<SCI_LINK, GRID, PEER>::scalar_seed(self);
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.x.cooperative = src.cooperative;
        self.x.pair.turns = src.turns;
        self.x.receiver = input::Receiver::from_state(&src.receiver);
        self.irq_edges = src.irq_edges;
        self.map = src.map;
        self.x.fifo = src.fifo;
        self.x.pwm = src.pwm;
        self.x.video.regs = src.video;
        self.x.video.invalidate_calendar();
        if let Some(out) = &mut self.x.video.capture {
            **out = video::Capture::new(src.pair.edge());
        }
        self.m.board.restore_pwm(src.integration);
        self.comm_cycle = src.comm_cycle;
        self.pair_comm_cycle = src.pair_comm_cycle;
        self.sound_cart_end = src.sound_cart_end;
        self.m.board.load_scalars(&src.md);
        self.m.port = src.m;
        self.x.port = src.x;
        self.x.sdram_fixture = src.sdram_fixture;
        self.x.pair.load(&src.pair);
        self.transfers = src.transfers;
    }

    fn validate(s: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        let direct = s.cooperative.active;
        if direct
            && (!config.cooperative
                || !s.cooperative.valid(s.pair.edge())
                || s.comm_cycle != top_bus::Transaction::default()
                || s.pair_comm_cycle != top_bus::Transaction::default()
                || !s.receiver.idle(config.initial_raster, config.initial_phase))
        {
            return Err(StateError::InvalidScalar);
        }
        if GRID
            && !direct
            && (!s
                .receiver
                .valid(s.pair.edge(), s.video.raster_phase(), s.map.irq.fm)
                || (s.receiver.fifo_cause.is_some() && s.fifo.deadline().is_none()))
        {
            return Err(StateError::InvalidScalar);
        }
        // Both boards consume future edges scheduled through submit_irq.
        if s.irq_edges
            .iter()
            .flatten()
            .any(|&at| at < s.pair.edge() || at == u64::MAX || PEER && at % input::QUANTUM != 0)
            || s.map.vres_at.is_some_and(|at| at >= s.pair.edge())
            || s.map.boot_fired & !config.boot_policy.enabled(crate::VideoHacks::STRICT).bits() != 0
            || !s.map.valid()
            || !s.video.valid(s.pair.edge())
            || s.video.half.is_some()
                && (s.pair_comm_cycle.phase() != RecordPhase::Granted
                    || !video::long_vdp(s.pair_comm_cycle.req()))
            || s.pair_comm_cycle.pending_effect().is_some()
                && video::long_vdp(s.pair_comm_cycle.req())
                && s.video.half.is_none()
            || !s.valid_pwm(config)
            || !s.fifo.valid(s.pair.edge())
            || !direct
                && (!s.valid_cart()
                    || !s
                        .md
                        .matches_comm(&s.comm_cycle, s.map.aden, config.boot_policy)
                    || !s.pair.matches_comm(&s.pair_comm_cycle))
        {
            return Err(StateError::InvalidScalar);
        }
        if s.pair.boot_len() != config.boot_len {
            return Err(StateError::Identity);
        }
        MdMachine::validate(&s.md, &config.md)?;
        s.m.validate(0, &s.transfers)?;
        s.x.validate(M_MASTERS, &s.transfers)?;
        if s.pair.sci_link != SCI_LINK {
            return Err(StateError::InvalidScalar);
        }
        if PEER && !s.turns.valid(s.pair.edge()) {
            return Err(StateError::InvalidScalar);
        }
        if direct {
            s.pair.validate_direct(&s.cooperative.turns)?;
        } else {
            pair::Sh2Pair::validate_profile(
                &s.pair,
                PEER.then_some(&s.turns),
                map::CartridgeSlot::Inserted,
            )?;
        }
        s.transfers.validate()
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.m.board.blocks(&mut f);
        self.x.pair.blocks(&mut f);
        self.x.video.pages.iter().for_each(&mut f);
        f(&self.x.video.cram);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.m.board.blocks_mut(&mut f);
        self.x.pair.blocks_mut(&mut f);
        self.x.video.pages.iter_mut().for_each(&mut f);
        f(&mut self.x.video.cram);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        MdMachine::describe_instances(w);
        w.put(b"X32 ");
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        <Endpoint<M_MASTERS> as top_state::Pod>::describe(w);
        <Endpoint<X_MASTERS> as top_state::Pod>::describe(w);
        u32::describe(w);
        pair::PairState::describe(w);
        map::Map::describe(w);
        dreq::Fifo::describe(w);
        pwm::Pwm::describe(w);
        video::Registers::describe(w);
        Option::<pwm::Integration>::describe(w);
        top_bus::Transaction::describe(w);
        top_bus::Transaction::describe(w);
        Option::<u64>::describe(w);
        <[Option<u64>; 3]>::describe(w);
        <driver::Transfers as top_state::Pod>::describe(w);
        if GRID {
            input::State::describe(w);
            if !PEER {
                cooperative::State::describe(w);
            }
        }
        if PEER {
            peer::Turns::describe(w);
        }
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Self::Scalars, mut f: F) {
        MdMachine::scalar_instances(&s.md, &mut f);
        let mut h = top_state::Xxh64::new(0);
        h.put(b"X32 ");
        h.put(&Self::CHUNK);
        s.m.put(&mut h);
        s.x.put(&mut h);
        s.sdram_fixture.put(&mut h);
        s.pair.put(&mut h);
        s.map.put(&mut h);
        s.fifo.put(&mut h);
        s.pwm.put(&mut h);
        s.video.put(&mut h);
        s.integration.put(&mut h);
        s.comm_cycle.put(&mut h);
        s.pair_comm_cycle.put(&mut h);
        s.sound_cart_end.put(&mut h);
        s.irq_edges.put(&mut h);
        s.transfers.put(&mut h);
        if GRID {
            s.receiver.put(&mut h);
            if !PEER {
                s.cooperative.put(&mut h);
            }
        }
        if PEER {
            s.turns.put(&mut h);
        }
        f(*b"X32 ", Self::CHUNK, h.finish());
    }
}

/// Authored diagnostic images, in master/slave order for the SH slots.
pub struct BootFixture {
    pub overlay: Box<[u8]>,
    pub writer: Box<[u8]>,
    pub boot: [Box<[u8]>; 2],
    pub vectors: [Box<[u8]>; 2],
    pub payload: [Box<[u8]>; 2],
}

impl<const LINK: bool, const GRID: bool, const PEER: bool> System<S32xProfile<LINK, GRID, PEER>> {
    /// Saved MD output contract; include in movie/netplay compatibility.
    #[must_use]
    pub const fn audio_projection(&self) -> top_audio::MdProjection {
        self.machine.sys.m.board.audio_projection()
    }

    /// Publish unoccluded MD video, native 32X active dots and mixed PCM at the same cut.
    /// A missing 32X span reports its first unresolved raster or page-end condition.
    /// The source spans are staged only for this call and replayed on an observer stop.
    pub fn run_serial_with_sources<X: Exec>(
        &mut self,
        exec: &mut X,
        target: crate::Time,
        recovery: &mut crate::Slot<S32xMachine<LINK, GRID, PEER>>,
        md: &mut impl top_bus::av::FrameSink,
        mars: &mut impl top_bus::av::FrameSink,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> (
        crate::RunOutcome<<X::Obs as crate::Observer>::Reason>,
        Option<top_bus::AdapterObservation>,
    )
    where
        X::Obs: crate::Rewind,
    {
        self.run_serial_video(exec, target, recovery, &mut (), audio, Some((md, mars)))
    }

    /// Drive the mux once and optionally deliver its two unoccluded inputs at the same cut.
    /// The second return value identifies the first missing MARS source span.
    pub fn run_serial_video<X: Exec>(
        &mut self,
        exec: &mut X,
        target: crate::Time,
        recovery: &mut crate::Slot<S32xMachine<LINK, GRID, PEER>>,
        composite: &mut impl top_bus::av::FrameSink,
        audio: &mut impl top_bus::av::AudioSink,
        layers: Option<(
            &mut dyn top_bus::av::FrameSink,
            &mut dyn top_bus::av::FrameSink,
        )>,
    ) -> (
        crate::RunOutcome<<X::Obs as crate::Observer>::Reason>,
        Option<top_bus::AdapterObservation>,
    )
    where
        X::Obs: crate::Rewind,
    {
        self.machine.sys.x.video.capture = Some(Box::new(video::Capture::new(self.cut().edge)));
        let sys = &mut self.machine.sys;
        if sys.config.cooperative && !X::OBSERVED && !X::STEPPED {
            sys.m.board.begin_mux_output();
        } else {
            sys.m.board.begin_output(crate::MdOutput::default(), true);
        }
        let outcome = self.run_until(exec, target, recovery);
        let hooks = exec.hooks();
        let md = {
            let _audio = hooks.scope(Stage::Mix);
            self.machine
                .sys
                .m
                .board
                .publish_output(&outcome, &mut (), audio)
        };
        let _video = hooks.scope(Stage::Video);
        let end = self.cut().edge;
        let committed = matches!(
            outcome,
            crate::RunOutcome::Reached(_)
                | crate::RunOutcome::Stopped { .. }
                | crate::RunOutcome::DeviceStopped { .. }
                | crate::RunOutcome::UnknownHardware { .. }
        );
        if committed {
            self.machine.sys.x.video.capture_until(end);
        }
        let mars = self.machine.sys.x.video.capture.take();
        let missing = mars
            .zip(md)
            .filter(|_| committed)
            .and_then(|(mars, md)| mars.compose(md, composite, layers));
        (outcome, missing)
    }

    /// Publish this exclusive interval on the mux output and native stereo PCM grid.
    pub fn run_serial_with_sinks<X: Exec>(
        &mut self,
        exec: &mut X,
        target: crate::Time,
        recovery: &mut crate::Slot<S32xMachine<LINK, GRID, PEER>>,
        video: &mut impl top_bus::av::FrameSink,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> crate::RunOutcome<<X::Obs as crate::Observer>::Reason>
    where
        X::Obs: crate::Rewind,
    {
        self.run_serial_video(exec, target, recovery, video, audio, None)
            .0
    }
}

/// Immutable vector overlay and per-CPU boot ROMs supplied by the host.
pub struct S32xFirmware {
    pub overlay: Box<[u8; 256]>,
    pub master: Box<[u8; 2048]>,
    pub slave: Box<[u8; 1024]>,
}

enum SerialBoot {
    Empty,
    Diagnostic(BootFixture),
    Firmware(S32xFirmware),
}

impl<const PEER: bool> System<S32xProfile<false, true, PEER>> {
    #[must_use]
    #[cfg(feature = "native-bench")]
    pub fn benchmark_retirements(&self) -> [u64; 2] {
        self.machine.sys.x.pair.benchmark_retirements()
    }

    #[must_use]
    pub fn md_board(&self) -> Board {
        self.machine.sys.m.board.md_board()
    }

    #[must_use]
    pub fn multitap_bus(&self) -> (bool, usize) {
        self.machine.sys.m.board.multitap_bus_at(self.cut().edge)
    }

    #[must_use]
    pub fn accessory(&self, port: top_io::PortId) -> top_io::Accessory {
        self.machine.sys.m.board.accessory_at(port, self.cut().edge)
    }

    /// Free keyboard FIFO slots, including pending host events at the cut.
    #[must_use]
    pub fn keyboard_capacity(&self, port: top_io::PortId) -> usize {
        self.machine
            .sys
            .m
            .board
            .keyboard_capacity_at(port, self.cut().edge)
    }

    #[must_use]
    pub fn pad_buttons(&self, port: top_io::PortId) -> Option<u16> {
        self.machine
            .sys
            .m
            .board
            .pad_buttons_at(port, self.cut().edge)
    }

    /// # Errors
    /// Rejects invalid submissions to the underlying MD board.
    pub fn submit_input(
        &mut self,
        at: crate::Time,
        port: top_io::PortId,
        event: top_io::Event,
    ) -> Result<(), crate::SubmitError> {
        if at.domain != top_time::DomainId::Md {
            return Err(crate::SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(crate::SubmitError::Past);
        }
        self.machine.sys.m.board.queue_input(at.edge, port, event)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    pub fn set_audio_mix(&mut self, mix: top_audio::MdAudioMix) {
        self.machine.sys.m.board.set_audio_mix(mix);
    }

    /// # Errors
    /// Rejects invalid submissions to the underlying MD board.
    pub fn import_save(&mut self, bytes: &[u8]) -> Result<(), top_cart::CartError> {
        self.machine.sys.m.board.import_save(bytes)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    #[must_use]
    pub fn audio_position(&self) -> u64 {
        self.machine.sys.m.board.audio_position()
    }

    #[must_use]
    pub fn video_columns(&self) -> u8 {
        self.machine.sys.m.board.video_columns_at()
    }

    #[must_use]
    pub fn video_field_rows(&self, parity: crate::av::Parity) -> (u16, u16) {
        self.machine.sys.m.board.video_field_rows_at(parity)
    }

    #[must_use]
    pub fn video_active_area(&self) -> (core::ops::Range<u16>, u16) {
        self.machine.sys.m.board.video_active_area_at()
    }

    #[must_use]
    pub fn video_hacks(&self) -> crate::VideoHacks {
        let sys = &self.machine.sys;
        sys.config
            .boot_policy
            .enabled(sys.m.board.video_hacks_at())
            .with(HackId::X32FastCartridgeRom, sys.config.fast_cartridge_rom)
    }

    #[must_use]
    pub fn fired_boot_hacks(&self) -> u32 {
        self.machine.sys.map.boot_fired
    }

    /// Active timing enhancements and adapter boot hypotheses observed so far.
    #[must_use]
    pub fn reported_adapter_hacks(&self) -> u32 {
        self.fired_boot_hacks()
            | VideoHacks::STRICT
                .with(
                    HackId::X32FastCartridgeRom,
                    self.machine.sys.config.fast_cartridge_rom,
                )
                .bits()
    }

    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        self.machine.sys.m.board.content_hash()
    }

    /// Guest diagnostics retained before the current cut since the last call
    /// (`top_bus::guest`). Derived from bus activity; each kind is reported
    /// once per machine. Observations from execution a restore discarded are
    /// dropped and may be reported again when that execution is replayed.
    pub fn take_guest_diagnostics(&mut self) -> alloc::vec::Vec<top_bus::guest::GuestDiagnostic> {
        let cut = self.cut().edge;
        self.machine.sys.m.board.take_guest_diagnostics(cut)
    }

    /// Collection is on by default. Turning it off never changes emulation.
    pub fn set_guest_diagnostics(&mut self, enabled: bool) {
        self.machine.sys.m.board.set_guest_diagnostics(enabled);
    }

    /// # Panics
    /// Requires the native MD cartridge installed at construction.
    #[must_use]
    pub fn export_save(&self) -> &[u8] {
        self.machine
            .sys
            .m
            .board
            .export_save()
            .expect("native cartridge")
    }

    /// Queue the press and release of the reset button atomically.
    /// # Errors
    /// Refuses invalid times or insufficient queue capacity.
    pub fn submit_soft_reset(&mut self, at: crate::Time) -> Result<(), crate::SubmitError> {
        if at.domain != top_time::DomainId::Md {
            return Err(crate::SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(crate::SubmitError::Past);
        }
        self.machine
            .sys
            .m
            .board
            .queue_soft_reset(at.edge, 132 * u64::from(top_time::M68000_TICKS))?;
        self.debug_admissions = self.debug_admissions.wrapping_add(2);
        Ok(())
    }
    #[must_use]
    pub fn predict_field(&self) -> Option<crate::FieldInterval> {
        self.machine.sys.m.board.predict_field_at(self.cut().edge)
    }

    #[must_use]
    pub fn field_info(&self, index: u64, interval: crate::FieldInterval) -> crate::av::FieldInfo {
        self.machine.sys.m.board.field_info_at(index, interval)
    }

    /// Predicted end of the current MD presentation field on the serial board.
    #[must_use]
    pub fn field_end(&self) -> Option<u64> {
        self.machine.sys.m.board.field_end(self.cut().edge)
    }

    /// Advance the serial board to the earlier of the next field and the
    /// requested cut. Publish the frame hash only after the cut commits.
    #[cfg(feature = "serial-measurement")]
    pub fn run_measurement_field<X: Exec>(
        &mut self,
        exec: &mut X,
        index: u64,
        target: crate::Time,
        recovery: &mut crate::Slot<S32xMachine<false, true, PEER>>,
        scratch: &mut crate::Scratch<S32xMachine<false, true, PEER>>,
        cache: &mut crate::HashCache,
    ) -> crate::RunOutcome<<X::Obs as crate::Observer>::Reason>
    where
        X::Obs: crate::Rewind,
    {
        use crate::RunOutcome;
        let start = self.cut().edge;
        let Some(field) = self.field_end() else {
            return RunOutcome::InvalidTarget;
        };
        let cut = crate::Time::md(target.edge.min(field));
        if target.domain != cut.domain || cut.edge <= start {
            return RunOutcome::InvalidTarget;
        }
        let outcome = self.run_until(exec, cut, recovery);
        if matches!(outcome, RunOutcome::Reached(_)) {
            let hash = match self.state_hash(scratch, cache) {
                Ok(hash) => hash,
                Err(error) => return RunOutcome::StateError(error),
            };
            exec.measurement_frame(crate::measurement::FrameBoundary {
                index,
                start,
                end: cut.edge,
                complete: cut.edge == field,
                state_hash: hash,
            });
        }
        outcome
    }

    /// Restore the pinned diagnostic's synthetic post-release entry.
    ///
    /// # Errors
    /// Rejects any image whose named slot differs from the build manifest.
    pub fn synthetic_boot(
        board: Board,
        cartridge: Box<[u8]>,
        fixture: BootFixture,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        Self::synthetic_boot_wiring(board, cartridge, fixture, instance, false)
    }

    /// Build the diagnostic with the specified master WDT output connection.
    /// # Errors
    /// Rejects an image that differs from the diagnostic manifest.
    pub fn synthetic_boot_wiring(
        board: Board,
        cartridge: Box<[u8]>,
        fixture: BootFixture,
        instance: NonZeroU64,
        corrected_wdt: bool,
    ) -> Result<Self, MdLoadError> {
        use sha2::{Digest, Sha256};
        let manifest = include_str!("../../../../testroms/x32/SHA256SUMS");
        for (name, data) in [
            ("md-cart.bin", &*cartridge),
            ("md-overlay.bin", &*fixture.overlay),
            ("md-writer.bin", &*fixture.writer),
            ("master-boot.bin", &*fixture.boot[0]),
            ("slave-boot.bin", &*fixture.boot[1]),
            ("master-vectors.bin", &*fixture.vectors[0]),
            ("slave-vectors.bin", &*fixture.vectors[1]),
            ("master-payload.bin", &*fixture.payload[0]),
            ("slave-payload.bin", &*fixture.payload[1]),
        ] {
            let line = alloc::format!("{:x}  {name}", Sha256::digest(data));
            if !manifest.lines().any(|entry| entry == line) {
                return Err(MdLoadError::State(StateError::Identity));
            }
        }
        Self::build_serial_config(
            board,
            Image::from_raw(cartridge),
            Box::new([]),
            instance,
            SerialBoot::Diagnostic(fixture),
            corrected_wdt,
            MdOptions::default(),
        )
    }

    /// Construct the serial composition with an MD cartridge and two
    /// held SH-2s. Use the synthetic constructor to install the diagnostic firmware.
    ///
    /// # Errors
    /// Rejects invalid cartridge/firmware, SVP cartridges or an invalid
    /// table/state layout.
    pub fn power_on_serial(
        board: Board,
        cartridge: Box<[u8]>,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        Self::power_on_serial_profile(board, cartridge, tmss_rom, instance)
    }
}

impl<const SCI_LINK: bool, const GRID: bool, const PEER: bool>
    System<S32xProfile<SCI_LINK, GRID, PEER>>
{
    /// Schedule the next eligible raster or PWM source edge for the board encoder.
    /// # Errors
    /// Refuses past or invalid instants and a second pending edge for the same source.
    pub fn submit_irq(
        &mut self,
        source: S32xIrq,
        at: top_time::Time,
    ) -> Result<(), crate::SubmitError> {
        if at.domain != top_time::DomainId::Md || at.edge == u64::MAX {
            return Err(crate::SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(crate::SubmitError::Past);
        }
        let slot = &mut self.machine.sys.irq_edges[source as usize];
        if slot.is_some() {
            return Err(crate::SubmitError::Full);
        }
        let due = if PEER {
            input::boundary(at.edge)
        } else {
            at.edge
        };
        if due == u64::MAX {
            return Err(crate::SubmitError::Invalid);
        }
        *slot = Some(due);
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Queue a front-panel reset edge on the shared MD timebase.
    /// # Errors
    /// Rejects invalid or past times and a full host queue.
    pub fn submit_reset(
        &mut self,
        at: top_time::Time,
        asserted: bool,
    ) -> Result<(), crate::SubmitError> {
        if at.domain != top_time::DomainId::Md || PEER && input::boundary(at.edge) == u64::MAX {
            return Err(crate::SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(crate::SubmitError::Past);
        }
        self.machine.sys.m.board.queue_button(at.edge, asserted)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }
    /// Cold start with a normalized cartridge and the three adapter ROMs.
    /// # Errors
    /// Returns MD cartridge, board, or state construction errors.
    pub fn load_cartridge(
        board: Board,
        image: Image,
        tmss: Box<[u8]>,
        options: MdOptions,
        firmware: S32xFirmware,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        Self::build_serial_config(
            board,
            image,
            tmss,
            instance,
            SerialBoot::Firmware(firmware),
            false,
            options,
        )
    }

    /// Construct the selected SCI board profile with both SH-2s held in reset.
    ///
    /// # Errors
    /// Returns the same cartridge, firmware and layout errors as `power_on_serial`.
    pub fn power_on_serial_profile(
        board: Board,
        cartridge: Box<[u8]>,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        Self::build_serial_config(
            board,
            Image::from_raw(cartridge),
            tmss_rom,
            instance,
            SerialBoot::Empty,
            false,
            MdOptions::default(),
        )
    }

    #[cfg(test)]
    fn build_serial(
        board: Board,
        cartridge: Box<[u8]>,
        tmss: Box<[u8]>,
        instance: NonZeroU64,
        fixture: Option<BootFixture>,
    ) -> Result<Self, MdLoadError> {
        Self::build_serial_config(
            board,
            Image::from_raw(cartridge),
            tmss,
            instance,
            fixture.map_or(SerialBoot::Empty, SerialBoot::Diagnostic),
            false,
            MdOptions::default(),
        )
    }

    #[cfg(test)]
    fn build_serial_wiring(
        board: Board,
        cartridge: Box<[u8]>,
        tmss: Box<[u8]>,
        instance: NonZeroU64,
        fixture: Option<BootFixture>,
        corrected: bool,
    ) -> Result<Self, MdLoadError> {
        Self::build_serial_config(
            board,
            Image::from_raw(cartridge),
            tmss,
            instance,
            fixture.map_or(SerialBoot::Empty, SerialBoot::Diagnostic),
            corrected,
            MdOptions::default(),
        )
    }
    #[allow(clippy::too_many_lines)] // Assemble the configuration and its identity together.
    fn build_serial_config(
        board: Board,
        image: Image,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
        boot: SerialBoot,
        corrected_wdt: bool,
        options: MdOptions,
    ) -> Result<Self, MdLoadError> {
        if PEER && !GRID {
            return Err(MdLoadError::State(StateError::Identity));
        }
        let tables = [TableKind::Fast, TableKind::Exact, TableKind::Audit]
            .map(S32xProfile::<SCI_LINK, GRID, PEER>::table);
        decode::validate::<SCI_LINK>(
            tables,
            md::route_requirements().map_err(MdLoadError::State)?,
            decode::NEVER_REACH,
        )
        .map_err(MdLoadError::State)?;
        // ADR-0012 r4 point 3: decoder/route V1–V6 and W1–W9 validation
        // above precedes admission of the finite private continuation classes.
        // The helper checks decoder/config compatibility only. M empty prefixes
        // introduce no routes/storage declarations: existing table validation
        // applies, and each dynamic receiver/source/deadline is guarded at use.
        // Their independent action/cut audits and binding mutants live in
        // master::drain_latches and x32_serial/x32_pair tests (PR 4 report).
        if !driver::owner_routes_supported() {
            return Err(MdLoadError::State(StateError::InvalidScalar));
        }
        if !pair::private_prefix_decode_classes_supported() {
            return Err(MdLoadError::State(StateError::InvalidScalar));
        }
        let mut video = video::Video::new(board.pal);
        let boot_policy = map::BootPolicy::from_options(options);
        let fast_cartridge_rom = options
            .video_hacks
            .is_some_and(|bits| bits.used(HackId::X32FastCartridgeRom));
        // Adapter-only policy gets its own identity field. Keep the MD VDP profile intact.
        let mut options = options;
        options.video_hacks = options.video_hacks.map(|bits| {
            bits.with(crate::HackId::X32PreEnableComm, false)
                .with(crate::HackId::X32ResetEnable, false)
                .with(HackId::X32FastCartridgeRom, false)
        });
        let (mut board, _) = MdMachine::build(board, image, tmss_rom, &[], options)?;
        let (at, phase) = board.adapter_raster();
        video.sync(at, phase);
        let mut pair = pair::Sh2Pair::new(SCI_LINK, map::CartridgeSlot::Inserted);
        pair.cooperative = PEER;
        let (map, overlay, boot_profile) = match boot {
            SerialBoot::Diagnostic(fixture) => {
                let map = map::Map::enabled(&fixture.overlay);
                board.seed_writer(&fixture.overlay, &fixture.writer);
                pair.install(
                    fixture.boot,
                    fixture.vectors.each_ref().map(AsRef::as_ref),
                    fixture.payload.each_ref().map(AsRef::as_ref),
                );
                (map, fixture.overlay, 1)
            }
            SerialBoot::Empty => (map::Map::POWER, Box::<[u8]>::default(), 0),
            SerialBoot::Firmware(firmware) => {
                let mut map = map::Map::enabled(firmware.overlay.as_slice());
                map.aden = false;
                map.released = false;
                pair.cold_boot([firmware.master, firmware.slave]);
                (map, firmware.overlay as Box<[u8]>, 2)
            }
        };
        let cooperative = GRID && !SCI_LINK && !PEER && boot_profile == 2 && !boot_policy.strict;
        let fast_cartridge_rom = cooperative && fast_cartridge_rom;
        pair.fast_cartridge_rom = fast_cartridge_rom;
        let file = file::Configuration::new::<SCI_LINK, GRID, PEER>(
            pair.boot_media(),
            &overlay,
            boot_profile,
            corrected_wdt,
            boot_policy,
        );
        let receiver = input::Receiver::new(map.irq, video.irq_raster(), video.raster_phase());
        let machine = S32xMachine {
            fixture_endpoints: false,
            config: S32xConfig {
                file: alloc::sync::Arc::new(file),
                initial_raster: video.irq_raster(),
                initial_phase: video.raster_phase(),
                cooperative,
                fast_cartridge_rom,
                corrected_wdt,
                boot_policy,
                md: board.config().clone(),
                boot_len: pair.boot_len(),
            },
            map,
            comm_cycle: top_bus::Transaction::default(),
            pair_comm_cycle: top_bus::Transaction::default(),
            irq_edges: [None; 3],
            sound_cart_end: None,
            overlay,
            m: MIsland {
                board,
                port: Endpoint::new(),
            },
            x: XIsland {
                cooperative: cooperative::State::default(),
                receiver,
                video,
                pwm: pwm::Pwm::POWER,
                fifo: dreq::Fifo::POWER,
                port: Endpoint::new(),
                sdram_fixture: 0,
                pair,
            },
            transfers: driver::Transfers::new(),
        };
        let identity = machine.config.fingerprint();
        let behaviour_epoch = if machine.config.cooperative {
            40
        } else if PEER {
            39
        } else if GRID {
            38
        } else {
            37
        };
        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint: identity,
                behaviour_epoch,
                tables: tables[0].fingerprint(),
                continuations: &md::continuation_identity(),
                host_event_capacity: md::HOST_CAPACITY,
            },
        )
        .map(Self::new)
        .map_err(MdLoadError::State)
    }
}

/// A continuation stays in its own island while the request is held by
/// the driver. The next local entry consumes its receipt by retry token.
#[derive(Clone, Copy)]
struct Endpoint<const N: usize> {
    queued: [Option<CycleReq>; N],
    // Fixture requests are encoded with edge zero until the first receipt.
    follow_up: [Option<CycleReq>; N],
    blocked: [Option<u32>; N],
    result: [Option<u32>; N],
    latch: u32,
}

impl<const N: usize> Pod for Endpoint<N> {
    const WIRE_LEN: usize =
        4 + 2 * <[Option<CycleReq>; N]>::WIRE_LEN + 2 * <[Option<u32>; N]>::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        self.queued.put(w);
        self.follow_up.put(w);
        self.blocked.put(w);
        self.result.put(w);
        self.latch.put(w);
    }

    fn get<R: top_state::Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.queued.get(r)?;
        self.follow_up.get(r)?;
        self.blocked.get(r)?;
        self.result.get(r)?;
        self.latch.get(r)
    }

    fn describe<W: Put>(w: &mut W) {
        <[Option<CycleReq>; N]>::describe(w);
        <[Option<CycleReq>; N]>::describe(w);
        <[Option<u32>; N]>::describe(w);
        <[Option<u32>; N]>::describe(w);
        u32::describe(w);
    }
}

impl<const N: usize> Endpoint<N> {
    const fn new() -> Self {
        Self {
            queued: [None; N],
            follow_up: [None; N],
            blocked: [None; N],
            result: [None; N],
            latch: 0,
        }
    }

    fn frontiers(&self) -> [u64; N] {
        self.queued
            .map(|req| req.map_or(u64::MAX, |req| req.request.edge))
    }

    fn run(
        &mut self,
        limits: [u64; N],
        reverse: bool,
        port: &mut impl MdExt,
        mut on_post: impl FnMut(),
    ) {
        while let Some((i, req)) = self
            .queued
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(i, req)| req.map(|req| (i, req)))
            .filter(|(i, req)| req.request.edge < limits[*i])
            .min_by_key(|(_, req)| (req.request.edge, rank(req.master, reverse)))
        {
            assert_eq!(port.post_crossing(req), Some(Access::Posted));
            self.queued[i] = None;
            self.blocked[i] = Some(req.seq);
            on_post();
        }
    }

    fn resume(&mut self, offset: usize, receipt: driver::Receipt) {
        let index = usize::from(receipt.req.master) - offset;
        assert_eq!(self.blocked[index], Some(receipt.req.seq));
        self.blocked[index] = None;
        self.result[index] = Some(receipt.cycle.data);
        if let Some(mut req) = self.follow_up[index].take() {
            req.request.edge = receipt.cycle.end;
            self.queued[index] = Some(req);
        }
    }

    fn validate(&self, offset: usize, transfers: &driver::Transfers) -> Result<(), StateError> {
        for (i, (queued, blocked)) in self.queued.iter().zip(self.blocked).enumerate() {
            let tx = &transfers.records[offset + i];
            if blocked != (tx.phase() != RecordPhase::Idle).then(|| tx.req().seq)
                || queued.is_some_and(|req| {
                    blocked.is_some()
                        || usize::from(req.master) != offset + i
                        || decode::route(&req).is_none()
                        || !decode::start_fits(req.request.edge)
                })
                || self.follow_up[i].is_some_and(|req| {
                    let active = blocked.or_else(|| queued.map(|req| req.seq));
                    active.is_none()
                        || active == Some(req.seq)
                        || usize::from(req.master) != offset + i
                        || req.request.edge != 0
                        || decode::route(&req).is_none()
                })
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
}

const fn rank(master: u8, reverse: bool) -> u8 {
    if reverse { u8::MAX - master } else { master }
}

/// The waiting beat starts on the first CPU clock edge at or after release.
/// ADR-0002 §4.1 (2026-12-03 clarification) counts the eight clocks from that
/// edge. U-0332 tracks the undocumented 32X cartridge hand-over timing.
pub(crate) fn cart_ready_edge(select: u64, period: u64) -> u64 {
    select.div_ceil(period).saturating_mul(period)
}

#[cfg(test)]
#[path = "../../tests/support/x32_serial.rs"]
mod tests;
