// SPDX-License-Identifier: MPL-2.0
//! Big-endian ARM60 remote target for the 3DO composition.

use std::{io, net::SocketAddr, ops::RangeInclusive};

use top_core::{
    System,
    tdo::{
        Tdo,
        debug::{self, Debugger, Space, Step},
    },
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugCpu, DebugError, DebugStop,
    LastWriter, Probe, Register, RegisterPoke, Rule, RuleAction, RuleId, RuleSelector, SourceId,
    StepUnit, StopDetail, StopReason, Time,
};

use super::{ByteOrder, GdbArch, GdbConfig, GdbRegister, GdbServer, GdbTarget};

/// Architectural source and byte address space exposed to the probe.
pub use top_session::tdo::{ARM60, ARM60_BUS as ARM60_SPACE};

const CPU: DebugCpu = DebugCpu {
    source: ARM60,
    name: "ARM60",
    address_digits: 8,
    space: ARM60_SPACE,
    ram_start: 0,
};

const fn reg(number: usize, name: &'static str) -> GdbRegister {
    GdbRegister {
        number,
        name,
        width: 4,
    }
}

pub(super) const REGISTERS: [GdbRegister; 17] = [
    reg(0, "r0"),
    reg(1, "r1"),
    reg(2, "r2"),
    reg(3, "r3"),
    reg(4, "r4"),
    reg(5, "r5"),
    reg(6, "r6"),
    reg(7, "r7"),
    reg(8, "r8"),
    reg(9, "r9"),
    reg(10, "r10"),
    reg(11, "r11"),
    reg(12, "r12"),
    reg(13, "r13"),
    reg(14, "r14"),
    reg(15, "r15"),
    reg(25, "cpsr"),
];

// GDB's ARM core feature uses the architectural aliases for R13 through R15
// and keeps the legacy CPSR register number even without FPA registers.
pub(super) const XML: &str = r#"<?xml version="1.0"?>
<!DOCTYPE target SYSTEM "gdb-target.dtd">
<target>
<architecture>arm</architecture>
<feature name="org.gnu.gdb.arm.core">
<reg name="r0" bitsize="32"/><reg name="r1" bitsize="32"/>
<reg name="r2" bitsize="32"/><reg name="r3" bitsize="32"/>
<reg name="r4" bitsize="32"/><reg name="r5" bitsize="32"/>
<reg name="r6" bitsize="32"/><reg name="r7" bitsize="32"/>
<reg name="r8" bitsize="32"/><reg name="r9" bitsize="32"/>
<reg name="r10" bitsize="32"/><reg name="r11" bitsize="32"/>
<reg name="r12" bitsize="32"/>
<reg name="sp" bitsize="32" type="data_ptr"/>
<reg name="lr" bitsize="32"/>
<reg name="pc" bitsize="32" type="code_ptr"/>
<reg name="cpsr" bitsize="32" regnum="25"/>
</feature>
</target>
"#;

/// `ARMv3` register, address and stop-rule semantics for GDB.
pub struct Arm;

