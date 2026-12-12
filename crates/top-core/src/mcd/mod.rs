// SPDX-License-Identifier: MPL-2.0
//! Mega CD serial composition. The MD island posts expansion cycles
//! by value. Only the CD island resolves those cycles against the gate array.
mod bios;
mod bram;
#[cfg(test)]
use crate::cdrom as ecc;
pub use bios::{
    CD_BIOS_LEN, CD_BOOT_NONSTRICT_PROFILE, CdBios, CdBiosError, CdBiosIdentity, CdBiosStatus,
    CdCartridgeConflict, CdLoadError, CdModel, CdRegion, MSU_MD_NONSTRICT_PROFILE, Mode1Config,
    Mode2Config, check_cartridge_conflict,
};
pub use bram::{CD_BRAM_LEN, CdBramError};
mod cdc;
mod cdd;
pub use cdd::{CdMedia, CdSector, CdToc, CdTrack, Frame, FrameSource, MediaFault, SectorKind};
mod file;
pub use file::CdFileTools;
mod gate;
mod graphics;
mod pcm;
pub use pcm::CONTRACT_VERSION as PCM_CONTRACT_VERSION;
mod play;
pub(crate) use play::CdPlayView;
mod sub;
mod word;
pub use word::WordRamProfile;

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::{
    cmp::Ordering,
    num::{NonZeroU32, NonZeroU64},
};
use sha2::{Digest, Sha256};
use top_bus::{CycleReq, Timing, Transaction};
use top_m68000::M68000;
use top_state::{MachineIdentity, MemBlock, Pod, Put, StateError, Stateful, Synced, pod_struct};
use top_time::DriveClock;
use top_time::{ClockDef, DomainId, DomainTimebase, Epoch, M68000_TICKS, Ratio, Time, Timebase};

use crate::{
    Board, Composition, Exec, Execution, MdLoadError, MdMachine, MdOptions, MdScalars,
    ResourceTable, SubmitError, System, TableKind,
    cartridge::{CartError, Format, Image},
    md,
};
pub use gate::Unknown;
use gate::{Gate, Port};
use sub::{CLOCK, CONFIG, Island, Lines, cd};

impl From<Unknown> for crate::RunFault {
    fn from(unknown: Unknown) -> Self {
        Self::UnknownHardware(unknown.evidence())
    }
}

pub(crate) const SUB_PERIOD: u32 = CLOCK.period.get();

const CDC_DMA: u8 = 4;

const BEHAVIOUR_EPOCH: u32 = 26;
// DomainTimebase exposes the CD epoch only; MD is its fixed reference domain.
const MD_EPOCH: Epoch = Epoch::new(0, 0, 1, 1, 0).unwrap();

pub(crate) const MD: ClockDef = ClockDef {
    domain: DomainId::Md,
    period: NonZeroU32::MIN,
    phase: 0,
    cost: Ratio::IDENTITY,
};
/// Expansion decode selected by the physical cartridge slot (cd-boot.md §1).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Boot {
    Cartridge,
    Disc,
}
impl Boot {
    pub(crate) const fn base(self) -> u32 {
        match self {
            Self::Cartridge => 0x40_0000,
            Self::Disc => 0,
        }
    }
    fn put_identity(self, w: &mut impl Put) {
        w.put(match self {
            Self::Cartridge => b"MCD-MODE1",
            Self::Disc => b"MCD-MODE2",
        });
        // Preserve the established Mode 1 fingerprint and bind Mode 2's base.
        if self == Self::Disc {
            self.base().put(w);
        }
    }
    const fn profile(self) -> &'static str {
        match self {
            Self::Cartridge => MSU_MD_NONSTRICT_PROFILE,
            Self::Disc => CD_BOOT_NONSTRICT_PROFILE,
        }
    }
    pub(crate) const fn is_bios_aperture(self, a: u32) -> bool {
        self.base() <= a && a < self.base() + 0x20_0000 && a & 0x20000 == 0
    }
    pub(crate) const fn word_ram(self, a: u32) -> bool {
        self.base() + 0x20_0000 <= a && a < self.base() + 0x40_0000
    }
    pub(crate) const fn selects(self, a: u32) -> bool {
        matches!(a, 0xa1_2000..=0xa1_20ff)
            || self.word_ram(a)
            || (self.base() <= a
                && a < self.base() + 0x20_0000
                && (a & 0x20000 != 0 || matches!(a & 0x3ffff, 0x70..=0x73)))
    }
}
#[derive(Default)]
pub(crate) struct Window {
    pub post: Option<(CycleReq, u32)>,
    pub grant: Option<(CycleReq, Timing)>,
    pub effects: [Option<(CycleReq, u16)>; 3],
}

#[derive(Clone, Copy)]
struct Crossing {
    cycle: Transaction,
    address: u32,
    select: u64,
    dtack: u64,
    word: word::Mode,
}
pod_struct!(Crossing {1 => cycle:Transaction, 2 => address:u32, 3 => select:u64, 4 => dtack:u64, 5 => word:word::Mode});

impl Crossing {
    fn idle() -> Self {
        Self {
            cycle: Transaction::default(),
            address: 0,
            select: 0,
            dtack: 0,
            word: word::Mode::POWER,
        }
    }

    fn for_address(
        time: &DomainTimebase,
        master: u8,
        at: u64,
        address: u32,
        profile: WordRamProfile,
        boot: Boot,
    ) -> (u64, u64) {
        let edges = Self::release_edges(time, master, Time::md(at));
        if boot.word_ram(address) {
            Self::release_edges(time, master, cd(profile.select(edges.0)))
        } else {
            edges
        }
    }

    /// The gate-array arbiter starts on or after release. The master that
    /// already owns its initiating bus samples DTACK strictly after the drive.
    fn release_edges(time: &DomainTimebase, master: u8, released: Time) -> (u64, u64) {
        let arbiter = ClockDef {
            period: NonZeroU32::MIN,
            ..CLOCK
        };
        let requester = ClockDef {
            period: NonZeroU32::new(match master {
                0 => 21,
                1 => 45,
                _ => 1,
            })
            .unwrap(),
            ..MD
        };
        let select = time.align_up(&arbiter, released);
        (select, time.align_after(&requester, cd(select)))
    }
}

/// Drive-side continuation. The byte and sample streams share one head.
#[derive(Clone, Copy)]
struct Stream {
    pos: u32,
    index: u16,
    next: Option<u64>,
    audio: bool,
    gain: u16,
    held: [i16; 2],
    fade: Option<u64>,
}
pod_struct!(Stream {1=>pos:u32,2=>index:u16,3=>next:Option<u64>,4=>audio:bool,5=>gain:u16,6=>held:[i16;2],7=>fade:Option<u64>});
impl Stream {
    const fn power() -> Self {
        Self {
            pos: 0,
            index: 0,
            next: None,
            audio: false,
            gain: 1024,
            held: [0; 2],
            fade: None,
        }
    }
}

/// Mega Drive with a Mega CD attached, in cartridge-boot or disc-boot mode.
pub struct MdCd;

#[derive(Clone)]
pub struct CdConfig {
    boot: Boot,
    drive: DriveClock,
    toc: Arc<CdToc>, // Empty timeline used when no disc is inserted.
    discs: Vec<Arc<CdToc>>,
    disc_set_digest: [u8; 32],
    bios: CdBios,
    md: <MdMachine as Stateful>::Config,
    epoch: Epoch,
    strict: bool,
    word: WordRamProfile,
}
impl CdConfig {
    fn media(&self, inserted: Option<u32>) -> &CdToc {
        inserted
            .and_then(|i| self.discs.get(i as usize))
            .unwrap_or(&self.toc)
    }
}
pub struct CdMachine {
    md: MdMachine,
    c: Island,
    config: CdConfig,
    next_sub: u64,
    dma_latch: u16,
    crossings: [Crossing; 3],
    // Host-only: never serialized or hashed; every cut/load refetches on demand.
    frame_cache: Option<(u32, Frame)>,
    // Host event has no execution observer; deliver its stem at the next run.
    pending_cdda_mute: Option<Time>,
}

#[derive(Clone, Copy)]
pub struct CdScalars {
    md: MdScalars,
    cpu: top_m68000::Scalars,
    board: BoardScalars,
}
#[derive(Clone, Copy)]
struct BoardScalars {
    bram_generation: u64,
    inserted: Option<u32>,
    stream: Stream,
    cdc: cdc::Cdc,
    pcm: pcm::Pcm,
    pcm_input: top_audio::PcmInput,
    cdda_input: top_audio::PcmInput,
    cdd: cdd::Cdd,
    drive_epoch: Epoch,
    lines: Lines,
    gate: Gate,
    cycle: Transaction,
    next_sub: u64,
    dma_latch: u16,
    crossings: [Crossing; 3],
    epoch: Epoch,
}
pod_struct!(CdScalars {1 => md:MdScalars, 2 => cpu:top_m68000::Scalars, 3 => board:BoardScalars});
pod_struct!(BoardScalars {1 => lines:Lines, 2 => gate:Gate, 3 => cycle:Transaction, 4 => next_sub:u64, 5 => crossings:[Crossing;3], 6 => epoch:Epoch, 7 => dma_latch:u16, 8 => cdd:cdd::Cdd, 9 => drive_epoch:Epoch,10=>cdc:cdc::Cdc,11=>pcm:pcm::Pcm,12=>stream:Stream,13=>pcm_input:top_audio::PcmInput,14=>bram_generation:u64,15=>cdda_input:top_audio::PcmInput,16=>inserted:Option<u32>});

