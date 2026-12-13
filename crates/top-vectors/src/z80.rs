// SPDX-License-Identifier: MPL-2.0
//! `SingleStepTests` Z80 register and input mapping (crates/top-z80/src/lib.rs T-1).
use std::num::NonZeroU32;

use top_time::DomainId;
use top_z80::{Registers as CpuRegisters, Silicon, Z80, Z80Config, Z80Inputs, Z80State};

use crate::{Registers, RigInputs, Vector, VectorMaster, Z80Registers};

pub const BUSREQ_LINE: u8 = 1;
pub const INT_LINE: u8 = 2;
pub const NMI_LINE: u8 = 3;

impl VectorMaster for Z80 {
    fn from_vector(vector: &Vector) -> Result<(Self, Z80State), &'static str> {
        let Registers::Z80(registers) = &vector.initial else {
            return Err("Z80 vector registers required");
        };
        if registers.im > 2
            || [registers.iff1, registers.iff2, registers.ei, registers.p]
                .into_iter()
                .any(|value| value > 1)
        {
            return Err("Z80 vector has invalid latch values");
        }
        let cpu = Self::new(
            Z80Config {
                master: 0,
                domain: DomainId::Md,
                period: NonZeroU32::MIN,
                silicon: Silicon::Nmos,
                private_ram_halt: false,
            },
            CpuRegisters {
                a: registers.a,
                f: registers.f,
                bc: u16::from_be_bytes([registers.b, registers.c]),
                de: u16::from_be_bytes([registers.d, registers.e]),
                hl: u16::from_be_bytes([registers.h, registers.l]),
                af_alt: registers.af_,
                bc_alt: registers.bc_,
                de_alt: registers.de_,
                hl_alt: registers.hl_,
                ix: registers.ix,
                iy: registers.iy,
                pc: registers.pc,
                sp: registers.sp,
                wz: registers.wz,
                i: registers.i,
                r: registers.r,
                iff1: registers.iff1 != 0,
                iff2: registers.iff2 != 0,
                im: registers.im,
                ei: registers.ei != 0,
                p: registers.p != 0,
                q: registers.q,
            },
            0,
        );
        let state = *cpu.state();
        Ok((cpu, state))
    }

    fn vector_inputs(&self, inputs: &RigInputs) -> Z80Inputs {
        Z80Inputs {
            reset: inputs.reset,
            busreq: inputs.lines[usize::from(BUSREQ_LINE)],
            int: inputs.lines[usize::from(INT_LINE)],
            nmi: inputs.lines[usize::from(NMI_LINE)],
        }
    }

    #[allow(clippy::many_single_char_names)] // The scalar names are the Z80 registers.
    fn registers(&self) -> Registers {
        let r = self.state().regs;
        let [b, c] = r.bc.to_be_bytes();
        let [d, e] = r.de.to_be_bytes();
        let [h, l] = r.hl.to_be_bytes();
        Registers::Z80(Z80Registers {
            a: r.a,
            f: r.f,
            b,
            c,
            d,
            e,
            h,
            l,
            af_: r.af_alt,
            bc_: r.bc_alt,
            de_: r.de_alt,
            hl_: r.hl_alt,
            ix: r.ix,
            iy: r.iy,
            pc: r.pc,
            sp: r.sp,
            wz: r.wz,
            i: r.i,
            r: r.r,
            iff1: u8::from(r.iff1),
            iff2: u8::from(r.iff2),
            im: r.im,
            ei: u8::from(r.ei),
            p: u8::from(r.p),
            q: r.q,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use top_bus::{AsyncIn, CycleKind, Limit, Master, ProbeEvent, Received, Stop};

    use super::*;
    use crate::{Corpus, CycleScript, RESET_LINE, SplitPlan, TestBus, Trace};

    fn fixture(
        registers: CpuRegisters,
        ram: &[(u32, u8)],
        write_addresses: &[u32],
        cycles: Vec<CycleScript>,
        inputs: Vec<crate::InputChange>,
    ) -> (Z80, TestBus) {
        let core = Z80::new(
            Z80Config {
                master: 0,
                domain: DomainId::Md,
                period: NonZeroU32::MIN,
                silicon: Silicon::Nmos,
                private_ram_halt: false,
            },
            registers,
            0,
        );
        let initial = core.registers();
        let vector = Vector {
            name: "hand-computed z80 phase fixture".into(),
            file: "synthetic".into(),
            corpus: Corpus::Z80,
            initial: initial.clone(),
            expected: initial,
            ram: ram.iter().copied().collect(),
            final_ram: BTreeMap::from_iter(write_addresses.iter().map(|&addr| (addr, 0))),
            trace: Trace::Z80 {
                rows: Vec::new(),
                ports: Vec::new(),
            },
            clocks: 100,
            inputs,
            cycles,
        };
        let mut bus = TestBus::new(&vector, SplitPlan::Straight);
        bus.stop_at_end = false;
        (core, bus)
    }

    const fn asserted(since: u64, edge_id: u64) -> Received {
        Received {
            level: 1,
            since,
            edge_id,
        }
    }

    const fn captured(since: u64) -> AsyncIn {
        AsyncIn {
            level: 1,
            since,
            edge_id: 1,
            released: None,
        }
    }

    fn step(core: &mut Z80, bus: &mut TestBus, inputs: &Z80Inputs, until: u64) -> Stop {
        bus.set_bound(until);
        core.run(
            bus,
            inputs,
            Limit {
                until,
                steps: u32::MAX,
            },
        )
    }

    #[test]
    fn one_step_budget_keeps_inline_start_and_sample_separate() {
        use top_state::Stateful;

        let (mut core, mut bus) = fixture(
            CpuRegisters::power_on(),
            &[(0, 0)],
            &[],
            Vec::new(),
            Vec::new(),
        );
        let initial = *core.state();
        assert_eq!(
            core.run(
                &mut bus,
                &Z80Inputs::default(),
                Limit {
                    until: 100,
                    steps: 0
                }
            ),
            Stop::Bound
        );
        assert_eq!(*core.state(), initial);
        assert!(bus.log.probes.is_empty());

        let mut step = |core: &mut Z80| {
            assert_eq!(
                core.run(
                    &mut bus,
                    &Z80Inputs::default(),
                    Limit {
                        until: 100,
                        steps: 1
                    }
                ),
                Stop::Bound
            );
            assert!(Z80::validate(core.state(), core.config()).is_ok());
        };
        step(&mut core); // Insn
        step(&mut core); // Prepare
        assert_eq!(core.now(), 0);
        step(&mut core); // Inline result
        assert_eq!((core.now(), core.state().regs.pc), (3, 0));
        step(&mut core); // Sample and commit
        assert_eq!((core.now(), core.state().regs.pc), (4, 1));
        assert!(matches!(
            bus.log.probes.last(),
            Some(ProbeEvent::InsnEnd { at: 4, .. })
        ));
    }

    #[test]
    fn sampled_busreq_survives_pending_and_line_release() {
        let (mut core, mut bus) = fixture(
            CpuRegisters::power_on(),
            &[(0, 0x06), (1, 0x5a)],
            &[],
            vec![CycleScript {
                seq: 1,
                pending: 3,
                open: true,
                wait: 2,
                ..CycleScript::default()
            }],
            Vec::new(),
        );
        let asserted = Z80Inputs {
            busreq: asserted(4, 1),
            ..Z80Inputs::default()
        };

        assert_eq!(
            step(&mut core, &mut bus, &Z80Inputs::default(), 5),
            Stop::Blocked
        );
        assert_eq!(step(&mut core, &mut bus, &asserted, 9), Stop::Bound);
        // The open wait moved the final-T sample from edge 6 to edge 8.
        // The bound includes the sample and excludes the first finish.
        assert_eq!(core.now(), 9);
        let sample = *core.state();
        bus.set_bound(10);
        let limit = Limit {
            until: 10,
            steps: 1,
        };
        assert_eq!(core.run(&mut bus, &asserted, limit), Stop::Blocked);
        assert_eq!(*core.state(), sample);

        let released = Z80Inputs {
            busreq: Received {
                level: 0,
                since: 9,
                edge_id: 1,
            },
            ..Z80Inputs::default()
        };
        // Keep retrying after release. Re-sampling on entry to Finish
        // would lose the grant the sample at edge 8 owed.
        for _ in 0..2 {
            assert_eq!(core.run(&mut bus, &released, limit), Stop::Blocked);
            assert_eq!(*core.state(), sample);
        }
        let outcome = core.run(&mut bus, &released, limit);
        assert!(
            core.busack(),
            "BUSREQ mismatch at edge 8: sampled assertion was lost after Pending"
        );
        assert_eq!(outcome, Stop::Dormant);
        assert_eq!(bus.log.effects.len(), 2);
        assert_eq!(core.state().regs.pc, 2);
    }

    #[test]
    fn interrupt_modes_push_the_boundary_pc() {
        for (mode, handler, clocks) in [(0, 0x0038, 17), (1, 0x0038, 17), (2, 0x9876, 23)] {
            let mut registers = CpuRegisters::power_on();
            registers.im = mode;
            registers.iff1 = true;
            registers.iff2 = true;
            registers.i = 0x21;
            registers.sp = 0x4000;
            registers.pc = 0x1234;
            let (mut core, mut bus) = fixture(
                registers,
                &[(0x1234, 0x76), (0x21ff, 0x76), (0x2200, 0x98)],
                &[0x3fff, 0x3ffe],
                Vec::new(),
                Vec::new(),
            );
            let inputs = Z80Inputs {
                int: asserted(0, 1),
                ..Z80Inputs::default()
            };
            bus.break_at_insn = Some(clocks);
            assert_eq!(step(&mut core, &mut bus, &inputs, clocks + 1), Stop::Bound);
            assert_eq!(core.now(), clocks);
            assert_eq!(core.state().regs.pc, handler);
            assert_eq!(core.state().regs.wz, handler);
            assert_eq!(core.state().regs.r, 2);
            assert!(!core.state().regs.iff1 && !core.state().regs.iff2 && !core.halted());
            assert_eq!(bus.peek(0x3fff), Some(0x12));
            assert_eq!(bus.peek(0x3ffe), Some(0x35));
            assert_eq!(bus.log.effects[1].req.kind, CycleKind::Iack);
        }
    }

    #[test]
    fn ei_delay_spans_index_prefixes() {
        let mut registers = CpuRegisters::power_on();
        registers.sp = 0x4000;
        registers.im = 1;
        let (mut core, mut bus) = fixture(
            registers,
            &[
                (0, 0xfb),
                (1, 0xfd),
                (2, 0xdd),
                (3, 0x21),
                (4, 0x34),
                (5, 0x12),
            ],
            &[0x3fff, 0x3ffe],
            Vec::new(),
            Vec::new(),
        );
        let inputs = Z80Inputs {
            int: asserted(0, 1),
            ..Z80Inputs::default()
        };
        // Three M1s and two operands after EI.
        bus.stop_at_end = true;
        assert_eq!(step(&mut core, &mut bus, &inputs, 5), Stop::Bound);
        bus.stopped = None;
        bus.stop_at_end = false;
        assert_eq!(core.state().regs.pc, 1);
        assert!(core.state().regs.ei);
        bus.break_at_insn = Some(35);
        assert_eq!(step(&mut core, &mut bus, &inputs, 36), Stop::Bound);
        assert_eq!(core.now(), 35);
        assert_eq!(core.state().regs.ix, 0x1234);
        assert_eq!(core.state().regs.pc, 0x38);
        assert_eq!(bus.peek(0x3ffe), Some(6));
    }

    #[test]
    fn nmi_preserves_iff2_and_accepts_each_edge_only_once() {
        let mut registers = CpuRegisters::power_on();
        registers.iff1 = true;
        registers.iff2 = true;
        registers.sp = 0x4000;
        let (mut core, mut bus) = fixture(
            registers,
            &[(0, 0x00), (1, 0x00), (0x66, 0x00), (0x67, 0x00)],
            &[0x3fff, 0x3ffe, 0x3ffd, 0x3ffc],
            vec![CycleScript {
                seq: 1,
                posted: 3,
                ..CycleScript::default()
            }],
            Vec::new(),
        );
        let first = Z80Inputs {
            nmi: asserted(0, 1),
            ..Z80Inputs::default()
        };
        assert_eq!(step(&mut core, &mut bus, &first, 5), Stop::Blocked);
        let second = Z80Inputs {
            nmi: asserted(4, 2),
            ..Z80Inputs::default()
        };
        bus.break_at_insn = Some(15);
        assert_eq!(step(&mut core, &mut bus, &second, 16), Stop::Blocked);
        assert_eq!(step(&mut core, &mut bus, &second, 16), Stop::Blocked);
        assert_eq!(step(&mut core, &mut bus, &second, 16), Stop::Bound);
        assert_eq!(core.now(), 15);
        assert_eq!(core.state().regs.pc, 0x66);
        assert!(!core.state().regs.iff1 && core.state().regs.iff2);
        assert_eq!(bus.peek(0x3ffe), Some(1));
        bus.stopped = None;
        bus.break_at_insn = Some(30);
        assert_eq!(step(&mut core, &mut bus, &second, 31), Stop::Bound);
        assert_eq!(core.now(), 30);
        assert_eq!(core.state().regs.pc, 0x66);
        assert_eq!(bus.peek(0x3ffc), Some(0x67));
    }

    #[test]
    fn scf_and_ccf_use_the_selected_silicon_rule() {
        use top_state::Stateful;

        // §3.3: A drives Y but not X. Old F drives X but not Y.
        // NEC must set Y and clear X regardless of Q and the prefix.
        for (opcode, carry_flags) in [(0x37, 0x01), (0x3f, 0x10)] {
            for (prefix, bytes, bound) in [
                (false, vec![(0, opcode)], 5),
                (true, vec![(0, 0xdd), (1, opcode)], 9),
            ] {
                for q in [0, 0x09] {
                    for silicon in [Silicon::Nmos, Silicon::Cmos, Silicon::NecNmos] {
                        let regs = CpuRegisters {
                            a: 0x20,
                            f: 0x09,
                            q,
                            ..CpuRegisters::power_on()
                        };
                        let (base, mut bus) = fixture(regs, &bytes, &[], Vec::new(), Vec::new());
                        let mut core = Z80::new(
                            Z80Config {
                                silicon,
                                ..*base.config()
                            },
                            regs,
                            0,
                        );
                        let expected = carry_flags
                            | if silicon != Silicon::NecNmos && (q == 0 || prefix) {
                                0x28
                            } else {
                                0x20
                            };
                        assert_eq!(
                            step(&mut core, &mut bus, &Z80Inputs::default(), bound),
                            Stop::Bound
                        );
                        assert_eq!(core.state().regs.f, expected);
                        assert_eq!(core.state().regs.q, expected);
                    }
                }
            }
        }
    }

    #[test]
    fn special_reset_finishes_the_store_and_ignores_the_next_opcode() {
        let registers = CpuRegisters {
            pc: 0x100,
            a: 0x42,
            bc: 0x2000,
            i: 0x58,
            r: 0x83,
            iff1: true,
            iff2: true,
            im: 2,
            wz: 0xfedc,
            ..CpuRegisters::power_on()
        };
        for (reset_at, script) in [
            (1, Vec::new()),
            (5, Vec::new()),
            (
                1,
                vec![CycleScript {
                    open: true,
                    ..CycleScript::default()
                }],
            ),
        ] {
            // DD, then LD (BC),A, then a HALT byte that must be ignored.
            let (mut core, mut bus) = fixture(
                registers,
                &[(0, 0), (0x100, 0xdd), (0x101, 0x02), (0x102, 0x76)],
                &[0x2000],
                script,
                Vec::new(),
            );
            step(&mut core, &mut bus, &Z80Inputs::default(), reset_at);
            let mut inputs = Z80Inputs {
                reset: captured(reset_at),
                ..Z80Inputs::default()
            };
            step(&mut core, &mut bus, &inputs, reset_at + 1);
            inputs.reset.level = 0;
            inputs.reset.released = Some(reset_at + 1);
            bus.drive_reset(0, reset_at - 1, 1);
            bus.drive_reset(0, reset_at, 0);
            assert_eq!(step(&mut core, &mut bus, &inputs, 11), Stop::Bound);
            assert_eq!(core.state().regs.pc, 0x102);
            assert_eq!(step(&mut core, &mut bus, &inputs, 15), Stop::Bound);
            assert_eq!(bus.peek(0x2000), Some(0x42));
            assert_eq!(
                core.state().regs,
                CpuRegisters {
                    pc: 0,
                    r: 0x85,
                    q: 0,
                    wz: 0x4201,
                    ..registers
                }
            );
            assert_eq!(step(&mut core, &mut bus, &inputs, 16), Stop::Bound);
            assert_eq!(bus.log.effects[3].req.addr, 0x102);
            assert!(!core.halted());
        }
    }

    #[test]
    fn normal_reset_accepts_short_pulses_outside_m1_t2_and_across_t2_t3() {
        for (reset_at, width) in [(2, 1), (1, 2)] {
            let registers = CpuRegisters {
                pc: 0x100,
                i: 0x58,
                r: 0x83,
                iff1: true,
                iff2: true,
                im: 2,
                ..CpuRegisters::power_on()
            };
            let (mut core, mut bus) =
                fixture(registers, &[(0x100, 0)], &[], Vec::new(), Vec::new());
            step(&mut core, &mut bus, &Z80Inputs::default(), reset_at);
            let inputs = Z80Inputs {
                reset: captured(reset_at),
                ..Z80Inputs::default()
            };
            assert_eq!(
                step(&mut core, &mut bus, &inputs, reset_at + width),
                Stop::Bound
            );
            // These transfers have committed occupancy through edge 4.
            // Check the reset before the first fetch can change the registers.
            assert_eq!(core.now(), 4);
            assert_eq!(core.state().regs, CpuRegisters::power_on());
        }
    }

    #[test]
    fn special_reset_during_halt_inhibits_the_post_halt_pc_increment() {
        let registers = CpuRegisters {
            pc: 0x100,
            a: 0x42,
            ..CpuRegisters::power_on()
        };
        let (mut core, mut bus) = fixture(
            registers,
            &[
                (0, 0),
                (0x100, 0x76),
                (0x101, 0x32),
                (0x102, 0),
                (0x103, 0x80),
            ],
            &[0x0032, 0x8000],
            Vec::new(),
            Vec::new(),
        );
        bus.stop_at_end = true;
        assert_eq!(
            step(&mut core, &mut bus, &Z80Inputs::default(), 5),
            Stop::Bound
        );
        assert!(core.halted());
        bus.stopped = None;
        bus.stop_at_end = false;
        assert_eq!(
            step(&mut core, &mut bus, &Z80Inputs::default(), 5),
            Stop::Bound
        );
        let mut inputs = Z80Inputs {
            reset: captured(5),
            ..Z80Inputs::default()
        };
        assert_eq!(step(&mut core, &mut bus, &inputs, 6), Stop::Bound);
        inputs.reset.level = 0;
        inputs.reset.released = Some(6);
        bus.drive_reset(0, 4, 1);
        bus.drive_reset(0, 5, 0);
        assert_eq!(step(&mut core, &mut bus, &inputs, 25), Stop::Bound);
        assert_eq!(bus.peek(0x0032), Some(0x42));
        assert_eq!(bus.peek(0x8000), None);
        assert_eq!(core.state().regs.pc, 0);
        assert!(!core.halted());
    }

    #[test]
    fn reset_revokes_posted_or_open_fetches_and_abandons_closed_fetches() {
        for (posted, open, completed) in [(2, false, false), (0, true, false), (0, false, true)] {
            // crates/top-z80/src/state.rs §1.2: RESET clears PC, I, R, IFF1/2, IM and the latches,
            // sets WZ to 0, and leaves every other register alone.
            let registers = CpuRegisters {
                a: 0x12,
                f: 0x34,
                bc: 0x5678,
                de: 0x9abc,
                hl: 0xdef0,
                af_alt: 0x1357,
                bc_alt: 0x2468,
                de_alt: 0x3579,
                hl_alt: 0x468a,
                ix: 0x1111,
                iy: 0x2222,
                pc: 0x100,
                sp: 0x3456,
                wz: 0x7777,
                i: 0x5a,
                r: 0xc3,
                iff1: true,
                iff2: true,
                im: 2,
                ei: false,
                p: false,
                q: 0x34,
            };
            let expected = CpuRegisters {
                pc: 0,
                wz: 0,
                i: 0,
                r: 0,
                iff1: false,
                iff2: false,
                im: 0,
                q: 0,
                ..registers
            };
            let (mut core, mut bus) = fixture(
                registers,
                &[(0, 0x00), (0x100, 0x00)],
                &[],
                vec![CycleScript {
                    posted,
                    open,
                    wait: if open { 6 } else { 0 },
                    ..CycleScript::default()
                }],
                vec![crate::InputChange {
                    at: 1,
                    line: RESET_LINE,
                    level: 1,
                }],
            );
            let first = step(&mut core, &mut bus, &Z80Inputs::default(), 1);
            assert_eq!(
                first,
                if completed {
                    Stop::Bound
                } else {
                    Stop::Blocked
                }
            );
            bus.advance_inputs(2);
            let inputs = core.vector_inputs(&bus.inputs(2));
            bus.schedule(0, 2, 8);
            assert_eq!(step(&mut core, &mut bus, &inputs, 8), Stop::Dormant);
            assert_eq!(core.now(), if completed { 4 } else { 2 });
            assert_eq!(core.state().regs, expected);
            bus.apply_before(8);
            assert_eq!(bus.log.effects.len(), usize::from(completed));
        }
    }

    #[test]
    fn private_ram_halt_skips_to_the_same_interrupt_boundary() {
        use top_state::Stateful;

        let registers = CpuRegisters {
            iff1: true,
            im: 1,
            r: 0xff,
            sp: 0x4000,
            ..CpuRegisters::power_on()
        };
        let (mut exact, mut exact_bus) = fixture(
            registers,
            &[(0, 0x76), (1, 0x00)],
            &[0x3fff, 0x3ffe],
            Vec::new(),
            Vec::new(),
        );
        let (_, mut skip_bus) = fixture(
            registers,
            &[(0, 0x76), (1, 0x00)],
            &[0x3fff, 0x3ffe],
            Vec::new(),
            Vec::new(),
        );
        let mut skipped = Z80::new(
            Z80Config {
                private_ram_halt: true,
                ..*exact.config()
            },
            registers,
            0,
        );
        for (core, bus) in [(&mut exact, &mut exact_bus), (&mut skipped, &mut skip_bus)] {
            bus.stop_at_end = true;
            assert_eq!(step(core, bus, &Z80Inputs::default(), 5), Stop::Bound);
            assert!(core.halted());
            bus.stopped = None;
            bus.stop_at_end = false;
        }
        assert_eq!(
            step(&mut exact, &mut exact_bus, &Z80Inputs::default(), 15),
            Stop::Bound
        );
        assert_eq!(
            step(&mut skipped, &mut skip_bus, &Z80Inputs::default(), 15),
            Stop::Dormant
        );
        skipped.skip_to(15);
        assert_eq!(skipped.now(), 15);
        assert_eq!(exact.state().regs, skipped.state().regs);
        let inputs = Z80Inputs {
            int: asserted(14, 1),
            ..Z80Inputs::default()
        };
        for (core, bus) in [(&mut exact, &mut exact_bus), (&mut skipped, &mut skip_bus)] {
            bus.break_at_insn = Some(29);
            assert_eq!(step(core, bus, &inputs, 30), Stop::Bound);
            assert_eq!(core.now(), 29);
            assert_eq!(core.state().regs.pc, 0x38);
            assert_eq!(bus.peek(0x3ffe), Some(1));
        }
        assert_eq!(exact.state(), skipped.state());
    }
    #[test]
    fn im0_executes_the_acknowledged_byte() {
        // crates/top-z80/src/engine.rs §7.1: IM 0 executes the byte read by the acknowledge,
        // which carries two automatic waits. RST 08 takes 13 T and pushes
        // the boundary PC. NOP takes 6 T and leaves PC and SP alone.
        for (byte, clocks, pc, sp, wz) in [
            (0xcf, 17, 0x0008, 0x3ffe, 0x0008),
            (0x00, 10, 0x1235, 0x4000, 0x0000),
        ] {
            let registers = CpuRegisters {
                im: 0,
                iff1: true,
                iff2: true,
                sp: 0x4000,
                pc: 0x1234,
                ..CpuRegisters::power_on()
            };
            let (mut core, mut bus) = fixture(
                registers,
                &[(0x1234, 0x00)],
                &[0x3fff, 0x3ffe],
                Vec::new(),
                Vec::new(),
            );
            bus.set_acknowledge(byte);
            let inputs = Z80Inputs {
                int: asserted(0, 1),
                ..Z80Inputs::default()
            };
            bus.break_at_insn = Some(clocks);
            assert_eq!(step(&mut core, &mut bus, &inputs, clocks + 1), Stop::Bound);
            let regs = core.state().regs;
            assert_eq!(core.now(), clocks, "acknowledged byte {byte:#04x}");
            assert_eq!((regs.pc, regs.sp, regs.wz, regs.r), (pc, sp, wz, 2));
            assert!(!regs.iff1 && !regs.iff2);
            assert_eq!(bus.log.effects[1].req.kind, CycleKind::Iack);
            if sp == 0x3ffe {
                assert_eq!(bus.peek(0x3fff), Some(0x12));
                assert_eq!(bus.peek(0x3ffe), Some(0x35));
            } else {
                assert_eq!(bus.log.effects.len(), 2);
            }
        }
    }

    #[test]
    fn busack_defers_a_pending_nmi_until_release() {
        // crates/top-z80/src/engine.rs §7.2 and §7.5: BUSREQ outranks NMI at a boundary. While
        // BUSACK is asserted nothing executes and the NMI edge stays
        // pending; it is accepted once the bus is released.
        let registers = CpuRegisters {
            sp: 0x4000,
            ..CpuRegisters::power_on()
        };
        let (mut core, mut bus) = fixture(
            registers,
            &[(0, 0x00), (0x66, 0x00)],
            &[0x3fff, 0x3ffe],
            Vec::new(),
            Vec::new(),
        );
        let held = Z80Inputs {
            busreq: asserted(0, 1),
            nmi: asserted(0, 1),
            ..Z80Inputs::default()
        };
        assert_eq!(step(&mut core, &mut bus, &held, 20), Stop::Dormant);
        assert!(core.busack());
        assert_eq!((core.now(), core.state().regs.pc), (4, 1));
        assert_eq!(bus.log.effects.len(), 1);
        assert_eq!(step(&mut core, &mut bus, &held, 20), Stop::Dormant);
        core.skip_to(6);
        assert_eq!((core.now(), core.state().regs.r), (6, 1));

        let released = Z80Inputs {
            busreq: Received {
                level: 0,
                since: 6,
                edge_id: 1,
            },
            ..held
        };
        bus.log.probes.clear();
        // Accepted at the release edge: 11 T of NMI response from 6, so the
        // handler's first instruction starts at 17.
        assert_eq!(step(&mut core, &mut bus, &released, 18), Stop::Bound);
        assert!(!core.busack());
        assert!(bus.log.probes.iter().any(|probe| matches!(
            probe,
            ProbeEvent::Insn {
                pc: 0x66,
                at: 17,
                ..
            }
        )));
        assert_eq!(core.state().regs.pc, 0x66);
        assert_eq!(bus.peek(0x3fff), Some(0x00));
        assert_eq!(bus.peek(0x3ffe), Some(0x01));
    }
}
