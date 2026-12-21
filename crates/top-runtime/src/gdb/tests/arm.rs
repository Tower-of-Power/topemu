// SPDX-License-Identifier: MPL-2.0
//! A synthetic ARM-like probe with its own register file and 32-bit bus.
//! The companion targets will supply their own descriptors and probe adapters.

use std::{collections::BTreeMap, ops::RangeInclusive, thread};

use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, AvInfo, CoreInfo, CoreSession, DebugError,
    DebugStop, EventError, FrameOutputs, HostEvent, IntegrityReport, LastWriter, LayerTap, Level,
    MediaControl, MemoryMap, OptionSet, PortSet, Probe, Register, RegisterPoke, ResetKind,
    ReverseAction, ReverseStop, Rule, RuleAction, RuleId, RuleSelector, RunControl, RunOutcome,
    SessionCaps, SourceId, StateContext, StateError, StateSink, StateSource, StateToken, StepUnit,
    StopDetail, StopReason, Time, VideoOut,
};

use super::{Client, wait_until};
use crate::gdb::{
    GdbConfig, GdbServer, GdbTarget, LiveGdb,
    live::{LiveEvent, StopOutcome},
    m68k::DEFAULT_M68K,
    server::{Handler, PacketAction},
    target::{ByteOrder, GdbArch, GdbRegister},
};

const ARM: SourceId = SourceId(42);
const SPACE: AddressSpace = AddressSpace(43);
const LOW: u32 = 0x0200_0000;
const HIGH: u32 = 0x8000_0004;
const LAST_WORD: u32 = 0xffff_fffc;
const PC: usize = 15;

const TARGET_XML: &str = concat!(
    "<?xml version=\"1.0\"?>\n",
    "<!DOCTYPE target SYSTEM \"gdb-target.dtd\">\n",
    "<target version=\"1.0\" xmlns:xi=\"http://www.w3.org/2001/XInclude\">\n",
    "<architecture>arm</architecture>\n",
    "<xi:include href=\"arm-test.xml\"/>\n",
    "</target>\n",
);
const FEATURE_XML: &str = concat!(
    "<feature name=\"org.topemu.test.arm\">\n",
    "<reg name=\"r0\" bitsize=\"32\" regnum=\"0\"/>\n",
    "<reg name=\"pc\" bitsize=\"32\" type=\"code_ptr\" regnum=\"15\"/>\n",
    "<reg name=\"cpsr\" bitsize=\"32\" regnum=\"25\"/>\n",
    "</feature>\n",
);
const REGISTERS: [GdbRegister; 3] = [
    GdbRegister {
        number: 0,
        name: "R0",
        width: 4,
    },
    GdbRegister {
        number: PC,
        name: "R15",
        width: 4,
    },
    GdbRegister {
        number: 25,
        name: "CPSR",
        width: 4,
    },
];

struct ArmArch(ByteOrder);

impl GdbArch for ArmArch {
    fn master(&self) -> SourceId {
        ARM
    }

    fn memory_space(&self) -> AddressSpace {
        SPACE
    }

