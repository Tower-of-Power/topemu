// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU32;
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleRole, CycleStatus, Finish, Limit, Master,
    SampleAt, observe::DecodeEvent,
};
use top_time::DomainId;
use top_z80::{Registers, Silicon, Z80, Z80Config, Z80Inputs};

#[derive(Default)]
struct Pins {
    armed: bool,
    reads: Vec<(u32, u32)>,
    events: Vec<DecodeEvent>,
}

impl Bus for Pins {
    const OBSERVED: bool = true;
    const DECODE_EVIDENCE: bool = true;

    fn wants_decode_evidence(&self) -> bool {
        self.armed
    }

    fn decode_evidence(&mut self, _: u8, _: u64, event: DecodeEvent) {
        self.events.push(event);
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        self.reads.push((req.seq, req.addr));
        let grant = req.request.edge;
        let end = grant + if req.kind == CycleKind::Fetch { 4 } else { 3 };
        Access::Done(Cycle {
            grant,
            sample: SampleAt::At(end - 1),
            effect: end - 1,
            end,
            // LD A,($0001). The data read repeats the low operand address.
            data: match req.addr {
                0 => 0x3a,
                1 => 1,
                _ => 0,
            },
            status: CycleStatus::Ok,
        })
    }

    fn finish(&mut self, _: u8, _: u32) -> Finish {
        unreachable!()
    }
    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        at
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
    fn granted(&self, _: u8, _: u32) -> bool {
        false
    }
    fn until(&self) -> u64 {
        u64::MAX
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
}

#[test]
fn decode_associations_exclude_same_address_data_with_trace_off() {
    let run = |armed| {
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::MIN,
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        let mut cpu = Z80::new(cfg, Registers::power_on(), 0);
        let mut pins = Pins {
            armed,
            ..Pins::default()
        };
        for until in 1..=13 {
            cpu.run(
                &mut pins,
                &Z80Inputs::default(),
                Limit { until, steps: 100 },
            );
        }
        assert_eq!(cpu.state().regs.a, 1);
        pins
    };
    let silent = run(false);
    let pins = run(true);
    assert_eq!(silent.reads, pins.reads);
    assert!(silent.events.is_empty());
    assert_eq!(
        pins.reads.iter().map(|r| r.1).collect::<Vec<_>>(),
        [0, 1, 2, 1]
    );
    let [a, b, c] = [0, 1, 2].map(|i| pins.reads[i].0);
    assert_eq!(
        pins.events,
        [
            DecodeEvent::Z80Read {
                seq: a,
                role: CycleRole::Opcode
            },
            DecodeEvent::Z80Byte {
                seq: a,
                value: 0x3a
            },
            DecodeEvent::Z80Read {
                seq: b,
                role: CycleRole::Operand
            },
            DecodeEvent::Z80Byte { seq: b, value: 1 },
            DecodeEvent::Z80Read {
                seq: c,
                role: CycleRole::Operand
            },
            DecodeEvent::Z80Byte { seq: c, value: 0 },
        ]
    );
}
