// SPDX-License-Identifier: MPL-2.0
use alloc::format;
use core::{fmt, num::NonZeroU64};

use sha1::{Digest, Sha1};

use top_6502::{
    AccessKind, Cpu, Direction, Lines, M65sc02, M65sc02BitOps, Profile, Proposal, Registers, Timing,
};
use top_bus::{CycleKind, CycleStatus, Event, Observer, ProbeEvent, Size, av::FrameSink};
use top_cart::lynx::{ResolveError, ResolveOptions, Resolved, resolve};
use top_mikey::{Audio, Mikey};
use top_state::{
    MachineIdentity, MemBlock, MemClass, MemId, Pod, StateError, Synced, file::PowerOn,
};
use top_suzy::{RamAccess, Suzy};
use top_time::{DomainId, LynxTimebase, Time};

use super::{
    audio::{LynxMixer, PcmCapture},
    cart::{Cart, Counter},
    state::{Parameters, Scalars},
    video,
};
use crate::{
    SubmitError, System,
    exec::{Composition, Exec, Execution, Resource, ResourceTable, TableKind},
};

pub(super) const HOST_SLOTS: usize = 32;
const SUZY_MASTER: u8 = 1;
pub(super) const POLICY: &[u8] = b"Lynx/CORE1/seed-v1/tie-v1/frame-cut-v1/mixer-v1";
pub(super) static TABLE: ResourceTable =
    ResourceTable::exact::<2, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, POLICY)
    });
static EXACT: ResourceTable = ResourceTable {
    audit: true,
    ..TABLE
};
pub(super) const MAX_CYCLE: u64 = 20;

pub enum Lynx {}

/// Retail CPU and board profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum LynxModel {
    LynxI = 0,
    #[default]
    LynxII = 1,
}

impl LynxModel {
    pub(super) const fn lynx_ii(self) -> bool {
        matches!(self, Self::LynxII)
    }
}

/// Construction-bound model and durable cold seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LynxConfig {
    pub model: LynxModel,
    pub seed: u64,
}

impl Default for LynxConfig {
    fn default() -> Self {
        Self {
            model: LynxModel::default(),
            seed: PowerOn::default().seed,
        }
    }
}

/// An immutable boot image, verified against the two stock SHA-1 hashes.
pub struct LynxBoot {
    pub(super) bytes: [u8; 512],
    pub(super) stock: bool,
}

impl LynxBoot {
    /// Resolve the contents provided by the host's `lynx-boot` firmware slot.
    ///
    /// # Errors
    /// Reports absent, wrong-sized, or unrecognized firmware.
    pub fn from_slot(bytes: Option<&[u8]>) -> Result<Self, LynxError> {
        let bytes = bytes.ok_or(LynxError::MissingBoot)?;
        let bytes = <[u8; 512]>::try_from(bytes).map_err(|_| LynxError::BootSize(bytes.len()))?;
        if !top_cart::lynx::BOOT_ROM_SHA1.contains(&format!("{:x}", Sha1::digest(bytes)).as_str()) {
            return Err(LynxError::BootHash);
        }
        Ok(Self { bytes, stock: true })
    }

    /// Construct a synthetic 512-byte boot ROM (without stock firmware hashes)
    /// for headless tests and clean-room music driver playback.
    #[must_use]
    pub const fn synthetic(bytes: [u8; 512]) -> Self {
        Self {
            bytes,
            stock: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LynxError {
    MissingBoot,
    BootSize(usize),
    BootHash,
    Cartridge(ResolveError),
    CartridgeGeometry,
    State(StateError),
}

impl fmt::Display for LynxError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingBoot => {
                out.write_str("Select stock Lynx firmware in Settings → Firmware (lynx-boot)")
            }
            Self::BootSize(size) => write!(out, "Lynx firmware needs 512 bytes, received {size}"),
            Self::BootHash => out.write_str("Lynx firmware SHA-1 is unknown"),
            Self::Cartridge(error) => write!(out, "{error}"),
            Self::CartridgeGeometry => out.write_str("Lynx cartridge RAM is unavailable"),
            Self::State(error) => write!(out, "Lynx state error: {error:?}"),
        }
    }
}