impl GdbArch for Arm {
    fn master(&self) -> SourceId {
        ARM60
    }
    fn memory_space(&self) -> AddressSpace {
        ARM60_SPACE
    }
    fn target_xml(&self, annex: &str) -> Option<&'static str> {
        (annex == "target.xml").then_some(XML)
    }
    fn registers(&self) -> &'static [GdbRegister] {
        &REGISTERS
    }
    fn byte_order(&self) -> ByteOrder {
        ByteOrder::Big
    }
    fn pc_register(&self) -> usize {
        15
    }

    fn validate_register_write(&self, register: GdbRegister, value: u64) -> Result<(), DebugError> {
        if value > u64::from(u32::MAX) || (register.number == 15 && value & 3 != 0) {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    fn breakpoint(&self, address: u32, kind: u32) -> Result<Rule, DebugError> {
        if kind != 4 || address & 3 != 0 {
            return Err(DebugError::InvalidTarget);
        }
        Ok(Rule {
            source: ARM60,
            selector: RuleSelector::Instruction { pc: address },
        })
    }

    fn watchpoint(
        &self,
        kind: AccessKind,
        addresses: RangeInclusive<u32>,
    ) -> Result<Rule, DebugError> {
        if addresses.is_empty() || kind == AccessKind::Execute {
            return Err(DebugError::InvalidTarget);
        }
        Ok(Rule {
            source: ARM60,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(ARM60_SPACE),
                addresses: u64::from(*addresses.start())..=u64::from(*addresses.end()),
                kind,
                lanes: 0,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
    }
}

/// A guarded GDB target over a 3DO system.
pub struct ArmSession {
    debug: Debugger,
    writes: bool,
}

impl ArmSession {
    /// Wrap a 3DO system with the session's integrity and write policy.
    #[must_use]
    pub fn new(system: System<Tdo>, integrity: bool, allow_writes: bool) -> Self {
        Self {
            debug: Debugger::new(system, integrity),
            writes: allow_writes,
        }
    }

    fn permit(&self) -> Result<(), DebugError> {
        if self.permits_gdb() {
            Ok(())
        } else {
            Err(DebugError::Refused)
        }
    }

    fn permit_write(&self) -> Result<(), DebugError> {
        if self.permits_writes() {
            Ok(())
        } else {
            Err(DebugError::Refused)
        }
    }

    /// Run one bounded GDB interval, allowing the transport to poll for an interrupt
    /// between intervals. Polling is independent of the current raster position.
    ///
    /// # Errors
    /// Refuses integrity sessions or returns an emulated execution error.
    pub fn advance(&mut self) -> io::Result<Option<StopReason>> {
        self.permit().map_err(|_| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "GDB disabled by integrity mode",
            )
        })?;
        let field_target = self.debug.next_field_cut();
        let limit = Time::tdo(
            self.debug
                .cut()
                .edge
                .saturating_add(1 << 27)
                .min(field_target.edge),
        );
        let outcome = self
            .debug
            .run_for_arm_debugger(limit)
            .map_err(|error| io::Error::other(format!("{error:?}")))?;
        let debug::Outcome::Stopped { cut, stops } = outcome else {
            return Ok(None);
        };
        Ok(Some(StopReason {
            cut,
            stops: stops.iter().map(host_stop).collect(),
            device_errors: Vec::new(),
            step_pending: self.debug.step_pending(),
            field_target,
            field_finalized: cut == field_target,
        }))
    }
}

impl GdbServer {
    /// Bind a loopback socket and serve the 3DO ARM60. The caller must
    /// explicitly opt in to memory and register writes.
    ///
    /// # Errors
    /// Refuses integrity sessions or non-loopback addresses and propagates
    /// socket and emulated execution errors.
    pub fn serve_arm(addr: SocketAddr, session: &mut ArmSession) -> io::Result<()> {
        if !session.permits_gdb() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "GDB disabled by integrity mode",
            ));
        }
        let server = Self::bind(addr)?;
        let config = GdbConfig {
            allow_writes: session.permits_writes(),
        };
        server.serve_target(session, config, ArmSession::advance)
    }
}

impl GdbTarget for ArmSession {
    fn arch(&self) -> &'static dyn GdbArch {
        &Arm
    }
    fn cut(&self) -> Time {
        self.debug.cut()
    }
    fn permits_gdb(&self) -> bool {
        !self.debug.integrity()
    }
    fn permits_writes(&self) -> bool {
        self.writes && self.permits_gdb()
    }
}

