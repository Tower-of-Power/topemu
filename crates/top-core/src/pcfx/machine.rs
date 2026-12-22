// SPDX-License-Identifier: MPL-2.0
//! PC-FX board composition and exclusive-edge scheduler (ADR-0037 §§3–5).

use alloc::boxed::Box;
use core::num::NonZeroU64;

use sha1::{Digest, Sha1};
use top_bus::av::{FrameSink, PcmBatch};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Synced};
use top_time::{DomainId, PcfxTimebase, Time};
use top_v810::{Beat, Bus, BusResult, Cpu, Event, ExceptionKind, Lock, Width, WordBus};

use super::{
    Q, RUN_HORIZON,
    backup::{Backup, PcfxSaveStore},
    board::{PCFX_BIOS_SHA1, PCFX_BIOS_SIZE, PCFX_RAM_SIZE},
    bus::{BoardBus, Gates, Receipt},
    cd::Drive,
    debug,
    devices::{ConsolePart, Device},
    host::{self, HOST_SLOTS},
    huc6261::{Edge, Timing},
    input::KPort,
    king::King,
    rainbow::Rainbow,
    soundbox::SoundBoxSlot,
    state::{Parameters, PcfxScalars, RAM_PATH},
    vdc::Vdc,
};
use crate::{
    Composition, Exec, Execution, Resource, ResourceTable, System, TableKind,
    exec::register_masters,
    profile::{Hooks, Stage},
};

register_masters!(PcfxMaster { Cpu, Video, King });
pub(super) const CPU: u8 = PcfxMaster::Cpu as u8;
const VIDEO: u8 = PcfxMaster::Video as u8;

pub(super) const POLICY: &[u8] = b"pcfx/core1/epoch-1/tie-1/video-1/silence-1";
pub(super) static TABLE: ResourceTable = ResourceTable::exact::<
    { PcfxMaster::COUNT },
    { Resource::Global as usize + 1 },
>(|seed| top_state::xxh64(seed, POLICY));

static AUDIT: ResourceTable = ResourceTable {
    audit: true,
    ..TABLE
};

pub enum Pcfx {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum PcfxBiosRevision {
    Synthetic,
    V100,
    V101,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxBiosError {
    Missing,
    Size(usize),
    Unknown,
    FxgaBoard,
    FixtureOnly,
    State(StateError),
}

impl core::fmt::Display for PcfxBiosError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Missing => out.write_str("PC-FX BIOS is required"),
            Self::Size(size) => write!(out, "expected a 1 MiB PC-FX BIOS, received {size} bytes"),
            Self::Unknown => out.write_str("unrecognized PC-FX BIOS SHA-1"),
            Self::FxgaBoard => out.write_str("PC-FXGA board is unsupported"),
            Self::FixtureOnly => {
                out.write_str("this PC-FX composition only admits synthetic fixtures")
            }
            Self::State(error) => write!(out, "PC-FX state initialization failed ({error:?})"),
        }
    }
}

pub struct PcfxBios {
    bytes: Box<[u8]>,
    digest: [u8; 20],
    revision: PcfxBiosRevision,
}

impl PcfxBios {
    /// Resolve a retail console BIOS from the pinned SHA-1 table.
    ///
    /// # Errors
    /// Refuses missing, wrong-sized, unrecognized or PC-FXGA firmware.
    pub fn resolve(bytes: Option<Box<[u8]>>) -> Result<Self, PcfxBiosError> {
        let bytes = bytes.ok_or(PcfxBiosError::Missing)?;
        let digest = Self::digest(&bytes)?;
        let hex = alloc::format!("{:x}", Sha1::digest(&bytes));
        let revision = match hex.as_str() {
            hash if hash == PCFX_BIOS_SHA1[0] => PcfxBiosRevision::V100,
            hash if hash == PCFX_BIOS_SHA1[1] => PcfxBiosRevision::V101,
            "a9372202a5db302064c994fcda9b24d29bb1b41c" => return Err(PcfxBiosError::FxgaBoard),
            _ => return Err(PcfxBiosError::Unknown),
        };
        Ok(Self {
            bytes,
            digest,
            revision,
        })
    }