pub(crate) fn describe(seed: u64) -> u64 {
    top_state::xxh64(seed, b"MdCd-line-slice-v1")
}
const ROWS: usize = crate::Resource::CdSubBus as usize + 1;
const EXACT: ResourceTable = ResourceTable::exact::<6, ROWS>(describe);
pub(crate) const FAST: ResourceTable = ResourceTable {
    touchers: &{
        use crate::Resource;
        let mut rows = [0; ROWS];
        rows[Resource::Main as usize] = 7;
        rows[Resource::Sound as usize] = 3;
        rows[Resource::Bridge as usize] = 3;
        rows[Resource::Board as usize] = 3;
        rows[Resource::Vdp as usize] = 3;
        rows[Resource::CdPrgRam as usize] = 31;
        rows[Resource::Comm as usize] = 31;
        rows[Resource::AdapterControl as usize] = 31;
        rows[Resource::CdWordRam as usize] = 31 | (1 << graphics::MASTER);
        rows[Resource::CdSubBus as usize] = 0x18 | (1 << graphics::MASTER);
        rows
    },
    influencers: [63; 8],
    global: false,
    x32_cart_trace: false,
    audit: false,
    describe,
};
const _: () = assert!(FAST.closed(6) && EXACT.closed(6));
const AUDIT: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    ..FAST
};

impl Composition for MdCd {
    type Machine = CdMachine;
    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast => &FAST,
            TableKind::Exact => &EXACT,
            TableKind::Audit => &AUDIT,
        }
    }
    fn master_rank(machine: &CdMachine, master: u8) -> u8 {
        crate::Md::master_rank(&machine.md, master)
    }
    fn device_can_stop(_machine: &Self::Machine) -> bool {
        true
    }
    fn reference_bounds(m: &CdMachine, from: Time, target: Time) -> Option<(u64, u64)> {
        let t = DomainTimebase::with_drive(m.config.epoch, m.config.drive);
        (t.is_live(from) && t.is_live(target) && t.cmp(from, target) != Ordering::Greater)
            .then(|| (t.align_up(&MD, from), t.align_up(&MD, target)))
    }
    fn scalar_seed(m: &CdMachine) -> CdScalars {
        CdScalars {
            md: m.md.seed(),
            cpu: m.c.cpu_image(),
            board: BoardScalars {
                inserted: m.c.inserted,
                stream: m.c.stream,
                cdc: m.c.cdc,
                pcm: m.c.pcm,
                bram_generation: m.c.bram_generation,
                pcm_input: m.md.pcm_input(),
                cdda_input: m.md.cdda_input(),
                cdd: m.c.cdd,
                drive_epoch: m.config.drive.0,
                lines: m.c.lines,
                gate: m.c.gate,
                cycle: m.c.cycle,
                next_sub: m.next_sub,
                dma_latch: m.dma_latch,
                crossings: m.crossings,
                epoch: m.config.epoch,
            },
        }
    }
    fn run_interval<X: Exec>(
        m: &mut CdMachine,
        exec: &mut Execution<'_, X>,
        from: u64,
        target: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        m.frame_cache = None;
        m.advance(exec, from, target)
    }
    fn run<X: Exec>(m: &mut CdMachine, exec: &mut Execution<'_, X>, from: u64) {
        m.advance(exec, from, Time::md(exec.target))
            .expect("use domain-qualified CD entry");
    }
}

fn observe<X: Exec>(
    exec: &mut Execution<'_, X>,
    req: &CycleReq,
    at: Time,
    sampled: u32,
    order: u8,
) {
    let mut events = exec.cd_events();
    if events.observed() {
        let storage = if (matches!(req.master, sub::SUB | graphics::MASTER)
            && matches!(req.addr & 0xfffff, 0x80000..=0xdffff))
            || (req.master != sub::SUB
                && req.addr < 0x80_0000
                && matches!(req.addr & 0x3f_ffff, 0x20_0000..=0x3f_ffff))
        {
            crate::Storage::CdWordRam
        } else if req.addr & 0xf_ffff < 0x80000 && (req.master == sub::SUB || req.addr < 0xa0_0000)
        {
            crate::Storage::CdPrgRam
        } else {
            crate::Storage::CdRegisters
        };
        events.apply(
            storage,
            &top_bus::Apply {
                source: top_bus::SourceId::Master(req.master),
                class: if req.kind.is_write() {
                    top_bus::Class::Change
                } else {
                    top_bus::Class::Sample
                },
                at,
                order,
                addr: req.addr,
                written: req.data,
                sampled,
                status: top_bus::CycleStatus::Ok,
            },
        );
    }
}

impl CdMachine {
    fn main_effect(&mut self, crossing: Crossing, edge: u64, iack: bool) -> Result<u16, Unknown> {
        let req = CycleReq {
            addr: crossing.address,
            ..*crossing.cycle.req()
        };
        match req.addr {
            0xa1_2000..=0xa1_20ff => {
                let offset = req.addr & 0x3e;
                if matches!(offset, 4 | 8) {
                    return self
                        .c
                        .cdc
                        .register(Port::Main, offset, &req, edge, self.config.strict);
                }
                if self.config.strict
                    && self.c.gate.graphics.active()
                    && req.kind.is_write()
                    && (offset == 0 && req.strobes().1 && req.data & 1 == 0
                        || offset == 2
                            && req.strobes().1
                            && req.data & 2 != 0
                            && !self.c.gate.word.main_blocked())
                {
                    return Err(if offset == 0 {
                        Unknown::GraphicsLatches
                    } else {
                        Unknown::WordRam
                    });
                }
                if self.config.strict
                    && req.kind.is_write()
                    && offset == 0
                    && let Some(reason) = self.c.gate.control_edge(
                        &req,
                        self.c.cycle.pending_effect().is_some(),
                        iack,
                    )
                {
                    return Err(reason);
                }
                if req.kind.is_write() {
                    self.c.gate.main_write(&req, edge);
                }
                self.c.gate.register(Port::Main, offset, &req, edge)
            }
            address if self.config.boot.word_ram(address) => {
                let dma = req.master == crate::MasterSlot::MdVdpDma as u8;
                if self.config.strict
                    && crossing.select
                        != Crossing::release_edges(
                            &DomainTimebase::with_drive(self.config.epoch, self.config.drive),
                            req.master,
                            Time::md(crossing.cycle.timing().grant),
                        )
                        .0
                {
                    return Err(Unknown::Refresh);
                }
                // A view change between grant and effect races the access,
                // including a denied write that RET=1 would have admitted.
                if self.config.strict && (dma || !self.c.gate.word.same_view(crossing.word)) {
                    return Err(Unknown::WordRam);
                }
                if crossing.word.main_blocked() {
                    if self.config.strict && !req.kind.is_write() {
                        return Err(Unknown::WordRam);
                    }
                    return Ok(0);
                }
                let value = crossing.word.access(Port::Main, &req, &mut self.c.word)?;
                Ok(if dma {
                    core::mem::replace(&mut self.dma_latch, value)
                } else {
                    value
                })
            }
            address if address & 0x20000 == 0 => {
                if req.kind.is_write() {
                    Ok(0)
                } else if address & 2 == 0 {
                    if self.config.strict
                        && (self.config.boot == Boot::Cartridge
                            || self.config.bios.word(0x70) != 0xffff)
                    {
                        return Err(Unknown::VectorLane);
                    }
                    // cd-boot.md §2: strict disc boot is settled when both
                    // vector-high models return the bound ROM word $FFFF.
                    Ok(self.config.bios.word(0x70))
                } else {
                    self.c.gate.register(Port::Main, 6, &req, edge)
                }
            }
            _ => self.c.gate.prg(Port::Main, &req, &mut self.c.ram),
        }
    }

