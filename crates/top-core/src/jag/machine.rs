// SPDX-License-Identifier: MPL-2.0
//! Jaguar grid scheduler. Each deadline runs the ADR-0035 phases once.

use core::num::NonZeroU64;

use top_bus::{
    Limit, Master,
    arbitration::{Deadline, DmaChannel},
};
use top_m68000::{Config, DebugRegister, Inputs, M68000};
use top_state::{MachineIdentity, StateError, Synced};
use top_time::{ClockDef, DomainId, Ratio, Time};

use super::{
    JagTimebase, Profile,
    av::AvCapture,
    board::Board,
    bus::{Arbiter, Port, ReadyPort, RiscPort, deadline},
    cart::{Cartridge, CartridgeFormat},
    device::{Device, Signals},
    firmware::Firmware,
    ports::Pad,
    sideload::{Sideload, SideloadError, development},
    state::{JagScalars, Parameters},
};
use crate::{
    System,
    exec::{Composition, Exec, Execution, Resource, ResourceTable, TableKind},
};

pub(super) const POLICY: &[u8] = b"jag/epoch-9/tie-1";
pub const EPOCH: u32 = 9;

crate::exec::register_masters!(Slot {
    Cpu,
    Gpu,
    Dsp,
    Op,
    Blitter,
    Refresh
});
pub(super) const CPU: u8 = Slot::Cpu as u8;
pub(super) const GPU: u8 = Slot::Gpu as u8;
pub(super) const DSP: u8 = Slot::Dsp as u8;
pub(super) const OP: u8 = Slot::Op as u8;
pub(super) const BLITTER: u8 = Slot::Blitter as u8;
pub(super) const REFRESH: u8 = Slot::Refresh as u8;

#[derive(Clone, Copy)]
enum Dma {
    Refresh,
    Dsp,
    Gpu,
    Blitter,
    Op,
}

const CHANNELS: [DmaChannel<Dma>; 5] = [
    DmaChannel {
        key: Dma::Refresh,
        master: REFRESH,
    },
    DmaChannel {
        key: Dma::Dsp,
        master: super::jerry::Jerry::MASTER,
    },
    DmaChannel {
        key: Dma::Gpu,
        master: GPU,
    },
    DmaChannel {
        key: Dma::Blitter,
        master: super::blitter::Blitter::MASTER,
    },
    DmaChannel {
        key: Dma::Op,
        master: super::op::ObjectProcessor::MASTER,
    },
];

fn describe(seed: u64) -> u64 {
    top_state::xxh64(
        top_state::xxh64(seed, POLICY),
        &CHANNELS.map(|channel| channel.master),
    )
}

static TABLE: ResourceTable =
    ResourceTable::exact::<{ Slot::COUNT }, { Resource::Global as usize + 1 }>(describe);

pub struct Jag;

pub struct JagMachine {
    pub(super) params: Parameters,
    pub(super) board: Board,
    pub(super) bus: Arbiter,
    pub(super) cpu: M68000,
    pub(super) av: AvCapture,
    sideload: Option<Sideload>,
}

#[derive(Debug)]
pub enum JagBootError {
    CartridgeLength(usize),
    Sideload(SideloadError),
    State(StateError),
}

impl core::fmt::Display for JagBootError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::CartridgeLength(len) => write!(f, "unsupported Jaguar cartridge size {len}"),
            Self::Sideload(err) => err.fmt(f),
            Self::State(err) => write!(f, "Jaguar state allocation: {err:?}"),
        }
    }
}

impl core::error::Error for JagBootError {}

pub(super) fn cpu_config(grid: JagTimebase) -> Config {
    Config {
        master: CPU,
        clock: ClockDef {
            domain: DomainId::Jag,
            period: NonZeroU64::new(grid.m68000_period()).unwrap_or(NonZeroU64::MIN),
            phase: 0,
            cost: Ratio::IDENTITY,
        },
    }
}

impl JagMachine {
    fn next(&self, from: u64, target: u64) -> Option<u64> {
        let board = &self.board;
        let mut d = Deadline::new(target);
        d.include(Some(board.state.next_system));
        d.include(board.state.reset);
        d.include(self.bus.effect_deadline());
        d.include(self.bus.refresh_deadline());
        d.include(board.tom.deadline());
        d.include(board.blitter.deadline());
        d.include(Some(
            board.jerry.deadline(self.params.grid.audio_48k_period()),
        ));
        d.include(board.ports.deadline());
        d.include(board.cart.deadline());
        d.include(board.cd.as_ref().and_then(Device::deadline));
        d.next_at(from)
    }