    /// Use a project-authored fixture as boot firmware.
    ///
    /// # Errors
    /// Requires exactly 1 MiB.
    pub fn synthetic(bytes: Box<[u8]>) -> Result<Self, PcfxBiosError> {
        let digest = Self::digest(&bytes)?;
        Ok(Self {
            bytes,
            digest,
            revision: PcfxBiosRevision::Synthetic,
        })
    }

    fn digest(bytes: &[u8]) -> Result<[u8; 20], PcfxBiosError> {
        if bytes.len() == PCFX_BIOS_SIZE {
            Ok(Sha1::digest(bytes).into())
        } else {
            Err(PcfxBiosError::Size(bytes.len()))
        }
    }
}

/// Resolved console geometry. A fitted card always has the stock capacity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxProfile {
    bios: PcfxBiosRevision,
    fxbmp: bool,
}

impl PcfxProfile {
    #[must_use]
    pub const fn console(bios: &PcfxBios, fxbmp: bool) -> Self {
        Self {
            bios: bios.revision,
            fxbmp,
        }
    }

    #[must_use]
    pub const fn bios(self) -> PcfxBiosRevision {
        self.bios
    }

    #[must_use]
    pub const fn fxbmp(self) -> bool {
        self.fxbmp
    }
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct ClockState {
    #[id(1)]
    pub cpu_at: u64,
    #[id(2)]
    pub receipt: Option<Receipt>,
    #[id(3)]
    pub ordinal: u64,
    #[id(4)]
    pub locked: bool,
    #[id(5)]
    pub reset: bool,
    #[id(6)]
    pub handler: Option<u32>,
    #[id(7)]
    pub host_ordinal: u64,
    #[id(8)]
    pub host: [Option<host::Event>; HOST_SLOTS],
}

pub struct PcfxMachine {
    pub(super) params: Parameters,
    pub(super) clock: ClockState,
    pub(super) cpu: Cpu,
    pub(super) bus: BoardBus,
    pub(super) pcm: u64,
}

impl System<Pcfx> {
    /// Boot with the resolver's console geometry and an explicit fixture BIOS.
    ///
    /// # Errors
    /// CORE1 accepts fixture firmware and matching geometry only.
    pub fn pcfx_power_on(
        profile: PcfxProfile,
        bios: PcfxBios,
        instance: NonZeroU64,
    ) -> Result<Self, PcfxBiosError> {
        if profile.bios != bios.revision || profile.bios != PcfxBiosRevision::Synthetic {
            return Err(PcfxBiosError::FixtureOnly);
        }
        let params = Parameters::new(profile, bios.digest, &bios.bytes);
        let id = params.fingerprint();
        let machine = PcfxMachine {
            params,
            clock: ClockState::default(),
            cpu: Cpu::new(),
            bus: BoardBus {
                gates: Gates::default(),
                bios: bios.bytes,
                dram: MemBlock::new(
                    MemId {
                        path: RAM_PATH,
                        key: 1,
                    },
                    MemClass::Volatile,
                    PCFX_RAM_SIZE,
                ),
                internal: Backup::new(PcfxSaveStore::Internal),
                card: profile.fxbmp.then(|| Backup::new(PcfxSaveStore::FxBmp)),
                kport: KPort::default(),
                encoder: Timing::new(0, 0),
                vdc_a: Vdc,
                vdc_b: Vdc,
                king: King,
                rainbow: Rainbow,
                sound: SoundBoxSlot,
                drive: Drive,
                part: ConsolePart,
            },
            pcm: 1,
        };
        let mut synced = Synced::new(
            machine,
            instance,
            &top_state::MachineIdentity {
                fingerprint: id,
                behaviour_epoch: 1,
                tables: TABLE.fingerprint(),
                continuations: &[top_state::file::layout::<top_v810::Snapshot>()],
                host_event_capacity: 32,
            },
        )
        .map_err(PcfxBiosError::State)?;
        synced.set_cut(Time::pcfx(0));
        Ok(Self::new(synced))
    }

