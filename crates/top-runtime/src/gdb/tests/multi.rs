// SPDX-License-Identifier: MPL-2.0
use std::{collections::BTreeMap, thread};

use top_host_api::{
    AddressSpace, DebugError, DebugStop, LastWriter, MdProbeExt, Probe, Register, RegisterPoke,
    Rule, RuleId, SourceId, StepUnit, StopDetail, StopReason, Time,
};

use super::super::{
    GdbArch, GdbConfig, GdbServer, GdbTarget,
    m68k::M68k,
    server::{Handler, PacketAction},
};
use super::Client;

const FIRST: SourceId = SourceId(100);
const SECOND: SourceId = SourceId(101);
const FIRST_RAM: AddressSpace = AddressSpace(100);
const SECOND_RAM: AddressSpace = AddressSpace(101);
const CUT: Time = Time::md(0);

#[derive(Default)]
struct TwoCpus {
    d0: [u64; 2],
    ram: [u8; 2],
    rules: BTreeMap<RuleId, Rule>,
    next_id: RuleId,
    step: Option<(RuleId, SourceId)>,
}

impl GdbTarget for TwoCpus {
    fn arch(&self) -> &'static dyn GdbArch {
        static PRIMARY: M68k = M68k::new(FIRST, FIRST_RAM);
        &PRIMARY
    }

    fn additional_cpus(&self) -> &'static [&'static dyn GdbArch] {
        static SECONDARY: M68k = M68k::new(SECOND, SECOND_RAM);
        const CPUS: &[&dyn GdbArch] = &[&SECONDARY];
        CPUS
    }

    fn cut(&self) -> Time {
        CUT
    }
}

impl MdProbeExt for TwoCpus {
    fn md_sound_ram(&self) -> Result<(Time, &[u8]), DebugError> {
        Err(DebugError::Unsupported)
    }

    fn md_raster_line(&self) -> Option<u16> {
        None
    }

    fn md_read_watch_note(&self, source: SourceId) -> Option<&'static str> {
        (source == SECOND).then_some("limit")
    }
}

impl Probe for TwoCpus {
    fn md_ext(&self) -> Option<&dyn MdProbeExt> {
        Some(self)
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.next_id += 1;
        self.rules.insert(self.next_id, rule);
        Ok(self.next_id)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.step.is_some_and(|(step, _)| step == id) {
            self.step = None;
        } else {
            self.rules.remove(&id).ok_or(DebugError::UnknownRule)?;
        }
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let StepUnit::Instruction { master } = unit else {
            return Err(DebugError::InvalidTarget);
        };
        self.next_id += 1;
        self.step = Some((self.next_id, master));
        Ok(self.next_id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(CUT)
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if address != 0 || out.len() != 1 {
            return Err(DebugError::InvalidTarget);
        }
        out.copy_from_slice(&[self.ram[space_index(space)?]]);
        Ok(())
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        cut: Time,
    ) -> Result<(), DebugError> {
        let [byte] = bytes else {
            return Err(DebugError::InvalidTarget);
        };
        assert_eq!((address, cut), (0, CUT));
        self.ram[space_index(space)?] = *byte;
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        Ok(vec![Register {
            name: "D0",
            value: self.d0[cpu_index(master)?],
            bits: 32,
        }])
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        let [poke] = pokes else {
            return Err(DebugError::InvalidTarget);
        };
        assert_eq!(poke.name, "D0");
        self.d0[cpu_index(poke.master)?] = poke.value;
        Ok(())
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
}

fn cpu_index(source: SourceId) -> Result<usize, DebugError> {
    match source {
        FIRST => Ok(0),
        SECOND => Ok(1),
        _ => Err(DebugError::InvalidTarget),
    }
}

fn space_index(space: AddressSpace) -> Result<usize, DebugError> {
    match space {
        FIRST_RAM => Ok(0),
        SECOND_RAM => Ok(1),
        _ => Err(DebugError::InvalidTarget),
    }
}

fn reply(handler: &mut Handler, target: &mut TwoCpus, packet: &str) -> String {
    match handler.dispatch(target, packet.as_bytes()) {
        PacketAction::Reply(reply) => reply,
        _ => panic!("expected a reply for {packet}"),
    }
}

#[test]
fn selects_registers_and_local_storage_by_thread() {
    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let mut target = TwoCpus {
            d0: [1, 2],
            ram: [0x11, 0x22],
            ..TwoCpus::default()
        };
        server
            .serve_target(&mut target, GdbConfig::default(), |_| {
                panic!("inspection packets must not advance the driver")
            })
            .unwrap();
        target
    });
    let mut client = Client::connect(addr);
    for (packet, expected) in [
        ("qfThreadInfo", "m1,2"),
        ("qsThreadInfo", "l"),
        ("qC", "QC1"),
        ("T2", "OK"),
        ("Hg2", "OK"),
        ("Hg3", "E22"),
        ("p0", "00000002"),
        ("m0,1", "22"),
        ("P0=12345678", "OK"),
        ("M0,1:ab", "OK"),
        ("Hg1", "OK"),
        ("p0", "00000001"),
        ("m0,1", "11"),
    ] {
        assert_eq!(client.roundtrip(packet), expected, "{packet}");
    }
    assert_eq!(client.roundtrip("D"), "OK");
    let target = worker.join().unwrap();
    assert_eq!(target.d0, [1, 0x1234_5678]);
    assert_eq!(target.ram, [0x11, 0xab]);
}