    fn step<X: Exec>(&mut self, at: u64, run: &mut Execution<'_, X>) {
        self.board
            .jerry
            .close_audio(at, self.params.grid.audio_48k_period(), &mut self.av.audio);
        if self.board.state.reset == Some(at) {
            let period = self.params.grid.m68000_period();
            let next_cpu = at.div_ceil(period).saturating_mul(period);
            self.board.reset(at, self.board.state.next_system);
            self.bus = Arbiter::new(self.bus.period);
            self.cpu = M68000::power_on(
                cpu_config(self.params.grid),
                crate::md::initial_main(),
                next_cpu,
            );
        }
        let board = &mut self.board;
        if let Some(cd) = &mut board.cd {
            cd.host_cut(at);
        }
        board.ports.host_cut(at);
        board.cart.host_cut(at);
        let inputs = Inputs {
            ipl: board.state.ipl,
            ..Inputs::default()
        };
        let mut signals = Signals::default();
        if board.state.next_system == at {
            board.tom.sample_video(at, &mut signals, &mut self.av.video);
            board
                .op
                .sample_video(at, &board.tom.raster, board.state.unlocked, &mut self.bus);
        }
        if let Some(cd) = &mut board.cd {
            cd.sample(at, &mut signals);
        }
        signals.jerry |= board
            .jerry
            .sample(at, self.bus.period, signals.jerry_serial);
        board.cart.sample(at, &mut signals);
        board.ports.sample(at, &mut signals);

        board.blitter.effects(at, &mut signals);
        self.bus.effect(at, board, run);
        board.blitter.finish_bus(&mut self.bus, &mut signals);
        board.tom.effects(at, &mut signals);
        if board.state.next_system == at {
            board.op.engine.tick_pixels(&mut board.tom.raster, at);
        }
        board
            .op
            .finish_bus(&mut self.bus, &board.tom.raster, &mut signals);
        board.ports.effects(at, &mut signals);
        board.cart.effects(at, &mut signals);
        if let Some(cd) = &mut board.cd {
            cd.effects(at, &mut signals);
        }

        let system_edge = board.state.next_system == at;
        if system_edge {
            board.state.next_system = deadline(at, 1, self.bus.period);
            let mut port = RiscPort {
                bus: &mut self.bus,
                at,
            };
            let tick = board
                .gpu
                .tick(&mut port, core::mem::take(&mut board.gpu_host_busy));
            if let Some(transfer) = tick.transfer {
                if transfer.seq.is_none() && transfer.kind == top_jrisc::Kind::Write {
                    board.sync_gpu_word(transfer.address);
                    if transfer.width == top_jrisc::Width::Phrase {
                        board.sync_gpu_word(transfer.address + 4);
                    }
                }
            }
            if board.gpu.take_cpu_irq() {
                signals.tom |= 1 << 1;
            }
            board.jerry.tick(at, &mut self.bus);
        }
        board.settle(at, &mut signals, &mut self.bus);
        if !system_edge {
            return;
        }
        self.tick_cpu(at, &inputs);
        self.post_and_grant(at);
    }

    fn tick_cpu(&mut self, at: u64, inputs: &Inputs) {
        if self.cpu.now() > at {
            return;
        }
        let limit = Limit {
            until: at.saturating_add(1),
            steps: u32::MAX,
        };
        let stop = match self.pending_ready_pc() {
            Some(ready_pc) => {
                let mut port = ReadyPort::new(
                    Port {
                        bus: &mut self.bus,
                        at,
                    },
                    ready_pc,
                );
                let stop = self.cpu.run(&mut port, inputs, limit);
                if port.reached() {
                    self.apply_sideload();
                    self.cpu.run(
                        &mut Port {
                            bus: &mut self.bus,
                            at,
                        },
                        inputs,
                        limit,
                    )
                } else {
                    stop
                }
            }
            None => self.cpu.run(
                &mut Port {
                    bus: &mut self.bus,
                    at,
                },
                inputs,
                limit,
            ),
        };
        if stop == top_bus::Stop::Dormant {
            let next = deadline(
                at - at % self.params.grid.m68000_period(),
                1,
                self.params.grid.m68000_period(),
            );
            if next != u64::MAX {
                self.cpu.skip_to(next);
            }
        }
    }

