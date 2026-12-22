// SPDX-License-Identifier: MPL-2.0
use alloc::{
    string::{String, ToString},
    vec::Vec,
};

use top_core::jag::debug::{Disassembly, Variant, decode, disassemble};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugCpu, DebugError, JagVideoRequest,
    JagVideoView, LastWriter, ListingLine, Location, Probe, Register, Rule, RuleAction, RuleId,
    RuleSelector, RuleTrigger, SourceId, StepUnit, Time,
};
use top_probe::listing;

use super::{
    JagSession,
    stops::{Step, Writes, covers},
    video_debug::Recorder,
};
use crate::{M68K, M68K_SPACE, debug::m68k_registers};

pub(super) const DRAM: AddressSpace = AddressSpace(u32::from_be_bytes(*b"DRAM"));
pub const GPU: SourceId = SourceId(u32::from_be_bytes(*b"JGPU"));
pub const GPU_SPACE: AddressSpace = AddressSpace(u32::from_be_bytes(*b"JGPU"));
pub(super) const MAX_ADDRESS: u32 = 0xff_ffff;
const ADDRESS_LEN: u64 = 0x100_0000;

const CPUS: [DebugCpu; 2] = [
    DebugCpu {
        source: M68K,
        name: "68000",
        address_digits: 6,
        space: M68K_SPACE,
        ram_start: 0,
    },
    DebugCpu {
        source: GPU,
        name: "GPU",
        address_digits: 6,
        space: GPU_SPACE,
        ram_start: 0xf0_3000,
    },
];

fn source_space(master: SourceId) -> Result<AddressSpace, DebugError> {
    CPUS.iter()
        .find(|cpu| cpu.source == master)
        .map(|cpu| cpu.space)
        .ok_or(DebugError::InvalidTarget)
}

impl JagSession {
    pub(super) fn instruction(
        &self,
        master: SourceId,
        pc: u32,
    ) -> Result<(Location, Option<String>), DebugError> {
        let space = source_space(master)?;
        if pc > MAX_ADDRESS || pc & 1 != 0 {
            return Err(DebugError::InvalidTarget);
        }
        let gpu = master == GPU;
        let risc = self.system.jag_debug_gpu();
        let mut words = [0; 5];
        let mut bytes = Vec::new();
        let mut len = 2;
        for (index, word) in words.iter_mut().enumerate() {
            if bytes.len() == len {
                break;
            }
            let address = (pc + 2 * u32::try_from(index).unwrap_or_default()) & MAX_ADDRESS;
            let mut pair = [0; 2];
            if let Some(banked) = gpu.then(|| risc.debug_prefetch_word(address)).flatten() {
                pair = banked.to_be_bytes();
            } else {
                let address = if gpu {
                    risc.debug_fetch_address(address)
                } else {
                    address
                };
                if self.peek(space, u64::from(address), &mut pair).is_err() {
                    break;
                }
            }
            bytes.extend_from_slice(&pair);
            *word = u16::from_be_bytes(pair);
            if index == 0 {
                len = if gpu {
                    2 * decode(Variant::Gpu, *word).words
                } else {
                    listing::m68k_bytes(*word)
                }
                .into();
            }
        }
        let complete = bytes.len() == len;
        let text = if !complete {
            None
        } else if gpu {
            self.decode_gpu(pc, &words[..len / 2])
                .map(|line| line.to_string())
        } else {
            listing::decode(listing::Cpu::M68k, pc, &bytes).map(|row| row.instruction)
        };
        Ok((
            Location {
                pc,
                bytes,
                complete,
                label: None,
            },
            text,
        ))
    }

    fn decode_gpu(&self, pc: u32, words: &[u16]) -> Option<Disassembly> {
        let cpu = self.system.jag_debug_gpu();
        // Other listing rows can show operand roles but have no live stalls.
        let scoreboard = if pc == cpu.pc() {
            cpu.debug_scoreboard()
        } else {
            [0; 2]
        };
        disassemble(cpu.variant(), pc, words, cpu.active_bank(), scoreboard)
    }
}

