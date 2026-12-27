// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, format};
use core::{fmt, num::NonZeroU64};

use sha1::{Digest, Sha1};

use top_6502::{
    AccessKind, Cpu, Direction, Lines, M65sc02, M65sc02BitOps, Profile, Proposal, Registers, Timing,
};
use top_bus::{
    Apply, Class, CycleKind, CycleStatus, Event, HackId, Observer, ProbeEvent, Size, SourceId,
    av::FrameSink, lynx_target,
};
use top_cart::lynx::cart::{
    Cart, EEPROM_BUSY_POLLS, EepromPhase, EepromState, LynxDurableSnapshot, LynxSaveError,
};
use top_cart::lynx::{
    BankKind, BootMode, Eeprom, EepromOrg, Format, ResolveError, ResolveOptions, Resolved,
    SaveWarning, resolve,
};
use top_lynx::hle::{
    HLE_HANDOFF_A, HLE_HANDOFF_MAPCTL, HLE_HANDOFF_MIKEY, HLE_HANDOFF_P, HLE_HANDOFF_S,
    HLE_HANDOFF_X, HLE_HANDOFF_Y, HleBootError, resolve_hle_boot,
};
use top_mikey::{Audio, LcdPixel, Mikey, TimerClocks};
use top_state::{
    MachineIdentity, MemBlock, MemClass, MemId, Pod, StateError, Synced, file::PowerOn,
};
use top_suzy::{CartAccess, RamAccess, SpriteBusEvent, SpriteTrace, Suzy};
use top_time::{DomainId, LynxTimebase, Time};

use super::{
    LynxExt,
    audio::{LynxMixer, PcmCapture},
    debug::{
        LYNX_APPLY_AUDIO_MONITOR, LYNX_APPLY_CART_ACCESS, LYNX_APPLY_CPU_CYCLE,
        LYNX_APPLY_EVENT_BUS, LYNX_APPLY_EVENT_IRQ, LYNX_APPLY_MIKEY_TIMER,
        LYNX_APPLY_PALETTE_WRITE, lynx_event_trace as ev_trace, lynx_guest_trace as guest,
        lynx_scb_trace as scb,
    },
    owner::KEY,
    state::{LynxScalars, Parameters},
    video,
};
use crate::{
    Composition, Exec, Execution, Resource, ResourceTable, SubmitError, System, TableKind,
};

pub(super) const HOST_SLOTS: usize = 32;
const SUZY_MASTER: u8 = 1;
pub(super) const POLICY: &[u8] = b"Lynx/CORE1/seed-v1/tie-v1/frame-cut-v1/mixer-v1";
const EXACT: ResourceTable = ResourceTable::exact::<2, { Resource::Global as usize + 1 }>(|seed| {
    top_state::xxh64(seed, POLICY)
});
pub(super) static TABLE: ResourceTable = EXACT;
static AUDIT: ResourceTable = EXACT.with_audit();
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

/// Construction-bound model, durable cold seed, BLL direct-load policy, and
/// optional HLE boot switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LynxConfig {
    pub model: LynxModel,
    pub seed: u64,
    /// Enable `HACK-0029` (`HackId::LynxBllDirectLoad`) for BLL `.o` images.
    /// Defaults to `true`; disable for strict mode to refuse BLL cleanly.
    pub bll_direct_load: bool,
    /// Optional boot-time `MachineAltering` clean-room HLE boot alternative
    /// (ADR-0005 §8.2, ADR-0027 §9.1). Defaults to `false`, never overrides a
    /// supplied boot ROM, and is refused under `Hardcore`, `Ranked`, and `Verify`.
    pub hle_boot: bool,
}

impl Default for LynxConfig {
    fn default() -> Self {
        Self {
            model: LynxModel::default(),
            seed: PowerOn::default().seed,
            bll_direct_load: true,
            hle_boot: false,
        }
    }
}

/// ADR-0005 / ADR-0027 §11.3 integrity claim classes enforced at the core
/// boundary and reused by `LynxSession` (`#405`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LynxClaim {
    Hardcore,
    Ranked,
    Verify,
}

/// Enforce the ADR-0027 §9.2 / §11.3 integrity claim gate for BLL direct load.
///
/// # Errors
/// Returns [`LynxError::ClaimRefused`] when `HACK-0029` (`HackId::LynxBllDirectLoad`)
/// is active under `Hardcore`, `Ranked`, or `Verify`.
pub const fn check_lynx_claim(
    claim: LynxClaim,
    bll_direct_load_active: bool,
) -> Result<(), LynxError> {
    if bll_direct_load_active {
        Err(LynxError::ClaimRefused {
            claim,
            hack: HackId::LynxBllDirectLoad,
        })
    } else {
        Ok(())
    }
}