    /// The upload waits for DRAM to be mapped at zero by the console ROM.
    fn pending_ready_pc(&self) -> Option<u32> {
        let state = &self.board.state;
        self.sideload
            .as_ref()
            .filter(|_| !state.sideloaded && state.overlay_done && self.bus.state.memcon1 & 1 != 0)
            .map(|sideload| sideload.ready_pc)
    }

    /// Copy the image and BSS and enter it, between two instructions.
    fn apply_sideload(&mut self) {
        let Some(sideload) = &self.sideload else {
            return;
        };
        let executable = sideload.executable();
        let load = executable.load_address() as usize;
        let written = self.board.dram.write(load, executable.image());
        debug_assert!(written);
        let zeros = [0; 256];
        let mut at = load + executable.image().len();
        let mut left = executable.bss_len() as usize;
        while left != 0 {
            let len = left.min(zeros.len());
            let written = self.board.dram.write(at, &zeros[..len]);
            debug_assert!(written);
            at += len;
            left -= len;
        }
        let entry = executable.entry();
        let dram = self.board.dram.bytes();
        let fetch = |address: u32| {
            let index = address as usize;
            u16::from_be_bytes([
                dram.get(index).copied().unwrap_or(0),
                dram.get(index + 1).copied().unwrap_or(0),
            ])
        };
        self.cpu.debug_apply_registers(
            &[
                (DebugRegister::Sr, 0x2700),
                (DebugRegister::Ssp, 0x20_0000),
                (DebugRegister::Pc, entry),
            ],
            Some((entry, fetch(entry), fetch(entry + 2))),
        );
        self.board.state.sideloaded = true;
    }

    fn post_and_grant(&mut self, at: u64) {
        let board = &mut self.board;
        for channel in CHANNELS {
            match channel.key {
                Dma::Refresh => self
                    .bus
                    .refresh(at, !board.state.unlocked || board.op.idle()),
                Dma::Blitter if board.state.unlocked => board.blitter.post(at, &mut self.bus),
                Dma::Op if board.state.unlocked => board.op.post(at, &mut self.bus),
                _ => {}
            }
        }
        let gpu_dma = board.gpu.flags() & 0x8000 != 0;
        let hold = board
            .op
            .held_rank()
            .or_else(|| board.jerry.held_rank())
            .or_else(|| super::gpu::held_rank(&board.gpu));
        if let Some(owner) = self.bus.winner(
            at,
            board.blitter.bushi(),
            [gpu_dma, board.jerry.dma_enabled()],
            hold,
        ) {
            self.bus.grant(at, owner, board);
        }
    }
}

impl Composition for Jag {
    type Machine = JagMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Jag;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn normalize_target(machine: &JagMachine, target: Time) -> Option<Time> {
        machine.params.grid.is_live(target).then_some(target)
    }

    fn scalar_seed(machine: &JagMachine) -> JagScalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut JagMachine, run: &mut Execution<'_, X>, from: u64) {
        machine.av.begin_pass();
        let mut cursor = from;
        while let Some(at) = machine.next(cursor, run.target) {
            machine.step(at, run);
            cursor = at + 1;
        }
        machine.board.jerry.audio.advance(run.target);
    }
}

impl System<Jag> {
    /// Start the selected console and expansion from the ROM0 reset overlay.
    ///
    /// # Errors
    /// The cartridge exceeds the unbanked board aperture or internal state
    /// allocation failed.
    pub fn jag_power_on(
        firmware: Firmware,
        cartridge: Option<&[u8]>,
        seed: u64,
        instance: NonZeroU64,
    ) -> Result<Self, JagBootError> {
        let cartridge = cartridge
            .map(|bytes| Cartridge::parse(bytes, CartridgeFormat::Raw))
            .transpose()?;
        Self::jag_power_on_cartridge(firmware, cartridge, seed, instance)
    }

    /// Start a development ROM that will receive an executable upload.
    ///
    /// # Errors
    /// The firmware is a retail row or internal state allocation failed.
    pub fn jag_power_on_sideload(
        firmware: Firmware,
        sideload: Sideload,
        seed: u64,
        instance: NonZeroU64,
    ) -> Result<Self, JagBootError> {
        if !development(firmware.console_class) {
            return Err(JagBootError::Sideload(SideloadError::Firmware));
        }
        Self::jag_assemble(firmware, None, Some(sideload), seed, instance)
    }

    /// Start with explicitly resolved retail cartridge media.
    ///
    /// # Errors
    /// Internal state allocation failed.
    pub fn jag_power_on_cartridge(
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        seed: u64,
        instance: NonZeroU64,
    ) -> Result<Self, JagBootError> {
        Self::jag_assemble(firmware, cartridge, None, seed, instance)
    }