impl core::error::Error for LynxError {}

/// Physical button levels and the power switch. Pause remains a guest input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LynxInput {
    Pad { buttons: u8, pause: bool },
    PowerOn,
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct InputEdge {
    #[id(1)]
    pub(super) tick: u64,
    #[id(2)]
    buttons: u8,
    #[id(3)]
    pause: bool,
    #[id(4)]
    pub(super) power: bool,
}

impl InputEdge {
    pub(super) const fn valid(self, at: u64) -> bool {
        self.tick >= at
            && self.tick < u64::MAX
            && (!self.power || (self.buttons == 0 && !self.pause))
    }
}

pub(super) enum MainCpu {
    I(Cpu<M65sc02>),
    II(Cpu<M65sc02BitOps>),
}

impl MainCpu {
    fn cold(config: LynxConfig) -> Self {
        match config.model {
            LynxModel::LynxI => Self::I(cold_cpu(config)),
            LynxModel::LynxII => Self::II(cold_cpu(config)),
        }
    }

    pub(super) fn registers(&self) -> Registers {
        match self {
            Self::I(cpu) => cpu.registers(),
            Self::II(cpu) => cpu.registers(),
        }
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct LynxBoard {
    #[id(1)]
    pub(super) map: u8,
    #[id(2)]
    pub(super) map_written: bool,
    #[id(3)]
    pub(super) row: Option<u16>,
    #[id(4)]
    pub(super) next_fetch: u16,
    #[id(5)]
    pub(super) jmp: bool,
    #[id(6)]
    pub(super) bus_until: u64,
    #[id(7)]
    pub(super) request: Option<u64>,
    #[id(8)]
    pub(super) inputs: [Option<InputEdge>; HOST_SLOTS],
    #[id(9)]
    pub(super) retime: u64,
    #[id(10)]
    pub(super) fields: u64,
}

impl LynxBoard {
    const COLD: Self = Self {
        map: 0,
        map_written: false,
        row: None,
        next_fetch: 0,
        jmp: false,
        bus_until: 0,
        request: None,
        inputs: [None; HOST_SLOTS],
        retime: 0,
        fields: 0,
    };
}

pub struct Machine {
    pub(super) cpu: MainCpu,
    pub(super) bus: Bus,
    pub(super) parameters: Parameters,
}

pub(super) struct Bus {
    pub(super) board: LynxBoard,
    pub(super) dram: MemBlock,
    pub(super) mikey: Mikey,
    pub(super) audio: Audio,
    pub(super) mixer: LynxMixer,
    pub(super) pcm: PcmCapture,
    pub(super) suzy: Suzy,
    pub(super) boot: LynxBoot,
    pub(super) cart: Cart,
    model: LynxModel,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
enum Target {
    Ram = 0,
    Rom = 1,
    Map = 2,
    Mikey = 3,
    Suzy = 4,
}

impl LynxBoard {
    const fn decode(&self, address: u16) -> Target {
        match address {
            0xfc00..=0xfcff if self.map & 1 == 0 => Target::Suzy,
            0xfd00..=0xfdff if self.map & 2 == 0 => Target::Mikey,
            0xfe00..=0xfff7 if self.map & 4 == 0 => Target::Rom,
            0xfffa..=0xffff if self.map & 8 == 0 => Target::Rom,
            0xfff9 => Target::Map,
            _ => Target::Ram,
        }
    }
}

fn power(config: LynxConfig) -> PowerOn {
    PowerOn {
        seed: config.seed,
        ..PowerOn::default()
    }
}

fn cold_cpu<P: Profile>(config: LynxConfig) -> Cpu<P> {
    let byte = |offset| power(config).byte(*b"65SC", config.model as u8, 1, offset);
    let mut cpu = Cpu::new(Registers {
        a: byte(0),
        x: byte(1),
        y: byte(2),
        s: byte(3),
        p: (byte(4) | 4) & !8,
        ..Registers::ZERO
    });
    cpu.reset(true);
    cpu.reset(false);
    cpu
}

impl Bus {
    fn reset_devices(&mut self, config: LynxConfig, at: u64) {
        let source = power(config);
        for address in 0..=u16::MAX {
            let byte = source.byte(*b"LXBD", config.model as u8, 1, u64::from(address));
            assert!(self.dram.set(usize::from(address), byte));
        }
        self.mikey = Mikey::power_on(
            config.model.lynx_ii(),
            source.byte(*b"MIKY", config.model as u8, 1, 0),
        );
        self.audio = Audio::power_on(config.model.lynx_ii());
        if at == 0 {
            self.mixer = LynxMixer::power_on(self.audio.active_weights());
            self.pcm.sync_edge(&self.mixer);
        } else {
            self.mixer
                .set_state(self.audio.stems(), self.audio.active_weights());
        }
        self.suzy = Suzy::power_on();
        self.cart.counter = Counter::COLD;
        self.board = LynxBoard {
            bus_until: at,
            inputs: self.board.inputs,
            retime: self.board.retime.wrapping_add(1),
            fields: self.board.fields,
            ..LynxBoard::COLD
        };
    }

    fn ram(&self, address: u16) -> u8 {
        self.dram.bytes()[usize::from(address)]
    }

    pub(super) fn peek(&self, address: u16) -> u8 {
        let reg = address.to_le_bytes()[0];
        match self.board.decode(address) {
            Target::Ram => self.ram(address),
            Target::Rom => self.boot.bytes[usize::from(address - 0xfe00)],
            Target::Map if self.model.lynx_ii() => (self.board.map | 0x70) ^ 0x80,
            Target::Map => self.board.map,
            Target::Mikey if matches!(reg, 0x20..=0x50) => self.audio.read(reg),
            Target::Mikey => self.mikey.read(reg, true, true),
            Target::Suzy if matches!(reg, 0xb2 | 0xb3) => self.cart.peek(reg - 0xb2),
            Target::Suzy => self.suzy.peek(reg),
        }
    }

    fn lines(&self) -> Lines {
        Lines {
            irq_low: self.mikey.irq(),
            ..Lines::default()
        }
    }

    pub(super) fn cost(&self, proposal: Proposal) -> u64 {
        let address = proposal.pin_address;
        let reg = address.to_le_bytes()[0];
        match self.board.decode(address) {
            Target::Mikey => 5 + self.mikey.wait(reg),
            Target::Suzy if proposal.direction == Direction::Read => {
                if matches!(reg, 0xb2 | 0xb3) {
                    15
                } else {
                    8
                }
            }
            Target::Ram | Target::Rom if self.page_fetch(proposal) => 4,
            Target::Map | Target::Ram | Target::Rom | Target::Suzy => 5,
        }
    }

    fn page_fetch(&self, proposal: Proposal) -> bool {
        let address = proposal.pin_address;
        self.board.map_written
            && self.board.map & 0x80 == 0
            && matches!(proposal.kind, AccessKind::Opcode | AccessKind::Operand)
            && address & 15 != 0
            && self.board.row == Some(address & !15)
            && (self.board.next_fetch == address || self.board.jmp)
    }

    fn transfer(&mut self, proposal: Proposal, at: u64) -> u8 {
        let address = proposal.pin_address;
        let reg = address.to_le_bytes()[0];
        let target = self.board.decode(address);
        let data = match proposal.direction {
            Direction::Read if target == Target::Suzy => {
                self.suzy.read(reg, |port, op| self.cart.access(port, op))
            }
            Direction::Read if target == Target::Mikey && matches!(reg, 0x20..=0x50) => {
                self.audio.read(reg)
            }
            Direction::Read if target == Target::Mikey => self.mikey.read_bus(reg, true, true),
            Direction::Read => self.peek(address),
            Direction::Write(data) => {
                self.write(target, address, data);
                data
            }
        };
        match (target, proposal.kind) {
            (Target::Ram | Target::Rom, AccessKind::Opcode | AccessKind::Operand) => {
                self.board.row = (at >= self.board.bus_until).then_some(address & !15);
                self.board.next_fetch = address.wrapping_add(1);
                if proposal.kind == AccessKind::Opcode {
                    self.board.jmp = data == 0x4c;
                }
            }
            (Target::Ram | Target::Rom, AccessKind::DummyRead) => {}
            _ => {
                self.board.row = None;
                self.board.jmp = false;
            }
        }
        data
    }

    fn write(&mut self, target: Target, address: u16, data: u8) {
        let reg = address.to_le_bytes()[0];
        match target {
            Target::Ram | Target::Rom => {
                assert!(self.dram.set(usize::from(address), data));
            }
            Target::Map => {
                self.board.map = data;
                self.board.map_written = true;
            }
            Target::Mikey => {
                if matches!(reg, 0..=3 | 8..=11) && data != self.mikey.read(reg, true, true) {
                    self.board.retime = self.board.retime.wrapping_add(1);
                }
                if matches!(reg, 0x20..=0x50) {
                    if self.audio.write(reg, data, self.mikey.timer7_period()) {
                        self.mikey.audio3_borrow();
                    }
                } else {
                    let edges = self.mikey.write(reg, data, self.suzy.eligible());
                    if edges.timer4 {
                        let wire_high = self.mikey.tx_pin_drive();
                        self.mikey.software_uart_borrow(wire_high);
                    }
                    self.board.fields = self.board.fields.wrapping_add(u64::from(edges.field));
                    if edges.audio0 {
                        self.audio.link_channel(0);
                    }
                    if matches!(reg, 0x04..=0x07 | 0x0c..=0x0f | 0x14..=0x17 | 0x1c..=0x1f) {
                        self.audio.refresh_ultrasonic(self.mikey.timer7_period());
                    }
                    self.cart.pins(self.mikey.cart_pins());
                }
            }
            Target::Suzy => {
                if self
                    .suzy
                    .write(reg, data, |port, op| self.cart.access(port, op))
                {
                    self.mikey.suzy_done();
                }
            }
        }
    }

    fn inputs<P: Profile>(&mut self, cpu: &mut Cpu<P>, at: u64, config: LynxConfig) {
        while let Some(edge) = self.board.inputs[0].filter(|edge| edge.tick == at) {
            self.board.inputs.rotate_left(1);
            self.board.inputs[HOST_SLOTS - 1] = None;
            if edge.power {
                *cpu = cold_cpu(config);
                self.reset_devices(config, at);
            } else {
                let mut buttons = edge.buttons;
                if self.suzy.left_hand() {
                    buttons = (buttons & 15) | ((buttons & 0xa0) >> 1) | ((buttons & 0x50) << 1);
                }
                self.suzy.pad(buttons, edge.pause);
            }
        }
    }

    fn tick<P: Profile, X: Exec>(
        &mut self,
        cpu: &mut Cpu<P>,
        run: &mut Execution<'_, X>,
        at: u64,
        config: LynxConfig,
        video: &mut impl FrameSink,
    ) {
        // Phase 0. The loop excludes the horizon, then applies stamped inputs.
        self.inputs(cpu, at, config);
        let powered = self.mikey.powered();
        // Phase 1. Close any 48 kHz sample due at `at` using pre-tick stems.
        self.pcm.close_due(&mut self.mixer, at, powered);
        if !powered {
            self.service(cpu, run, at);
            self.mixer
                .integrate_tick(at, self.audio.stems(), self.audio.active_weights(), false);
            return;
        }
        let wire_high = self.mikey.tx_pin_drive();
        // Phase 2. LCD pixel emission (12-tick grid) uses pre-write palette and
        // existing pen FIFO half before Phase 3/5/7 mutations on this tick.
        if let Some(pixel) = self.mikey.tick_pixel() {
            video::emit_pixel(pixel, at, video);
        }
        // Phase 3. Shared domains, then linked slot across timers and audio 0..=3.
        let edges = self.mikey.tick_timers_with_audio(&mut self.audio);
        if edges.field {
            self.board.fields = self.board.fields.wrapping_add(1);
        }
        // Phase 4. RX uses the frozen wire and TX stages its next intent.
        self.mikey.tick_uart(wire_high, edges.timer4);
        // Phase 5. DMA samples DRAM before any CPU write on this tick.
        let claim = self
            .mikey
            .tick_bus(|address| self.dram.bytes()[usize::from(address)]);
        if claim.ticks != 0 {
            self.board.row = None;
            if self.mikey.sleeping() && claim.lcd_dma {
                self.suzy.queue_lcd_ticks(claim.ticks);
            }
            let start = cpu
                .in_flight()
                .and_then(|(_, _, timing)| timing.end)
                .unwrap_or(at);
            self.board.bus_until = self
                .board
                .bus_until
                .max(start)
                .saturating_add(u64::from(claim.ticks));
        }
        // Phase 6. IRQ takes the bus away from a sleeping Suzy.
        let woke = self.mikey.wake_irq();
        // Phase 7. A granted cycle drains even if its own strobe requests sleep.
        let sleeping = self.mikey.sleeping();
        let triggered = self.service(cpu, run, at);
        if !woke {
            self.suzy.tick_math(triggered);
            if sleeping && self.suzy.eligible() && cpu.in_flight().is_none() {
                self.suzy_transfer(run, at);
            }
        }
        self.mixer.integrate_tick(
            at,
            self.audio.stems(),
            self.audio.active_weights(),
            self.mikey.powered(),
        );
    }

    fn suzy_transfer<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        let dram = &mut self.dram;
        let row = &mut self.board.row;
        if self.suzy.advance_sprites(1, |access| {
            let (address, kind) = match access {
                RamAccess::Read(address) => (address, CycleKind::Read),
                RamAccess::Write(address, _) => (address, CycleKind::Write),
            };
            let addr = u32::from(address);
            if X::OBSERVED {
                run.probe(&ProbeEvent::Before {
                    master: SUZY_MASTER,
                    addr,
                    kind,
                    at,
                });
            }
            *row = None;
            let index = usize::from(address);
            let data = match access {
                RamAccess::Read(_) => dram.bytes()[index],
                RamAccess::Write(_, data) => {
                    assert!(dram.set(index, data));
                    data
                }
            };
            if X::OBSERVED {
                run.probe(&ProbeEvent::After {
                    master: SUZY_MASTER,
                    addr,
                    size: Size::Byte,
                    pc: None,
                    data: u32::from(data),
                    kind,
                    at,
                });
            }
            data
        }) {
            self.mikey.suzy_done();
        }
    }

    fn service<P: Profile, X: Exec>(
        &mut self,
        cpu: &mut Cpu<P>,
        run: &mut Execution<'_, X>,
        at: u64,
    ) -> bool {
        if let Some((proposal, grant, timing)) = cpu.in_flight() {
            if timing.effect == Some(at) {
                return self.effect(cpu, run, proposal, grant, at);
            }
            if timing.end != Some(at) {
                return false;
            }
            cpu.complete(proposal.id, at)
                .expect("retire Lynx CPU cycle");
            self.board.request = None;
        }
        self.arbitrate(cpu, run, at);
        false
    }

    fn arbitrate<P: Profile, X: Exec>(
        &mut self,
        cpu: &mut Cpu<P>,
        run: &mut Execution<'_, X>,
        at: u64,
    ) {
        if !self.mikey.powered() {
            return;
        }
        let Some(proposal) = cpu.proposal() else {
            return;
        };
        self.board.request.get_or_insert(at);
        if self.mikey.sleeping() || at < self.board.bus_until {
            if !cpu.was_held() {
                cpu.hold(proposal.id, self.lines())
                    .expect("Lynx cycles accept holds");
            }
            return;
        }
        let timing = at
            .checked_add(self.cost(proposal))
            .map_or_else(Timing::default, |end| Timing::timed(end - 1, end - 1, end));
        if X::OBSERVED && proposal.kind == AccessKind::Opcode {
            if <X::Obs as top_bus::Observer>::CPU_REGISTERS
                && let Some(observer) = run.exec.observer()
            {
                let r = cpu.registers();
                observer.cpu_registers(
                    0,
                    u32::from(r.pc),
                    [
                        r.pc,
                        u16::from(r.a),
                        u16::from(r.x),
                        u16::from(r.y),
                        u16::from(r.s),
                        u16::from(r.p),
                    ],
                );
            }
            run.probe(&ProbeEvent::Insn {
                master: 0,
                pc: u32::from(proposal.logical_address),
                at,
            });
        }
        cpu.grant(proposal.id, at, timing)
            .expect("grant an unoccupied Lynx bus");
        run.count(|c| c.masters[0].cycles += 1);
    }

    fn effect<P: Profile, X: Exec>(
        &mut self,
        cpu: &mut Cpu<P>,
        run: &mut Execution<'_, X>,
        proposal: Proposal,
        grant: u64,
        at: u64,
    ) -> bool {
        let address = proposal.pin_address;
        let kind = cycle_kind(proposal);
        let target = self.board.decode(address);
        let addr = u32::from(address);
        let triggered = target == Target::Suzy
            && matches!(address, 0xfc55 | 0xfc63)
            && matches!(proposal.direction, Direction::Write(_));
        if X::OBSERVED {
            run.probe(&ProbeEvent::Before {
                master: 0,
                addr,
                kind,
                at,
            });
        }
        let transfer = cpu
            .effect(proposal.id, at, |p| self.transfer(p, at))
            .expect("single Lynx CPU effect");
        cpu.sample(proposal.id, at, self.lines())
            .expect("single Lynx CPU sample");
        if X::OBSERVED {
            let data = u32::from(transfer.data);
            run.event(
                0,
                &Event::Cycle {
                    seq: u32::try_from(proposal.id & u64::from(u32::MAX))
                        .expect("masked request id"),
                    target: target as u16,
                    kind,
                    addr,
                    data,
                    status: CycleStatus::Ok,
                    request: self.board.request.expect("occupied Lynx bus"),
                    grant,
                    effect: at,
                    end: at + 1,
                },
            );
            run.probe(&ProbeEvent::After {
                master: 0,
                addr,
                size: Size::Byte,
                pc: None,
                data,
                kind,
                at,
            });
        }
        triggered
    }
}

const fn cycle_kind(proposal: Proposal) -> CycleKind {
    match (proposal.kind, proposal.direction) {
        (AccessKind::Opcode | AccessKind::DiscardedOpcode, _) => CycleKind::Fetch,
        (_, Direction::Read) => CycleKind::Read,
        (_, Direction::Write(_)) => CycleKind::Write,
    }
}

impl Composition for Lynx {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Lynx;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast | TableKind::Exact => &TABLE,
            TableKind::Audit => &EXACT,
        }
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        LynxTimebase.reference_bounds(from, target)
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, from: u64) {
        machine.run_with_video(run, from, &mut ());
    }
}