/// Enforce the ADR-0005 §8.2 / ADR-0027 §9.1 integrity claim gate for the
/// optional HLE boot alternative.
///
/// # Errors
/// Returns [`LynxError::ClaimRefusedHle`] when HLE boot is active under
/// `Hardcore`, `Ranked`, or `Verify`.
pub const fn check_lynx_hle_claim(
    claim: LynxClaim,
    hle_boot_active: bool,
) -> Result<(), LynxError> {
    if hle_boot_active {
        Err(LynxError::ClaimRefusedHle { claim })
    } else {
        Ok(())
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
    HleBoot(HleBootError),
    Cartridge(ResolveError),
    CartridgeGeometry,
    DisabledHack(HackId),
    ClaimRefused { claim: LynxClaim, hack: HackId },
    ClaimRefusedHle { claim: LynxClaim },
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
            Self::HleBoot(error) => write!(out, "{error}"),
            Self::Cartridge(error) => write!(out, "{error}"),
            Self::CartridgeGeometry => out.write_str("Lynx cartridge RAM is unavailable"),
            Self::DisabledHack(hack) => {
                write!(out, "Atari Lynx launch requires disabled hack {hack:?}")
            }
            Self::ClaimRefused { claim, hack } => write!(
                out,
                "Integrity claim {claim:?} refuses Atari Lynx hack {hack:?}"
            ),
            Self::ClaimRefusedHle { claim } => write!(
                out,
                "Integrity claim {claim:?} refuses Atari Lynx HLE boot; supply a verified lynx-boot image"
            ),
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

    fn bll(model: LynxModel, load_addr: u16) -> Self {
        match model {
            LynxModel::LynxI => Self::I(bll_cpu(load_addr)),
            LynxModel::LynxII => Self::II(bll_cpu(load_addr)),
        }
    }

    fn hle(model: LynxModel, entry_addr: u16) -> Self {
        match model {
            LynxModel::LynxI => Self::I(hle_cpu(entry_addr)),
            LynxModel::LynxII => Self::II(hle_cpu(entry_addr)),
        }
    }

    pub(super) fn registers(&self) -> Registers {
        match self {
            Self::I(cpu) => cpu.registers(),
            Self::II(cpu) => cpu.registers(),
        }
    }

    pub(super) fn was_held(&self) -> bool {
        match self {
            Self::I(cpu) => cpu.was_held(),
            Self::II(cpu) => cpu.was_held(),
        }
    }

    pub(super) fn in_flight_address(&self) -> Option<u16> {
        match self {
            Self::I(cpu) => cpu
                .in_flight()
                .map(|(proposal, _, _)| proposal.logical_address),
            Self::II(cpu) => cpu
                .in_flight()
                .map(|(proposal, _, _)| proposal.logical_address),
        }
    }

    pub(super) fn in_flight_timing(&self) -> Option<Timing> {
        match self {
            Self::I(cpu) => cpu.in_flight().map(|(_, _, timing)| timing),
            Self::II(cpu) => cpu.in_flight().map(|(_, _, timing)| timing),
        }
    }

    pub(super) fn debug_between_instructions(&self) -> bool {
        match self {
            Self::I(cpu) => cpu.debug_between_instructions(),
            Self::II(cpu) => cpu.debug_between_instructions(),
        }
    }

    pub(super) fn debug_register(&self, register: top_6502::DebugRegister) -> u16 {
        match self {
            Self::I(cpu) => cpu.debug_register(register),
            Self::II(cpu) => cpu.debug_register(register),
        }
    }

    pub(super) fn debug_poke(
        &mut self,
        register: top_6502::DebugRegister,
        value: u32,
    ) -> Result<(), top_6502::DebugPokeError> {
        match self {
            Self::I(cpu) => cpu.debug_poke(register, value),
            Self::II(cpu) => cpu.debug_poke(register, value),
        }
    }

    pub(super) fn in_flight_grant(&self) -> Option<u64> {
        match self {
            Self::I(cpu) => cpu.in_flight().map(|(_, grant, _)| grant),
            Self::II(cpu) => cpu.in_flight().map(|(_, grant, _)| grant),
        }
    }
}

/// Per-pass opt-in debug observation flags (always `false` on `Play`).
#[derive(Clone, Copy, Default)]
pub(super) struct ObserveOpts {
    pub(super) mikey: bool,
    pub(super) events: bool,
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

pub(super) struct BllProgram {
    pub(super) load_addr: u16,
    pub(super) payload: Box<[u8]>,
}

pub(super) struct HleProgram {
    pub(super) entry_addr: u16,
    pub(super) payload: Box<[u8]>,
}

pub(super) struct Bus {
    pub(super) board: LynxBoard,
    pub(super) dram: MemBlock,
    pub(super) mikey: Mikey,
    pub(super) audio: Audio,
    pub(super) mixer: LynxMixer,
    pub(super) pcm: PcmCapture,
    pub(super) suzy: Suzy,
    pub(super) boot: Option<LynxBoot>,
    pub(super) bll: Option<BllProgram>,
    pub(super) hle: Option<HleProgram>,
    pub(super) cart: Cart,
    pub(super) model: LynxModel,
    link: Option<LinkPins>,
}

#[derive(Clone, Copy)]
struct LinkPins {
    wire_high: bool,
    local_high: bool,
    noexp: bool,
    masters: (u8, u8),
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub(super) enum Target {
    Ram = 0,
    Rom = 1,
    Map = 2,
    Mikey = 3,
    Suzy = 4,
}

impl LynxBoard {
    pub(super) const fn decode(&self, address: u16) -> Target {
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

/// The provisional part of `HACK-0029`: the state a BLL loader is assumed to
/// hand to the program it received (`U-2258`, confidence `single-source`).
/// Everything a hardware capture of that handoff would replace is in these
/// three items and in the zero fill of DRAM in `reset_devices`. The header
/// checks and the load itself follow from the file format.
///
/// Mikey writes, in order: `TIM0BKUP`, `TIM0CTLA`, `TIM0CNT`, `TIM2BKUP`,
/// `TIM2CTLA`, `TIM2CNT`, `DISPCTL`, `PBKUP`. The palette `$FDA0..=$FDBF` is
/// zeroed after them.
const BLL_HANDOFF_MIKEY: [(u8, u8); 8] = [
    (0x00, 0x9e),
    (0x01, 0x18),
    (0x02, 0x9e),
    (0x08, 0x68),
    (0x09, 0x1f),
    (0x0a, 0x68),
    (0x92, 0x09),
    (0x93, 0x29),
];

/// `MAPCTL` at the handoff: the ROM and the vector overlays are off.
const BLL_HANDOFF_MAPCTL: u8 = 0x0c;

/// CPU registers at the handoff: `A`, `X` and `Y` clear, an empty stack and
/// interrupts masked.
fn bll_cpu<P: Profile>(load_addr: u16) -> Cpu<P> {
    Cpu::new(Registers {
        pc: load_addr,
        a: 0,
        x: 0,
        y: 0,
        s: 0xff,
        p: 0x34,
    })
}

/// CPU registers at the clean-room HLE boot handoff (ADR-0027 §9.1).
fn hle_cpu<P: Profile>(entry_addr: u16) -> Cpu<P> {
    Cpu::new(Registers {
        pc: entry_addr,
        a: HLE_HANDOFF_A,
        x: HLE_HANDOFF_X,
        y: HLE_HANDOFF_Y,
        s: HLE_HANDOFF_S,
        p: HLE_HANDOFF_P,
    })
}

fn resolve_hle_program(image: &Resolved<'_>) -> Result<HleProgram, LynxError> {
    let bank0 = image.board().geometry.banks[0];
    if bank0.kind != BankKind::Rom || bank0.blocks == 0 || bank0.page_size == 0 {
        return Err(LynxError::HleBoot(HleBootError::MissingBank0));
    }
    let start = image.rom_offsets()[0];
    let payload = image.payload();
    let end = start.saturating_add(bank0.capacity()).min(payload.len());
    if start >= end {
        return Err(LynxError::HleBoot(HleBootError::MissingBank0));
    }
    let bank0_bytes = &payload[start..end];
    let entry =
        resolve_hle_boot(bank0_bytes, bank0.blocks, bank0.page_size).map_err(LynxError::HleBoot)?;
    let bytes = &bank0_bytes[entry.rom_start..entry.rom_start + usize::from(entry.len)];
    Ok(HleProgram {
        entry_addr: entry.dest,
        payload: Box::from(bytes),
    })
}

#[derive(Default)]
struct TickObservation {
    mikey: bool,
    events: bool,
    guest: bool,
    audio: Option<AudioObservation>,
}

#[derive(Default)]
struct AudioObservation {
    last: Option<([i8; 4], [[u8; 4]; 2])>,
}

impl AudioObservation {
    fn record<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        mixer: &LynxMixer,
        powered: bool,
    ) {
        let signal = if powered {
            (mixer.stems(), mixer.weights())
        } else {
            ([0; 4], [[0; 4]; 2])
        };
        if self.last == Some(signal) {
            return;
        }
        self.last = Some(signal);
        let (stems, weights) = signal;
        let packed = weights
            .into_iter()
            .flatten()
            .rev()
            .fold(0, |packed, weight| (packed << 4) | u32::from(weight));
        emit_apply(
            run,
            LYNX_APPLY_AUDIO_MONITOR,
            SourceId::Device(lynx_target::MIKEY),
            Class::Change,
            at,
            0,
            0,
            u32::from_le_bytes(stems.map(|s| s.to_le_bytes()[0])),
            packed,
        );
    }
}

fn cart_access(cart: &mut Cart, port: u8, access: CartAccess) -> u8 {
    let write = match access {
        CartAccess::Read => None,
        CartAccess::Write(byte) => Some(byte),
    };
    cart.access(port, write)
}

type CartAccessSnapshot = (Option<(u8, u8, u32)>, EepromState);

impl Bus {
    pub(super) fn sync_cart_pins(&mut self) {
        let pins = self.mikey.cart_pins();
        self.cart.pins(pins.strobe, pins.serial_data, pins.audin);
    }

    fn apply_bll_mikey(&mut self) {
        for (register, value) in BLL_HANDOFF_MIKEY {
            self.mikey.write(register, value, false);
        }
        for pen in 0..16u8 {
            self.mikey.write(0xa0 + pen, 0, false);
            self.mikey.write(0xb0 + pen, 0, false);
        }
    }

    fn apply_hle_mikey(&mut self) {
        for (register, value) in HLE_HANDOFF_MIKEY {
            self.mikey.write(register, value, false);
        }
    }

    pub(super) fn bll_dram_range(&self) -> core::ops::Range<usize> {
        if let Some(program) = &self.bll {
            let start = usize::from(program.load_addr);
            start..start + program.payload.len()
        } else if let Some(program) = &self.hle {
            let start = usize::from(program.entry_addr);
            start..start + program.payload.len()
        } else {
            0..0
        }
    }

    fn reset_devices(&mut self, config: LynxConfig, at: u64) {
        let source = power(config);
        if let Some(bll) = &self.bll {
            assert!(self.dram.fill(0, 65536, 0));
            assert!(self.dram.write(usize::from(bll.load_addr), &bll.payload));
        } else if let Some(hle) = &self.hle {
            assert!(self.dram.fill(0, 65536, 0));
            assert!(self.dram.write(5, &hle.entry_addr.to_le_bytes()));
            assert!(self.dram.write(usize::from(hle.entry_addr), &hle.payload));
        } else {
            for address in 0..=u16::MAX {
                let byte = source.byte(*b"LXBD", config.model as u8, 1, u64::from(address));
                assert!(self.dram.set(usize::from(address), byte));
            }
        }
        self.mikey = Mikey::power_on(
            config.model.lynx_ii(),
            source.byte(*b"MIKY", config.model as u8, 1, 0),
        );
        if self.bll.is_some() {
            self.apply_bll_mikey();
        } else if self.hle.is_some() {
            self.apply_hle_mikey();
        }
        self.audio = Audio::power_on(config.model.lynx_ii());
        if at == 0 {
            self.mixer = LynxMixer::power_on(self.audio.active_weights());
            self.pcm.sync_edge(&self.mixer);
        } else {
            self.mixer
                .set_state(self.audio.stems(), self.audio.active_weights());
        }
        self.suzy = Suzy::power_on();
        self.cart.reset_power_on();
        if self.hle.is_some() {
            self.sync_cart_pins();
        }
        self.board = LynxBoard {
            map: if self.bll.is_some() {
                BLL_HANDOFF_MAPCTL
            } else if self.hle.is_some() {
                HLE_HANDOFF_MAPCTL
            } else {
                0
            },
            map_written: self.bll.is_some() || self.hle.is_some(),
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
        self.peek_with_noexp(address, true)
    }

    pub(super) fn peek_with_noexp(&self, address: u16, noexp: bool) -> u8 {
        let reg = address.to_le_bytes()[0];
        match self.board.decode(address) {
            Target::Ram => self.ram(address),
            Target::Rom => self
                .boot
                .as_ref()
                .map_or(0xff, |boot| boot.bytes[usize::from(address - 0xfe00)]),
            Target::Map if self.model.lynx_ii() => (self.board.map | 0x70) ^ 0x80,
            Target::Map => self.board.map,
            Target::Mikey if matches!(reg, 0x20..=0x50) => self.audio.read(reg),
            Target::Mikey => self.mikey.read(reg, noexp, self.cart.audin_out()),
            Target::Suzy if matches!(reg, 0xb2 | 0xb3) => self.cart.peek(reg - 0xb2),
            Target::Suzy => self.suzy.peek(reg),
        }
    }

    fn master(&self) -> u8 {
        self.link.map_or(0, |pins| pins.masters.0)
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

    fn transfer<const CAPTURE: bool>(
        &mut self,
        proposal: Proposal,
        at: u64,
        clocks: &mut TimerClocks,
    ) -> u8 {
        let address = proposal.pin_address;
        let reg = address.to_le_bytes()[0];
        let target = self.board.decode(address);
        let data = match proposal.direction {
            Direction::Read if target == Target::Suzy => self
                .suzy
                .read(reg, |port, op| cart_access(&mut self.cart, port, op)),
            Direction::Read if target == Target::Mikey && matches!(reg, 0x20..=0x50) => {
                self.audio.read(reg)
            }
            Direction::Read if target == Target::Mikey => {
                let audin = if reg == 0x8b && self.mikey.cart_pins().audin.is_none() {
                    self.cart.poll_audin()
                } else {
                    self.cart.audin_out()
                };
                self.mikey
                    .read_bus(reg, self.link.is_none_or(|pins| pins.noexp), audin)
            }
            Direction::Read => self.peek(address),
            Direction::Write(data) => {
                self.write::<CAPTURE>(target, address, data, clocks);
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

    fn write<const CAPTURE: bool>(
        &mut self,
        target: Target,
        address: u16,
        data: u8,
        clocks: &mut TimerClocks,
    ) {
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
                    let edges = if CAPTURE && matches!(reg, 0..=0x1f) && reg & 3 == 3 {
                        let (edges, sample) =
                            self.mikey.write_observed(reg, data, self.suzy.eligible());
                        *clocks = sample;
                        edges
                    } else {
                        self.mikey.write(reg, data, self.suzy.eligible())
                    };
                    if edges.timer4 {
                        if let Some(pins) = self.link {
                            self.mikey
                                .software_link_uart_borrow(pins.wire_high, pins.local_high);
                        } else {
                            let wire_high = self.mikey.tx_pin_drive();
                            self.mikey.software_uart_borrow(wire_high);
                        }
                    }
                    self.board.fields = self.board.fields.wrapping_add(u64::from(edges.field));
                    if edges.audio0 {
                        self.audio.link_channel(0);
                    }
                    if matches!(reg, 0x04..=0x07 | 0x0c..=0x0f | 0x14..=0x17 | 0x1c..=0x1f) {
                        self.audio.refresh_ultrasonic(self.mikey.timer7_period());
                    }
                    self.sync_cart_pins();
                }
            }
            Target::Suzy => {
                if self
                    .suzy
                    .write(reg, data, |port, op| cart_access(&mut self.cart, port, op))
                {
                    self.mikey.suzy_done();
                }
            }
        }
    }

    fn inputs<P: Profile, X: Exec>(
        &mut self,
        cpu: &mut Cpu<P>,
        run: &mut Execution<'_, X>,
        at: u64,
        config: LynxConfig,
        observe_guest: bool,
    ) {
        while let Some(edge) = self.board.inputs[0].filter(|edge| edge.tick == at) {
            self.board.inputs.rotate_left(1);
            self.board.inputs[HOST_SLOTS - 1] = None;
            if edge.power {
                *cpu = match (&self.bll, &self.hle) {
                    (Some(bll), _) => bll_cpu(bll.load_addr),
                    (None, Some(hle)) => hle_cpu(hle.entry_addr),
                    (None, None) => cold_cpu(config),
                };
                self.reset_devices(config, at);
                if X::OBSERVED && observe_guest {
                    let range = self.bll_dram_range();
                    emit_guest(
                        run,
                        at,
                        guest::POWER,
                        [
                            u32::try_from(range.start).expect("DRAM start"),
                            u32::try_from(range.end).expect("DRAM end"),
                            0,
                        ],
                    );
                }
            } else {
                let mut buttons = edge.buttons;
                if self.suzy.left_hand() {
                    buttons = (buttons & 15) | ((buttons & 0xa0) >> 1) | ((buttons & 0x50) << 1);
                }
                self.suzy.pad(buttons, edge.pause);
            }
        }
    }

    #[allow(clippy::too_many_lines)] // Single-tick Lynx hardware phase order (ADR-0027 §4).
    fn tick<P: Profile, X: Exec>(
        &mut self,
        cpu: &mut Cpu<P>,
        run: &mut Execution<'_, X>,
        at: u64,
        config: LynxConfig,
        video: &mut impl FrameSink,
        observation: &mut TickObservation,
    ) -> Option<LcdPixel> {
        let observe = Observations {
            mikey: observation.mikey,
            events: observation.events,
            guest: observation.guest,
        };
        // Phase 0. The loop excludes the horizon, then applies stamped inputs.
        self.inputs(cpu, run, at, config, observe.guest);
        let powered = self.mikey.powered();
        // Phase 1. Close any 48 kHz sample due at `at` using pre-tick stems.
        self.pcm.close_due(&mut self.mixer, at, powered);
        if !powered {
            self.service(cpu, run, at, observe);
            self.integrate_audio(run, at, false, observation);
            return None;
        }
        let wire_high = if let Some(pins) = &mut self.link {
            pins.local_high = self.mikey.local_tx_high();
            pins.wire_high
        } else {
            self.mikey.tx_pin_drive()
        };
        // Phase 2. LCD pixel emission (12-tick grid) uses pre-write palette and
        // existing pen FIFO half before Phase 3/5/7 mutations on this tick.
        let pixel = self.mikey.tick_pixel();
        if let Some(pixel) = pixel {
            video::emit_pixel(pixel, at, video);
        }
        let prev_irq_pending = if X::OBSERVED && observe.events {
            self.mikey.read(0x80, true, true)
        } else {
            0
        };
        // Phase 3. Shared domains, then linked slot across timers and audio 0..=3.
        let edges = if X::OBSERVED && (observe.mikey || observe.events) {
            let (edges, clocks) = self.mikey.tick_timers_with_audio_observed(&mut self.audio);
            if observe.mikey {
                self.emit_timer_clocks(run, at, clocks, false);
            }
            if observe.events {
                if clocks.borrowed & 1 != 0 {
                    self.emit_event_line_start(run, at, edges.field);
                }
                let timer_irqs = clocks.borrowed & !0x10;
                if timer_irqs != 0 {
                    self.emit_event_irq(run, at, timer_irqs, prev_irq_pending, false);
                }
            }
            edges
        } else {
            self.mikey.tick_timers_with_audio(&mut self.audio)
        };
        if edges.field {
            self.board.fields = self.board.fields.wrapping_add(1);
            emit_apply(
                run,
                super::debug::LYNX_APPLY_FIELD_EDGE,
                SourceId::Device(lynx_target::MIKEY),
                Class::Change,
                at,
                0,
                u32::from(self.mikey.lcd_ref().latched_dispadr()),
                u32::from(self.mikey.lcd_ref().visible_lines()),
                u32::try_from(self.board.fields & u64::from(u32::MAX))
                    .expect("masked field counter"),
            );
        }
        // Phase 4. RX uses the frozen wire and TX stages its next intent.
        let had_overrun = X::OBSERVED && observe.guest && self.mikey.uart_overrun();
        self.mikey.tick_uart(wire_high, edges.timer4);
        if X::OBSERVED && observe.guest {
            self.observe_uart_overrun(run, at, had_overrun, 0);
        }
        if X::OBSERVED && observe.events {
            let cur_irq = self.mikey.read(0x80, true, true);
            if (cur_irq & 0x10) != 0 && (prev_irq_pending & 0x10) == 0 {
                self.emit_event_irq(run, at, 0x10, prev_irq_pending, false);
            }
        }
        if edges.timer4 {
            emit_apply(
                run,
                super::debug::LYNX_APPLY_UART_TICK,
                SourceId::Device(lynx_target::MIKEY),
                Class::Sample,
                at,
                u8::from(wire_high),
                0xfd8c,
                u32::from(self.mikey.read(0x8c, true, true)),
                u32::from(self.mikey.read(0x8d, true, true)),
            );
        }
        // Phase 5. DMA samples DRAM before any CPU write on this tick.
        let claim = self.mikey.tick_bus(|address| {
            let value = self.dram.bytes()[usize::from(address)];
            if X::OBSERVED && observe.guest {
                emit_guest(
                    run,
                    at,
                    guest::DRAM_READ,
                    [u32::from(address), u32::from(value), 2],
                );
            }
            value
        });
        if claim.ticks != 0 {
            emit_apply(
                run,
                super::debug::LYNX_APPLY_LCD_DMA,
                SourceId::Device(lynx_target::MIKEY),
                Class::Start,
                at,
                u8::from(claim.lcd_dma),
                u32::from(self.mikey.lcd_ref().dma_address()),
                u32::from(claim.ticks),
                u32::from(self.mikey.lcd_ref().raster()),
            );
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
            if X::OBSERVED && observe.events {
                let stall_start = self.board.bus_until.saturating_sub(u64::from(claim.ticks));
                let offset = u32::try_from(stall_start.saturating_sub(at)).unwrap_or(u32::MAX);
                let lcd = self.mikey.lcd_ref();
                emit_apply(
                    run,
                    LYNX_APPLY_EVENT_BUS,
                    SourceId::Device(lynx_target::MIKEY),
                    Class::Start,
                    at,
                    ev_trace::BUS_CLAIM,
                    u32::from(lcd.dma_address()) | (u32::from(claim.lcd_dma) << 16),
                    offset,
                    u32::from(claim.ticks)
                        | (u32::from(lcd.raster()) << 8)
                        | (u32::from(self.mikey.sleeping()) << 16),
                );
            }
        }
        // Phase 6. IRQ takes the bus away from a sleeping Suzy.
        let woke = self.mikey.wake_irq();
        if woke {
            emit_apply(
                run,
                super::debug::LYNX_APPLY_IRQ_WAKE,
                SourceId::Device(lynx_target::MIKEY),
                Class::Change,
                at,
                0,
                0xfd80,
                u32::from(self.mikey.read(0x80, true, true)),
                0,
            );
        }
        // Phase 7. A granted cycle drains even if its own strobe requests sleep.
        let sleeping = self.mikey.sleeping();
        let triggered = self.service(cpu, run, at, observe);
        if !woke {
            self.suzy.tick_math(triggered);
            if sleeping && self.suzy.eligible() && cpu.in_flight().is_none() {
                self.suzy_transfer(run, at, observe);
            }
        }
        if X::OBSERVED && observe.guest && self.sleep_without_wake_source() {
            emit_guest(run, at, guest::SLEEP, [0xfd91, 0, 0]);
        }
        let prev_stems = if X::OBSERVED && <X::Obs as Observer>::BUS_STREAMS {
            self.mixer.stems()
        } else {
            [0; 4]
        };
        self.integrate_audio(run, at, self.mikey.powered(), observation);
        if X::OBSERVED && <X::Obs as Observer>::BUS_STREAMS {
            let next_stems = self.audio.stems();
            if next_stems != prev_stems {
                emit_apply(
                    run,
                    super::debug::LYNX_APPLY_AUDIO_STEMS,
                    SourceId::Device(lynx_target::MIKEY),
                    Class::Change,
                    at,
                    self.audio.ultrasonic_mute(),
                    0xfd20,
                    u32::from_le_bytes(next_stems.map(|s| s.to_le_bytes()[0])),
                    u32::from(self.audio.read(0x50)),
                );
            }
        }
        pixel
    }

    #[inline]
    fn integrate_audio<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        powered: bool,
        observation: &mut TickObservation,
    ) {
        self.mixer
            .integrate_tick(at, self.audio.stems(), self.audio.active_weights(), powered);
        if X::OBSERVED
            && let Some(audio) = &mut observation.audio
        {
            audio.record(run, at, &self.mixer, powered);
        }
    }

    fn suzy_transfer<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        observe: Observations,
    ) {
        let master = self.link.map_or(SUZY_MASTER, |pins| pins.masters.1);
        let lcd_debt_before = if X::OBSERVED && observe.events {
            self.suzy.sprite_lcd_debt()
        } else {
            0
        };
        let dram = &mut self.dram;
        let row = &mut self.board.row;
        let mut transfer = |run: &mut Execution<'_, X>, access| {
            let (address, kind) = match access {
                RamAccess::Read(address) => (address, CycleKind::Read),
                RamAccess::Write(address, _) => (address, CycleKind::Write),
            };
            let addr = u32::from(address);
            if X::OBSERVED {
                run.probe(&ProbeEvent::Before {
                    master,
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
            if X::OBSERVED && observe.guest {
                let tag = if kind.is_write() {
                    guest::DRAM_WRITE
                } else {
                    guest::DRAM_READ
                };
                emit_guest(run, at, tag, [addr, u32::from(data), 1]);
            }
            if X::OBSERVED {
                run.probe(&ProbeEvent::After {
                    master,
                    addr,
                    size: Size::Byte,
                    pc: None,
                    data: u32::from(data),
                    kind,
                    at,
                });
            }
            data
        };
        let done = if X::OBSERVED && wants_scb_facts(run) {
            self.suzy.advance_sprites_observed(1, |event| match event {
                SpriteBusEvent::Ram(access) => transfer(run, access),
                SpriteBusEvent::Trace(trace) => {
                    emit_scb_trace(run, at, trace, observe.guest);
                    0
                }
            })
        } else {
            self.suzy.advance_sprites(1, |access| transfer(run, access))
        };
        if X::OBSERVED && observe.events && !done {
            let lcd_debt_after = self.suzy.sprite_lcd_debt();
            if lcd_debt_after < lcd_debt_before {
                let granted = lcd_debt_before - lcd_debt_after;
                let total_stolen = u32::from(self.suzy.sprite_stolen()) + 1;
                emit_apply(
                    run,
                    LYNX_APPLY_EVENT_BUS,
                    SourceId::Device(lynx_target::SUZY),
                    Class::Start,
                    at,
                    ev_trace::SUZY_LCD_GRANT,
                    u32::from(self.suzy.debug_view().scb),
                    total_stolen,
                    u32::try_from(granted).unwrap_or(28),
                );
            }
        }
        if done {
            self.mikey.suzy_done();
            emit_apply(
                run,
                super::debug::LYNX_APPLY_SUZY_DONE,
                SourceId::Device(lynx_target::SUZY),
                Class::Change,
                at,
                0,
                u32::from(self.suzy.debug_view().scb),
                u32::from(self.suzy.peek(0x92)),
                0,
            );
        }
    }

    fn service<P: Profile, X: Exec>(
        &mut self,
        cpu: &mut Cpu<P>,
        run: &mut Execution<'_, X>,
        at: u64,
        observe: Observations,
    ) -> bool {
        let mut completed_at = None;
        if let Some((proposal, grant, timing)) = cpu.in_flight() {
            if timing.effect == Some(at) {
                return self.effect(cpu, run, proposal, grant, at, observe);
            }
            if timing.end != Some(at) {
                return false;
            }
            cpu.complete(proposal.id, at)
                .expect("retire Lynx CPU cycle");
            self.board.request = None;
            completed_at = Some(at);
        }
        self.arbitrate(cpu, run, at, completed_at);
        false
    }

    fn arbitrate<P: Profile, X: Exec>(
        &mut self,
        cpu: &mut Cpu<P>,
        run: &mut Execution<'_, X>,
        at: u64,
        completed_at: Option<u64>,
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
        cpu.grant(proposal.id, at, timing)
            .expect("grant an unoccupied Lynx bus");
        run.count(|c| c.masters[0].cycles += 1);
        if X::OBSERVED && proposal.kind == AccessKind::Opcode {
            if <X::Obs as Observer>::CPU_REGISTERS {
                run.observe(|observer| {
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
                });
            }
            // The cycle that completed at this edge retires the previous instruction.
            // Holding that retirement (ADR-0013 rule 1) shows the registers of the
            // instruction about to run and leaves the CPU between instructions.
            run.probe_committed(
                &ProbeEvent::Insn {
                    master: self.master(),
                    pc: u32::from(proposal.logical_address),
                    at,
                },
                completed_at,
            );
        }
    }

    #[allow(clippy::too_many_lines)] // Single CPU bus-effect commit and observation site.
    fn effect<P: Profile, X: Exec>(
        &mut self,
        cpu: &mut Cpu<P>,
        run: &mut Execution<'_, X>,
        proposal: Proposal,
        grant: u64,
        at: u64,
        observe: Observations,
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
                master: self.master(),
                addr,
                kind,
                at,
            });
        }
        let eeprom = (X::OBSERVED
            && observe.guest
            && ((target == Target::Suzy && matches!(address, 0xfcb2..=0xfcb3))
                || (target == Target::Mikey && kind.is_write())))
        .then(|| self.cart.state().eeprom);
        let had_overrun =
            X::OBSERVED && observe.guest && target == Target::Mikey && self.mikey.uart_overrun();
        let cart_obs = (X::OBSERVED && <X::Obs as Observer>::BUS_STREAMS)
            .then(|| self.cart_access_snapshot(target, address))
            .flatten();
        let was_sleeping = X::OBSERVED && observe.events && self.mikey.sleeping();
        let was_powered = X::OBSERVED && observe.events && self.mikey.powered();
        let prev_irq = if X::OBSERVED && observe.events && target == Target::Mikey {
            self.mikey.read(0x80, true, true)
        } else {
            0
        };
        let transfer = cpu
            .effect(proposal.id, at, |p| {
                if X::OBSERVED
                    && (observe.mikey || observe.events)
                    && target == Target::Mikey
                    && matches!(p.direction, Direction::Write(_))
                {
                    self.observed_mikey_write(run, p, at, observe, prev_irq)
                } else {
                    self.transfer::<false>(p, at, &mut TimerClocks::default())
                }
            })
            .expect("single Lynx CPU effect");
        cpu.sample(proposal.id, at, self.lines())
            .expect("single Lynx CPU sample");
        if X::OBSERVED && observe.guest {
            let data = transfer.data;
            self.observe_cpu_cycle(run, at, proposal, target, data);
            if let Some(before) = eeprom
                && let Some(reason) = self.cart.eeprom_violation_since(before)
            {
                emit_guest(
                    run,
                    at,
                    guest::EEPROM,
                    [
                        addr,
                        u32::from(reason as u8),
                        u32::from(before.bits_remaining) | (u32::from(kind.is_write()) << 8),
                    ],
                );
            }
            if target == Target::Mikey {
                self.observe_uart_overrun(run, at, had_overrun, addr);
            }
        }
        if X::OBSERVED {
            self.emit_cpu_effect(
                run,
                proposal,
                target,
                kind,
                grant,
                at,
                transfer.data,
                cart_obs,
            );
        }
        if X::OBSERVED && observe.events {
            if !was_sleeping && self.mikey.sleeping() {
                emit_apply(
                    run,
                    LYNX_APPLY_EVENT_BUS,
                    SourceId::Device(lynx_target::MIKEY),
                    Class::Start,
                    at,
                    ev_trace::SLEEP_ENTER,
                    u32::from(self.suzy.debug_view().scb),
                    u32::from(self.suzy.peek(0x92)),
                    0,
                );
            }
            if was_powered != self.mikey.powered() {
                emit_apply(
                    run,
                    LYNX_APPLY_EVENT_BUS,
                    SourceId::Device(lynx_target::MIKEY),
                    Class::Change,
                    at,
                    ev_trace::POWER_CHANGE,
                    0xfd87,
                    u32::from(self.mikey.powered()),
                    0,
                );
            }
        }
        if X::OBSERVED
            && target == Target::Suzy
            && address == 0xfc91
            && let Direction::Write(strobe) = proposal.direction
            && wants_scb_facts(run)
        {
            let view = self.suzy.debug_view();
            let fields = self.board.fields.to_le_bytes();
            emit_apply(
                run,
                scb::RESOURCE,
                SourceId::Device(lynx_target::SUZY),
                Class::Sample,
                at,
                scb::SPRGO,
                u32::from(view.scb) | (u32::from(strobe) << 16),
                u32::from_le_bytes([fields[0], fields[1], fields[2], fields[3]]),
                u32::from_le_bytes([fields[4], fields[5], fields[6], fields[7]]),
            );
        }
        triggered
    }

    fn observe_cpu_cycle<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        proposal: Proposal,
        target: Target,
        value: u8,
    ) {
        let address = u32::from(proposal.pin_address);
        let data = u32::from(value);
        match (proposal.kind, address) {
            (AccessKind::StackPush, 0x0100) => {
                emit_guest(run, at, guest::PUSH_WRAP, [address, data, 0]);
            }
            (AccessKind::StackPull, 0x0100) => {
                emit_guest(run, at, guest::PULL_WRAP, [address, data, 0]);
            }
            _ => {}
        }
        match proposal.direction {
            Direction::Write(_) if matches!(target, Target::Ram | Target::Rom) => {
                emit_guest(run, at, guest::DRAM_WRITE, [address, data, 0]);
            }
            Direction::Read
                if !matches!(
                    proposal.kind,
                    AccessKind::DummyRead | AccessKind::DiscardedOpcode
                ) =>
            {
                if target == Target::Ram {
                    let tag = if proposal.kind == AccessKind::Opcode {
                        guest::DRAM_FETCH
                    } else {
                        guest::DRAM_READ
                    };
                    emit_guest(run, at, tag, [address, data, 0]);
                }
                if target == Target::Suzy
                    && matches!(address, 0xfc52..=0xfc55 | 0xfc60..=0xfc63 | 0xfc6c..=0xfc6f)
                    && self.suzy.math_ticks() != 0
                {
                    let sample =
                        u32::from(self.suzy.math_ticks()) | (u32::from(self.suzy.peek(0x92)) << 16);
                    emit_guest(run, at, guest::MATH_READ, [address, data, sample]);
                }
            }
            _ => {}
        }
    }

    fn sleep_without_wake_source(&self) -> bool {
        self.mikey.sleeping()
            && self.mikey.enabled_irq_mask() == 0
            && self.suzy.peek(0x92) & 0x81 == 0
    }

    fn observe_uart_overrun<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        before: bool,
        trigger: u32,
    ) {
        if !before && self.mikey.uart_overrun() {
            emit_guest(
                run,
                at,
                guest::UART_OVERRUN,
                [
                    0xfd8c,
                    u32::from(self.mikey.read(0x8c, true, true)),
                    trigger,
                ],
            );
        }
    }

    fn cart_access_snapshot(&self, target: Target, address: u16) -> Option<CartAccessSnapshot> {
        if target != Target::Suzy || !matches!(address, 0xfcb2 | 0xfcb3) {
            return None;
        }
        let port = u8::try_from(address - 0xfcb2).expect("cart port 0 or 1");
        Some((
            self.cart.current_access_backing(port),
            self.cart.state().eeprom,
        ))
    }

    #[allow(clippy::too_many_arguments)] // Flat observed CPU-cycle fields, compiled away on Play.
    fn emit_cpu_effect<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        proposal: Proposal,
        target: Target,
        kind: CycleKind,
        grant: u64,
        at: u64,
        byte: u8,
        cart_obs: Option<CartAccessSnapshot>,
    ) {
        if X::OBSERVED {
            let addr = u32::from(proposal.pin_address);
            let data = u32::from(byte);
            emit_apply(
                run,
                LYNX_APPLY_CPU_CYCLE,
                SourceId::Master(self.master()),
                Class::Sample,
                at,
                proposal.kind as u8,
                addr,
                data | (u32::from(target as u16) << 8),
                u32::try_from(at.saturating_sub(grant).min(u64::from(u32::MAX)))
                    .unwrap_or(u32::MAX),
            );
            if let Some((backing, prev_eeprom)) = cart_obs {
                let is_write = matches!(proposal.direction, Direction::Write(_));
                self.emit_cart_access(run, at, backing, is_write, data, prev_eeprom);
            }
            run.event(
                self.master(),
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
                master: self.master(),
                addr,
                size: Size::Byte,
                pc: None,
                data,
                kind,
                at,
            });
        }
    }

    fn emit_cart_access<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        backing: Option<(u8, u8, u32)>,
        is_write: bool,
        data: u32,
        prev_eeprom: EepromState,
    ) {
        if let Some((space_tag, bank, offset)) = backing
            && (!is_write || space_tag == 1)
        {
            emit_apply(
                run,
                LYNX_APPLY_CART_ACCESS,
                SourceId::Device(lynx_target::CARTRIDGE),
                Class::Sample,
                at,
                space_tag | (u8::from(is_write) << 4),
                offset,
                data,
                u32::from(bank),
            );
        }
        let Eeprom::Microwire(_, org) = self.cart.eeprom_kind() else {
            return;
        };
        let now = self.cart.state().eeprom;
        let access = if prev_eeprom.phase == EepromPhase::WriteData
            && prev_eeprom.bits_remaining == 1
            && !prev_eeprom.readonly
            && now.phase == EepromPhase::WaitCsLow
        {
            Some((prev_eeprom.address, true))
        } else if prev_eeprom.phase == EepromPhase::Command
            && prev_eeprom.bits_remaining == 1
            && !prev_eeprom.readonly
            && prev_eeprom.busy_polls == 0
            && now.busy_polls == EEPROM_BUSY_POLLS
            && now.phase == EepromPhase::WaitCsLow
        {
            Some((now.address, true))
        } else if prev_eeprom.phase == EepromPhase::Command
            && prev_eeprom.bits_remaining == 1
            && now.phase == EepromPhase::ReadData
        {
            Some((now.address, false))
        } else {
            None
        };
        let Some((cell, eeprom_write)) = access else {
            return;
        };
        let Some(bytes) = self.cart.eeprom_bytes() else {
            return;
        };
        let (start, width) = match org {
            EepromOrg::X16 => (usize::from(cell) * 2, 2usize),
            EepromOrg::X8 => (usize::from(cell), 1usize),
        };
        let order = 2 | (u8::from(eeprom_write) << 4);
        for i in 0..width {
            let offset = start + i;
            if let (Some(&byte), Ok(addr)) = (bytes.get(offset), u32::try_from(offset)) {
                emit_apply(
                    run,
                    LYNX_APPLY_CART_ACCESS,
                    SourceId::Device(lynx_target::CARTRIDGE),
                    Class::Sample,
                    at,
                    order,
                    addr,
                    u32::from(byte),
                    0,
                );
            }
        }
    }

    fn emit_timer_clocks<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        clocks: TimerClocks,
        software: bool,
    ) {
        if clocks.clocked != 0 {
            emit_apply(
                run,
                LYNX_APPLY_MIKEY_TIMER,
                SourceId::Device(lynx_target::MIKEY),
                Class::Sample,
                at,
                u8::from(software),
                0,
                u32::from(u16::from_le_bytes([clocks.clocked, clocks.borrowed])),
                u32::from(self.mikey.prescaler_phase()),
            );
        }
    }

    fn emit_event_line_start<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        field_edge: bool,
    ) {
        let lcd = self.mikey.lcd_ref();
        let tim0_bkup = self.mikey.read(0x00, true, true);
        let tim0_ctla = self.mikey.read(0x01, true, true);
        let line_ticks = (16_u32 << (tim0_ctla & 7)) * (u32::from(tim0_bkup) + 1);
        emit_apply(
            run,
            LYNX_APPLY_EVENT_BUS,
            SourceId::Device(lynx_target::MIKEY),
            Class::Change,
            at,
            ev_trace::LINE_START,
            line_ticks,
            u32::from_le_bytes([
                lcd.raster(),
                lcd.visible_lines(),
                u8::from(lcd.visible()),
                u8::from(field_edge),
            ]),
            u32::from(self.mikey.read(0x0a, true, true)),
        );
    }

    fn emit_event_irq<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        sources: u8,
        prev_pending: u8,
        software: bool,
    ) {
        let view = self.mikey.debug_view();
        let effective_mask = view.irq_mask | (u8::from(view.uart.control & 0xc0 != 0) << 4);
        let newly_latched = sources & !prev_pending;
        emit_apply(
            run,
            LYNX_APPLY_EVENT_IRQ,
            SourceId::Device(lynx_target::MIKEY),
            Class::Change,
            at,
            sources,
            u32::from(view.irq_pending),
            u32::from(effective_mask),
            u32::from(newly_latched) | (u32::from(software) << 8),
        );
    }

    fn observed_mikey_write<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        proposal: Proposal,
        at: u64,
        observe: Observations,
        prev_irq: u8,
    ) -> u8 {
        let reg = proposal.pin_address.to_le_bytes()[0];
        let index = reg & 15;
        let old_gbr = (observe.mikey && (0xa0..=0xbf).contains(&reg))
            .then(|| self.mikey.lcd_ref().palette_gbr(index));
        let prev_fields = self.board.fields;
        let mut clocks = TimerClocks::default();
        let data = self.transfer::<true>(proposal, at, &mut clocks);
        if observe.mikey {
            self.emit_timer_clocks(run, at, clocks, true);
        }
        if observe.events {
            if clocks.borrowed & 1 != 0 {
                let field_edge = self.board.fields != prev_fields;
                self.emit_event_line_start(run, at, field_edge);
            }
            let timer_irqs = clocks.borrowed & !0x10;
            let cur_irq = self.mikey.read(0x80, true, true);
            let uart_rose = (cur_irq & 0x10) != 0 && (prev_irq & 0x10) == 0;
            let intset_bits = if reg == 0x81 { data } else { 0 };
            let sources = timer_irqs | (u8::from(uart_rose) << 4) | intset_bits;
            if sources != 0 {
                self.emit_event_irq(run, at, sources, prev_irq, true);
            }
        }
        if let Some(old_gbr) = old_gbr {
            let lcd = self.mikey.lcd_ref();
            let new_gbr = lcd.palette_gbr(index);
            if old_gbr != new_gbr {
                emit_apply(
                    run,
                    LYNX_APPLY_PALETTE_WRITE,
                    SourceId::Device(lynx_target::MIKEY),
                    Class::Change,
                    at,
                    index,
                    u32::from(u16::from_le_bytes([lcd.pixel(), lcd.raster()])),
                    u32::from(new_gbr),
                    u32::from(old_gbr),
                );
            }
        }
        data
    }
}

