// SPDX-License-Identifier: MPL-2.0
//! # Dreamcast processor and sound inspection (DBG-01 and DBG-02)
//!
//! See [`sh4`] for SH-4 registers, FPU banks, TLB arrays and breakpoints
//! (DBG-01), [`graphics`] for the tile accelerator and polygon inspector
//! (DBG-03), [`texture`] for stored textures and palette RAM (DBG-04) and
//! [`traffic`] for peripheral logs and instruction traces (DBG-05 and DBG-06).
//!
//! ## Overview
//!
//! The sound processor runs before each 44,100 Hz stereo sample. These views
//! use the state already present at the cut, including intervening SH-4
//! writes. They never run another instruction or synthesise another sample.
//!
//! ## Register and port map
//!
//! | ARM address | Contents |
//! |---|---|
//! | `000000..7FFFFF` | Wave RAM, 2 MiB repeated |
//! | `800000 + 80*n` | Slot n, 18 low halfwords at offsets `00..44` in steps of four |
//! | `80280C/10/14` | Monitor selection, envelope with loop latch, position |
//! | `802D00` | Latched FIQ level |
//!
//! ## Behaviour and quirks
//!
//! 1. The SH-4 holds the ARM in reset with bit 0 at `00702C00`. Until
//!    release there is no executing PC. At an instruction boundary R15 is
//!    the fetch address, eight bytes ahead of the instruction. Use the
//!    processor's pipeline for both PC and opcode. (official \[1]\[2], high)
//!    The shared register panel labels the instruction address r15, as on
//!    GBA and 3DO. The family view retains both addresses.
//! 2. A key execute applies all 64 key bits together. The key bit alone
//!    cannot say whether a voice is playing. The loop flag normally clears
//!    on an envelope read. A peek and a slot view both preserve it, even
//!    for the currently selected voice. (official \[1], high)
//! 3. Logical reads follow the ARM bus, including memory inhibits, register
//!    lanes and mirrors. The separate physical view always shows the fitted
//!    RAM. (model \[3], medium for aliases and unused lanes)
//!
//! ## Known unknowns
//!
//! U-5250 (ARM timing), U-5251 (bus holes), U-5252 (envelope arithmetic)
//! and U-5253 (register readback and FIQ) follow the current machine model.
//!
//! ## References
//!
//! 1. Sega, *Dreamcast / Dev.Box System Architecture*, 2 September 1999,
//!    §§4.2.2, 8.1.1 and 8.4.5.
//! 2. ARM, *ARM7DI Data Sheet*, ARM DDI 0027D, §§3.1–3.5 and 4.
//! 3. `TopEmu` at `17ce379383854d19ecd35dea719406e18fef0beb`,
//!    `crates/top-aica/src/arm_bus.rs:11–31`, `crates/top-dc/src/sound.rs:151–184,197–213`
//!    and `crates/top-arm/src/armv3/core.rs:326–343,478–539`.

use alloc::{
    boxed::Box,
    string::{String, ToString},
    vec::Vec,
};

use top_core::dc::{AICA_SLOTS, Arm60Mode, ArmInstruction, SampleFormat, filter_bypassed};
use top_host_api::{
    AddressSpace, DC_AICA_SLOTS, DC_ARM, DC_ARM_BUS, DC_MAIN_RAM, DC_SH4, DC_SH4_BUS,
    DC_TEXTURE_RAM, DC_WAVE_RAM, DcAicaSlotView, DcArmView, DcEnvelope, DcGdEvent, DcList,
    DcListWord, DcLog, DcMapleEvent, DcMmuView, DcNativeView, DcPaletteView, DcPolygonId,
    DcPolygonView, DcProbeExt, DcRegionView, DcSampleFormat, DcSampleSource, DcSh4View, DcTaView,
    DcTextureSource, DcTextureView, DcTileMask, DebugCpu, DebugError, LastWriter, ListingLine,
    Location, Probe, Register, RegisterFlag, Rule, RuleHit, RuleId, RuleStatus, SourceId, StepUnit,
    Time, TraceEntry,
};

use super::DcSession;

mod graphics;
mod sh4;
mod texture;
mod traffic;

pub(super) use sh4::Debugger;