    /// Identity of the running console for same-instance snapshots.
    #[must_use]
    pub const fn pcfx_instance(&self) -> u64 {
        self.machine.instance()
    }

    #[must_use]
    pub const fn pcfx_profile(&self) -> PcfxProfile {
        self.machine.sys.params.profile
    }
}

impl Composition for Pcfx {
    type Machine = PcfxMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Pcfx;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast | TableKind::Exact => &TABLE,
            TableKind::Audit => &AUDIT,
        }
    }

    fn reference_bounds(_: &PcfxMachine, from: Time, to: Time) -> Option<(u64, u64)> {
        PcfxTimebase
            .reference_bounds(from, to)
            .filter(|&(_, end)| end <= RUN_HORIZON)
    }

    fn scalar_seed(machine: &PcfxMachine) -> PcfxScalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut PcfxMachine, run: &mut Execution<'_, X>, _: u64) {
        machine.run_av(run, &mut (), false);
    }
}

fn service(device: &mut impl Device, at: u64, hooks: impl Hooks, stage: Stage) {
    if device.next_edge() == at {
        let _scope = hooks.scope(stage);
        device.service(at);
        hooks.work(stage, 1);
    }
}

impl PcfxMachine {
    fn deadline(&self) -> u64 {
        let bus = &self.bus;
        [
            self.clock.cpu_at,
            self.clock.host[0].map_or(u64::MAX, |event| event.at),
            self.pcm * PcfxTimebase::SAMPLE,
            bus.encoder.next_edge(),
            bus.vdc_a.next_edge(),
            bus.vdc_b.next_edge(),
            bus.rainbow.next_edge(),
            bus.sound.next_edge(),
            bus.sound.next_psg_edge(),
            bus.drive.next_edge(),
            bus.king.next_edge(),
            bus.gates.timer.next_edge(),
            bus.kport.next_edge(),
            bus.part.next_edge(),
        ]
        .into_iter()
        .min()
        .unwrap_or(u64::MAX)
    }