fn wants_scb_facts<X: Exec>(run: &mut Execution<'_, X>) -> bool {
    X::OBSERVED
        && <X::Obs as Observer>::BUS_STREAMS
        && <X::Obs as Observer>::CYCLE_FACTS
        && run.observe(|observer| observer.wants_cycle_facts()) == Some(true)
}

fn emit_scb_trace<X: Exec>(
    run: &mut Execution<'_, X>,
    at: u64,
    trace: SpriteTrace,
    observe_guest: bool,
) {
    if X::OBSERVED {
        let pair = |low: u16, high: u16| u32::from(low) | (u32::from(high) << 16);
        let optional = |value: Option<u8>| u32::from(value.unwrap_or(u8::MAX));
        let (tag, addr, written, sampled) = match trace {
            SpriteTrace::Begin(address) => (scb::BEGIN, u32::from(address), 0, 0),
            SpriteTrace::DrawWrite {
                address,
                value,
                base,
                collision,
            } => {
                if observe_guest {
                    let tag = if collision {
                        guest::COLLISION_WRITE
                    } else {
                        guest::VIDEO_WRITE
                    };
                    emit_guest(
                        run,
                        at,
                        tag,
                        [u32::from(address), u32::from(value), u32::from(base)],
                    );
                }
                return;
            }
            SpriteTrace::Setup {
                sizes: [h, v, stretch, tilt],
                pens,
            } => {
                let packed: [u8; 8] =
                    core::array::from_fn(|i| (pens[2 * i] << 4) | pens[2 * i + 1]);
                emit_apply(
                    run,
                    scb::RESOURCE,
                    SourceId::Device(lynx_target::SUZY),
                    Class::Sample,
                    at,
                    scb::PENS,
                    0,
                    u32::from_le_bytes([packed[0], packed[1], packed[2], packed[3]]),
                    u32::from_le_bytes([packed[4], packed[5], packed[6], packed[7]]),
                );
                (scb::SETUP, 0, pair(h, v), pair(stretch, tilt))
            }
            SpriteTrace::Pixel { x, y, pen, paints } => (
                scb::PIXEL,
                u32::from_le_bytes([x, y, 0, 0]),
                u32::from(pen),
                u32::from(paints),
            ),
            SpriteTrace::Charge {
                work,
                previous_offset,
            } => (
                scb::CHARGE,
                0,
                u32::from(work as u8),
                u32::from(previous_offset),
            ),
            SpriteTrace::Spent { ticks, pipeline } => (scb::SPENT, 0, ticks, u32::from(pipeline)),
            SpriteTrace::End {
                next,
                stop_on_current,
                collision,
                everon_flag,
            } => (
                scb::END,
                u32::from(next),
                optional(collision) | (u32::from(stop_on_current) << 8),
                optional(everon_flag.map(u8::from)),
            ),
        };
        emit_apply(
            run,
            scb::RESOURCE,
            SourceId::Device(lynx_target::SUZY),
            Class::Sample,
            at,
            tag,
            addr,
            written,
            sampled,
        );
        if tag == scb::END {
            // The master-edge cut retains the depository and link, including
            // any prefix access that shares their tick.
            run.probe_committed(
                &ProbeEvent::InsnEnd {
                    master: SUZY_MASTER,
                    at,
                },
                Some(at),
            );
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Observations {
    mikey: bool,
    events: bool,
    guest: bool,
}

fn emit_guest<X: Exec>(
    run: &mut Execution<'_, X>,
    at: u64,
    tag: u8,
    [addr, written, sampled]: [u32; 3],
) {
    let source = match (tag, sampled) {
        (guest::VIDEO_WRITE | guest::COLLISION_WRITE, _)
        | (guest::DRAM_READ | guest::DRAM_WRITE, 1) => SourceId::Device(lynx_target::SUZY),
        (guest::DRAM_READ, 2) | (guest::SLEEP | guest::UART_OVERRUN | guest::POWER, _) => {
            SourceId::Device(lynx_target::MIKEY)
        }
        _ => SourceId::Master(0),
    };
    emit_apply(
        run,
        guest::RESOURCE,
        source,
        Class::Sample,
        at,
        tag,
        addr,
        written,
        sampled,
    );
}

#[allow(clippy::too_many_arguments)] // Flat fields of top_bus::Apply compiled away on Play.
fn emit_apply<X: Exec>(
    run: &mut Execution<'_, X>,
    resource: u16,
    source: SourceId,
    class: Class,
    at: u64,
    order: u8,
    addr: u32,
    written: u32,
    sampled: u32,
) {
    if X::OBSERVED && <X::Obs as Observer>::BUS_STREAMS {
        run.apply(
            resource,
            &Apply {
                source,
                class,
                at: Time::lynx(at),
                order,
                addr,
                written,
                sampled,
                status: CycleStatus::Ok,
            },
        );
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
            TableKind::Audit => &AUDIT,
        }
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        LynxTimebase.reference_bounds(from, target)
    }

    fn scalar_seed(machine: &Machine) -> LynxScalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, from: u64) {
        machine.run_with_video(run, from, &mut ());
    }
}

impl Machine {
    /// Safe lookahead ends at the next CPU effect or arbitration, input,
    /// or possible hardware UART sample. Without a grant, a fresh CPU cycle
    /// takes at least four ticks, including its effect on the last tick.
    pub(super) fn link_deadline(&self, from: u64) -> u64 {
        let cpu = match &self.cpu {
            MainCpu::I(cpu) => cpu
                .in_flight()
                .map(|(proposal, _, timing)| (proposal.pin_address, timing)),
            MainCpu::II(cpu) => cpu
                .in_flight()
                .map(|(proposal, _, timing)| (proposal.pin_address, timing)),
        };
        let cpu = match cpu {
            Some((address, timing)) if self.bus.board.decode(address) == Target::Mikey => timing
                .effect
                .filter(|&effect| effect >= from)
                .or_else(|| timing.end.map(|end| end.saturating_add(4)))
                .unwrap_or(u64::MAX),
            Some((_, timing)) => timing.end.map_or(u64::MAX, |end| end.saturating_add(4)),
            None if !self.bus.mikey.sleeping() && from < self.bus.board.bus_until => {
                self.bus.board.bus_until.saturating_add(4)
            }
            None => from.saturating_add(4),
        };
        let input = self.bus.board.inputs[0].map_or(u64::MAX, |input| input.tick);
        let uart = self
            .bus
            .mikey
            .uart_link_deadline()
            .map_or(u64::MAX, |offset| from.saturating_add(offset));
        cpu.min(input).min(uart)
    }

    pub(super) fn run_link_play<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        ticks: core::ops::Range<u64>,
        wire_high: bool,
        connected: bool,
        masters: (u8, u8),
        sink: &mut impl PlaySink,
    ) {
        self.bus.link = Some(LinkPins {
            wire_high,
            local_high: self.bus.mikey.local_tx_high(),
            noexp: !connected,
            masters,
        });
        let config = self.parameters.config;
        match &mut self.cpu {
            MainCpu::I(cpu) => {
                run_ticks_play(
                    &mut self.bus,
                    cpu,
                    run,
                    config,
                    ticks.start,
                    ticks.end,
                    sink,
                );
            }
            MainCpu::II(cpu) => {
                run_ticks_play(
                    &mut self.bus,
                    cpu,
                    run,
                    config,
                    ticks.start,
                    ticks.end,
                    sink,
                );
            }
        }
        self.bus.link = None;
    }

    pub(super) fn link_power_due(&self, at: u64) -> bool {
        self.bus
            .board
            .inputs
            .iter()
            .flatten()
            .take_while(|edge| edge.tick == at)
            .any(|edge| edge.power)
    }

    pub(super) fn link_tick<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        wire_high: bool,
        connected: bool,
        masters: (u8, u8),
    ) -> Option<LcdPixel> {
        self.bus.link = Some(LinkPins {
            wire_high,
            local_high: self.bus.mikey.local_tx_high(),
            noexp: !connected,
            masters,
        });
        let config = self.parameters.config;
        let pixel = match &mut self.cpu {
            MainCpu::I(cpu) => self.bus.tick(
                cpu,
                run,
                at,
                config,
                &mut (),
                &mut TickObservation::default(),
            ),
            MainCpu::II(cpu) => self.bus.tick(
                cpu,
                run,
                at,
                config,
                &mut (),
                &mut TickObservation::default(),
            ),
        };
        self.bus.link = None;
        pixel
    }

    pub(super) fn run_with_video<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        from: u64,
        video: &mut impl FrameSink,
    ) {
        self.run_with_video_observed(run, from, video, ObserveOpts::default());
    }

    pub(super) fn run_with_video_observed<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        from: u64,
        video: &mut impl FrameSink,
        observe: ObserveOpts,
    ) {
        let config = self.parameters.config;
        match &mut self.cpu {
            MainCpu::I(cpu) => run_ticks(&mut self.bus, cpu, run, config, from, video, observe),
            MainCpu::II(cpu) => run_ticks(&mut self.bus, cpu, run, config, from, video, observe),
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
    observe: ObserveOpts,
) {
    if !X::OBSERVED {
        let mut sink = VideoPlaySink(video);
        run_ticks_play(bus, cpu, run, config, at, run.stop_at(), &mut sink);
        return;
    }
    let observe_audio = X::OBSERVED
        && <X::Obs as Observer>::BUS_STREAMS
        && !run.checking_ties()
        && run.observe(|obs| obs.wants_lynx_audio()) == Some(true);
    let observe_guest =
        X::OBSERVED && run.observe(|obs| obs.wants_lynx_guest_facts()) == Some(true);
    let mut observation = TickObservation {
        mikey: observe.mikey,
        events: observe.events,
        guest: observe_guest,
        audio: observe_audio.then(AudioObservation::default),
    };
    while at < run.stop_at() {
        let _ = bus.tick(cpu, run, at, config, video, &mut observation);
        if X::OBSERVED {
            run.verify_cut(at);
        }
        at += 1;
    }
}

pub(super) trait PlaySink {
    fn pixel(&mut self, pixel: LcdPixel, at: u64);
    fn power(&mut self);
    fn field_edge(&mut self, at: u64);
}

struct VideoPlaySink<'a, V>(&'a mut V);