const _: () = assert!(AICA_SLOTS == DC_AICA_SLOTS);
const BUS_BYTES: u64 = 1 << 32;
const GENERAL_REGISTERS: [&str; 16] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "r13", "r14",
    "r15",
];

impl DcProbeExt for DcSession {
    fn dc_sh4(&self) -> DcSh4View {
        sh4::view(self.system.machine())
    }

    fn dc_mmu(&self) -> DcMmuView {
        sh4::mmu(self.system.machine())
    }

    fn dc_native(&self) -> Option<DcNativeView> {
        self.native_blocks()
    }

    fn dc_trace_log(&self, source: SourceId) -> Result<Option<DcLog<TraceEntry>>, DebugError> {
        traffic::trace(&self.traffic.history, source)
    }

    fn set_dc_trace_log(
        &mut self,
        source: SourceId,
        capacity: Option<usize>,
    ) -> Result<(), DebugError> {
        traffic::configure(
            traffic::trace_mut(&mut self.traffic.history, source)?,
            capacity,
        )
    }

    fn clear_dc_trace_log(&mut self, source: SourceId) -> Result<(), DebugError> {
        traffic::clear(traffic::trace_mut(&mut self.traffic.history, source)?)
    }

    fn dc_arm(&self) -> DcArmView {
        use Arm60Mode::{Abt32, Fiq32, Irq32, Svc32, Und32, Usr32};

        let sound = &self.system.machine().board().sound;
        let common = &sound.chip().common;
        let cpu = sound.arm_snapshot();
        let state = cpu.state();
        // The saved bank arrays only hold *inactive* registers. Ask the CPU
        // for each bank so the current mode contributes its live registers.
        let bank = |mode, index| cpu.reg_in(mode, index).unwrap_or_default();
        let (pc, opcode) = if common.arm_reset {
            (None, None)
        } else {
            (cpu.current_pc(), cpu.synchronous_opcode())
        };
        DcArmView {
            r: state.r,
            cpsr: state.cpsr,
            spsr: state.spsr,
            r8_r12: [Usr32, Fiq32].map(|mode| core::array::from_fn(|i| bank(mode, 8 + i))),
            sp_lr: [Usr32, Fiq32, Irq32, Svc32, Abt32, Und32]
                .map(|mode| [bank(mode, 13), bank(mode, 14)]),
            pc,
            opcode,
            reset: common.arm_reset,
            fiq_level: common.arm_request,
        }
    }

    fn dc_aica_slot(&self, slot: usize) -> Result<DcAicaSlotView, DebugError> {
        let chip = self.system.machine().board().sound.chip();
        let regs = chip.slots().get(slot).ok_or(DebugError::InvalidTarget)?;
        let voice = &chip.voices()[slot];
        let format = match regs.format() {
            SampleFormat::Pcm16 => DcSampleFormat::Pcm16,
            SampleFormat::Pcm8 => DcSampleFormat::Pcm8,
            SampleFormat::Adpcm => DcSampleFormat::Adpcm,
            SampleFormat::AdpcmStream => DcSampleFormat::AdpcmStream,
        };
        Ok(DcAicaSlotView {
            raw: regs.raw,
            source: DcSampleSource {
                key_on: regs.key_on(),
                noise: regs.noise(),
                format,
                address: regs.sample_address(),
                looping: regs.looped(),
                loop_start: regs.loop_start(),
                loop_end: regs.loop_end(),
            },
            octave: i8::try_from(regs.octave() ^ 8).unwrap_or_default() - 8,
            frequency_number: regs.frequency_number(),
            pan: regs.pan(),
            direct_level: regs.send_level(),
            dsp_input: regs.dsp_input(),
            dsp_level: regs.dsp_level(),
            total_level: regs.total_level(),
            active: voice.play.active(),
            position: voice.play.position(),
            loop_end_seen: voice.play.loop_end_seen(),
            amplitude: DcEnvelope {
                stage: voice.amplitude.stage(),
                level: voice.amplitude.level(),
            },
            filter: DcEnvelope {
                stage: voice.filter.stage(),
                level: voice.filter.level(),
            },
            filter_bypassed: filter_bypassed(regs),
        })
    }

