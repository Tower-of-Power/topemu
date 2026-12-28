// SPDX-License-Identifier: MPL-2.0
use super::{Cpu, Unavailable, register::Register};
use top_core::snes::SnesDebugExt;
use top_core::{
    M68kRegisters, MasterSlot, Md, System, Z80Registers,
    observe::{self, Detail, ObservationFact, RasterPosition},
};

use super::A7800Position;
use super::nes::{NesExpressionContext, NesOperand};
use super::snes::{SnesCpu, SnesSpace};
use top_core::snes::Snes;

/// Source-local architectural registers sampled at the declared event phase.
#[derive(Clone, Copy, Debug)]
pub enum CpuRegisters {
    M68k {
        registers: M68kRegisters,
        pc: Option<u32>,
    },
    Z80(Z80Registers),
    Captured(observe::RegisterSample),
}

impl CpuRegisters {
    pub(super) fn sample(&self) -> observe::RegisterSample {
        match self {
            Self::M68k { registers, pc } => registers.sample(*pc),
            Self::Z80(registers) => registers.sample(),
            Self::Captured(sample) => *sample,
        }
    }
}

/// Logical byte requested from a phase-ordered storage view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CapturedAddress {
    M68k(u32),
    Z80Local(u16),
    Z80Banked { address: u16, bank: u16 },
}

/// A borrowed, ordered view of logical storage at one event phase. Implementors
/// must freeze the mapping (including the Z80 bank), refuse hardware ports and
/// partial drives, and never allocate, mutate the guest or consult a later cut.
pub trait CapturedStorage {
    /// # Errors
    /// Return the refusal reason, including `NotCaptured` if ordering or
    /// mapping is unknown. A successful byte must have all eight bits driven.
    fn byte(&self, address: CapturedAddress) -> Result<u8, Unavailable>;
}

/// Optional synchronous operands alongside an A2 fact. Default is sufficient
/// for an ordinary captured port-value/line predicate.
#[derive(Default)]
pub struct EventOperands<'a> {
    pub registers: Option<&'a CpuRegisters>,
    pub vdp_registers: Option<&'a [u8; 24]>,
    pub raster: Option<RasterPosition>,
    /// Nine-bit Z80 bank sampled with the storage view, independently of any
    /// earlier instruction-start or outstanding transaction's bank.
    pub z80_bank: Option<u16>,
    pub storage: Option<&'a dyn CapturedStorage>,
}