impl<V: FrameSink> PlaySink for VideoPlaySink<'_, V> {
    #[inline]
    fn pixel(&mut self, pixel: LcdPixel, at: u64) {
        video::emit_pixel(pixel, at, self.0);
    }

    #[inline]
    fn power(&mut self) {}

    #[inline]
    fn field_edge(&mut self, _at: u64) {}
}

type CpuFlight = Option<(Proposal, u64, Timing)>;

impl Bus {
    fn transfer_play<S: PlaySink>(&mut self, proposal: Proposal, at: u64, sink: &mut S) -> u8 {
        let address = proposal.pin_address;
        let reg = address.to_le_bytes()[0];
        let target = self.board.decode(address);
        let data = match proposal.direction {
            Direction::Read if target == Target::Suzy => self
                .suzy
                .read(reg, |port, op| cart_access(&mut self.cart, port, op)),
            Direction::Read if target == Target::Mikey && matches!(reg, 0x20..=0x50) => {
                self.audio.read(reg)
            }
            Direction::Read if target == Target::Mikey => {
                let audin = if reg == 0x8b && self.mikey.cart_pins().audin.is_none() {
                    self.cart.poll_audin()
                } else {
                    self.cart.audin_out()
                };
                self.mikey
                    .read_bus(reg, self.link.is_none_or(|pins| pins.noexp), audin)
            }
            Direction::Read => self.peek(address),
            Direction::Write(data) => {
                self.write_play(target, address, data, at, sink);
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

    fn write_play<S: PlaySink>(
        &mut self,
        target: Target,
        address: u16,
        data: u8,
        at: u64,
        sink: &mut S,
    ) {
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
                    self.pcm.sync_mixer_state(
                        &mut self.mixer,
                        at,
                        self.mikey.powered(),
                        self.audio.stems(),
                        self.audio.active_weights(),
                    );
                } else {
                    if reg == 0x87 {
                        self.mixer
                            .integrate_to_cached(at, self.mikey.powered(), self.pcm.levels());
                    }
                    let edges = self.mikey.write(reg, data, self.suzy.eligible());
                    if edges.timer4 {
                        if let Some(pins) = self.link {
                            self.mikey
                                .software_link_uart_borrow(pins.wire_high, pins.local_high);
                        } else {
                            let wire_high = self.mikey.tx_pin_drive();
                            self.mikey.software_uart_borrow(wire_high);
                        }
                    }
                    if edges.field {
                        self.board.fields = self.board.fields.wrapping_add(1);
                        sink.field_edge(at);
                    }
                    if edges.audio0 {
                        self.audio.link_channel(0);
                    }
                    if matches!(reg, 0x04..=0x07 | 0x0c..=0x0f | 0x14..=0x17 | 0x1c..=0x1f) {
                        self.audio.refresh_ultrasonic(self.mikey.timer7_period());
                        self.pcm.sync_mixer_state(
                            &mut self.mixer,
                            at,
                            self.mikey.powered(),
                            self.audio.stems(),
                            self.audio.active_weights(),
                        );
                    }
                    self.sync_cart_pins();
                }
            }
            Target::Suzy => {
                if self
                    .suzy
                    .write(reg, data, |port, op| cart_access(&mut self.cart, port, op))
                {
                    self.mikey.suzy_done();
                }
            }
        }
    }