impl Machine {
    pub(super) fn run_with_video<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        from: u64,
        video: &mut impl FrameSink,
    ) {
        let config = self.parameters.config;
        match &mut self.cpu {
            MainCpu::I(cpu) => run_ticks(&mut self.bus, cpu, run, config, from, video),
            MainCpu::II(cpu) => run_ticks(&mut self.bus, cpu, run, config, from, video),
        }
    }
}

fn run_ticks<P: Profile, X: Exec>(
    bus: &mut Bus,
    cpu: &mut Cpu<P>,
    run: &mut Execution<'_, X>,
    config: LynxConfig,
    mut at: u64,
    video: &mut impl FrameSink,
) {
    while at < run.stop_at {
        bus.tick(cpu, run, at, config, video);
        if X::OBSERVED {
            run.verify_cut(at);
        }
        at += 1;
    }
}

impl System<Lynx> {
    /// Resolve a byte buffer and power on a standalone model.
    ///
    /// # Errors
    /// Refuses unresolved images, unsupported hardware and invalid state layouts.
    pub fn lynx_power_on(
        config: LynxConfig,
        boot: LynxBoot,
        image: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, LynxError> {
        let resolved = resolve(image, ResolveOptions::default()).map_err(LynxError::Cartridge)?;
        Self::lynx_power_on_resolved(config, boot, &resolved, instance)
    }

    /// Power on using cartridge metadata already resolved by the caller.
    /// The caller selects the console model in `config`.
    ///
    /// # Errors
    /// Refuses unsupported hardware and invalid state layouts.
    pub fn lynx_power_on_resolved(
        config: LynxConfig,
        boot: LynxBoot,
        image: &Resolved<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, LynxError> {
        let cart = Cart::from_resolved(image).ok_or(LynxError::CartridgeGeometry)?;
        let parameters = Parameters::new(config, &boot, image);
        let identity = MachineIdentity {
            fingerprint: parameters.fingerprint(),
            behaviour_epoch: 1,
            tables: TABLE.fingerprint(),
            continuations: &[],
            host_event_capacity: u16::try_from(HOST_SLOTS)
                .map_err(|_| LynxError::State(StateError::Layout))?,
        };
        let audio = Audio::power_on(config.model.lynx_ii());
        let mixer = LynxMixer::power_on(audio.active_weights());
        let pcm = PcmCapture::new(&mixer);
        let mut bus = Bus {
            board: LynxBoard::COLD,
            dram: MemBlock::new(
                MemId {
                    path: [0; 4],
                    key: 1,
                },
                MemClass::Volatile,
                65536,
            ),
            mikey: Mikey::power_on(config.model.lynx_ii(), 0),
            audio,
            mixer,
            pcm,
            suzy: Suzy::power_on(),
            boot,
            cart,
            model: config.model,
        };
        bus.reset_devices(config, 0);
        let machine = Machine {
            cpu: MainCpu::cold(config),
            bus,
            parameters,
        };
        let mut synced = Synced::new(machine, instance, &identity).map_err(LynxError::State)?;
        synced.set_cut(Time::lynx(0));
        Ok(Self::new(synced))
    }

    #[must_use]
    pub const fn lynx_config(&self) -> LynxConfig {
        self.machine.sys.parameters.config
    }

    #[must_use]
    pub fn lynx_registers(&self) -> Registers {
        self.machine.sys.cpu.registers()
    }

    #[must_use]
    pub fn lynx_peek(&self, address: u16) -> u8 {
        self.machine.sys.bus.peek(address)
    }

    #[must_use]
    pub fn lynx_ram(&self) -> &[u8] {
        self.machine.sys.bus.dram.bytes()
    }

    /// # Errors
    /// Rejects foreign or past ticks and a full input queue.
    pub fn submit_lynx(&mut self, at: Time, input: LynxInput) -> Result<(), SubmitError> {
        if !LynxTimebase.is_live(at) || at.edge == u64::MAX {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        let edge = match input {
            LynxInput::Pad { buttons, pause } => InputEdge {
                tick: at.edge,
                buttons,
                pause,
                power: false,
            },
            LynxInput::PowerOn => InputEdge {
                tick: at.edge,
                buttons: 0,
                pause: false,
                power: true,
            },
        };
        let queue = &mut self.machine.sys.bus.board.inputs;
        if queue[HOST_SLOTS - 1].is_some() {
            return Err(SubmitError::Full);
        }
        let index = queue.partition_point(|entry| entry.is_some_and(|other| other.tick <= at.edge));
        queue[index..].rotate_right(1);
        queue[index] = Some(edge);
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }
}