    pub(super) fn run_av<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        sink: &mut impl FrameSink,
        field: bool,
    ) {
        loop {
            let wrap = self.bus.encoder.wrap;
            if field && wrap > run.from {
                run.stop_at = run.stop_at.min(wrap);
            }
            let at = {
                let _scope = run.exec.hooks().scope(Stage::Scheduler);
                self.deadline()
            };
            if at >= run.stop_at {
                return;
            }
            self.admit(at);
            self.devices(run, at, sink);
            self.interrupts(run, at, 7);
            if self.clock.cpu_at == at {
                self.cpu_edge(run, at);
            }
            run.through = Some(at);
        }
    }

    fn devices<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64, sink: &mut impl FrameSink) {
        let hooks = run.exec.hooks();
        if self.pcm * PcfxTimebase::SAMPLE == at {
            let _scope = hooks.scope(Stage::PcfxAudio);
            sink.pcm(PcmBatch {
                first: self.pcm - 1,
                rate: 48_000,
                frames: &[[0, 0]],
            });
            self.pcm += 1;
            hooks.work(Stage::PcfxAudio, 1);
        }
        service(&mut self.bus.vdc_a, at, hooks, Stage::PcfxVideo);
        service(&mut self.bus.vdc_b, at, hooks, Stage::PcfxVideo);
        let encoder_due = self.bus.encoder.next_edge() == at;
        if encoder_due {
            let _scope = hooks.scope(Stage::PcfxVideo);
            let lower = self
                .bus
                .part
                .lower_vdc_line()
                .or_else(|| self.bus.vdc_a.lower_vdc_line());
            let edge = self.bus.encoder.edge();
            self.bus.encoder.service(at, lower, sink);
            let raster = self.bus.encoder.raster;
            match edge {
                Edge::Latch => {
                    self.bus.rainbow.latch_line(&self.bus.king, raster, at);
                    self.bus.king.latch_line(raster, at);
                }
                Edge::Raster => self.bus.king.raster(raster, at),
                Edge::Mix | Edge::Release => {}
            }
            let (hsync, vsync) = self.bus.encoder.sync();
            self.bus.vdc_a.sync(hsync, vsync, at);
            self.bus.vdc_b.sync(hsync, vsync, at);
            hooks.work(Stage::PcfxVideo, 1);
        }
        service(&mut self.bus.rainbow, at, hooks, Stage::PcfxVideo);
        if self.bus.sound.next_edge() == at {
            let _scope = hooks.scope(Stage::PcfxAudio);
            self.bus.sound.service_adpcm(&mut self.bus.king, at);
        }
        service(&mut self.bus.drive, at, hooks, Stage::PcfxKing);
        if self.bus.king.next_edge() == at {
            let _scope = hooks.scope(Stage::PcfxKing);
            self.bus.king.service_transport(&mut self.bus.drive, at);
            hooks.work(Stage::PcfxKing, 1);
        }
        service(&mut self.bus.part, at, hooks, Stage::Scheduler);
        if self.bus.sound.next_psg_edge() == at {
            let _scope = hooks.scope(Stage::Psg);
            self.bus.sound.service_psg(at);
            hooks.work(Stage::Psg, 1);
        }
        self.bus.gates.timer.service(at);
        self.bus.kport.service(at);
        if X::OBSERVED && encoder_due {
            let resource = if self.bus.encoder.opened == at {
                debug::FIELD_WRAP
            } else {
                debug::VIDEO_TIMING
            };
            debug::signal(
                run,
                at,
                VIDEO,
                resource,
                3,
                u32::from(self.bus.encoder.raster),
            );
        }
    }

    fn interrupts<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64, order: u8) {
        let lines = self.bus.lines();
        let pins = self.bus.gates.irq.pins(lines);
        let before = self.cpu.interrupts();
        self.cpu.set_interrupts(pins);
        if before != pins {
            if X::OBSERVED {
                debug::signal(run, at, CPU, debug::IRQ_LINES, order, u32::from(lines));
            }
            if self.clock.cpu_at == u64::MAX && pins.irq.is_some() {
                // A device can assert a line between CPU clocks.
                self.clock.cpu_at = at + (Q - at % Q) % Q;
            }
        }
    }

    fn admit(&mut self, at: u64) {
        while let Some(event) = self.clock.host[0].filter(|event| event.at == at) {
            self.clock.host.rotate_left(1);
            self.clock.host[HOST_SLOTS - 1] = None;
            match event.decode() {
                super::PcfxHostEvent::Reset => {
                    self.clock.reset = true;
                    self.cpu.request_reset();
                    if self.clock.receipt.is_none() {
                        self.clock.cpu_at = at;
                    }
                }
                super::PcfxHostEvent::Device { port, device } => {
                    self.bus.kport.ports[usize::from(port)].set_device(device);
                }
                super::PcfxHostEvent::Pad { port, buttons } => {
                    let port = &mut self.bus.kport.ports[usize::from(port)];
                    if port.device == super::PcfxPortDevice::Pad {
                        port.buttons = buttons;
                    }
                }
                super::PcfxHostEvent::Mouse {
                    port,
                    buttons,
                    dx,
                    dy,
                } => {
                    self.bus.kport.ports[usize::from(port)].mouse(u16::from(buttons), dx, dy);
                }
                super::PcfxHostEvent::Write {
                    space,
                    address,
                    width,
                    data,
                } => {
                    let mut beat = Beat {
                        space,
                        address,
                        width,
                        logical_address: address,
                        logical_width: width,
                        write: Some(data),
                        ..Beat::default()
                    };
                    if width == Width::Word
                        && self.bus.word_bus(space, address, true) == WordBus::Split16
                    {
                        beat.width = Width::Half;
                        beat.write = Some(data & 0xffff);
                        self.bus.access(beat, at);
                        beat.address = address.wrapping_add(2);
                        beat.write = Some(data >> 16);
                    }
                    self.bus.access(beat, at);
                }
            }
        }
    }

    fn complete_due<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        if let Some(mut receipt) = self
            .clock
            .receipt
            .filter(|receipt| receipt.result.is_none() && receipt.effect == at)
        {
            let grant = receipt.grant();
            let (result, open) = {
                let _scope = run.exec.hooks().scope(Stage::BusDecode);
                self.bus.access(grant.beat, at)
            };
            let sampled = match result {
                BusResult::Read(data) => data,
                BusResult::Written => 0,
            };
            assert!(self.cpu.complete_bus(grant, result).is_ok());
            receipt.result = Some(sampled);
            self.clock.receipt = Some(receipt);
            if grant.beat.lock == Lock::Release {
                self.clock.locked = false;
            }
            if X::OBSERVED {
                debug::applied(run, receipt, open);
            }
            self.interrupts(run, at, 8);
        }
    }

    fn cpu_edge<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        loop {
            self.complete_due(run, at);
            let event = {
                let _scope = run.exec.hooks().scope(Stage::PcfxCpu);
                self.cpu.advance(&self.bus)
            };
            if self
                .clock
                .receipt
                .is_some_and(|receipt| receipt.result.is_some())
                && self
                    .cpu
                    .bus_state()
                    .is_none_or(|state| !matches!(state, top_v810::BusState::Applied(..)))
            {
                self.clock.receipt = None;
            }
            match event {
                Event::Clock => {
                    self.clock.cpu_at = at + Q;
                    return;
                }
                Event::Waiting(grant) => {
                    let receipt = self
                        .clock
                        .receipt
                        .expect("waiting V810 has a board receipt");
                    debug_assert_eq!(grant, receipt.grant());
                    self.clock.cpu_at = receipt.effect;
                    return;
                }
                Event::Halted(_) => {
                    self.clock.cpu_at = u64::MAX;
                    return;
                }
                Event::Request(beat) => {
                    if X::OBSERVED {
                        debug::issue(run, beat, at);
                    }
                    let receipt = {
                        let hooks = run.exec.hooks();
                        let _scope = hooks.scope(Stage::BusDecode);
                        self.bus.grant(beat, self.clock.ordinal, at)
                    };
                    self.clock.ordinal += 1;
                    self.clock.locked |= beat.lock == Lock::Held;
                    assert!(self.cpu.grant(receipt.grant()).is_ok());
                    if X::OBSERVED {
                        debug::granted(run, receipt);
                    }
                    self.clock.receipt = Some(receipt);
                }
                Event::Instruction(pc) => {
                    if X::OBSERVED {
                        debug::instruction(run, pc, at, self.clock.handler);
                    }
                    self.clock.handler = None;
                }
                Event::Retired(retirement) => {
                    run.exec.hooks().work(Stage::PcfxCpu, 1);
                    if X::OBSERVED {
                        debug::retired(run, retirement, at);
                    }
                }
                Event::Exception(exception) => {
                    if exception.kind == ExceptionKind::Reset {
                        self.clock.reset = false;
                        self.clock.receipt = None;
                        self.clock.locked = false;
                        self.bus.reset(at);
                        self.interrupts(run, at, 8);
                    }
                    self.clock.handler = exception.handler;
                    if X::OBSERVED {
                        debug::exception(run, exception, at);
                    }
                }
                Event::StringProgress => {
                    if X::OBSERVED {
                        debug::progress(run, at);
                    }
                }
            }
        }
    }
}