    fn dc_ta(&self) -> DcTaView {
        graphics::ta(self.system.machine())
    }

    fn dc_regions(&self) -> Box<dyn Iterator<Item = DcRegionView> + '_> {
        Box::new(graphics::regions(graphics::scene(self.system.machine())))
    }

    fn dc_objects(
        &self,
        region: usize,
        list: DcList,
    ) -> Result<Box<dyn Iterator<Item = DcListWord> + '_>, DebugError> {
        let scene = graphics::scene(self.system.machine());
        Ok(Box::new(graphics::objects(scene, region, list)?))
    }

    fn dc_polygon(&self, id: DcPolygonId) -> Result<DcPolygonView, DebugError> {
        graphics::polygon(graphics::scene(self.system.machine()), id)
    }

    fn dc_highlight(&self, id: DcPolygonId) -> Result<Vec<DcTileMask>, DebugError> {
        if !self.floats.usable() || !crate::thread_float_mode_holds() {
            return Err(DebugError::Unavailable);
        }
        graphics::highlight(graphics::scene(self.system.machine()), id)
    }

    fn dc_texture(&self, source: DcTextureSource, level: u32) -> Result<DcTextureView, DebugError> {
        texture::view(graphics::scene(self.system.machine()), source, level)
    }

    fn dc_palette(&self) -> DcPaletteView {
        texture::palette(graphics::scene(self.system.machine()))
    }

    fn dc_maple_log(&self) -> Option<DcLog<DcMapleEvent>> {
        traffic::view(&self.traffic.history.maple, traffic::maple)
    }

    fn set_dc_maple_log(&mut self, capacity: Option<usize>) -> Result<(), DebugError> {
        traffic::configure(&mut self.traffic.history.maple, capacity)
    }

    fn clear_dc_maple_log(&mut self) -> Result<(), DebugError> {
        traffic::clear(&mut self.traffic.history.maple)
    }

    fn dc_gdrom_log(&self) -> Option<DcLog<DcGdEvent>> {
        traffic::view(&self.traffic.history.gdrom, traffic::gdrom)
    }

    fn set_dc_gdrom_log(&mut self, capacity: Option<usize>) -> Result<(), DebugError> {
        traffic::configure(&mut self.traffic.history.gdrom, capacity)
    }

    fn clear_dc_gdrom_log(&mut self) -> Result<(), DebugError> {
        traffic::clear(&mut self.traffic.history.gdrom)
    }
}

impl Probe for DcSession {
    fn dc_ext(&self) -> Option<&dyn DcProbeExt> {
        Some(self)
    }