    fn target_xml(&self, annex: &str) -> Option<&'static str> {
        match annex {
            "target.xml" => Some(TARGET_XML),
            "arm-test.xml" => Some(FEATURE_XML),
            _ => None,
        }
    }

    fn registers(&self) -> &'static [GdbRegister] {
        &REGISTERS
    }

    fn byte_order(&self) -> ByteOrder {
        self.0
    }

    fn pc_register(&self) -> usize {
        PC
    }

    fn validate_register_write(&self, register: GdbRegister, value: u64) -> Result<(), DebugError> {
        if register.number == PC && value & 1 != 0 {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    // GNU GDB ARM Breakpoint Kinds defines 2 for Thumb and 4 for ARM.
    fn breakpoint(&self, address: u32, kind: u32) -> Result<Rule, DebugError> {
        if !matches!(kind, 2 | 4) || address % kind != 0 {
            return Err(DebugError::InvalidTarget);
        }
        Ok(Rule {
            source: ARM,
            selector: RuleSelector::Instruction { pc: address },
        })
    }

    fn watchpoint(
        &self,
        kind: AccessKind,
        addresses: RangeInclusive<u32>,
    ) -> Result<Rule, DebugError> {
        // This synthetic probe has word-only watchpoints and four bus lanes.
        let (start, end) = addresses.into_inner();
        if start & 3 != 0 || end & 3 != 3 {
            return Err(DebugError::InvalidTarget);
        }
        Ok(Rule {
            source: ARM,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(SPACE),
                addresses: u64::from(start)..=u64::from(end),
                kind,
                lanes: 0xf,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
    }
}

struct ArmTarget {
    order: ByteOrder,
    cut: Time,
    regs: [u32; REGISTERS.len()],
    memory: BTreeMap<u32, u8>,
    rules: BTreeMap<RuleId, Rule>,
    next_id: RuleId,
    step: Option<RuleId>,
    integrity_claim: bool,
    memory_write_attempts: usize,
    history: Option<Vec<(Time, u32)>>,
    reverse_continue: bool,
    reverse_error: Option<DebugError>,
}

impl ArmTarget {
    fn new(order: ByteOrder) -> Self {
        let memory = [LOW, HIGH, LAST_WORD]
            .into_iter()
            .flat_map(|base| (base..=base + 3).zip([0x12, 0x34, 0x56, 0x78]))
            .collect();
        Self {
            order,
            cut: Time::md(21),
            regs: [0x1234_5678, LOW, 0x10],
            memory,
            rules: BTreeMap::new(),
            next_id: 0,
            step: None,
            integrity_claim: false,
            memory_write_attempts: 0,
            history: None,
            reverse_continue: false,
            reverse_error: None,
        }
    }

    fn advance_to_stop(&mut self) -> StopReason {
        let rule_id = if let Some(id) = self.step.take() {
            self.regs[1] = self.regs[1].wrapping_add(4);
            id
        } else {
            *self
                .rules
                .iter()
                .find(|(_, rule)| rule.selector == RuleSelector::Instruction { pc: self.regs[1] })
                .expect("a synthetic continue must land on an armed breakpoint")
                .0
        };
        self.cut.edge += 1;
        self.stop(Some(rule_id))
    }

    fn stop(&self, hit: Option<RuleId>) -> StopReason {
        StopReason {
            cut: self.cut,
            stops: hit
                .into_iter()
                .map(|rule_id| DebugStop {
                    source: ARM,
                    at: self.cut,
                    occurrence: 1,
                    rule_id,
                    pending: false,
                    detail: StopDetail::Instruction { pc: self.regs[1] },
                    location: None,
                    activity: None,
                })
                .collect(),
            device_errors: Vec::new(),
            step_pending: false,
            field_target: self.cut,
            field_finalized: false,
        }
    }
}

impl GdbTarget for ArmTarget {
    fn arch(&self) -> &'static dyn GdbArch {
        match self.order {
            ByteOrder::Big => &ArmArch(ByteOrder::Big),
            ByteOrder::Little => &ArmArch(ByteOrder::Little),
        }
    }

    fn cut(&self) -> Time {
        self.cut
    }
}

impl Probe for ArmTarget {
    fn supports_reverse(&self, master: SourceId, action: ReverseAction) -> bool {
        master == ARM
            && self.history.is_some()
            && (action == ReverseAction::Step || self.reverse_continue)
    }

    fn reverse(
        &mut self,
        master: SourceId,
        action: ReverseAction,
    ) -> Result<ReverseStop, DebugError> {
        if !self.supports_reverse(master, action) {
            return Err(DebugError::Unsupported);
        }
        if self.integrity_claim {
            return Err(DebugError::Refused);
        }
        if let Some(error) = self.reverse_error {
            return Err(error);
        }
        // Only PC and cut vary along this synthetic instruction trace.
        while let Some((cut, pc)) = self.history.as_mut().unwrap().pop() {
            self.cut = cut;
            self.regs[1] = pc;
            if action == ReverseAction::Step {
                return Ok(ReverseStop::Stopped(self.stop(None)));
            }
            if let Some((&id, _)) = self
                .rules
                .iter()
                .find(|(_, rule)| rule.selector == RuleSelector::Instruction { pc })
            {
                return Ok(ReverseStop::Stopped(self.stop(Some(id))));
            }
        }
        Ok(ReverseStop::HistoryStart)
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        assert_eq!(rule.source, ARM);
        self.next_id += 1;
        self.rules.insert(self.next_id, rule);
        Ok(self.next_id)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.step == Some(id) {
            self.step = None;
            return Ok(());
        }
        self.rules
            .remove(&id)
            .map(|_| ())
            .ok_or(DebugError::InvalidTarget)
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        assert_eq!(unit, StepUnit::Instruction { master: ARM });
        self.next_id += 1;
        self.step = Some(self.next_id);
        Ok(self.next_id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.cut)
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        assert_eq!(space, SPACE);
        let bytes = (address..)
            .take(out.len())
            .map(|addr| {
                u32::try_from(addr)
                    .ok()
                    .and_then(|addr| self.memory.get(&addr))
                    .copied()
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(DebugError::Unavailable)?;
        out.copy_from_slice(&bytes);
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        assert_eq!(master, ARM);
        Ok(REGISTERS
            .iter()
            .zip(self.regs)
            .map(|(reg, value)| Register {
                name: reg.name,
                value: u64::from(value),
                bits: 32,
            })
            .collect())
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        panic!("GDB must use guarded write_bytes");
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        addr: u64,
        bytes: &[u8],
        cut: Time,
    ) -> Result<(), DebugError> {
        assert_eq!(space, SPACE);
        assert_eq!(cut, self.cut);
        self.memory_write_attempts += 1;
        if self.integrity_claim {
            return Err(DebugError::Refused);
        }
        let addresses = (addr..)
            .take(bytes.len())
            .map(|addr| {
                u32::try_from(addr)
                    .ok()
                    .filter(|addr| self.memory.contains_key(addr))
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(DebugError::Unavailable)?;
        self.memory
            .extend(addresses.into_iter().zip(bytes.iter().copied()));
        Ok(())
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        if self.integrity_claim {
            return Err(DebugError::Refused);
        }
        let mut next = self.regs;
        for poke in pokes {
            assert_eq!(poke.master, ARM);
            let slot = REGISTERS
                .iter()
                .position(|reg| reg.name == poke.name)
                .ok_or(DebugError::InvalidTarget)?;
            next[slot] = u32::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?;
        }
        self.regs = next;
        Ok(())
    }
}

impl CoreSession for ArmTarget {
    fn info(&self) -> &CoreInfo {
        unreachable!()
    }
    fn caps(&self) -> &SessionCaps {
        unreachable!()
    }
    fn av_info(&self) -> AvInfo {
        unreachable!()
    }
    fn options(&mut self) -> &mut dyn OptionSet {
        unreachable!()
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        unreachable!()
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        None
    }
    fn memory(&self) -> &dyn MemoryMap {
        unreachable!()
    }
    fn levels(&self) -> Option<&[Level]> {
        None
    }
    fn push_event(&mut self, _: HostEvent) -> Result<(), EventError> {
        unreachable!()
    }

    fn run_frame<'frame>(
        &'frame mut self,
        _: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        RunOutcome::Stopped(self.advance_to_stop())
    }

    fn save_state(
        &mut self,
        _: StateContext,
        _: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        Err(StateError::Unsupported)
    }
    fn load_state(&mut self, _: StateContext, _: StateSource<'_>) -> Result<(), StateError> {
        Err(StateError::Unsupported)
    }
    fn release_state(&mut self, _: StateToken) {}
    fn reset(&mut self, _: ResetKind) -> Result<(), EventError> {
        unreachable!()
    }
    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        Some(self)
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

fn ask(handler: &mut Handler, target: &mut ArmTarget, packet: &str) -> String {
    ask_bytes(handler, target, packet.as_bytes())
}

fn ask_bytes(handler: &mut Handler, target: &mut ArmTarget, packet: &[u8]) -> String {
    match handler.dispatch(target, packet) {
        PacketAction::Reply(reply) => reply,
        _ => panic!("{packet:?} did not produce a reply"),
    }
}

#[test]
fn byte_order_handles_narrow_values_and_rejects_bad_widths() {
    for (order, expected) in [(ByteOrder::Big, "345678"), (ByteOrder::Little, "785634")] {
        assert_eq!(order.encode(0x1234_5678, 3).as_deref(), Some(expected));
        assert_eq!(order.decode(expected, 3), Some(0x34_5678));
        assert_eq!(order.decode("34zz78", 3), None);
        assert_eq!(order.decode("3456", 3), None);
        assert_eq!(order.decode("345678", 0), None);
        assert_eq!(order.encode(0, 9), None);
        assert_eq!(
            order.decode(&order.encode(u64::MAX, 8).unwrap(), 8),
            Some(u64::MAX)
        );
    }
}

#[test]
fn arm_xml_annexes_and_register_packets_use_the_descriptor() {
    for (order, initial, new_r0, new_batch) in [
        (
            ByteOrder::Little,
            "785634120000000210000000",
            "efcdab89",
            "xxxxxxxx0400008020000000",
        ),
        (
            ByteOrder::Big,
            "123456780200000000000010",
            "89abcdef",
            "xxxxxxxx8000000400000020",
        ),
    ] {
        let mut target = ArmTarget::new(order);
        let mut handler = Handler::new(GdbConfig::default());
        let supported = ask(&mut handler, &mut target, "qSupported");
        assert!(supported.contains("qXfer:features:read+"));
        for (annex, expected) in [("target.xml", TARGET_XML), ("arm-test.xml", FEATURE_XML)] {
            let first = ask(
                &mut handler,
                &mut target,
                &format!("qXfer:features:read:{annex}:0,20"),
            );
            assert_eq!(first, format!("m{}", &expected[..0x20]));
            let last = ask(
                &mut handler,
                &mut target,
                &format!("qXfer:features:read:{annex}:20,1000"),
            );
            assert_eq!(last, format!("l{}", &expected[0x20..]));
        }
        assert_eq!(
            ask(
                &mut handler,
                &mut target,
                "qXfer:features:read:missing.xml:0,ff"
            ),
            ""
        );
        assert_eq!(ask(&mut handler, &mut target, "g"), initial);
        assert_eq!(ask(&mut handler, &mut target, "p19"), &initial[16..]);
        assert_eq!(ask(&mut handler, &mut target, "p1"), "E22");
        assert_eq!(ask(&mut handler, &mut target, "P0=42"), "E22");
        assert_eq!(
            ask(&mut handler, &mut target, &format!("P0={new_r0}")),
            "OK"
        );
        assert_eq!(ask(&mut handler, &mut target, "p0"), new_r0);
        assert_eq!(
            ask(&mut handler, &mut target, &format!("G{new_batch}")),
            "OK"
        );
        assert_eq!(target.regs, [0x89ab_cdef, HIGH, 0x20]);

        let odd_pc = order.encode(u64::from(HIGH + 1), 4).unwrap();
        assert_eq!(
            ask(&mut handler, &mut target, &format!("Pf={odd_pc}")),
            "E22"
        );
        assert_eq!(
            ask(
                &mut handler,
                &mut target,
                &format!("G00000000{odd_pc}00000000")
            ),
            "E22"
        );
        assert_eq!(target.regs, [0x89ab_cdef, HIGH, 0x20]);
    }
}

#[test]
fn m68k_bulk_register_pokes_restore_sp_after_a_supervisor_bit_swap() {
    let m68k = DEFAULT_M68K;
    let mut values = [None; super::super::m68k::REGISTER_COUNT];
    values[15] = Some(0x0200);
    values[16] = Some(0x2000);
    let current = [
        Register {
            name: "A7",
            value: 0x0200,
            bits: 32,
        },
        Register {
            name: "SR",
            value: 0,
            bits: 16,
        },
    ];
    let pokes = m68k.register_pokes(&values, &current);
    assert_eq!(
        pokes.iter().map(|poke| poke.name).collect::<Vec<_>>(),
        ["SR", "A7"]
    );
}

#[test]
fn arm_high_addresses_and_guarded_memory_writes() {
    let mut target = ArmTarget::new(ByteOrder::Little);
    let mut handler = Handler::new(GdbConfig::default());
    let mut read_only = Handler::new(GdbConfig {
        allow_writes: false,
    });
    for addr in [LOW, HIGH, LAST_WORD] {
        assert_eq!(
            ask(&mut handler, &mut target, &format!("m{addr:x},4")),
            "12345678"
        );
    }
    assert_eq!(ask(&mut handler, &mut target, "mfffffffc,5"), "12345678");
    assert_eq!(ask(&mut handler, &mut target, "m100000000,1"), "E14");
    assert_eq!(
        ask(&mut handler, &mut target, "Mfffffffc,5:0000000000"),
        "E22"
    );
    let binary = b"X80000004,4:\x24\x23\x7d\x2a";
    let hex = "Mfffffffc,4:deadbeef";
    assert_eq!(ask(&mut read_only, &mut target, hex), "E30");
    assert_eq!(ask_bytes(&mut read_only, &mut target, binary), "E30");
    assert_eq!(target.memory_write_attempts, 0);

    target.integrity_claim = true;
    assert_eq!(ask(&mut handler, &mut target, hex), "E30");
    assert_eq!(ask_bytes(&mut handler, &mut target, binary), "E30");
    assert_eq!(target.memory_write_attempts, 2);
    assert_eq!(ask(&mut handler, &mut target, "mfffffffc,4"), "12345678");
    assert_eq!(ask(&mut handler, &mut target, "m80000004,4"), "12345678");

    target.integrity_claim = false;
    assert_eq!(ask(&mut handler, &mut target, hex), "OK");
    assert_eq!(ask_bytes(&mut handler, &mut target, binary), "OK");
    assert_eq!(ask(&mut handler, &mut target, "mfffffffc,4"), "deadbeef");
    assert_eq!(ask(&mut handler, &mut target, "m80000004,4"), "24237d2a");
}

#[test]
fn arm_breakpoint_kinds_and_watchpoints_use_architecture_rules() {
    let mut target = ArmTarget::new(ByteOrder::Little);
    let mut handler = Handler::new(GdbConfig::default());
    for packet in [
        "Z0,80000004,4",
        "Z1,80000006,2",
        "Z0,fffffffc,4",
        "Z4,fffffffc,4",
    ] {
        assert_eq!(ask(&mut handler, &mut target, packet), "OK", "{packet}");
    }
    assert_eq!(ask(&mut handler, &mut target, "Z0,80000004,4"), "OK");
    for packet in [
        "Z0,80000006,4",
        "Z0,80000005,2",
        "Z1,80000004,3",
        "Z0,80000004,foo",
        "Z0,100000000,4",
        "Z4,fffffffc,5",
        "Z2,80000005,4",
        "Z3,80000004,2",
    ] {
        assert_eq!(ask(&mut handler, &mut target, packet), "E22", "{packet}");
    }
    assert_eq!(target.rules.len(), 5);
    for (id, kind) in [(4, AccessKind::Read), (5, AccessKind::Write)] {
        assert_eq!(
            target.rules[&id].selector,
            RuleSelector::Access {
                space: AccessSpace::Architectural(SPACE),
                addresses: u64::from(LAST_WORD)..=u64::from(u32::MAX),
                kind,
                lanes: 0xf,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            }
        );
    }
    assert_eq!(ask(&mut handler, &mut target, "z0,80000004,2"), "E01");
    assert_eq!(ask(&mut handler, &mut target, "z1,80000006,2"), "OK");
    assert_eq!(ask(&mut handler, &mut target, "z4,fffffffc,4"), "OK");
    assert_eq!(target.rules.len(), 2);
    handler.clear_all(&mut target);
    assert!(target.rules.is_empty());
}

#[test]
fn blocking_arm_target_continues_and_steps_at_full_width_addresses() {
    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let mut target = ArmTarget::new(ByteOrder::Big);
        server.serve(&mut target).unwrap();
        target
    });
    let mut client = Client::connect(addr);
    assert_eq!(client.roundtrip("Z0,80000004,4"), "OK");
    assert_eq!(client.roundtrip("c80000004"), "T05thread:1;swbreak:;");
    assert_eq!(client.roundtrip("pf"), "80000004");
    assert_eq!(client.roundtrip("sfffffffc"), "T05thread:1;");
    assert_eq!(client.roundtrip("pf"), "00000000");
    assert_eq!(client.roundtrip("D"), "OK");
    let target = worker.join().unwrap();
    assert!(target.rules.is_empty());
    assert!(target.step.is_none());
}

#[test]
fn live_arm_target_polls_and_reports_reverse_execution_as_unsupported() {
    let mut live = LiveGdb::bind("127.0.0.1:0".parse().unwrap(), GdbConfig::default()).unwrap();
    let addr = live.local_addr().unwrap();
    let client = thread::spawn(move || {
        let mut client = Client::connect(addr);
        let supported = client.roundtrip("qSupported");
        assert!(!supported.contains("ReverseStep") && !supported.contains("ReverseContinue"));
        assert_eq!(client.roundtrip("bs"), "");
        assert_eq!(client.roundtrip("bc"), "");
        assert_eq!(client.roundtrip("pf"), "00000002");
        assert_eq!(client.roundtrip("M80000004,4:44332211"), "OK");
        assert_eq!(client.roundtrip("m80000004,4"), "44332211");
        assert_eq!(client.roundtrip("Z1,80000006,2"), "OK");
        assert_eq!(client.roundtrip("s80000004"), "T05thread:1;");
        assert_eq!(client.roundtrip("pf"), "08000080");
        assert_eq!(client.roundtrip("D"), "OK");
    });
    let mut target = ArmTarget::new(ByteOrder::Little);
    wait_until(
        || live.poll(&mut target, true).event == LiveEvent::Pause,
        "ARM live attach",
    );
    wait_until(
        || live.poll(&mut target, false).event == (LiveEvent::Resume { step: true }),
        "ARM live step",
    );
    assert_eq!(target.cut, Time::md(21));
    let reason = target.advance_to_stop();
    assert_eq!(live.on_stop(&mut target, &reason), StopOutcome::Delivered);
    wait_until(
        || live.poll(&mut target, false).event == LiveEvent::Detached,
        "ARM live detach",
    );
    client.join().unwrap();
    assert!(target.rules.is_empty());
}

#[test]
fn blocking_reverse_uses_current_rules_and_stops_at_history_start() {
    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let mut target = ArmTarget::new(ByteOrder::Big);
        target.history = Some(vec![
            (Time::md(17), LOW),
            (Time::md(18), HIGH),
            (Time::md(19), HIGH + 4),
            (Time::md(20), HIGH + 8),
        ]);
        target.reverse_continue = true;
        server
            .serve_with_config(
                &mut target,
                GdbConfig {
                    allow_writes: false,
                },
            )
            .unwrap();
        target
    });
    let mut client = Client::connect(addr);
    let supported = client.roundtrip("qSupported");
    assert!(supported.contains("ReverseStep+") && supported.contains("ReverseContinue+"));
    assert_eq!(client.roundtrip("Z0,80000004,4"), "OK");
    assert_eq!(client.roundtrip("Z0,8000000c,4"), "OK");
    assert_eq!(client.roundtrip("bs"), "T05thread:1;");
    assert_eq!(client.roundtrip("pf"), "8000000c");
    assert_eq!(client.roundtrip("bc"), "T05thread:1;swbreak:;");
    assert_eq!(client.roundtrip("pf"), "80000004");
    assert_eq!(client.roundtrip("bc"), "T05thread:1;replaylog:begin;");
    assert_eq!(client.roundtrip("pf"), "02000000");
    assert_eq!(client.roundtrip("bs"), "T05thread:1;replaylog:begin;");
    assert_eq!(client.roundtrip("D"), "OK");
    let target = worker.join().unwrap();
    assert_eq!(target.cut, Time::md(17));
    assert!(target.rules.is_empty() && target.step.is_none());
}

#[test]
fn live_reverse_step_only_respects_integrity() {
    let mut target = ArmTarget::new(ByteOrder::Big);
    target.history = Some(vec![(Time::md(20), HIGH)]);
    target.integrity_claim = true;
    let mut handler = Handler::new(GdbConfig::default());
    assert_eq!(ask(&mut handler, &mut target, "bs"), "E30");
    assert_eq!(target.cut, Time::md(21));
    target.integrity_claim = false;
    assert!(
        matches!(handler.dispatch_at_prompt(&mut target, b"bs", true), PacketAction::Reply(reply) if reply == "E30")
    );
    let mut live = LiveGdb::bind("127.0.0.1:0".parse().unwrap(), GdbConfig::default()).unwrap();
    let addr = live.local_addr().unwrap();
    let client = thread::spawn(move || {
        let mut client = Client::connect(addr);
        let supported = client.roundtrip("qSupported");
        assert!(supported.contains("ReverseStep+") && !supported.contains("ReverseContinue"));
        assert_eq!(client.roundtrip("bc"), "");
        assert_eq!(client.roundtrip("bs"), "T05thread:1;");
        assert_eq!(client.roundtrip("pf"), "80000004");
        assert_eq!(client.roundtrip("D"), "OK");
    });
    wait_until(
        || live.poll(&mut target, false).event == LiveEvent::Detached,
        "reverse detach",
    );
    client.join().unwrap();
    assert_eq!(target.cut, Time::md(20));
}

#[test]
fn reverse_errors_leave_history_and_forward_step_intact() {
    let mut handler = Handler::new(GdbConfig::default());
    let mut target = ArmTarget::new(ByteOrder::Big);
    target.history = Some(vec![(Time::md(20), HIGH)]);
    for (error, reply) in [
        (DebugError::InvalidTarget, "E22"),
        (DebugError::Unavailable, "E01"),
        (DebugError::RefusedBecause("integrity"), "E30"),
        (DebugError::IntegrityRequiresColdBoot, "E30"),
        (DebugError::Unsupported, ""),
    ] {
        target.reverse_error = Some(error);
        assert_eq!(ask(&mut handler, &mut target, "bs"), reply);
    }
    target.reverse_error = None;
    assert!(matches!(
        handler.dispatch(&mut target, b"s"),
        PacketAction::Resume { step: true }
    ));
    let step = target.step.unwrap();
    assert_eq!(ask(&mut handler, &mut target, "bs"), "E30");
    assert_eq!(target.step, Some(step));
    assert_eq!(target.cut, Time::md(21));
    handler.clear_all(&mut target);
    assert_eq!(ask(&mut handler, &mut target, "bs"), "T05thread:1;");
    assert_eq!(target.cut, Time::md(20));
}