    fn inputs_play<P: Profile, S: PlaySink>(
        &mut self,
        cpu: &mut Cpu<P>,
        cpu_flight: &mut CpuFlight,
        at: u64,
        config: LynxConfig,
        sink: &mut S,
    ) {
        while let Some(edge) = self.board.inputs[0].filter(|edge| edge.tick == at) {
            self.board.inputs.rotate_left(1);
            self.board.inputs[HOST_SLOTS - 1] = None;
            if edge.power {
                sink.power();
                self.mixer
                    .integrate_to_cached(at, self.mikey.powered(), self.pcm.levels());
                *cpu = match (&self.bll, &self.hle) {
                    (Some(bll), _) => bll_cpu(bll.load_addr),
                    (None, Some(hle)) => hle_cpu(hle.entry_addr),
                    (None, None) => cold_cpu(config),
                };
                self.reset_devices(config, at);
                self.pcm.sync_levels(&self.mixer);
                *cpu_flight = cpu.in_flight();
            } else {
                let mut buttons = edge.buttons;
                if self.suzy.left_hand() {
                    buttons = (buttons & 15) | ((buttons & 0xa0) >> 1) | ((buttons & 0x50) << 1);
                }
                self.suzy.pad(buttons, edge.pause);
            }
        }
    }

    fn effect_play<P: Profile, S: PlaySink>(
        &mut self,
        cpu: &mut Cpu<P>,
        proposal: Proposal,
        at: u64,
        sink: &mut S,
    ) -> bool {
        let address = proposal.pin_address;
        let target = self.board.decode(address);
        let triggered = target == Target::Suzy
            && matches!(address, 0xfc55 | 0xfc63)
            && matches!(proposal.direction, Direction::Write(_));
        cpu.effect(proposal.id, at, |p| self.transfer_play(p, at, sink))
            .expect("single Lynx CPU effect");
        cpu.sample(proposal.id, at, self.lines())
            .expect("single Lynx CPU sample");
        triggered
    }