impl Probe for ArmSession {
    fn cpus(&self) -> &[DebugCpu] {
        if self.permits_gdb() { &[CPU] } else { &[] }
    }
    fn armed(&self) -> bool {
        self.debug.armed()
    }
    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.permit()?;
        if rule.source != ARM60 {
            return Err(DebugError::InvalidTarget);
        }
        let rule = match rule.selector {
            RuleSelector::Instruction { pc } if pc.trailing_zeros() >= 2 => debug::Rule {
                space: Space::Arm,
                access: debug::Access::Execute,
                addresses: pc..=pc,
                phase: debug::Phase::Pre,
                value: None,
                status: None,
            },
            RuleSelector::Access {
                space: AccessSpace::Architectural(ARM60_SPACE),
                addresses,
                kind,
                lanes: 0,
                phase: AccessPhase::Post,
                value,
                status: None,
                action: RuleAction::Stop,
            } => debug::Rule {
                space: Space::Arm,
                access: permission(kind),
                addresses: word(*addresses.start())?..=word(*addresses.end())?,
                phase: if kind == AccessKind::Execute {
                    debug::Phase::Pre
                } else {
                    debug::Phase::Post
                },
                value: value.map(word).transpose()?,
                status: None,
            },
            _ => return Err(DebugError::Unsupported),
        };
        self.debug.set_rule(rule).map_err(|error| map_error(&error))
    }
    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.debug.clear_rule(id).map_err(|error| map_error(&error))
    }
    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.permit()?;
        let mode = match unit {
            StepUnit::Instruction { master: ARM60 } => Step::Into,
            StepUnit::Over { master: ARM60 } => Step::Over,
            StepUnit::Out { master: ARM60 } => Step::Out,
            _ => return Err(DebugError::Unsupported),
        };
        self.debug
            .step(debug::Cpu::Arm, mode)
            .map_err(|error| map_error(&error))
    }
    fn pause(&mut self) -> Result<Time, DebugError> {
        self.permit()?;
        Ok(self.debug.cut())
    }
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.permit()?;
        if space != ARM60_SPACE {
            return Err(DebugError::InvalidTarget);
        }
        let mut cursor = word(address)?;
        let mut iter = out.iter_mut().peekable();
        while let Some(byte) = iter.next() {
            *byte = u8::try_from(
                self.debug
                    .peek(Space::Arm, cursor)
                    .map_err(|error| map_error(&error))?,
            )
            .map_err(|_| DebugError::Unavailable)?;
            if iter.peek().is_some() {
                cursor = cursor.checked_add(1).ok_or(DebugError::InvalidTarget)?;
            }
        }
        Ok(())
    }
    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.permit()?;
        if master != ARM60 {
            return Err(DebugError::InvalidTarget);
        }
        let (regs, cpsr) = self
            .debug
            .arm_registers()
            .map_err(|error| map_error(&error))?;
        Ok(REGISTERS
            .iter()
            .zip(regs.into_iter().chain([cpsr]))
            .map(|(reg, value)| Register {
                name: reg.name,
                value: u64::from(value),
                bits: 32,
            })
            .collect())
    }
    fn last_writer(&self, _storage: AddressSpace, _offset: u64) -> Result<LastWriter, DebugError> {
        self.permit()?;
        Err(DebugError::Unsupported)
    }
    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.permit_write()?;
        let values = pokes
            .iter()
            .map(|poke| {
                if poke.master != ARM60 {
                    return Err(DebugError::InvalidTarget);
                }
                let index = REGISTERS
                    .iter()
                    .position(|reg| reg.name == poke.name)
                    .ok_or(DebugError::InvalidTarget)?;
                Ok((index, word(poke.value)?))
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.debug
            .poke_arm(&values)
            .map_err(|error| map_error(&error))
    }
    fn write(
        &mut self,
        _space: AddressSpace,
        _address: u64,
        _lanes: u8,
        _value: u64,
        _at: Time,
    ) -> Result<(), DebugError> {
        self.permit_write()?;
        Err(DebugError::Unsupported)
    }
    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.permit_write()?;
        if space != ARM60_SPACE || at != self.debug.cut() {
            return Err(DebugError::InvalidTarget);
        }
        self.debug
            .write_arm_ram(word(address)?, bytes)
            .map_err(|error| map_error(&error))
    }
}

fn word(value: u64) -> Result<u32, DebugError> {
    u32::try_from(value).map_err(|_| DebugError::InvalidTarget)
}

fn permission(kind: AccessKind) -> debug::Access {
    match kind {
        AccessKind::Read => debug::Access::Read,
        AccessKind::Write => debug::Access::Write,
        AccessKind::Execute => debug::Access::Execute,
    }
}

fn map_error(error: &debug::Error) -> DebugError {
    match error {
        debug::Error::Integrity => DebugError::Refused,
        debug::Error::InvalidRule | debug::Error::InvalidTarget => DebugError::InvalidTarget,
        debug::Error::UnknownRule => DebugError::UnknownRule,
        debug::Error::PlayProfile => {
            DebugError::RefusedBecause(top_session::TDO_PLAY_PROFILE_DEBUG_REFUSAL)
        }
        debug::Error::Unavailable | debug::Error::State(_) => DebugError::Unavailable,
    }
}