/// A historical/event evaluation never falls back to a live machine.
pub enum Context<'a> {
    Event {
        fact: &'a ObservationFact,
        field: Option<u64>,
        operands: EventOperands<'a>,
    },
    Stop {
        system: &'a System<Md>,
        cpu: Cpu,
    },
    A5200(super::a5200::ExpressionContext<'a>),
    A8(super::a8::A8ExpressionContext<'a>),
    Pce(super::pce::PceExpressionContext<'a>),
    Nes(NesExpressionContext<'a>),
    Pcfx(super::pcfx::PcfxExpressionContext<'a>),
    /// Immutable ARM cut. Slots 0–15 are the GPRs, slot 16 is CPSR.
    Gba {
        registers: [u32; 17],
        tick: u64,
        peek: &'a dyn Fn(u32) -> Option<u8>,
    },
    A7800(&'a dyn top_bus::a7800::A7800Probe),
    SnesStop {
        system: &'a System<Snes>,
        cpu: SnesCpu,
    },
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Field {
    Source,
    Kind,
    Phase,
    Target,
    Tick,
    Sequence,
    Cpu,
    Pc,
    Bank,
    InstructionBank,
    Address,
    ResolvedAddress,
    Value,
    RawValue,
    Lanes,
    Status,
    DestinationAddress,
    Line,
    LineTick,
    H,
    Parity,
}

impl Field {
    pub(super) fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "source" => Self::Source,
            "kind" => Self::Kind,
            "phase" => Self::Phase,
            "target" => Self::Target,
            "tick" => Self::Tick,
            "field" => Self::Sequence,
            "cpu" => Self::Cpu,
            "pc" => Self::Pc,
            "bank" => Self::Bank,
            "instruction_bank" => Self::InstructionBank,
            "address" => Self::Address,
            "resolved_address" => Self::ResolvedAddress,
            "value" => Self::Value,
            "raw_value" => Self::RawValue,
            "lanes" => Self::Lanes,
            "status" => Self::Status,
            "destination_address" => Self::DestinationAddress,
            "line" | "vdp.V" | "vdp.v" => Self::Line,
            "line_tick" => Self::LineTick,
            "h" | "vdp.H" | "vdp.h" => Self::H,
            "parity" => Self::Parity,
            _ => return None,
        })
    }
}

fn master(cpu: Cpu) -> Option<MasterSlot> {
    match cpu {
        Cpu::M68k => Some(MasterSlot::M68000),
        Cpu::Z80 => Some(MasterSlot::Z80),
        Cpu::M65sc02 => None,
    }
}

pub(super) fn source(cpu: Cpu) -> Option<u16> {
    match cpu {
        Cpu::M68k => Some(observe::SOURCE_M68000),
        Cpu::Z80 => Some(observe::SOURCE_Z80),
        Cpu::M65sc02 => None,
    }
}

impl EventOperands<'_> {
    fn raster_at_event(&self, detail: &Detail) -> Option<RasterPosition> {
        self.raster.or(match detail {
            Detail::Raster { after, .. } => Some(*after),
            _ => None,
        })
    }
}

impl Context<'_> {
    pub(super) fn cpu_source(&self) -> Option<top_host_api::SourceId> {
        let id = match self {
            Self::Event { fact, .. } => fact.source,
            Self::Stop { cpu, .. } => source(*cpu)?,
            _ => return None,
        };
        Some(top_host_api::SourceId(u32::from(id)))
    }

    pub(super) fn snes_byte(&self, space: SnesSpace, addr: u32) -> Result<u8, Unavailable> {
        let Self::SnesStop { system, .. } = self else {
            return Err(Unavailable::WrongCpu);
        };
        space.byte(system, addr).ok_or(Unavailable::NotCaptured)
    }

    pub(super) fn snes_register(&self, source: SnesCpu, name: &str) -> Result<i64, Unavailable> {
        let Self::SnesStop { system, .. } = self else {
            return Err(Unavailable::WrongCpu);
        };
        source
            .register(system, name)
            .ok_or(Unavailable::NotCaptured)
    }

    pub(super) fn byte(&self, space: Cpu, addr: u32) -> Result<u8, Unavailable> {
        match self {
            Self::SnesStop { .. }
            | Self::Nes(_)
            | Self::A5200(_)
            | Self::A8(_)
            | Self::Pce(_)
            | Self::A7800(_)
            | Self::Gba { .. }
            | Self::Pcfx(_) => Err(Unavailable::WrongCpu),
            Self::Stop { system, .. } => system
                .debug_storage_byte(master(space).ok_or(Unavailable::WrongCpu)?, addr)
                .map_err(Unavailable::Storage),
            Self::Event { operands, .. } => {
                let storage = operands.storage.ok_or(Unavailable::NotCaptured)?;
                let address = match space {
                    Cpu::M68k => CapturedAddress::M68k(addr),
                    Cpu::Z80 => {
                        let address = u16::try_from(addr)
                            .map_err(|_| Unavailable::Storage(top_core::PeekError::Unmapped))?;
                        if address < 0x8000 {
                            CapturedAddress::Z80Local(address)
                        } else {
                            let bank = operands
                                .z80_bank
                                .filter(|&b| b <= 0x1ff)
                                .ok_or(Unavailable::NotCaptured)?;
                            CapturedAddress::Z80Banked { address, bank }
                        }
                    }
                    Cpu::M65sc02 => return Err(Unavailable::WrongCpu),
                };
                storage.byte(address)
            }
        }
    }

    pub(super) fn register(&self, reg: Register) -> Result<i64, Unavailable> {
        match self {
            Self::Event { fact, operands, .. } => {
                if let Register::Vdp(n) = reg {
                    if let Some(regs) = operands.vdp_registers {
                        return Ok(regs[usize::from(n)].into());
                    }
                    if let Some(after) = operands.raster_at_event(&fact.context.detail) {
                        let mode = match n {
                            0 => 0,
                            1 => 1,
                            12 => 2,
                            _ => return Err(Unavailable::NotCaptured),
                        };
                        return Ok(after.mode[mode].into());
                    }
                    return Err(Unavailable::NotCaptured);
                }
                if reg.cpu().and_then(source) != Some(fact.source) {
                    return Err(Unavailable::WrongCpu);
                }
                reg.read(operands.registers.ok_or(Unavailable::NotCaptured)?)
            }
            Self::SnesStop { .. }
            | Self::Nes(_)
            | Self::A5200(_)
            | Self::A8(_)
            | Self::Pce(_)
            | Self::A7800(_)
            | Self::Gba { .. }
            | Self::Pcfx(_) => Err(Unavailable::WrongCpu),
            Self::Stop { system, cpu } => {
                if let Register::Vdp(n) = reg {
                    return Ok(system.debug_vdp().registers[usize::from(n)].into());
                }
                if reg.cpu() != Some(*cpu) {
                    return Err(Unavailable::WrongCpu);
                }
                let regs = match cpu {
                    Cpu::M68k => CpuRegisters::M68k {
                        registers: system.main_registers(),
                        pc: system
                            .debug_location(MasterSlot::M68000)
                            .map(|_| system.main_debug_pc()),
                    },
                    Cpu::Z80 => CpuRegisters::Z80(system.sound_registers()),
                    Cpu::M65sc02 => return Err(Unavailable::WrongCpu),
                };
                reg.read(&regs)
            }
        }
    }

    pub(super) fn a7800_position(&self, position: A7800Position) -> Result<i64, Unavailable> {
        let Self::A7800(probe) = self else {
            return Err(Unavailable::WrongCpu);
        };
        if matches!(position, A7800Position::Frame) {
            return probe
                .frame()
                .and_then(|frame| i64::try_from(frame).ok())
                .ok_or(Unavailable::NotCaptured);
        }
        let value = match position {
            A7800Position::Frame => None,
            A7800Position::BeamX => probe.beam().map(|(x, _)| x),
            A7800Position::BeamY => probe.beam().map(|(_, y)| y),
            A7800Position::Zone => probe.zone(),
        };
        value.map(i64::from).ok_or(Unavailable::NotCaptured)
    }

    pub(super) fn a7800_byte(
        &self,
        device: super::A7800Device,
        address: u32,
    ) -> Result<u8, Unavailable> {
        let Self::A7800(probe) = self else {
            return Err(Unavailable::WrongCpu);
        };
        probe.byte(device, address).ok_or(Unavailable::NotCaptured)
    }

    pub(super) fn nes_operand(&self, operand: NesOperand) -> Result<i64, Unavailable> {
        let Self::Nes(ctx) = self else {
            return Err(Unavailable::WrongCpu);
        };
        operand.read(*ctx).ok_or(Unavailable::NotCaptured)
    }

    pub(super) fn nes_byte(
        &self,
        space: top_core::nes::NesMemory,
        address: u32,
    ) -> Result<u8, Unavailable> {
        let Self::Nes(ctx) = self else {
            return Err(Unavailable::WrongCpu);
        };
        let offset = usize::try_from(address).map_err(|_| Unavailable::NotCaptured)?;
        ctx.view
            .peek(space, offset)
            .ok_or(Unavailable::Storage(top_core::PeekError::Unmapped))
    }

    pub(super) fn field(&self, key: Field) -> Option<i64> {
        let (fact, field, operands) = match self {
            Self::Event {
                fact,
                field,
                operands,
            } => (*fact, *field, operands),
            Self::A5200(_) | Self::A8(_) | Self::Pce(_) | Self::Nes(_) | Self::A7800(_) => {
                return None;
            }
            Self::Pcfx(ctx) => return ctx.field(key),
            Self::Gba { tick, .. } => return matches!(key, Field::Tick).then(|| signed(*tick)),
            Self::SnesStop { system, cpu } => {
                return match key {
                    Field::Cpu | Field::Source => Some(match cpu {
                        SnesCpu::Main => 0,
                        SnesCpu::Sound => 1,
                    }),
                    Field::Pc => cpu.register(system, "PC"),
                    Field::Tick => Some(signed(system.cut().edge)),
                    Field::H => Some(i64::from(system.snes_beam().h)),
                    Field::Line => Some(i64::from(system.snes_beam().v)),
                    _ => None,
                };
            }
            Self::Stop { system, cpu } => {
                return Some(match key {
                    Field::Cpu => source(*cpu)?.into(),
                    Field::Pc => system.debug_location(master(*cpu)?)?.into(),
                    Field::Tick => signed(system.cut().edge),
                    Field::H => system.debug_vdp().raster[0].into(),
                    Field::Line => system.debug_vdp().raster[1].into(),
                    _ => return None,
                });
            }
        };
        let ctx = &fact.context;
        let cpu = match fact.source {
            observe::SOURCE_M68000 => Some(Cpu::M68k),
            observe::SOURCE_Z80 => Some(Cpu::Z80),
            _ => None,
        };
        // A device transition may carry a *causing* CPU beat. It is not
        // itself a bus access and must not acquire an implicit address.
        let beat = ctx.beat.filter(|_| {
            matches!(
                ctx.detail,
                Detail::Data { .. }
                    | Detail::Control { .. }
                    | Detail::Ym { .. }
                    | Detail::Psg { .. }
                    | Detail::Acknowledge { .. }
            ) || fact.kind == observe::KIND_Z80_BUS_REQUEST
        });
        let raster = operands.raster_at_event(&ctx.detail);
        Some(match key {
            Field::Source => fact.source.into(),
            Field::Kind => fact.kind.into(),
            Field::Phase => (fact.phase as u8).into(),
            Field::Target => fact.receiver?.into(),
            Field::Sequence => signed(field?),
            Field::Tick => signed(fact.at.edge),
            Field::Cpu => source(cpu?)?.into(),
            Field::Pc => (ctx.start?.pc & cpu?.mask()).into(),
            Field::Bank => beat?.bank?.into(),
            Field::InstructionBank => {
                cpu?;
                ctx.start?.bank?.into()
            }
            Field::Address => beat?.request.addr.into(),
            Field::ResolvedAddress => beat?.route.into(),
            Field::RawValue => {
                let req = beat?.request;
                req.kind.is_write().then_some(req.data)?.into()
            }
            Field::Status => (beat?.status as u8).into(),
            Field::Lanes => {
                let (hi, lo) = beat?.request.strobes();
                (i64::from(hi) << 1) | i64::from(lo)
            }
            Field::Value => match ctx.detail {
                Detail::Control { word, .. } | Detail::Data { word, .. } => word.into(),
                Detail::Ym { byte, .. } | Detail::Psg { byte, .. } => byte.into(),
                _ => return None,
            },
            Field::DestinationAddress => match ctx.detail {
                Detail::Data { command, .. } => command.address.into(),
                _ => return None,
            },
            Field::Line => raster
                .map(|r| r.v)
                .or_else(|| ctx.anchor.map(|a| a.position.v))?
                .into(),
            Field::Parity => raster
                .map(|r| r.odd)
                .or_else(|| ctx.anchor.map(|a| a.position.odd))?
                .into(),
            Field::H => raster?.h.into(),
            Field::LineTick => signed(fact.at.edge.checked_sub(ctx.anchor?.at.edge)?),
        })
    }
}

fn signed(value: u64) -> i64 {
    i64::from_ne_bytes(value.to_ne_bytes())
}