impl Probe for JagSession {
    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }

    fn armed(&self) -> bool {
        self.debug.active()
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debug.rules.clone()
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[
            (M68K, "68000"),
            (GPU, "GPU"),
            (super::stops::DSP, "DSP"),
            (super::stops::OP, "OP"),
            (super::stops::BLITTER, "BLIT"),
        ]
    }

    fn steps_fields(&self) -> bool {
        false
    }

    fn steps_branch_delay_slot(&self, master: SourceId) -> bool {
        master == GPU
    }

    fn ram_write_watch(&self, master: SourceId) -> Option<(core::ops::RangeInclusive<u64>, u8)> {
        CPUS.iter()
            .any(|cpu| cpu.source == master)
            .then_some((0..=u64::from(MAX_ADDRESS), 0))
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[(M68K_SPACE, "68000"), (GPU_SPACE, "GPU"), (DRAM, "DRAM")]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            DRAM => Some(self.system.jag_dram().len() as u64),
            M68K_SPACE | GPU_SPACE => Some(ADDRESS_LEN),
            _ => None,
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        let _ = self.pause.take_debug_pause();
        let _ = self.pause.take_field_pause();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if space == DRAM {
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let bytes = self
                .system
                .jag_dram()
                .get(start..)
                .and_then(|bytes| bytes.get(..out.len()))
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes);
            return Ok(());
        }
        if !matches!(space, M68K_SPACE | GPU_SPACE) {
            return Err(DebugError::Unsupported);
        }
        let end = address
            .checked_add(out.len() as u64)
            .filter(|end| *end <= ADDRESS_LEN)
            .ok_or(DebugError::InvalidTarget)?;
        let bytes = (address..end)
            .map(|address| {
                let address = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                self.system
                    .jag_debug_byte(space == GPU_SPACE, address)
                    .ok_or(DebugError::Unavailable)
            })
            .collect::<Result<Vec<_>, _>>()?;
        out.copy_from_slice(&bytes);
        Ok(())
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        let space = source_space(rule.source)?;
        match &rule.selector {
            RuleSelector::Instruction { pc } => validate_pc(*pc)?,
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } if *options == top_host_api::RuleOptions::default() => validate_pc(*pc)?,
            RuleSelector::Access {
                space: wanted,
                addresses,
                kind,
                lanes,
                phase,
                value,
                status,
                action,
            } if *wanted == AccessSpace::Architectural(space) && *action == RuleAction::Stop => {
                if addresses.is_empty() || *addresses.end() > u64::from(MAX_ADDRESS) {
                    return Err(DebugError::InvalidTarget);
                }
                if (*kind == AccessKind::Execute
                    && (*lanes != 0 || value.is_some() || status.is_some()))
                    || (*phase == AccessPhase::Pre && (value.is_some() || status.is_some()))
                {
                    return Err(DebugError::Unsupported);
                }
            }
            _ => return Err(DebugError::Unsupported),
        }
        let id = self.debug.id();
        self.debug.rules.push((id, rule));
        Ok(id)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.debug.remove(id) {
            Ok(())
        } else {
            Err(DebugError::UnknownRule)
        }
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let in_irq = match unit {
            StepUnit::Instruction { master: M68K } => self.system.jag_debug_m68k_in_irq(),
            StepUnit::Instruction { master: GPU }
            | StepUnit::BranchAndDelaySlot { master: GPU } => {
                self.system.jag_debug_gpu().debug_irq_pending()
            }
            _ => return Err(DebugError::Unsupported),
        };
        let id = self.debug.id();
        self.debug.set_step(Step::new(id, unit, in_irq));
        Ok(id)
    }

    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        match source {
            M68K => {
                let (registers, pc) = self.system.jag_debug_m68k();
                Ok(m68k_registers(registers, pc))
            }
            GPU => Ok(gpu_registers(self.system.jag_debug_gpu())),
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        let pc = match master {
            M68K => self
                .system
                .jag_debug_m68k()
                .1
                .ok_or(DebugError::Unavailable)?,
            GPU => self.system.jag_debug_gpu().pc(),
            _ => return Err(DebugError::InvalidTarget),
        };
        self.instruction(master, pc).map(|(location, _)| location)
    }

    fn listing(
        &self,
        master: SourceId,
        mut pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        let mut lines = Vec::new();
        for _ in 0..rows {
            let (location, text) = self.instruction(master, pc)?;
            let Some(text) = text else {
                break;
            };
            lines.push(ListingLine {
                pc,
                bytes: location.bytes,
                label: None,
                text,
                target: None,
            });
            let len = lines.last().map_or(0, |row| row.bytes.len());
            pc = (pc + u32::try_from(len).unwrap_or_default()) & MAX_ADDRESS;
        }
        Ok(lines)
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        if master != GPU {
            return None;
        }
        let mut words = [0; 3];
        let mut len = 0;
        for (word, pair) in words.iter_mut().zip(bytes.chunks_exact(2)) {
            *word = u16::from_be_bytes([pair[0], pair[1]]);
            len += 1;
        }
        self.decode_gpu(pc, &words[..len])
            .map(|line| line.to_string())
    }

    fn jag_video_tracking(&self) -> Option<bool> {
        Some(self.debug.video.is_some())
    }

    fn set_jag_video(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled != self.debug.video.is_some() {
            self.debug.video = enabled.then(Recorder::default);
        }
        Ok(())
    }

    fn clear_jag_video(&mut self) -> Result<(), DebugError> {
        let video = self.debug.video.as_mut().ok_or(DebugError::Unavailable)?;
        *video = Recorder::default();
        Ok(())
    }

    fn jag_video_view(&self, request: JagVideoRequest) -> Result<JagVideoView, DebugError> {
        Ok(self.video_view(request))
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(self.debug.writes.is_some())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled != self.debug.writes.is_some() {
            self.debug.writes = enabled.then(|| Writes::new(self.cut()));
        }
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        let address = u32::try_from(address)
            .ok()
            .filter(|address| *address <= MAX_ADDRESS)?;
        let offset = match space {
            DRAM if u64::from(address) < self.memory_len(DRAM)? => address,
            M68K_SPACE | GPU_SPACE => self
                .system
                .jag_debug_dram_offset(space == GPU_SPACE, address)?,
            _ => return None,
        };
        Some((DRAM, u64::from(offset)))
    }

    fn last_writer(&self, space: AddressSpace, address: u64) -> Result<LastWriter, DebugError> {
        let (_, offset) = self
            .last_writer_storage(space, address)
            .ok_or(DebugError::InvalidTarget)?;
        let writes = self.debug.writes.as_ref().ok_or(DebugError::Unavailable)?;
        let through = self.cut();
        let from = writes.from;
        Ok(writes
            .entries
            .iter()
            .rev()
            .find(|(access, _)| covers(*access, offset))
            .map_or(
                LastWriter::UnknownBeforeCoverage { from, through },
                |(_, write)| LastWriter::Covered {
                    from,
                    through,
                    write: *write,
                },
            ))
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

fn validate_pc(pc: u32) -> Result<(), DebugError> {
    if pc <= MAX_ADDRESS && pc & 1 == 0 {
        Ok(())
    } else {
        Err(DebugError::InvalidTarget)
    }
}

fn gpu_registers(cpu: &top_core::jag::debug::RiscCpu) -> Vec<Register> {
    const BANKS: [[&str; 32]; 2] = [
        [
            "B0:R0", "B0:R1", "B0:R2", "B0:R3", "B0:R4", "B0:R5", "B0:R6", "B0:R7", "B0:R8",
            "B0:R9", "B0:R10", "B0:R11", "B0:R12", "B0:R13", "B0:R14", "B0:R15", "B0:R16",
            "B0:R17", "B0:R18", "B0:R19", "B0:R20", "B0:R21", "B0:R22", "B0:R23", "B0:R24",
            "B0:R25", "B0:R26", "B0:R27", "B0:R28", "B0:R29", "B0:R30", "B0:R31",
        ],
        [
            "B1:R0", "B1:R1", "B1:R2", "B1:R3", "B1:R4", "B1:R5", "B1:R6", "B1:R7", "B1:R8",
            "B1:R9", "B1:R10", "B1:R11", "B1:R12", "B1:R13", "B1:R14", "B1:R15", "B1:R16",
            "B1:R17", "B1:R18", "B1:R19", "B1:R20", "B1:R21", "B1:R22", "B1:R23", "B1:R24",
            "B1:R25", "B1:R26", "B1:R27", "B1:R28", "B1:R29", "B1:R30", "B1:R31",
        ],
    ];
    let [bank0, bank1] = cpu.debug_scoreboard();
    let acc_bits = if cpu.variant() == Variant::Gpu {
        32
    } else {
        40
    };
    let mut regs = alloc::vec![
        Register {
            name: "PC",
            value: u64::from(cpu.pc()),
            bits: 24
        },
        Register {
            name: "FLAGS",
            value: u64::from(cpu.flags()),
            bits: 32
        },
        Register {
            name: "BANK",
            value: u64::from(cpu.active_bank()),
            bits: 1
        },
        Register {
            name: "ACC",
            value: u64::from_ne_bytes(cpu.accumulator().to_ne_bytes()) & ((1 << acc_bits) - 1),
            bits: acc_bits
        },
        Register {
            name: "REMAIN",
            value: u64::from(cpu.remainder()),
            bits: 32
        },
        Register {
            name: "B0:RAW",
            value: u64::from(bank0),
            bits: 32
        },
        Register {
            name: "B1:RAW",
            value: u64::from(bank1),
            bits: 32
        },
    ];
    if let Some(remaining) = cpu.debug_divide_remaining() {
        regs.push(Register {
            name: "DIV",
            value: u64::from(remaining),
            bits: 6,
        });
    }
    for (bank, names) in [0, 1].into_iter().zip(BANKS) {
        regs.extend(
            names
                .into_iter()
                .zip(cpu.registers(bank))
                .map(|(name, &value)| Register {
                    name,
                    value: u64::from(value),
                    bits: 32,
                }),
        );
    }
    regs
}