fn host_stop(stop: &debug::Stop) -> DebugStop {
    let source = ARM60;
    let event = stop.event;
    let detail = match (stop.step, event.access) {
        (Some(step_mode), _) => StopDetail::Step(match step_mode {
            Step::Into => StepUnit::Instruction { master: source },
            Step::Over => StepUnit::Over { master: source },
            Step::Out => StepUnit::Out { master: source },
            Step::To(pc) => StepUnit::RunTo { master: source, pc },
        }),
        (_, debug::Access::Execute) => StopDetail::Instruction { pc: event.address },
        (_, access) => StopDetail::Access {
            space: AccessSpace::Architectural(ARM60_SPACE),
            address: u64::from(event.address),
            kind: if access == debug::Access::Write {
                AccessKind::Write
            } else {
                AccessKind::Read
            },
            lanes: if event.units == 1 {
                8 >> (event.address & 3)
            } else {
                15
            },
            phase: AccessPhase::Post,
            value: Some(u64::from(event.value)),
            status: event.status.map(|status| status as u32),
        },
    };
    DebugStop {
        source,
        at: event.at,
        occurrence: stop.occurrence,
        rule_id: stop.rule,
        pending: stop.pending,
        detail,
        location: None,
        activity: None,
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use top_core::tdo::{ROM_LEN, TdoConfig, TdoFirmware, TdoProfile, prelude::*};

    use super::*;
    use crate::gdb::server::{Handler, PacketAction};

    fn session(integrity: bool, writes: bool) -> ArmSession {
        let mut rom = vec![0; ROM_LEN].into_boxed_slice();
        for (offset, word) in [
            (0, 0xe59f_f000_u32), // ldr pc, [pc]
            (8, 0x0300_0040),
            (0x40, 0xe3a0_0007), // mov r0, #7
            (0x44, 0xeaff_fffe), // b .
        ] {
            rom[offset..offset + 4].copy_from_slice(&word.to_be_bytes());
        }
        let firmware = TdoFirmware::synthetic(rom, None).unwrap();
        let system = System::tdo_power_on(
            TdoConfig::stock(TdoProfile::Fz1Usa),
            firmware,
            NonZeroU64::MIN,
        )
        .unwrap();
        ArmSession::new(system, integrity, writes)
    }

    fn reply(handler: &mut Handler, target: &mut ArmSession, input: &[u8]) -> String {
        match handler.dispatch(target, input) {
            PacketAction::Reply(reply) => reply,
            _ => panic!("expected a packet reply"),
        }
    }

    #[test]
    fn arm_rsp_can_read_break_and_step_above_the_68000_address_limit() {
        let mut target = session(false, false);
        let mut handler = Handler::new(GdbConfig { allow_writes: true });
        assert_eq!(Arm.max_address(), u32::MAX);
        assert_eq!(
            reply(&mut handler, &mut target, b"m3000040,8"),
            "e3a00007eafffffe"
        );
        assert_eq!(reply(&mut handler, &mut target, b"mff000040,4"), "E14");
        assert_eq!(reply(&mut handler, &mut target, b"Z0,3000040,2"), "E22");
        assert_eq!(reply(&mut handler, &mut target, b"Z0,3000040,4"), "OK");
        let reason = (0..100).find_map(|_| target.advance().unwrap()).unwrap();
        assert_eq!(
            reason.stops[0].detail,
            StopDetail::Instruction { pc: 0x0300_0040 }
        );
        assert_eq!(reply(&mut handler, &mut target, b"pf"), "03000040");
        assert_eq!(reply(&mut handler, &mut target, b"p0"), "00000000");
        assert_eq!(reply(&mut handler, &mut target, b"P0=01020304"), "E30");
        assert_eq!(reply(&mut handler, &mut target, b"c3000044"), "E30");
        assert!(matches!(
            handler.dispatch(&mut target, b"s"),
            PacketAction::Resume { step: true }
        ));
        let stepped = (0..100).find_map(|_| target.advance().unwrap()).unwrap();
        assert!(matches!(stepped.stops[0].detail, StopDetail::Step(_)));
        assert_eq!(reply(&mut handler, &mut target, b"pf"), "03000044");
        assert_eq!(reply(&mut handler, &mut target, b"p0"), "00000007");
    }

    #[test]
    fn opt_in_register_writes_keep_big_endian_values_and_full_pc_width() {
        let mut target = session(false, true);
        let mut handler = Handler::new(GdbConfig { allow_writes: true });
        assert_eq!(reply(&mut handler, &mut target, b"P0=01020304"), "OK");
        assert_eq!(reply(&mut handler, &mut target, b"p0"), "01020304");
        assert_eq!(reply(&mut handler, &mut target, b"Pf=ffff_fffc"), "E22");
        assert_eq!(reply(&mut handler, &mut target, b"Pf=fffffffc"), "OK");
        assert_eq!(reply(&mut handler, &mut target, b"pf"), "fffffffc");
    }

    #[test]
    fn arm_rsp_integrity_refuses_even_queries_and_socket_attachment() {
        let mut target = session(true, true);
        let mut handler = Handler::new(GdbConfig { allow_writes: true });
        for packet in [
            b"qSupported".as_slice(),
            b"g",
            b"m3000040,4",
            b"Z0,3000040,4",
            b"s",
            b"P0=01020304",
        ] {
            assert_eq!(reply(&mut handler, &mut target, packet), "E30");
        }
        let error = GdbServer::serve_arm("127.0.0.1:0".parse().unwrap(), &mut target).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }
}