    fn arbitrate_play<P: Profile, X: Exec>(
        &mut self,
        cpu: &mut Cpu<P>,
        cpu_flight: &mut CpuFlight,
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
        cpu.grant(proposal.id, at, timing)
            .expect("grant an unoccupied Lynx bus");
        run.count(|c| c.masters[0].cycles += 1);
        *cpu_flight = Some((proposal, at, timing));
    }

    fn service_play<P: Profile, X: Exec, S: PlaySink>(
        &mut self,
        cpu: &mut Cpu<P>,
        cpu_flight: &mut CpuFlight,
        run: &mut Execution<'_, X>,
        at: u64,
        sink: &mut S,
    ) -> bool {
        if let Some((proposal, _, timing)) = *cpu_flight {
            if timing.effect == Some(at) {
                return self.effect_play(cpu, proposal, at, sink);
            }
            if timing.end != Some(at) {
                return false;
            }
            cpu.complete(proposal.id, at)
                .expect("retire Lynx CPU cycle");
            self.board.request = None;
            *cpu_flight = None;
        }
        self.arbitrate_play(cpu, cpu_flight, run, at);
        false
    }

    fn tick_play<P: Profile, X: Exec, S: PlaySink>(
        &mut self,
        cpu: &mut Cpu<P>,
        cpu_flight: &mut CpuFlight,
        run: &mut Execution<'_, X>,
        at: u64,
        config: LynxConfig,
        sink: &mut S,
    ) {
        if self.board.inputs[0].is_some_and(|edge| edge.tick == at) {
            self.inputs_play(cpu, cpu_flight, at, config, sink);
        }
        let powered = self.mikey.powered();
        if at == self.pcm.next_edge() {
            self.pcm.close_due_cached(&mut self.mixer, at, powered);
        }
        if !powered {
            let _ = self.service_play(cpu, cpu_flight, run, at, sink);
            return;
        }
        let wire_high = if let Some(pins) = &mut self.link {
            pins.local_high = self.mikey.local_tx_high();
            pins.wire_high
        } else {
            self.mikey.tx_pin_drive()
        };
        if let Some(pixel) = self.mikey.tick_pixel() {
            sink.pixel(pixel, at);
        }
        let (edges, audio_borrowed) = self.mikey.tick_timers_with_audio_play(&mut self.audio);
        if edges.field {
            self.board.fields = self.board.fields.wrapping_add(1);
            sink.field_edge(at);
        }
        if audio_borrowed {
            self.pcm.sync_mixer_state(
                &mut self.mixer,
                at,
                powered,
                self.audio.stems(),
                self.audio.active_weights(),
            );
        }
        self.mikey.tick_uart(wire_high, edges.timer4);
        let claim = self
            .mikey
            .tick_bus(|address| self.dram.bytes()[usize::from(address)]);
        if claim.ticks != 0 {
            self.board.row = None;
            if self.mikey.sleeping() && claim.lcd_dma {
                self.suzy.queue_lcd_ticks(claim.ticks);
            }
            let start = cpu_flight
                .and_then(|(_, _, timing)| timing.end)
                .unwrap_or(at);
            self.board.bus_until = self
                .board
                .bus_until
                .max(start)
                .saturating_add(u64::from(claim.ticks));
        }
        let woke = self.mikey.wake_irq();
        let sleeping = self.mikey.sleeping();
        let triggered = self.service_play(cpu, cpu_flight, run, at, sink);
        if !woke {
            self.suzy.tick_math(triggered);
            if sleeping && self.suzy.eligible() && cpu_flight.is_none() {
                let dram = &mut self.dram;
                let row = &mut self.board.row;
                let (done, _) = self.suzy.advance_sprites_play(1, |access| {
                    *row = None;
                    match access {
                        RamAccess::Read(address) => dram.bytes()[usize::from(address)],
                        RamAccess::Write(address, data) => {
                            assert!(dram.set(usize::from(address), data));
                            data
                        }
                    }
                });
                if done {
                    self.mikey.suzy_done();
                }
            }
        }
    }
}