    fn main_window<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        mut at: u64,
        mut limit: u64,
        window: &mut Window,
    ) -> u64 {
        loop {
            let bios = &self.config.bios;
            exec.md_window(at, limit, |exec, from| {
                at = self.md.run_cd(exec, from, window, bios, self.config.boot);
            });
            let Some((req, address)) = window.post.take() else {
                return at;
            };
            #[cfg(feature = "serial-measurement")]
            if X::MEASURE {
                exec.exec
                    .cd_measurement(Time::md(at), crate::measurement::CdWork::MainPost);
            }
            let (mut timing, charged) = self.md.cd_timing(&req, at);
            let time = DomainTimebase::with_drive(self.config.epoch, self.config.drive);
            let (mut select, mut dtack) = Crossing::for_address(
                &time,
                req.master,
                at,
                address,
                self.config.word,
                self.config.boot,
            );
            if self.config.boot.word_ram(address)
                && !self.c.gate.word.main_blocked()
                && let Some(end) = self.c.gate.graphics.occupied_until()
                && select < end
            {
                (select, dtack) =
                    Crossing::release_edges(&time, req.master, cd(self.config.word.select(end)));
            }
            // A known target release can be priced at grant without a second post.
            if let Some(effect) = timing.effect
                && dtack > effect
            {
                let stretch = dtack - effect;
                timing.effect = Some(dtack);
                timing.end = timing.end.map(|end| end.saturating_add(stretch));
                if let top_bus::SampleAt::At(edge) = timing.sample {
                    timing.sample = top_bus::SampleAt::At(edge.saturating_add(stretch));
                }
            }
            let mut cycle = Transaction::posted(req);
            assert!(cycle.grant(0, timing, charged));
            self.crossings[usize::from(req.master)] = Crossing {
                cycle,
                address,
                select,
                dtack,
                word: self.c.gate.word,
            };
            window.grant = Some((req, timing));
            limit = at + 1;
        }
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)] // Resolve both ports in rank order at one instant.
    fn settle<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        t: &DomainTimebase,
        at: Time,
        md_at: u64,
        sub_due: bool,
        main_due: bool,
        window: &mut Window,
    ) -> Result<(), (Time, crate::RunFault)> {
        let cdda_before = self.c.stream.held;
        let owned = self.c.gate.word.main_blocked();
        let sub_effect = sub_due && self.c.cycle.pending_effect() == Some(at.edge);
        let sub_req = *self.c.cycle.req();
        let sub_rank = MdCd::master_rank(self, sub::SUB);
        let mut sub_change =
            sub_effect && (sub_req.kind.is_write() || sub_req.kind == top_bus::CycleKind::Iack);
        if sub_effect && !sub_change {
            self.c
                .effect(exec, at.edge, self.config.strict, sub_rank, &self.config)
                .map_err(|why| (at, why.into()))?;
        }
        if self.config.strict
            && sub_effect
            && self.c.gate.deadline() == Some(at.edge)
            && (sub_req.kind == top_bus::CycleKind::Iack
                || matches!(sub_req.addr & 0xf_ffff, 0xf8030..=0xf8033))
        {
            return Err((at, Unknown::TimerPhase.into()));
        }
        let md_time = Time::md(md_at);
        for write in [false, true] {
            if write && sub_change && self.md.reverse_rank() {
                self.c
                    .effect(exec, at.edge, self.config.strict, sub_rank, &self.config)
                    .map_err(|why| (at, why.into()))?;
                sub_change = false;
            }
            if !main_due {
                continue;
            }
            for i in 0..3 {
                let cross = self.crossings[i];
                let req = cross.cycle.req();
                if cross.cycle.pending_effect() != Some(md_at) || req.kind.is_write() != write {
                    continue;
                }
                let offset = cross.address & 0x3e;
                if self.config.strict
                    && sub_effect
                    && (0xa1_2000..=0xa1_20ff).contains(&cross.address)
                    && (0x0e..=0x2e).contains(&offset)
                    && (0xf8000..=0xf81ff).contains(&(sub_req.addr & 0xf_ffff))
                    && sub_req.addr & 0x1fe == offset
                    && sub_req.kind.is_write() != write
                {
                    return Err((md_time, Unknown::MailboxRace.into()));
                }
                let oscillator = ClockDef {
                    period: NonZeroU32::MIN,
                    ..CLOCK
                };
                let edge = t.align_after(&oscillator, md_time).saturating_sub(1);
                let value = self
                    .main_effect(
                        cross,
                        edge,
                        sub_effect
                            && sub_req.kind == top_bus::CycleKind::Iack
                            && (sub_req.addr >> 1) & 7 == 2,
                    )
                    .map_err(|why| (md_time, why.into()))?;
                observe(
                    exec,
                    &CycleReq {
                        addr: cross.address,
                        ..*req
                    },
                    md_time,
                    u32::from(value),
                    MdCd::master_rank(self, req.master),
                );
                window.effects[i] = Some((*req, value));
                self.crossings[i] = Crossing::idle();
                #[cfg(feature = "serial-measurement")]
                if X::MEASURE {
                    exec.exec
                        .cd_measurement(md_time, crate::measurement::CdWork::Resolver);
                }
            }
        }
        if sub_change {
            self.c
                .effect(exec, at.edge, self.config.strict, sub_rank, &self.config)
                .map_err(|why| (at, why.into()))?;
        }
        if self.c.stream.held != cdda_before {
            self.md
                .change_cdda(at.edge, self.config.epoch, self.c.stream.held);
            self.publish_cdda(exec, self.config.drive.align_up(*t, at));
        }
        let release = if main_due { md_time } else { at };
        if !owned && self.c.gate.word.main_blocked() {
            self.c
                .gate
                .graphics
                .release(t.align_up(&graphics::OSCILLATOR, release));
        }
        self.wake_word(t, release)?;
        if main_due && !sub_due {
            self.c.drive_ipl(t, md_time);
        }
        Ok(())
    }

    fn wake_word(
        &mut self,
        t: &DomainTimebase,
        release: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        let cycle = &mut self.c.cycle;
        if cycle.phase() != top_bus::RecordPhase::Granted || cycle.timing().end.is_some() {
            return Ok(());
        }
        if self.config.strict && (!self.c.gate.released || self.c.gate.requested) {
            return Err((release, Unknown::WordRam.into()));
        }
        if self.c.gate.word.sub_wait(cycle.req().addr) {
            return Ok(());
        }
        if self.config.strict {
            return Err((release, Unknown::WordRam.into()));
        }
        // The arbiter first sees the release on its own grid. The holder
        // samples the drive strictly later, retaining its original /AS.
        let oscillator = ClockDef {
            period: NonZeroU32::MIN,
            ..CLOCK
        };
        let arb = self.config.word.select(
            t.align_up(&oscillator, release)
                .max(self.c.gate.graphics.occupied_until().unwrap_or(0)),
        );
        let base_end = cycle
            .timing()
            .grant
            .saturating_add(4 * u64::from(cycle.charged()));
        let end = t.align_after(&CLOCK, cd(arb)).max(base_end);
        self.c.lines.arbitration = Some(arb);
        self.c.lines.word_mode = self.c.gate.word;
        assert!(cycle.resolve_open(end, end, top_bus::SampleAt::None));
        Ok(())
    }

    fn step_sub<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        t: &DomainTimebase,
        at: Time,
        port_state: (bool, bool),
    ) -> Result<(), (Time, crate::RunFault)> {
        self.c.gate.tick(at.edge);
        self.c.drive_ipl(t, at);
        // A receiver samples changes strictly after their drive.
        let current = (self.c.gate.released, self.c.gate.requested);
        (self.c.gate.released, self.c.gate.requested) = port_state;
        let stamp_end = self.c.gate.graphics.occupied_until();
        self.c.step(t, at.edge, exec, self.config.word);
        if self.config.strict
            && stamp_end.is_some()
            && self.c.cycle.phase() == top_bus::RecordPhase::Granted
            && self.c.cycle.timing().grant == at.edge
            && self
                .c
                .lines
                .arbitration
                .is_some_and(|select| Some(select) >= stamp_end)
        {
            return Err((at, Unknown::WordRam.into()));
        }
        (self.c.gate.released, self.c.gate.requested) = current;
        if self.config.strict
            && self.c.cycle.phase() == top_bus::RecordPhase::Granted
            && self.c.cycle.timing().end.is_none()
            && !self.c.cycle.req().kind.is_write()
        {
            return Err((at, Unknown::WordRam.into()));
        }
        self.next_sub = self.next_sub.saturating_add(4);
        Ok(())
    }

    fn main_limit(&self, t: DomainTimebase, md_at: u64, target: u64, window: &Window) -> u64 {
        let mut limit = t.align_up(&MD, cd(self.next_sub)).min(target);
        // Publish each native DAC change before the MD window crosses it,
        // so the output box includes its exact fractional hold duration.
        // drive_before is exclusive: a grid tick on the drive edge closes
        // the preceding hold interval. Split at the first MD tick strictly
        // after the drive edge, even between consecutive Sub entries.
        if let Some(edge) = self.drive_deadline() {
            let ceiling = self.config.drive.md_ceiling(edge);
            let equal = self.config.drive.compare(edge, t, Time::md(ceiling)) == Ordering::Equal;
            limit = limit.min(ceiling.saturating_add(u64::from(equal)).max(md_at + 1));
        }
        if let Some(edge) = self.stamp_deadline() {
            limit = limit.min(t.align_up(&MD, cd(edge)));
        }
        for crossing in &self.crossings {
            if let Some(effect) = crossing.cycle.pending_effect() {
                limit = limit.min(effect);
            }
        }
        if window.effects.iter().any(Option::is_some) {
            limit = md_at + 1;
        }
        limit
    }

    #[allow(clippy::too_many_lines)] // Serial resolver loop with Play line-slice dispatch.
    fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        mut md_at: u64,
        target: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        if !self.config.strict
            && !exec.exact()
            && !X::OBSERVED
            && !X::STEPPED
            && !X::COUNTED
            && !exec.audit()
        {
            #[cfg(feature = "serial-measurement")]
            let measure = X::MEASURE;
            #[cfg(not(feature = "serial-measurement"))]
            let measure = false;
            if !measure {
                return self.advance_play(exec, md_at, target);
            }
        }
        self.publish_pending_cdda(exec);
        let t = DomainTimebase::with_drive(self.config.epoch, self.config.drive);
        let cd_limit = t.align_up(&CLOCK, target);
        let mut window = Window::default();
        loop {
            let stamp = self
                .stamp_deadline()
                .filter(|&edge| t.cmp(cd(edge), target).is_lt());
            let stamp_md = stamp.map_or(u64::MAX, |edge| t.align_up(&MD, cd(edge)));
            if self.next_sub >= cd_limit && md_at >= exec.target && stamp.is_none() {
                break;
            }
            if !exec.exact() && self.c.gate.drive_irq == 0 && self.c.can_skip() {
                let skip_pcm =
                    !X::OBSERVED && self.c.pcm.quiescent() && self.md.pcm_input().quiescent();
                let deadline = self
                    .c
                    .gate
                    .deadline()
                    .into_iter()
                    .chain(self.c.cdc.next)
                    .chain(self.c.cdc.grant)
                    .chain((!skip_pcm).then_some(self.c.pcm.next))
                    .min()
                    .unwrap_or(u64::MAX);
                let limit = self
                    .crossings
                    .iter()
                    .filter_map(|c| c.cycle.pending_effect())
                    .min()
                    .unwrap_or(u64::MAX)
                    .min(t.align_up(&MD, cd(deadline)))
                    // Leave the last MD tick before a drive deadline to the
                    // resolver; a Sub sampling edge can lie inside that tick.
                    .min(self.drive_deadline().map_or(u64::MAX, |edge| {
                        self.config.drive.md_ceiling(edge).saturating_sub(1)
                    }))
                    .min(stamp_md)
                    .min(exec.target);
                if md_at < limit {
                    md_at = self.main_window(exec, md_at, limit, &mut window);
                    if exec.device_stop.is_some() {
                        break;
                    }
                    let to = t
                        .align_up(&CLOCK, Time::md(md_at))
                        .min(cd_limit)
                        .min(deadline)
                        .min(stamp.map_or(u64::MAX, |edge| t.align_up(&CLOCK, cd(edge))));
                    self.skip_sub_to(&t, to, skip_pcm);
                    continue;
                }
            }
            let at = cd(stamp.map_or(self.next_sub, |edge| edge.min(self.next_sub)));
            #[cfg(feature = "serial-measurement")]
            if X::MEASURE {
                exec.exec
                    .cd_measurement(at, crate::measurement::CdWork::Compare);
            }
            let ordering = t.cmp(at, Time::md(md_at));
            let cd_due = ordering != Ordering::Greater;
            let sub_due = self.next_sub < cd_limit && self.next_sub == at.edge && cd_due;
            let stamp_due = stamp == Some(at.edge) && cd_due;
            let main_due = md_at < exec.target && ordering != Ordering::Less;
            let instant = if main_due { Time::md(md_at) } else { at };
            self.drive_before(exec, t, instant)?;
            let sub_access = self.c.cycle.pending_effect() == Some(at.edge);
            let port_state =
                self.settle_pcm(exec, &t, at, (md_at, sub_due, main_due), &mut window)?;
            if sub_due {
                self.dma_tick(exec, at.edge, sub_access, stamp_due)
                    .map_err(|why| (at, why.into()))?;
            }
            if stamp_due && self.c.gate.graphics.occupied_until() == Some(at.edge) {
                self.stamp_effect(exec, at.edge)
                    .map_err(|why| (at, why.into()))?;
                self.c.drive_ipl(&t, at);
            }
            // A fresh start ties with a fresh Sub select after all effects.
            if (!sub_due && stamp_due) || (sub_due && self.md.reverse_rank()) {
                self.stamp_start(exec, &t, at.edge)
                    .map_err(|why| (at, why.into()))?;
            }
            if sub_due {
                self.step_sub(exec, &t, at, port_state)?;
            }
            if sub_due && !self.md.reverse_rank() {
                self.stamp_start(exec, &t, at.edge)
                    .map_err(|why| (at, why.into()))?;
            }
            if main_due {
                let limit = self.main_limit(t, md_at, exec.target, &window);
                md_at = self.main_window(exec, md_at, limit, &mut window);
                if exec.device_stop.is_some() {
                    break;
                }
            }
        }
        if exec.device_stop.is_none() {
            self.drive_before(exec, t, target)?;
        }
        Ok(())
    }
    fn skip_sub_to(&mut self, t: &DomainTimebase, to: u64, skip_pcm: bool) {
        if to > self.next_sub {
            self.c.skip(t, to - 4);
            self.next_sub = to;
            if skip_pcm && self.c.pcm.next < to {
                // Off frames only advance the frame/cursor clocks. The
                // MD window already integrated zero, so reconstruct
                // the last publication without visiting each frame.
                self.c.pcm.next = to.next_multiple_of(pcm::FRAME_EDGES);
                self.md
                    .skip_silent_pcm(self.c.pcm.next - pcm::FRAME_EDGES, self.config.epoch);
            }
        }
    }

    fn settle_pcm<X: Exec>(
        &mut self,
        exec: &mut Execution<X>,
        t: &DomainTimebase,
        at: Time,
        due: (u64, bool, bool),
        window: &mut Window,
    ) -> Result<(bool, bool), (Time, crate::RunFault)> {
        let (md_at, sub_due, main_due) = due;
        if sub_due && self.c.pcm.next == at.edge {
            self.pcm_frame(exec, at);
        }
        let port_state = (self.c.gate.released, self.c.gate.requested);
        let pcm_before = self.c.pcm.held;
        self.settle(exec, t, at, md_at, sub_due, main_due, window)?;
        // RES0 can silence the held DAC between frame edges.
        if sub_due && self.c.pcm.held != pcm_before {
            self.publish_pcm(exec, at);
        }
        Ok(port_state)
    }

    fn publish_pcm<X: Exec>(&mut self, exec: &mut Execution<X>, at: Time) {
        self.md
            .change_pcm(at.edge, self.config.epoch, self.c.pcm.held);
        if let Some(observer) = exec.exec.observer() {
            top_bus::Observer::audio_stem(
                observer,
                top_bus::AudioStem::McdPcm,
                at,
                self.c.pcm.held,
            );
        }
    }
    fn pcm_frame<X: Exec>(&mut self, exec: &mut Execution<X>, at: Time) {
        let fetches = self.c.pcm.frame(&self.c.wave);
        self.publish_pcm(exec, at);
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            exec.exec
                .cd_measurement(at, crate::measurement::CdWork::PcmFrame);
            for _ in 0..fetches {
                exec.exec
                    .cd_measurement(at, crate::measurement::CdWork::PcmFetch);
            }
        }
        #[cfg(not(feature = "serial-measurement"))]
        let _ = fetches;
    }

    fn dma_tick<X: Exec>(
        &mut self,
        exec: &mut Execution<X>,
        edge: u64,
        sub_access: bool,
        stamp_due: bool,
    ) -> Result<(), Unknown> {
        use cdc::Beat;
        if self.c.cdc.grant == Some(edge) {
            let dest = self.c.cdc.destination();
            let addr = self.c.cycle.req().addr & 0xfffff;
            let stamp_busy =
                dest == 7 && (stamp_due || self.c.gate.graphics.occupied_until().is_some());
            if stamp_busy && self.config.strict {
                return Err(Unknown::CdcDma);
            }
            let denied = match dest {
                5 => self.c.gate.granted || sub_access && addr < 0x80000,
                7 => {
                    stamp_busy
                        || self.c.gate.word.dma_address(0).is_none()
                        || self.config.word.select(edge) != edge
                        || sub_access && (0x80000..0xe0000).contains(&addr)
                }
                4 => {
                    sub_access
                        && (0xf0000..0xf8000).contains(&addr)
                        && (addr >> 1) & 0x1fff >= 0x1000
                }
                _ => unreachable!(),
            };
            if denied {
                #[cfg(feature = "serial-measurement")]
                if X::MEASURE {
                    exec.exec
                        .cd_measurement(cd(edge), crate::measurement::CdWork::CdcWait);
                }

                self.c.cdc.grant = edge.checked_add(4);
            } else {
                #[cfg(feature = "serial-measurement")]
                if X::MEASURE {
                    exec.exec
                        .cd_measurement(cd(edge), crate::measurement::CdWork::CdcEffect);
                }
                let (storage, address, data) = match self.c.cdc.commit() {
                    Beat::Prg(a, w) => {
                        assert!(self.c.ram.set16(a, w));
                        (crate::Storage::CdPrgRam, a, w)
                    }
                    Beat::Word(a, w) => {
                        let p = self.c.gate.word.dma_address(a).unwrap();
                        assert!(self.c.word.set16(p, w));
                        (crate::Storage::CdWordRam, p, w)
                    }
                    Beat::Pcm(a, b) => {
                        let p = usize::from(self.c.pcm.bank) * 4096 + a;
                        assert!(self.c.wave.set(p, b));
                        #[cfg(feature = "serial-measurement")]
                        if X::MEASURE {
                            exec.exec
                                .cd_measurement(cd(edge), crate::measurement::CdWork::PcmDma);
                        }
                        (crate::Storage::CdWaveRam, p, u16::from(b))
                    }
                };
                let mut events = exec.cd_events();
                events.device_beat(CDC_DMA);
                if events.observed() {
                    events.apply(
                        storage,
                        &top_bus::Apply {
                            source: top_bus::SourceId::Master(CDC_DMA),
                            class: top_bus::Class::Change,
                            at: cd(edge),
                            order: MdCd::master_rank(self, CDC_DMA),
                            addr: u32::try_from(address).unwrap(),
                            written: u32::from(data),
                            sampled: 0,
                            status: top_bus::CycleStatus::Ok,
                        },
                    );
                }
            }
        }
        if self.c.cdc.next == Some(edge) {
            if self.c.cdc.grant.is_some() {
                self.c.cdc.next = edge.checked_add(4);
                return Ok(());
            }
            let irq = self.c.cdc.irq();

            #[cfg(feature = "serial-measurement")]
            if X::MEASURE {
                exec.exec
                    .cd_measurement(cd(edge), crate::measurement::CdWork::CdcStrobe);
            }
            self.c.cdc.strobe(edge, &self.c.buffer);
            if !irq && self.c.cdc.irq() {
                self.c.gate.drive_irq |= 32;
            }
        }
        Ok(())
    }
    fn drive_deadline(&self) -> Option<u64> {
        self.c
            .cdd
            .deadline()
            .into_iter()
            .chain(self.c.stream.next)
            .chain(self.c.stream.fade)
            .chain(self.c.cdc.valid_until)
            .min()
    }
    fn acquire_frame(&mut self, pos: u32) -> Result<(), MediaFault> {
        if self
            .frame_cache
            .as_ref()
            .is_none_or(|(frame, _)| *frame != pos)
        {
            let mut frame = Frame::default();
            self.config.media(self.c.inserted).read(pos, &mut frame)?;
            self.frame_cache = Some((pos, frame));
        }
        Ok(())
    }
    fn stream_tick(&mut self, edge: u64) -> Result<(), Unknown> {
        let stream = &mut self.c.stream;
        let raw = &self
            .frame_cache
            .as_ref()
            .expect("frame acquired before drive edge")
            .1
            .raw;
        let i = usize::from(stream.index);
        let (count, spacing) = if stream.audio {
            let code = stream.gain;
            let gain = i32::from(if code < 4 { code } else { code & !3 });
            let sample = core::array::from_fn(|ch| {
                let j = 4 * i + 2 * ch;
                let v = i32::from(i16::from_le_bytes([raw[j], raw[j + 1]]));
                i16::try_from(v * gain / 1024).expect("gain is at most unity")
            });
            stream.held = sample;
            self.md.change_cdda(edge, self.config.drive.0, sample);
            (588, DriveClock::SAMPLE_EDGES)
        } else {
            self.c.cdc.check_mode(i, raw[15])?;
            let was = self.c.cdc.irq();
            self.c.cdc.incoming(i, raw, &mut self.c.buffer, edge);
            if !was && self.c.cdc.irq() {
                self.c.gate.drive_irq |= 32;
            }
            (2352, DriveClock::SAMPLE_EDGES / 4)
        };
        stream.index += 1;
        stream.next = if stream.index < count {
            edge.checked_add(spacing)
        } else {
            None
        };
        Ok(())
    }
    fn publish_pending_cdda<X: Exec>(&mut self, exec: &mut Execution<X>) {
        if let Some(at) = self.pending_cdda_mute.take() {
            self.publish_cdda_at(exec, at);
        }
    }
    fn publish_cdda<X: Exec>(&self, exec: &mut Execution<X>, edge: u64) {
        self.publish_cdda_at(exec, Time::drive(edge));
    }
    fn publish_cdda_at<X: Exec>(&self, exec: &mut Execution<X>, at: Time) {
        if let Some(observer) = exec.exec.observer() {
            top_bus::Observer::audio_stem(
                observer,
                top_bus::AudioStem::McdCdda,
                at,
                self.c.stream.held,
            );
        }
    }

    fn drive_before<X: Exec>(
        &mut self,
        exec: &mut Execution<X>,
        t: DomainTimebase,
        cut: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        #[cfg(not(feature = "serial-measurement"))]
        let _ = &exec;
        while let Some(edge) = self.drive_deadline() {
            if self.config.drive.compare(edge, t, cut) != Ordering::Less {
                break;
            }
            let delivery = (self.c.cdd.deadline() == Some(edge))
                .then(|| self.c.cdd.delivery(self.config.media(self.c.inserted)))
                .flatten();
            let needed = if self.c.stream.next == Some(edge) {
                Some(self.c.stream.pos)
            } else {
                delivery
            };
            if let Some(pos) = needed {
                self.acquire_frame(pos)
                    .map_err(|fault| (Time::drive(edge), crate::RunFault::Media(fault)))?;
            }
            if self.c.cdc.valid_until == Some(edge) {
                self.c.cdc.expire();
            }
            if self.c.stream.next == Some(edge) {
                #[cfg(feature = "serial-measurement")]
                if X::MEASURE && self.c.stream.audio {
                    exec.exec.cd_measurement(
                        Time::md(self.config.drive.md_ceiling(edge)),
                        crate::measurement::CdWork::AudioPair,
                    );
                }
                self.stream_tick(edge)
                    .map_err(|why| (Time::drive(edge), why.into()))?;
                if self.c.stream.audio {
                    self.publish_cdda(exec, edge);
                }
            }
            if self.c.stream.fade == Some(edge) {
                let current = self.c.stream.gain;
                let target = self.c.cdd.gain_target;
                self.c.stream.gain = match current.cmp(&target) {
                    Ordering::Less => current + 1,
                    Ordering::Greater => current - 1,
                    Ordering::Equal => current,
                };
                self.c.stream.fade = if self.c.stream.gain == target {
                    None
                } else {
                    edge.checked_add(DriveClock::SAMPLE_EDGES)
                };
            }
            if self.c.cdd.deadline() != Some(edge) {
                continue;
            }

            #[cfg(feature = "serial-measurement")]
            if X::MEASURE {
                exec.exec.cd_measurement(
                    Time::md(self.config.drive.md_ceiling(edge)),
                    crate::measurement::CdWork::DriveEvent,
                );
            }
            if let Some(pos) = delivery {
                // A stream ending on this edge may have used the prior frame.
                // A late failure is safe: the interval runner restores its
                // provisional state and replays exclusively up to this edge
                // (retain_fault_prefix), undoing stream/fader effects above.
                self.acquire_frame(pos)
                    .map_err(|fault| (Time::drive(edge), crate::RunFault::Media(fault)))?;
                let sector = &self.frame_cache.as_ref().expect("acquired delivery").1;
                if self.config.strict {
                    return Err((Time::drive(edge), Unknown::Subcode.into()));
                }

                #[cfg(feature = "serial-measurement")]
                if X::MEASURE {
                    exec.exec.cd_measurement(
                        Time::md(self.config.drive.md_ceiling(edge)),
                        crate::measurement::CdWork::Sector,
                    );
                }
                self.c.gate.publish_subcode(&sector.subcode);
                self.c.stream.pos = pos;
                self.c.stream.next = Some(edge);
                self.c.stream.index = 0;
            }
            let irq = self
                .c
                .cdd
                .tick(self.config.media(self.c.inserted))
                .map_err(|why| (Time::drive(edge), why.into()))?;
            if delivery.is_some() {
                self.c.stream.audio = self.c.cdd.audio;
            }
            if !self.c.cdd.audio && self.c.stream.held != [0; 2] {
                self.c.stream.held = [0; 2];
                self.md.change_cdda(edge, self.config.drive.0, [0; 2]);
                self.publish_cdda(exec, edge);
            }
            if self.c.stream.audio && !self.c.cdd.audio || matches!(self.c.cdd.state, 5 | 9 | 11) {
                self.c.stream.next = None;
            }
            self.c.gate.drive_irq |= u8::from(irq) << 4;
        }
        Ok(())
    }
}