#[test]
fn scopes_rules_and_reports_the_stopping_cpu() {
    let mut handler = Handler::new(GdbConfig::default());
    let mut target = TwoCpus::default();
    for (packet, expected) in [
        ("Z0,100,2", "OK"),
        ("Z2,0,1", "OK"),
        ("Hg2", "OK"),
        ("Z0,100,2", "OK"),
        ("Z2,0,1", "OK"),
        ("z0,100,2", "OK"),
        ("vCont;s:3;c", "E22"),
        ("vCont;s:2", "E22"),
        ("vCont;c:2", "E22"),
        ("Hg1", "OK"),
    ] {
        assert_eq!(
            reply(&mut handler, &mut target, packet),
            expected,
            "{packet}"
        );
    }
    assert_eq!(
        target
            .rules
            .values()
            .map(|rule| rule.source)
            .collect::<Vec<_>>(),
        [FIRST, FIRST, SECOND],
    );
    for (selection, packet) in [("Hc2", "s"), ("Hc1", "vCont;s:2;c")] {
        assert_eq!(reply(&mut handler, &mut target, selection), "OK");
        assert!(matches!(
            handler.dispatch(&mut target, packet.as_bytes()),
            PacketAction::Resume { step: true }
        ));
        let (rule_id, source) = target.step.take().unwrap();
        assert_eq!(source, SECOND);
        let reason = StopReason {
            cut: CUT,
            stops: vec![DebugStop {
                source,
                at: CUT,
                occurrence: 1,
                rule_id,
                pending: false,
                detail: StopDetail::Instruction { pc: 0x100 },
                location: None,
                activity: None,
            }],
            device_errors: Vec::new(),
            step_pending: false,
            field_target: CUT,
            field_finalized: false,
        };
        assert_eq!(handler.finish_stop(&mut target, &reason), "T05thread:2;");
        assert_eq!(reply(&mut handler, &mut target, "?"), "T05thread:2;");
        assert_eq!(reply(&mut handler, &mut target, "qC"), "QC2");
    }
    handler.clear_all(&mut target);
    assert!(target.rules.is_empty());
}

#[test]
fn a_read_watch_limit_reaches_the_console_once_after_a_resume() {
    let mut handler = Handler::new(GdbConfig::default());
    let mut target = TwoCpus::default();
    // The first CPU reports every read, and a write watch has no limit.
    for packet in ["Z3,0,1", "Hg2", "Z2,0,1"] {
        assert_eq!(reply(&mut handler, &mut target, packet), "OK");
    }
    assert_eq!(handler.take_note(), None);
    assert_eq!(reply(&mut handler, &mut target, "Z4,0,1"), "OK");
    assert_eq!(handler.take_note().as_deref(), Some("O6c696d69740a"));
    // The client removes and installs the watch around every stop.
    for packet in ["z4,0,1", "Z4,0,1"] {
        assert_eq!(reply(&mut handler, &mut target, packet), "OK");
    }
    assert_eq!(handler.take_note(), None);
}