fn run_ticks_play<P: Profile, X: Exec, S: PlaySink>(
    bus: &mut Bus,
    cpu: &mut Cpu<P>,
    run: &mut Execution<'_, X>,
    config: LynxConfig,
    mut at: u64,
    end: u64,
    sink: &mut S,
) {
    bus.pcm.sync_levels(&bus.mixer);
    let mut cpu_flight = cpu.in_flight();
    while at < end {
        if bus.mikey.powered() {
            let mut skip = end - at;
            if let Some(edge) = bus.board.inputs[0] {
                skip = skip.min(edge.tick.saturating_sub(at));
            }
            skip = skip.min(bus.pcm.next_edge().saturating_sub(at));
            let cpu_dt = if let Some((_, _, timing)) = cpu_flight {
                let next_edge = timing
                    .effect
                    .filter(|&e| e >= at)
                    .or(timing.end)
                    .unwrap_or(u64::MAX);
                next_edge.saturating_sub(at)
            } else if bus.mikey.sleeping() {
                if cpu.was_held() || cpu.proposal().is_none() {
                    u64::MAX
                } else {
                    0
                }
            } else if at < bus.board.bus_until && (cpu.was_held() || cpu.proposal().is_none()) {
                bus.board.bus_until - at
            } else {
                0
            };
            skip = skip.min(cpu_dt);
            if skip > 0 {
                skip = skip.min(bus.mikey.idle_ticks(&bus.audio));
            }
            skip = skip.min(u64::from(u32::MAX));
            if skip > 0 {
                if bus.mikey.sleeping() && cpu_flight.is_none() && bus.suzy.eligible() {
                    let dram = &mut bus.dram;
                    let row = &mut bus.board.row;
                    let (done, consumed) = bus.suzy.advance_sprites_play(
                        u32::try_from(skip).expect("bounded fast-forward"),
                        |access| {
                            *row = None;
                            match access {
                                RamAccess::Read(address) => dram.bytes()[usize::from(address)],
                                RamAccess::Write(address, data) => {
                                    assert!(dram.set(usize::from(address), data));
                                    data
                                }
                            }
                        },
                    );
                    let step = u64::from(consumed);
                    bus.mikey.fast_forward(step);
                    bus.suzy.tick_math_n(step);
                    if done {
                        bus.mikey.suzy_done();
                    }
                    at += step;
                } else {
                    bus.mikey.fast_forward(skip);
                    bus.suzy.tick_math_n(skip);
                    at += skip;
                }
                continue;
            }
        }
        bus.tick_play(cpu, &mut cpu_flight, run, at, config, sink);
        at += 1;
    }
    bus.mixer
        .integrate_to_cached(at, bus.mikey.powered(), bus.pcm.levels());
}

impl Lynx {
    /// Resolve a byte buffer and power on a standalone model with a boot ROM.
    ///
    /// # Errors
    /// Refuses unresolved images, disabled BLL hack, unsupported hardware, and invalid state layouts.
    pub fn power_on(
        config: LynxConfig,
        boot: LynxBoot,
        image: &[u8],
        instance: NonZeroU64,
    ) -> Result<System<Self>, LynxError> {
        Self::power_on_optional_boot(config, Some(boot), image, instance)
    }

    /// Resolve a BLL `.o` (`BS93`) image and power on via `HACK-0029` without
    /// requiring a stock 512-byte boot ROM.
    ///
    /// # Errors
    /// Refuses non-BLL images (without boot ROM), invalid BLL bounds/headers,
    /// or strict mode (`config.bll_direct_load == false`).
    pub fn power_on_bll(
        config: LynxConfig,
        image: &[u8],
        instance: NonZeroU64,
    ) -> Result<System<Self>, LynxError> {
        Self::power_on_optional_boot(config, None, image, instance)
    }

    /// Resolve a byte buffer and power on with an optional boot ROM (required
    /// for stock `.lnx`/`LNX2`/`.lyx` cartridges; omitted for BLL `.o` direct load).
    ///
    /// # Errors
    /// Refuses missing boot ROM on stock carts, disabled BLL hack, malformed images,
    /// unsupported hardware, and invalid state layouts.
    pub fn power_on_optional_boot(
        config: LynxConfig,
        boot: Option<LynxBoot>,
        image: &[u8],
        instance: NonZeroU64,
    ) -> Result<System<Self>, LynxError> {
        let resolved = resolve(image, ResolveOptions::default()).map_err(LynxError::Cartridge)?;
        Self::power_on_resolved_optional_boot(config, boot, &resolved, instance)
    }

    /// Resolve and power on while enforcing an ADR-0005 integrity claim gate
    /// (`Hardcore`, `Ranked`, `Verify`).
    ///
    /// # Errors
    /// Refuses BLL direct load (`HACK-0029`) and optional HLE boot unconditionally
    /// under all claims, plus all errors of [`Self::power_on_optional_boot`].
    pub fn power_on_for_claim(
        config: LynxConfig,
        boot: Option<LynxBoot>,
        image: &[u8],
        claim: LynxClaim,
        instance: NonZeroU64,
    ) -> Result<System<Self>, LynxError> {
        let resolved = resolve(image, ResolveOptions::default()).map_err(LynxError::Cartridge)?;
        let is_bll = matches!(resolved.boot_mode(), BootMode::BllDirectLoad { .. });
        check_lynx_claim(claim, is_bll)?;
        check_lynx_hle_claim(claim, !is_bll && boot.is_none() && config.hle_boot)?;
        Self::power_on_resolved_optional_boot(config, boot, &resolved, instance)
    }

    /// Power on using cartridge metadata already resolved by the caller.
    /// The caller selects the console model in `config`.
    ///
    /// # Errors
    /// Refuses disabled BLL hack, unsupported hardware, and invalid state layouts.
    pub fn power_on_resolved(
        config: LynxConfig,
        boot: LynxBoot,
        image: &Resolved<'_>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, LynxError> {
        Self::power_on_resolved_optional_boot(config, Some(boot), image, instance)
    }