    fn dc_ext_mut(&mut self) -> Option<&mut dyn DcProbeExt> {
        Some(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &[
            DebugCpu {
                source: DC_SH4,
                name: "SH-4",
                address_digits: 8,
                space: DC_SH4_BUS,
                ram_start: 0x0C00_0000,
            },
            DebugCpu {
                source: DC_ARM,
                name: "ARM7DI",
                address_digits: 8,
                space: DC_ARM_BUS,
                ram_start: 0,
            },
        ]
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(DC_SH4, "SH-4"), (DC_ARM, "ARM7DI")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[
            (DC_SH4_BUS, "SH-4 bus"),
            (DC_ARM_BUS, "ARM7DI bus"),
            (DC_MAIN_RAM, "Main RAM"),
            (DC_TEXTURE_RAM, "Texture RAM"),
            (DC_WAVE_RAM, "AICA wave RAM"),
        ]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            DC_SH4_BUS | DC_ARM_BUS => Some(BUS_BYTES),
            _ => physical(self.system.machine(), space).map(|memory| memory.len() as u64),
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        alloc::vec![DC_MAIN_RAM, DC_TEXTURE_RAM, DC_WAVE_RAM]
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let machine = self.system.machine();
        if let Some(memory) = physical(machine, space) {
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let bytes = memory
                .get(start..)
                .and_then(|tail| tail.get(..out.len()))
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes);
            return Ok(());
        }
        let start = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        if out.len() as u64 > BUS_BYTES - address {
            return Err(DebugError::InvalidTarget);
        }
        match space {
            DC_SH4_BUS => machine.peek_sh4(start, out),
            DC_ARM_BUS => {
                let memory = machine.sound_memory();
                for (at, byte) in (start..=u32::MAX).zip(out) {
                    *byte = machine.board().sound.peek_arm_byte(at, memory);
                }
            }
            _ => return Err(DebugError::InvalidTarget),
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        match master {
            DC_SH4 => Ok(sh4::registers(self.system.machine())),
            DC_ARM => {
                let mut arm = self.dc_arm();
                if let Some(pc) = arm.pc {
                    arm.r[15] = pc;
                }
                Ok(registers(arm.r, [("cpsr", arm.cpsr)]))
            }
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn register_flags(&self, master: SourceId, register: &str) -> &'static [RegisterFlag] {
        if master == DC_SH4 {
            sh4::register_flags(register)
        } else {
            &[]
        }
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        if master == DC_SH4 {
            let machine = self.system.machine();
            let pc = machine.processor().cpu.regs.pc;
            let word = machine
                .processor()
                .pending_opcode()
                .or_else(|| machine.sh4_opcode(pc))
                .ok_or(DebugError::Unavailable)?;
            return Ok(Location {
                pc,
                bytes: word.to_le_bytes().to_vec(),
                complete: true,
                label: None,
            });
        }
        if master != DC_ARM {
            return Err(DebugError::InvalidTarget);
        }
        let arm = self.dc_arm();
        let pc = arm.pc.ok_or(DebugError::Unavailable)?;
        let mut bytes = [0; 4];
        if let Some(opcode) = arm.opcode {
            bytes = opcode.to_le_bytes();
        } else {
            // Released but still waiting for the first refill.
            self.peek(DC_ARM_BUS, u64::from(pc), &mut bytes)?;
        }
        Ok(Location {
            pc,
            bytes: bytes.to_vec(),
            complete: true,
            label: None,
        })
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        let width: u32 = match master {
            DC_SH4 => 2,
            DC_ARM => 4,
            _ => return Err(DebugError::InvalidTarget),
        };
        let mut lines = Vec::new();
        let start = pc & !(width - 1);
        for address in core::iter::successors(Some(start), |at| at.checked_add(width)).take(rows) {
            let bytes = if master == DC_SH4 {
                let Some(word) = self.system.machine().sh4_opcode(address) else {
                    break;
                };
                word.to_le_bytes().to_vec()
            } else {
                let mut bytes = [0; 4];
                self.peek(DC_ARM_BUS, u64::from(address), &mut bytes)?;
                bytes.to_vec()
            };
            let text = self
                .disassemble(master, address, &bytes)
                .ok_or(DebugError::Unavailable)?;
            lines.push(ListingLine {
                pc: address,
                bytes,
                text,
                label: None,
                target: None,
            });
        }
        Ok(lines)
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        match master {
            DC_SH4 => {
                let word = u16::from_le_bytes(bytes.get(..2)?.try_into().ok()?);
                Some(self.system.machine().sh4_instruction(pc, word).to_string())
            }
            DC_ARM => Some(
                ArmInstruction {
                    opcode: u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?),
                    address: pc,
                }
                .to_string(),
            ),
            _ => None,
        }
    }

    fn armed(&self) -> bool {
        self.debugger.armed()
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.debugger.cancel_step();
        Ok(self.cut())
    }

    fn steps_fields(&self) -> bool {
        false
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.debugger.step(unit, self.system.machine())
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.debugger.install(None, rule)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.debugger.install(Some(id), rule)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.debugger.clear(id)
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger.rules()
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.debugger.status(id)
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.debugger.hits()
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

fn physical(machine: &top_core::dc::Machine, space: AddressSpace) -> Option<&[u8]> {
    match space {
        DC_MAIN_RAM => Some(machine.main_memory()),
        DC_TEXTURE_RAM => Some(machine.texture_memory()),
        DC_WAVE_RAM => Some(machine.sound_memory()),
        _ => None,
    }
}

fn registers<const N: usize>(
    general: [u32; 16],
    status: [(&'static str, u32); N],
) -> Vec<Register> {
    GENERAL_REGISTERS
        .into_iter()
        .zip(general)
        .chain(status)
        .map(|(name, value)| Register {
            name,
            value: u64::from(value),
            bits: 32,
        })
        .collect()
}