    fn jag_assemble(
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        sideload: Option<Sideload>,
        seed: u64,
        instance: NonZeroU64,
    ) -> Result<Self, JagBootError> {
        let params = Parameters::new(
            &firmware,
            cartridge.as_ref(),
            sideload.as_ref(),
            seed,
            TABLE.fingerprint(),
        );
        let fingerprint = params.fingerprint();
        let grid = params.grid;
        let mut synced = Synced::new(
            JagMachine {
                params,
                board: Board::new(firmware, cartridge),
                bus: Arbiter::new(grid.system_period().get()),
                av: AvCapture::default(),
                sideload,
                cpu: M68000::power_on(cpu_config(grid), crate::md::initial_main(), 0),
            },
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: EPOCH,
                tables: TABLE.fingerprint(),
                continuations: &crate::md::continuation_identity(),
                host_event_capacity: 1,
            },
        )
        .map_err(JagBootError::State)?;
        synced.set_cut(Time::jag(0));
        Ok(Self::new(synced))
    }

    /// Whether this machine was started as a development sideload.
    #[must_use]
    pub fn jag_is_sideload(&self) -> bool {
        self.machine.sys.sideload.is_some()
    }

    /// Whether the upload has replaced the console ROM's execution.
    #[must_use]
    pub fn jag_sideload_applied(&self) -> bool {
        self.machine.sys.board.state.sideloaded
    }

    /// Why this machine cannot back hardcore, ranked or verified evidence.
    /// The qualification allow-list is empty (ADR-0035), so there is
    /// always a reason.
    #[must_use]
    pub fn jag_integrity_refusal(&self) -> &'static str {
        if self.jag_is_sideload() {
            "A Jaguar development sideload cannot be used in integrity mode."
        } else {
            "No Jaguar configuration is qualified for integrity mode yet."
        }
    }

    #[must_use]
    pub fn jag_profile(&self) -> Profile {
        self.machine.sys.params.profile
    }

    #[must_use]
    pub fn jag_timebase(&self) -> JagTimebase {
        self.machine.sys.params.grid
    }

    /// Nominal host pacing before Tom can report a programmed field.
    #[must_use]
    pub fn jag_nominal_field_ticks(&self) -> u64 {
        let grid = self.jag_timebase();
        match self.jag_profile().region {
            super::JagStandard::Ntsc => grid.ticks_per_second() / 60,
            super::JagStandard::Pal => grid.ticks_per_second() / 50,
        }
    }

    /// The next candidate exclusive field cut under the current Tom timing.
    #[must_use]
    pub fn jag_field_candidate(&self) -> Time {
        let cut = self.cut();
        self.machine.sys.board.tom.field_timing(cut).map_or_else(
            || {
                let period = self.jag_nominal_field_ticks();
                Time::jag((cut.edge - cut.edge % period).saturating_add(period))
            },
            |(candidate, _)| candidate,
        )
    }

    /// Number of field boundaries reached, including nominal pacing cuts
    /// on the timing stub.
    #[must_use]
    pub fn jag_fields_completed(&self) -> u64 {
        let cut = self.cut();
        self.machine.sys.board.tom.field_timing(cut).map_or_else(
            || cut.edge / self.jag_nominal_field_ticks(),
            |(_, complete)| complete,
        )
    }

    /// Apply a standard pad sample at the current exclusive cut. During
    /// reset the port adapter is responsible for preserving held switches.
    pub fn jag_set_pad(&mut self, port: u8, pad: Pad) {
        self.machine.sys.board.ports.set_pad(port, pad);
    }

    /// Schedule one reset before any other work at that reference tick.
    /// Returns false for a foreign/past cut, or while a reset is pending.
    pub fn jag_schedule_reset(&mut self, at: Time) -> bool {
        if !self.jag_timebase().is_live(at)
            || at.edge < self.cut().edge
            || self.machine.sys.board.state.reset.is_some()
        {
            return false;
        }
        self.machine.sys.board.state.reset = Some(at.edge);
        true
    }

    #[must_use]
    pub fn jag_dram(&self) -> &[u8] {
        self.machine.sys.board.dram.bytes()
    }

    /// Diagnostic marker for the first bus effect to hit Tom's VMODE.
    #[must_use]
    pub fn jag_video_setup_seen(&self) -> bool {
        self.machine.sys.board.tom.video_setup_seen
    }
}