    /// Power on using already-resolved cartridge metadata and an optional boot ROM.
    ///
    /// Stock `.lnx`/`LNX2`/`.lyx` cartridges require `Some(boot)` unless the
    /// opt-in `config.hle_boot` alternative is enabled. A supplied boot ROM
    /// always takes precedence and is never overridden by `config.hle_boot`.
    /// BLL `.o` executables require `config.bll_direct_load == true` (`HACK-0029`)
    /// and do not require `lynx-boot` firmware bytes.
    ///
    /// # Errors
    /// Refuses missing boot ROM on stock carts (when `hle_boot == false`),
    /// invalid HLE directory layouts, disabled BLL hack, and invalid state layouts.
    pub fn power_on_resolved_optional_boot(
        config: LynxConfig,
        boot: Option<LynxBoot>,
        image: &Resolved<'_>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, LynxError> {
        let (bll, boot, hle) = match image.boot_mode() {
            BootMode::BllDirectLoad { load_addr, .. } => {
                if !config.bll_direct_load {
                    return Err(LynxError::DisabledHack(HackId::LynxBllDirectLoad));
                }
                (
                    Some(BllProgram {
                        load_addr,
                        payload: Box::from(image.payload()),
                    }),
                    None,
                    None,
                )
            }
            BootMode::StockBootRom => {
                if let Some(boot) = boot {
                    (None, Some(boot), None)
                } else if config.hle_boot {
                    (None, None, Some(resolve_hle_program(image)?))
                } else {
                    return Err(LynxError::MissingBoot);
                }
            }
        };
        let cart = Cart::from_resolved(image);
        let parameters = Parameters::new(config, boot.as_ref(), hle.is_some(), image);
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
        let cpu = match (&bll, &hle) {
            (Some(program), _) => MainCpu::bll(config.model, program.load_addr),
            (None, Some(program)) => MainCpu::hle(config.model, program.entry_addr),
            (None, None) => MainCpu::cold(config),
        };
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
            bll,
            hle,
            cart,
            model: config.model,
            link: None,
        };
        bus.reset_devices(config, 0);
        let machine = Machine {
            cpu,
            bus,
            parameters,
        };
        let mut synced = Synced::new(machine, instance, &identity).map_err(LynxError::State)?;
        synced.set_cut(Time::lynx(0));
        Ok(System::from_synced(synced))
    }
}

impl LynxExt for System<Lynx> {
    fn lynx_power_on(
        config: LynxConfig,
        boot: LynxBoot,
        image: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, LynxError> {
        Lynx::power_on(config, boot, image, instance)
    }

    fn lynx_power_on_bll(
        config: LynxConfig,
        image: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, LynxError> {
        Lynx::power_on_bll(config, image, instance)
    }

    fn lynx_power_on_optional_boot(
        config: LynxConfig,
        boot: Option<LynxBoot>,
        image: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, LynxError> {
        Lynx::power_on_optional_boot(config, boot, image, instance)
    }

    fn lynx_power_on_for_claim(
        config: LynxConfig,
        boot: Option<LynxBoot>,
        image: &[u8],
        claim: LynxClaim,
        instance: NonZeroU64,
    ) -> Result<Self, LynxError> {
        Lynx::power_on_for_claim(config, boot, image, claim, instance)
    }

    fn lynx_power_on_resolved(
        config: LynxConfig,
        boot: LynxBoot,
        image: &Resolved<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, LynxError> {
        Lynx::power_on_resolved(config, boot, image, instance)
    }

    fn lynx_power_on_resolved_optional_boot(
        config: LynxConfig,
        boot: Option<LynxBoot>,
        image: &Resolved<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, LynxError> {
        Lynx::power_on_resolved_optional_boot(config, boot, image, instance)
    }

    fn lynx_try_load_bll(&mut self, image: &[u8]) -> Result<(), LynxError> {
        let config = self.machine().parameters.config;
        if !config.bll_direct_load {
            return Err(LynxError::DisabledHack(HackId::LynxBllDirectLoad));
        }
        let resolved = resolve(
            image,
            ResolveOptions {
                format: Some(Format::Bll),
                ..ResolveOptions::default()
            },
        )
        .map_err(LynxError::Cartridge)?;
        let BootMode::BllDirectLoad { load_addr, .. } = resolved.boot_mode() else {
            return Err(LynxError::CartridgeGeometry);
        };
        let at = self.cut().edge;
        self.access(&KEY).edit_with(LynxError::State, |machine| {
            machine.bus.bll = Some(BllProgram {
                load_addr,
                payload: Box::from(resolved.payload()),
            });
            machine.bus.hle = None;
            machine.cpu = MainCpu::bll(config.model, load_addr);
            machine.bus.reset_devices(config, at);
            Ok(((), true))
        })
    }

    fn lynx_active_hack(&self) -> Option<HackId> {
        if self.lynx_bll_active() {
            Some(HackId::LynxBllDirectLoad)
        } else {
            None
        }
    }

    fn lynx_bll_active(&self) -> bool {
        self.machine().parameters.bll_active
    }

    fn lynx_hle_active(&self) -> bool {
        self.machine().parameters.hle_active
    }

    fn lynx_check_claim(&self, claim: LynxClaim) -> Result<(), LynxError> {
        check_lynx_claim(claim, self.lynx_bll_active())?;
        check_lynx_hle_claim(claim, self.lynx_hle_active())
    }

    fn lynx_battery_dirty(&self) -> bool {
        self.machine().bus.cart.battery_dirty()
    }

    fn lynx_dirty_generation(&self) -> Option<u64> {
        self.machine().bus.cart.dirty_generation()
    }

    fn lynx_durable_snapshot(&self) -> Option<LynxDurableSnapshot> {
        self.machine().bus.cart.durable_snapshot()
    }

    fn lynx_confirm_saved(&mut self, generation: u64) -> bool {
        // Host save bookkeeping, outside the canonical state.
        self.access(&KEY)
            .with_auxiliary(|machine| machine.bus.cart.confirm_saved(generation))
    }

    fn lynx_import_eeprom(
        &mut self,
        data: Option<&[u8]>,
    ) -> Result<Option<SaveWarning>, LynxSaveError> {
        // Host save media, so it keeps the debugger's history.
        self.access(&KEY)
            .drive(|machine| machine.bus.cart.import_eeprom(data))
    }

    fn lynx_import_nvram(
        &mut self,
        data: Option<&[u8]>,
    ) -> Result<Option<SaveWarning>, LynxSaveError> {
        // Host save media, so it keeps the debugger's history.
        self.access(&KEY)
            .drive(|machine| machine.bus.cart.import_nvram(data))
    }

    fn lynx_eeprom_bytes(&self) -> Option<&[u8]> {
        self.machine().bus.cart.eeprom_bytes()
    }

    fn lynx_config(&self) -> LynxConfig {
        self.machine().parameters.config
    }

    fn lynx_registers(&self) -> Registers {
        self.machine().cpu.registers()
    }

    fn lynx_peek(&self, address: u16) -> u8 {
        self.machine().bus.peek(address)
    }

    fn lynx_ram(&self) -> &[u8] {
        self.machine().bus.dram.bytes()
    }

    fn lynx_write_dram(&mut self, address: u16, value: u8) {
        let _ = self.access(&KEY).edit(|machine| {
            assert!(machine.bus.dram.set(usize::from(address), value));
            Ok::<_, StateError>(((), true))
        });
    }

    fn lynx_patch_rom(&mut self, writes: &[(u8, u8, u16, u8)]) -> bool {
        self.access(&KEY)
            .edit(|machine| {
                let changed = machine.bus.cart.patch_rom(writes);
                Ok::<_, StateError>((changed, changed))
            })
            .unwrap_or(false)
    }

    fn lynx_nvram_bytes(&self) -> Box<[u8]> {
        self.machine().bus.cart.export_nvram_raw()
    }

    fn lynx_stock_boot(&self) -> bool {
        self.machine()
            .bus
            .boot
            .as_ref()
            .is_some_and(|boot| boot.stock)
    }

    fn lynx_left_hand(&self) -> bool {
        self.machine().bus.suzy.left_hand()
    }

    fn lynx_reset(&mut self) {
        let at = self.cut().edge;
        let _ = self.access(&KEY).edit(|machine| {
            let config = machine.parameters.config;
            machine.cpu = match (&machine.bus.bll, &machine.bus.hle) {
                (Some(program), _) => MainCpu::bll(config.model, program.load_addr),
                (None, Some(program)) => MainCpu::hle(config.model, program.entry_addr),
                (None, None) => MainCpu::cold(config),
            };
            machine.bus.board.inputs = [None; HOST_SLOTS];
            machine.bus.reset_devices(config, at);
            Ok::<_, StateError>(((), true))
        });
    }

    fn submit_lynx(&mut self, at: Time, input: LynxInput) -> Result<(), SubmitError> {
        if !LynxTimebase.is_live(at) || at.edge == u64::MAX {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        self.access(&KEY).admit_with(
            |_| SubmitError::Invalid,
            |machine| machine.queue_input(at, input),
        )
    }
}

impl Machine {
    pub(super) fn queue_input(&mut self, at: Time, input: LynxInput) -> Result<(), SubmitError> {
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
        let queue = &mut self.bus.board.inputs;
        if queue[HOST_SLOTS - 1].is_some() {
            return Err(SubmitError::Full);
        }
        let index = queue.partition_point(|entry| entry.is_some_and(|other| other.tick <= at.edge));
        queue[index..].rotate_right(1);
        queue[index] = Some(edge);
        Ok(())
    }
}

#[cfg(test)]
mod guest_sleep_tests {
    use core::num::NonZeroU64;

    use super::*;
    use crate::lynx::tests::tamper;

    #[test]
    fn lynx_guest_sleep_requires_an_active_sleep_without_irq_or_suzy_work() {
        let image = [0x80, 8, 2, 0, 0, 12, b'B', b'S', b'9', b'3', 0x80, 0xfe];
        let mut system =
            System::lynx_power_on_bll(LynxConfig::default(), &image, NonZeroU64::MIN).unwrap();
        tamper(&mut system, |machine| {
            let bus = &mut machine.bus;
            // The modeled CPUSLEEP strobe checks Suzy eligibility. Inject the
            // sleeping latch directly through Mikey to exercise the state the
            // watchdog is meant to catch, with Suzy idle on the board.
            bus.mikey.write(0x90, 0, false); // SDONEACK clears power-on done latch.
            bus.mikey.write(0x91, 0, true);
            assert!(bus.sleep_without_wake_source());

            bus.mikey.write(0x8c, 0x40, false); // RX IRQ enabled, no IRQ pending.
            assert!(!bus.sleep_without_wake_source());
            bus.mikey.write(0x8c, 0, false);
            bus.mikey.suzy_done();
            assert!(!bus.sleep_without_wake_source());
        });
    }
}