impl Stateful for CdMachine {
    type Scalars = CdScalars;
    type Config = CdConfig;
    const CHUNK: [u8; 4] = *b"MCD ";
    const VERSION: u16 = 16;
    fn config(&self) -> &CdConfig {
        &self.config
    }
    fn save_scalars(&self, out: &mut CdScalars) {
        *out = MdCd::scalar_seed(self);
    }
    fn load_scalars(&mut self, s: &CdScalars) {
        self.frame_cache = None;
        self.md.load_scalars(&s.md);
        self.c.cpu.load_scalars(&s.cpu);
        self.c.lines = s.board.lines;
        self.c.cdd = s.board.cdd;
        self.pending_cdda_mute = None;
        self.c.inserted = s.board.inserted;
        self.c.cdc = s.board.cdc;
        self.c.pcm = s.board.pcm;
        self.c.bram_generation = s.board.bram_generation;
        self.md.restore_pcm(s.board.pcm_input, self.config.epoch);
        self.c.stream = s.board.stream;
        self.md
            .restore_cdda(s.board.cdda_input, self.config.drive.0);
        self.c.gate = s.board.gate;
        self.c.cycle = s.board.cycle;
        self.next_sub = s.board.next_sub;
        self.dma_latch = s.board.dma_latch;
        self.crossings = s.board.crossings;
    }
    fn validate(s: &CdScalars, config: &CdConfig) -> Result<(), StateError> {
        if s.board
            .inserted
            .is_some_and(|i| i as usize >= config.discs.len())
            || config.media(s.board.inserted).tracks.is_empty()
                && (!s.board.cdd.valid_without_disc()
                    || s.board.stream.next.is_some()
                    || s.board.stream.held != [0; 2])
            || !s
                .board
                .cdda_input
                .valid_clocks(config.drive.0, Some(config.epoch))
            || !s.board.pcm_input.valid_clocks(config.epoch, None)
            || s.board.cdda_input.held() != s.board.stream.held
            || !s
                .md
                .pcm_input_valid(&s.board.cdda_input, config.drive.0, &config.md)
            || s.board.pcm_input.held() != s.board.pcm.held
            || !s
                .md
                .pcm_input_valid(&s.board.pcm_input, config.epoch, &config.md)
            || !s.board.cdc.valid(s.board.next_sub)
            || !s.board.pcm.valid(s.board.next_sub)
            || s.board
                .stream
                .fade
                .is_some_and(|e| e % DriveClock::SAMPLE_EDGES != 0)
            || s.board.stream.gain > 1024
            || s.board.stream.next.is_some()
                && (!config
                    .media(s.board.inserted)
                    .contains_frame(s.board.stream.pos)
                    || s.board.stream.index >= if s.board.stream.audio { 588 } else { 2352 })
            || !s.board.cdd.valid()
            || s.board.drive_epoch != config.drive.0
            || !s.board.gate.valid(s.board.next_sub)
            || config.epoch != s.board.epoch
            || s.board.next_sub % 4 != 0
            || s.cpu.in_reset() != s.board.lines.awaiting_release
            || !s.board.cycle.is_valid()
            || s.board.lines.ipl_time().domain == DomainId::Ngcd
            || s.board.cycle.req().request.domain == DomainId::Ngcd
        {
            return Err(StateError::InvalidScalar);
        }
        let cycle = &s.board.cycle;
        if cycle.phase() == top_bus::RecordPhase::Granted {
            let timing = cycle.timing();
            if timing.end.is_none()
                && (!s.board.lines.word_mode.sub_wait(cycle.req().addr)
                    || s.board.lines.arbitration.is_some())
            {
                return Err(StateError::InvalidScalar);
            }
            if let Some(select) = s.board.lines.arbitration
                && (select < timing.grant
                    || timing.effect.is_none_or(|edge| edge <= select)
                    || config.word.select(select) != select)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        MdMachine::validate(&s.md, &config.md)?;
        M68000::validate(&s.cpu, &CONFIG)?;
        M68000::validate_transaction(&s.cpu, CONFIG, &s.board.cycle, s.board.lines.decided)?;
        let time = DomainTimebase::with_drive(config.epoch, config.drive);
        for (i, cross) in s.board.crossings.iter().enumerate() {
            let edges = if cross.cycle.phase() == top_bus::RecordPhase::Idle {
                (0, 0)
            } else {
                Crossing::for_address(
                    &time,
                    cross.cycle.req().master,
                    cross.cycle.timing().grant,
                    cross.address,
                    config.word,
                    config.boot,
                )
            };
            let stamp_stretch = config.boot.word_ram(cross.address)
                && !cross.word.main_blocked()
                && cross.select > edges.0
                && config.word.select(cross.select) == cross.select
                && Crossing::release_edges(&time, cross.cycle.req().master, cd(cross.select))
                    == (cross.select, cross.dtack);
            if ((cross.select, cross.dtack) != edges && !stamp_stretch)
                || cross
                    .cycle
                    .pending_effect()
                    .is_some_and(|e| e < cross.dtack)
            {
                return Err(StateError::InvalidScalar);
            }

            if !cross.cycle.is_valid()
                || !s.md.matches_cd(i, cross.address, &cross.cycle, config.boot)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.md.blocks(&mut f);
        f(&self.c.ram);
        f(&self.c.word);
        f(&self.c.buffer);
        f(&self.c.wave);
        f(&self.c.bram);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.md.blocks_mut(&mut f);
        f(&mut self.c.ram);
        f(&mut self.c.word);
        f(&mut self.c.buffer);
        f(&mut self.c.wave);
        f(&mut self.c.bram);
    }
    fn describe_instances<W: Put>(w: &mut W) {
        MdMachine::describe_instances(w);
        top_state::describe_instance::<M68000, _>(*b"CSUB", w);
        w.put(b"MCD ");
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        BoardScalars::describe(w);
    }
    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &CdScalars, mut f: F) {
        MdMachine::scalar_instances(&s.md, &mut f);
        f(
            *b"CSUB",
            M68000::CHUNK,
            top_state::scalar_hash(*b"CSUB", M68000::CHUNK, &s.cpu),
        );
        f(
            *b"MCD ",
            Self::CHUNK,
            top_state::scalar_hash(*b"MCD ", Self::CHUNK, &s.board),
        );
    }
}

impl System<MdCd> {
    #[must_use]
    pub const fn cd_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }
    /// # Errors
    /// Refuses a short buffer or provisional state.
    pub fn encode_cd(
        &self,
        out: &mut [u8],
        scratch: &mut crate::Scratch<CdMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, top_state::Form::Positional, out, scratch)
    }
    /// # Errors
    /// Refuses a mismatched identity, invalid continuation or inconsistent domain cut.
    pub fn decode_cd(
        &mut self,
        input: &[u8],
        scratch: &mut crate::Scratch<CdMachine>,
    ) -> Result<(), StateError> {
        top_state::decode_checked(
            &mut self.machine,
            top_state::Form::Positional,
            input,
            scratch,
            <CdMachine as top_state::file::FileMachine>::validate_image,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Deliver the MD raster and audio produced before a domain-qualified cut.
    pub fn run_cd_with_sinks<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut crate::Slot<CdMachine>,
        video: &mut impl crate::av::FrameSink,
        audio: &mut impl crate::av::AudioSink,
    ) -> crate::RunOutcome<<X::Obs as crate::Observer>::Reason>
    where
        X::Obs: crate::Rewind,
    {
        self.machine.sys.md.stage_output();
        let outcome = self.run_until(exec, target, recovery);
        self.machine.sys.md.publish_output(&outcome, video, audio);
        outcome
    }

    /// Same as [`Self::run_cd_with_sinks`], retaining the staging allocation
    /// in the caller's buffer between runs.
    pub fn run_cd_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut crate::Slot<CdMachine>,
        output: &mut crate::MdOutput,
        video: &mut impl crate::av::FrameSink,
        audio: &mut impl crate::av::AudioSink,
    ) -> crate::RunOutcome<<X::Obs as crate::Observer>::Reason>
    where
        X::Obs: crate::Rewind,
    {
        self.machine
            .sys
            .md
            .begin_output(core::mem::take(output), video.wants_palette());
        let outcome = self.run_until(exec, target, recovery);
        if let Some(mut staging) = self.machine.sys.md.publish_output(&outcome, video, audio) {
            staging.clear_staging();
            *output = staging;
        }
        outcome
    }

    /// First MD reference tick at or after the exact machine cut. CD and drive
    /// deadlines can stop execution between two MD ticks.
    #[must_use]
    pub fn next_md_tick(&self) -> Time {
        let config = &self.machine.sys.config;
        Time::md(DomainTimebase::with_drive(config.epoch, config.drive).align_up(&MD, self.cut()))
    }

    #[must_use]
    pub fn predict_field(&self) -> Option<crate::FieldInterval> {
        self.machine
            .sys
            .md
            .predict_field_at(self.next_md_tick().edge)
    }

    #[must_use]
    pub fn field_info(&self, index: u64, interval: crate::FieldInterval) -> crate::av::FieldInfo {
        self.machine.sys.md.field_info_at(index, interval)
    }

    #[must_use]
    pub fn audio_position(&self) -> u64 {
        self.machine.sys.md.audio_position()
    }

    #[must_use]
    pub const fn levels(&self) -> Option<&[crate::av::Level]> {
        None
    }

    #[must_use]
    pub fn video_field_rows(&self, parity: crate::av::Parity) -> (u16, u16) {
        self.machine.sys.md.video_field_rows_at(parity)
    }

    #[must_use]
    pub fn video_columns(&self) -> u8 {
        self.machine.sys.md.video_columns_at()
    }

    #[must_use]
    pub fn video_active_area(&self) -> (core::ops::Range<u16>, u16) {
        self.machine.sys.md.video_active_area_at()
    }

    #[must_use]
    pub fn take_video_hack_firings(&mut self) -> crate::VideoHackFirings {
        self.machine.sys.md.take_video_hack_firings_at()
    }

    #[must_use]
    pub fn video_hacks(&self) -> crate::VideoHacks {
        self.machine.sys.md.video_hacks_at()
    }

    #[must_use]
    pub fn using_svp_cartridge_boot(&self) -> bool {
        self.machine.sys.md.using_svp_cartridge_boot_at()
    }

    #[must_use]
    pub fn multitap_bus(&self) -> (bool, usize) {
        self.machine
            .sys
            .md
            .multitap_bus_at(self.next_md_tick().edge)
    }

    #[must_use]
    pub fn accessory(&self, port: top_io::PortId) -> top_io::Accessory {
        self.machine
            .sys
            .md
            .accessory_at(port, self.next_md_tick().edge)
    }

    /// Free keyboard FIFO slots, including pending host events at the cut.
    #[must_use]
    pub fn keyboard_capacity(&self, port: top_io::PortId) -> usize {
        self.machine
            .sys
            .md
            .keyboard_capacity_at(port, self.next_md_tick().edge)
    }

    #[must_use]
    pub fn pad_buttons(&self, port: top_io::PortId) -> Option<u16> {
        self.machine
            .sys
            .md
            .pad_buttons_at(port, self.next_md_tick().edge)
    }

    /// Identity of the complete Mode 1 configuration used by saves and replay.
    #[must_use]
    pub const fn configuration_fingerprint(&self) -> [u8; 16] {
        self.machine.configuration_fingerprint()
    }

    /// Canonical disc fingerprint bound by the importer, when present.
    #[must_use]
    pub fn cd_fingerprint(&self) -> Option<[u8; 32]> {
        self.machine
            .sys
            .config
            .media(self.machine.sys.c.inserted)
            .fingerprint()
    }

    /// Digest of the ordered disc set, independent of tray state and selected member.
    #[must_use]
    pub fn cd_media_digest(&self) -> [u8; 32] {
        self.machine.sys.config.disc_set_digest
    }

    /// SHA-256 of the cartridge image in the File media manifest.
    /// Stable regardless of whether a Mega CD is attached. Disc boot hashes the
    /// empty cartridge image; the BIOS is bound separately in the machine identity.
    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        self.machine.sys.md.content_hash()
    }

    #[must_use]
    pub fn md_board(&self) -> Board {
        self.machine.sys.md.md_board()
    }

    /// # Panics
    /// Requires the native MD media slot installed by the Mega CD constructor.
    /// In disc boot this describes the inert, zero-byte native backing used
    /// for the vacant slot; it exposes no cartridge mapper or save hardware.
    #[must_use]
    pub fn cartridge_board(&self) -> crate::cartridge::Board {
        // Mega CD construction accepts only native MD media.
        self.machine
            .sys
            .md
            .cartridge_board()
            .expect("Mega CD mounts a native MD cartridge")
    }

    #[must_use]
    pub fn md_options(&self) -> MdOptions {
        self.machine.sys.md.md_options()
    }

    #[must_use]
    pub fn cd_bios_identity(&self) -> CdBiosIdentity {
        self.machine.sys.config.bios.identity()
    }

    /// Playable profile identifier when running the non-strict physical Mega CD
    /// profile; `None` when running strict diagnostics.
    #[must_use]
    pub const fn cd_profile(&self) -> Option<&'static str> {
        if self.machine.sys.config.strict {
            None
        } else {
            Some(self.machine.sys.config.boot.profile())
        }
    }

    #[must_use]
    pub fn work_ram(&self) -> &[u8] {
        self.machine.sys.md.work_ram()
    }

    #[must_use]
    pub fn sound_ram(&self) -> &[u8] {
        self.machine.sys.md.sound_ram()
    }

    #[must_use]
    pub fn main_registers(&self) -> top_m68000::Registers {
        self.machine.sys.md.main_registers()
    }

    #[must_use]
    pub fn sound_registers(&self) -> top_z80::Registers {
        self.machine.sys.md.sound_registers()
    }

    /// # Panics
    /// Requires the native MD media slot installed by the Mega CD constructor.
    /// In disc boot this describes the inert, zero-byte native backing used
    /// for the vacant slot; it exposes no cartridge mapper or save hardware.
    #[must_use]
    pub fn export_save(&self) -> &[u8] {
        // Mega CD construction accepts only native MD media.
        self.machine
            .sys
            .md
            .export_save()
            .expect("Mega CD mounts a native MD cartridge")
    }

    /// Import the cartridge PCB's persistent save image.
    ///
    /// # Errors
    /// Refuses an image whose length differs from the selected save device.
    pub fn import_save(&mut self, bytes: &[u8]) -> Result<(), CartError> {
        self.machine.sys.md.import_save(bytes)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Saved MD output contract; include in movie/netplay compatibility.
    #[must_use]
    pub const fn audio_projection(&self) -> top_audio::MdProjection {
        self.machine.sys.md.audio_projection()
    }

    pub fn set_audio_mix(&mut self, mix: top_audio::MdAudioMix) {
        self.machine.sys.md.set_audio_mix(mix);
    }

    fn check_md_event_time(&self, at: Time) -> Result<u64, SubmitError> {
        if at.domain != DomainId::Md || at.edge == u64::MAX {
            return Err(SubmitError::Invalid);
        }
        let cfg = &self.machine.sys.config;
        let t = DomainTimebase::with_drive(cfg.epoch, cfg.drive);
        if !t.is_live(at) {
            return Err(SubmitError::Invalid);
        }
        if t.cmp(at, self.cut()).is_lt() {
            return Err(SubmitError::Past);
        }
        Ok(at.edge)
    }

    /// Queue the two edges of a front-panel soft reset together.
    ///
    /// # Errors
    /// Refuses a past or invalid time or a queue without room for both edges.
    pub fn submit_soft_reset(&mut self, at: Time) -> Result<(), SubmitError> {
        // MC68000UM §5.5: hold for 132 CPU clocks to cover a RESET instruction.
        const PULSE: u64 = 132 * M68000_TICKS as u64;
        let edge = self.check_md_event_time(at)?;
        self.machine.sys.md.queue_soft_reset(edge, PULSE)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(2);
        Ok(())
    }

    /// Submit a front-panel reset pin change at `at` in MD reference ticks.
    ///
    /// # Errors
    /// Refuses a past or invalid time or a full host-event queue.
    pub fn submit_reset(&mut self, at: Time, asserted: bool) -> Result<(), SubmitError> {
        let edge = self.check_md_event_time(at)?;
        self.machine.sys.md.queue_button(edge, asserted)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Queue a controller, UART or attachment event in MD reference ticks.
    ///
    /// # Errors
    /// Refuses a past edge, another clock domain, or a full queue.
    pub fn submit_input(
        &mut self,
        at: Time,
        port: top_io::PortId,
        event: top_io::Event,
    ) -> Result<(), SubmitError> {
        let edge = self.check_md_event_time(at)?;
        self.machine.sys.md.queue_input(edge, port, event)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Normalize a cartridge, validate its board profile against Mode 1 Mega CD
    /// decode, bind the required 128 KiB regional CD BIOS, and power on.
    ///
    /// # Errors
    /// Rejects invalid container bytes, unresolved or conflicting cartridge
    /// boards, invalid MD firmware, wrong save length, mismatched CD BIOS
    /// region, or invalid CD clock/Word RAM profile.
    pub fn load_mode1(
        config: Mode1Config,
        cartridge: &[u8],
        format: Format,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        save: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        let image = Image::load(cartridge, format).map_err(MdLoadError::Image)?;
        Self::power_on_mode1(config, image, tmss_rom, irom, save, instance)
    }

    /// Power on a Mode 1 (cartridge-boot) Mega CD machine from a normalized
    /// cartridge image, full MD options/firmware/save, and validated regional
    /// 128 KiB CD BIOS.
    ///
    /// # Errors
    /// Rejects invalid board/cartridge/firmware/save inputs, cartridge-to-CD
    /// address overlaps, mismatched BIOS region, or invalid CD clock/Word RAM
    /// parameters.
    pub fn power_on_mode1(
        config: Mode1Config,
        cartridge: Image,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        save: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_attachment(
            config,
            cartridge,
            tmss_rom,
            irom,
            save,
            instance,
            (Boot::Cartridge, Vec::new(), None),
        )
    }

    /// Power on a disc-boot Mega CD with an empty cartridge slot (cd-boot.md §1–4).
    /// No TMSS ROM is required. On TMSS boards, a supplied ROM stays unmapped;
    /// supplying one for a non-TMSS board is rejected by board validation.
    ///
    /// # Errors
    /// Rejects invalid board/firmware, mismatched BIOS region, invalid clocks or
    /// Word RAM profiles, and cartridge-only options.
    pub fn power_on_mode2(
        config: Mode2Config,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_mode2_with_discs(config, tmss_rom, instance, Vec::new(), None)
    }

    /// Power on with an ordered immutable disc set and an optional inserted member.
    /// The inserted member is state; only the ordered set binds identity.
    /// # Errors
    /// Refuses unverified discs, invalid indices or invalid machine configuration.
    pub fn power_on_mode2_with_discs(
        config: Mode2Config,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
        discs: Vec<CdToc>,
        inserted: Option<u32>,
    ) -> Result<Self, CdLoadError> {
        if discs.len() > 99
            || inserted.is_some_and(|i| i as usize >= discs.len())
            || discs.iter().any(|d| d.fingerprint().is_none())
        {
            return Err(CdLoadError::InvalidProfile);
        }
        if config.options.cartridge_board.is_some() {
            return Err(CdLoadError::InvalidProfile);
        }
        Self::power_on_attachment(
            Mode1Config {
                board: Board {
                    boot_tmss: false,
                    ..config.board
                },
                options: config.options,
                bios: config.bios,
                toc: CdToc::default(),
                phase: config.phase,
                drive_phase: config.drive_phase,
                strict: config.strict,
                word: config.word,
            },
            // Zero bytes, no mapper/save hardware. DevicesCd routes the vacant
            // slot as Float; this backing only reuses the native MD state shape.
            Image::from_raw(Box::default()),
            tmss_rom,
            &[],
            None,
            instance,
            (Boot::Disc, discs, inserted),
        )
    }

    /// Whether every member has an imported canonical fingerprint.
    #[must_use]
    pub fn cd_disc_set_verified(&self) -> bool {
        self.machine
            .sys
            .config
            .discs
            .iter()
            .all(|disc| disc.fingerprint().is_some())
    }

    /// Number of members bound to this machine's identity.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // Admission bounds every set to 99 members.
    pub fn cd_disc_count(&self) -> u32 {
        self.machine.sys.config.discs.len() as u32
    }

    /// Selected member, including while the tray is open.
    #[must_use]
    pub fn cd_disc_index(&self) -> Option<u32> {
        self.machine.sys.c.inserted
    }

    #[must_use]
    pub fn cd_tray_open(&self) -> bool {
        self.machine.sys.c.cdd.state == 5
    }

    /// Front-panel tray event at the current exclusive cut (disc-media.md §3.2).
    /// # Errors
    /// Refuses timestamps other than the current cut.
    pub fn set_cd_tray(&mut self, at: Time, open: bool) -> Result<(), SubmitError> {
        if at != self.cut() {
            return Err(SubmitError::Invalid);
        }
        if open == self.cd_tray_open() {
            return Ok(());
        }
        let m = &mut self.machine.sys;
        m.c.cdd.tray(m.config.media(m.c.inserted), open);
        m.c.stream.next = None;
        if m.c.stream.held != [0; 2] {
            // Publish at the exact cut, not the next drive edge: advancing
            // audio past an MD cut would consume guest time before the runner.
            let epoch = match at.domain {
                DomainId::Md => MD_EPOCH,
                DomainId::Cd => m.config.epoch,
                DomainId::Drive => m.config.drive.0,
                DomainId::Ngcd => return Err(SubmitError::Invalid),
            };
            m.md.change_cdda(at.edge, epoch, [0; 2]);
            m.pending_cdda_mute = Some(at);
        }
        m.c.stream.held = [0; 2];
        m.frame_cache = None;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Select a member, or no disc, while open. Selection is ordinary state.
    /// # Errors
    /// Refuses a closed tray, another cut, or an index outside the bound set.
    pub fn select_cd_disc(&mut self, at: Time, index: Option<u32>) -> Result<(), SubmitError> {
        if at != self.cut()
            || !self.cd_tray_open()
            || index.is_some_and(|i| i >= self.cd_disc_count())
        {
            return Err(SubmitError::Invalid);
        }
        self.machine.sys.c.inserted = index;
        self.machine.sys.frame_cache = None;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Physical expansion base, bound into every state identity.
    #[must_use]
    pub const fn cd_expansion_base(&self) -> u32 {
        self.machine.sys.config.boot.base()
    }

    #[allow(clippy::too_many_lines)] // One transactional admission binds firmware, clocks, media and board.
    fn power_on_attachment(
        config: Mode1Config,
        cartridge: Image,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        save: Option<&[u8]>,
        instance: NonZeroU64,
        media: (Boot, Vec<CdToc>, Option<u32>),
    ) -> Result<Self, CdLoadError> {
        let Mode1Config {
            board,
            options,
            bios,
            toc,
            phase,
            drive_phase,
            strict,
            word,
        } = config;
        let (boot, mut discs, mut inserted) = media;
        if discs.is_empty() && (!toc.tracks.is_empty() || toc.fingerprint().is_some()) {
            discs.push(toc);
            inserted = Some(0);
        }
        let mut digest = Sha256::new();
        digest.update(b"top-disc-set-v1");
        digest.update(
            u32::try_from(discs.len())
                .expect("bounded disc set")
                .to_be_bytes(),
        );
        for disc in &discs {
            // Low-level synthetic drive fixtures predate canonical admission.
            // Production sessions require canonical fingerprints.
            digest.update(disc.fingerprint().unwrap_or(disc.media_digest()));
        }
        let disc_set_digest: [u8; 32] = digest.finalize().into();
        let expected_region = CdRegion::from_board(board);
        let bios_id = bios.identity();
        if expected_region != Some(bios_id.region) {
            return Err(CdLoadError::BiosRegionMismatch {
                board: expected_region,
                bios: bios_id.region,
            });
        }
        let drive =
            DriveClock::nominal(board.pal, drive_phase).ok_or(CdLoadError::InvalidProfile)?;
        if !word.valid() {
            return Err(CdLoadError::InvalidProfile);
        }
        let (num, den) = if board.pal {
            (4_987_821, 1_562_500)
        } else {
            (567, 176)
        };
        let epoch = Epoch::new(0, 0, num, den, phase).ok_or(CdLoadError::InvalidProfile)?;
        let (mut md, mut identity) =
            MdMachine::build_with_attachment(board, cartridge, tmss_rom, irom, options, true)?;
        check_cartridge_conflict(md.cartridge_board().map_err(MdLoadError::Cartridge)?)?;
        if let Some(bytes) = save {
            md.import_save(bytes).map_err(MdLoadError::Cartridge)?;
        }
        let mut low = top_state::Xxh64::new(0);
        low.put(&identity);
        boot.put_identity(&mut low);
        low.put(&bios_id.identity_bytes());
        epoch.put(&mut low);
        drive.0.put(&mut low);
        disc_set_digest.put(&mut low);
        strict.put(&mut low);
        if !strict {
            low.put(boot.profile().as_bytes());
        }
        BEHAVIOUR_EPOCH.put(&mut low);
        low.put(PCM_CONTRACT_VERSION.as_bytes());
        low.put(&word.bytes());
        low.put(bios_id.region.bram_filename().as_bytes());
        let low_hash = low.finish();
        let mut high = top_state::Xxh64::new(low_hash);
        high.put(&identity[8..]);
        high.put(&bios_id.sha256);
        identity[..8].copy_from_slice(&low_hash.to_le_bytes());
        identity[8..].copy_from_slice(&high.finish().to_le_bytes());
        md.restore_pcm(top_audio::PcmInput::SILENT, epoch);
        md.restore_cdda(top_audio::PcmInput::SILENT, drive.0);
        let config = CdConfig {
            boot,
            drive,
            toc: Arc::new(CdToc::default()),
            discs: discs.into_iter().map(Arc::new).collect(),
            disc_set_digest,
            bios,
            md: md.config().clone(),
            epoch,
            strict,
            word,
        };
        let m = CdMachine {
            md,
            c: {
                let mut c = Island::new(config.media(inserted));
                c.inserted = inserted;
                c
            },
            config,
            next_sub: 0,
            dma_latch: word.dma_power_word,
            crossings: [Crossing::idle(); 3],
            frame_cache: None,
            pending_cdda_mute: None,
        };
        let [main, sound] = md::continuation_identity();
        Synced::new(
            m,
            instance,
            &MachineIdentity {
                fingerprint: identity,
                behaviour_epoch: BEHAVIOUR_EPOCH,
                tables: FAST.fingerprint(),
                continuations: &[main, sound, main],
                host_event_capacity: md::HOST_CAPACITY,
            },
        )
        .map(Self::new)
        .map_err(|err| CdLoadError::Md(MdLoadError::State(err)))
    }

    #[cfg(test)]
    pub(crate) fn power_on_cd(
        board: Board,
        cartridge: Box<[u8]>,
        phase: u64,
        strict: bool,
        instance: NonZeroU64,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_cd_profile(
            board,
            cartridge,
            phase,
            strict,
            instance,
            WordRamProfile::default(),
        )
    }

    #[cfg(test)]
    pub(crate) fn power_on_cd_profile(
        board: Board,
        cartridge: Box<[u8]>,
        phase: u64,
        strict: bool,
        instance: NonZeroU64,
        word: WordRamProfile,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_cd_transport(
            board,
            cartridge,
            phase,
            strict,
            instance,
            word,
            0,
            CdToc::default(),
        )
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn power_on_cd_transport(
        board: Board,
        cartridge: Box<[u8]>,
        phase: u64,
        strict: bool,
        instance: NonZeroU64,
        word: WordRamProfile,
        drive_phase: u64,
        toc: CdToc,
    ) -> Result<Self, CdLoadError> {
        Self::power_on_mode1(
            Mode1Config {
                board,
                options: MdOptions::default(),
                bios: bios::test_bios(board),
                toc,
                phase,
                drive_phase,
                strict,
                word,
            },
            Image::from_raw(cartridge),
            Box::default(),
            &[],
            None,
            instance,
        )
    }
}

#[cfg(test)]
#[path = "../../tests/support/mcd.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/support/mcd_mode1.rs"]
mod mode1_tests;

#[cfg(test)]
#[path = "../../tests/support/mcd_mode2.rs"]
mod mode2_tests;

#[cfg(test)]
#[path = "../../tests/support/mcd_pcm.rs"]
mod pcm_tests;

#[cfg(test)]
#[path = "../../tests/support/mcd_bram.rs"]
mod bram_tests;

#[cfg(test)]
mod tray_tests;
