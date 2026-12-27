// SPDX-License-Identifier: MPL-2.0
//! Exercise the public probe with the same synthetic boards as session play.

use top_core::tvboy::{E_TICKS, IRQ_TICKS, cpu};
use top_host_api::{
    AddressSpace, DebugError, Rule, RuleSelector, SourceId, StepUnit, TVBOY_BUS, TVBOY_CPU,
    TVBOY_PROGRAM, TVBOY_RAM, TVBOY_VRAM, TvBoyExecution, TvBoyView,
};

use super::*;

fn inspect(session: &mut TvBoySession) -> TvBoyView {
    let before = session.state_hash().unwrap();
    let board = session.system().machine().board().clone();
    let probe = session.probe().unwrap();
    let view = probe.tvboy_ext().unwrap().tvboy_view();
    assert_eq!(probe.tvboy_ext_mut().unwrap().tvboy_view(), view);
    assert_eq!(probe.beam(), Some(view.video.beam));
    assert_eq!(probe.pause(), Ok(view.at));
    let mut io = [0; 32];
    probe.peek(TVBOY_BUS, 0, &mut io).unwrap();
    assert_eq!(&io[2..4], &view.ports.data);
    assert_eq!(io[8], view.timer.tcsr);
    assert_eq!(io[0x11], view.sci.trcsr);
    assert_eq!(io[0x12], view.sci.receive);
    let registers = probe.registers(TVBOY_CPU).unwrap();
    assert_eq!(registers[0].value, u64::from(view.cpu.pc));
    assert_eq!(registers[3].value, u64::from(view.cpu.d));
    assert_eq!(
        registers[3].value,
        registers[4].value << 8 | registers[5].value
    );
    assert!(!probe.listing(TVBOY_CPU, 8, 24).unwrap().is_empty());
    assert_eq!(session.cut(), view.at);
    assert!(session.system().machine().board() == &board);
    assert_eq!(session.state_hash().unwrap(), before);
    view
}

fn advance(session: &mut TvBoySession, tick: u64) {
    let cut = Time::pcfx(tick);
    assert_eq!(
        session
            .system
            .run_until(&mut Play, cut, &mut session.recovery),
        top_core::RunOutcome::Reached(cut)
    );
}

#[test]
fn tvboy_probe_maps_each_fitted_part_and_refuses_mutations_atomically() {
    for (part, name, start) in [(Mc6801U4, "MC6801U4", 0x40), (Hd6801V0P, "HD6801V0P", 0x80)] {
        let mut live = session(part);
        let view = inspect(&mut live);
        assert_eq!(view.cpu.part, name);
        assert_eq!(view.cpu.mode, 6);
        assert_eq!(view.cpu.execution, TvBoyExecution::Vector(0xfffe));
        assert_eq!(view.mapping.program, 0xf000..=0xffff);
        assert_eq!(view.mapping.ram, Some(start..=0xff));
        assert_eq!(view.timer.u4.is_some(), part == Mc6801U4);
        assert_eq!(view.timer.counter, 0);
        assert_eq!(view.timer.compare, 0xffff);
        assert_eq!(view.sci.trcsr, 0x20);
        assert_eq!(view.ports.ddr, [0; 3]);
        let hash = live.state_hash().unwrap();
        let probe = live.probe().unwrap();
        assert_eq!(probe.sources(), &[(TVBOY_CPU, name)]);
        assert_eq!(probe.cpus()[0].ram_start, u32::from(start));
        assert_eq!(probe.register_flags(TVBOY_CPU, "CC").len(), 6);
        assert_eq!(probe.memory_len(TVBOY_RAM), Some(256 - u64::from(start)));
        assert_eq!(probe.memory_len(TVBOY_VRAM), Some(2048));
        assert_eq!(probe.memory_len(TVBOY_PROGRAM), Some(4096));
        assert_eq!(probe.memory_len(TVBOY_BUS), Some(65536));
        assert!(probe.editable_spaces().is_empty());
        assert!(!probe.steps_fields());
        assert!(!probe.armed());
        assert!(probe.field().is_none());
        let mut bytes = [0; 2];
        probe.peek(TVBOY_BUS, 0xfffe, &mut bytes).unwrap();
        assert_eq!(bytes, [0xf0, 0]);
        probe.peek(TVBOY_PROGRAM, 0, &mut bytes).unwrap();
        assert_eq!(bytes, PROGRAM[..2]);
        for &(space, _) in probe.address_spaces() {
            let last = probe.memory_len(space).unwrap() - 1;
            for at in [last, u64::MAX] {
                bytes = [0xa5; 2];
                assert_eq!(
                    probe.peek(space, at, &mut bytes),
                    Err(DebugError::InvalidTarget)
                );
                assert_eq!(bytes, [0xa5; 2]);
            }
        }
        assert_eq!(
            probe.peek(AddressSpace(99), 0, &mut bytes),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(
            probe.registers(SourceId(99)),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(
            probe.write(TVBOY_BUS, 0x2000, 1, 0xff, view.at),
            Err(DebugError::Unsupported)
        );
        assert_eq!(probe.step(StepUnit::Field), Err(DebugError::Unsupported));
        let rule = Rule {
            source: TVBOY_CPU,
            selector: RuleSelector::Instruction { pc: 0xf000 },
        };
        assert_eq!(probe.set_rule(rule), Err(DebugError::Unsupported));
        assert_eq!(live.state_hash().unwrap(), hash);
    }
}

#[test]
fn tvboy_probe_keeps_hidden_ram_and_write_only_serial_latches_visible() {
    // Load A and store direct. No guest status read precedes the TDR write.
    let mut code = Vec::new();
    for (address, value) in [(0x80, 0x55), (0x14, 0), (0x10, 0x84), (0x13, 0x5a)] {
        code.extend([0x86, value, 0x97, address]);
    }
    for part in PARTS {
        let mut live = boot(part, &code, 0, &CharacterRows::blank());
        inspect(&mut live);
        advance(&mut live, 22 * E_TICKS);
        let view = inspect(&mut live);
        assert_eq!(view.mapping.ram, None);
        assert_eq!(view.sci.rmcr, if part == Mc6801U4 { 0x84 } else { 4 });
        assert_eq!(view.sci.transmit, 0x5a);
        assert_eq!(view.sci.trcsr, 0x20);
        let probe = live.probe().unwrap();
        let mut byte = [0];
        for at in [0x80, 0x10, 0x13] {
            probe.peek(TVBOY_BUS, at, &mut byte).unwrap();
            assert_eq!(byte, [0xff]);
        }
        let offset = 0x80 - u64::from(part.ram_start());
        probe.peek(TVBOY_RAM, offset, &mut byte).unwrap();
        assert_eq!(byte, [0x55]);
    }
}

#[test]
fn tvboy_probe_decodes_all_assigned_opcodes_on_both_processors() {
    for part in PARTS {
        let mut live = session(part);
        let probe = live.probe().unwrap();
        let mut program = [0; 4096];
        program[4094] = 0xf0;
        for op in 0..=u8::MAX {
            program[0] = op;
            let mut chip = cpu::M6801::new(part);
            // Two vector reads, then the opcode fetch.
            for _ in 0..12 {
                chip.clock(&program, cpu::Inputs::default());
            }
            let decoded = probe.disassemble(TVBOY_CPU, 0xf000, &program[..3]);
            match chip.execution() {
                cpu::Execution::Unassigned(_) => assert!(decoded.is_none(), "{op:02X}"),
                cpu::Execution::AddressTest => assert_eq!(decoded.as_deref(), Some("TEST")),
                cpu::Execution::Instruction(_) => assert!(decoded.is_some(), "{op:02X}"),
                state => panic!("unexpected fetch result {state:?}"),
            }
        }
    }
}

#[test]
fn tvboy_probe_lists_real_widths_wrapped_targets_and_data_rows() {
    let mut live = session(Mc6801U4);
    advance(&mut live, 2 * E_TICKS);
    let probe = live.probe().unwrap();
    let location = probe.location(TVBOY_CPU).unwrap();
    assert_eq!(location.pc, 0xf000);
    assert_eq!(location.bytes, PROGRAM[..2]);
    assert!(location.complete);
    let rows = probe.listing(TVBOY_CPU, location.pc, 4).unwrap();
    assert_eq!(rows[0].text, "LDAA #$FF");
    assert_eq!(rows[1].text, "STAA $05");
    assert_eq!(rows[3].pc, 0xf006);
    assert_eq!(rows[3].text, "STAA $2000");
    assert_eq!(rows[3].bytes, PROGRAM[6..9]);
    let end = probe.listing(TVBOY_CPU, 0xffff, 2).unwrap();
    assert_eq!(end.len(), 1);
    assert_eq!(end[0].text, ".byte $00");
    for (pc, bytes, expected) in [
        (0xffff, &[0x20, 1][..], "BRA $0002"),
        (0, &[0x8d, 0xfc], "BSR $FFFE"),
        (0, &[0xce, 0x12, 0x34], "LDX #$1234"),
        (0, &[0xa6, 0xfe], "LDAA $FE,X"),
        (0, &[0x4f], "CLRA"),
        (0, &[0x7e, 0xab, 0xcd], "JMP $ABCD"),
    ] {
        assert_eq!(
            probe.disassemble(TVBOY_CPU, pc, bytes).as_deref(),
            Some(expected)
        );
        assert!(
            probe
                .disassemble(TVBOY_CPU, pc, &bytes[..bytes.len() - 1])
                .is_none()
        );
    }
    assert!(probe.disassemble(SourceId(9), 0, PROGRAM).is_none());
    assert_eq!(
        probe.listing(TVBOY_CPU, 0x1_0000, 1),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn tvboy_probe_distinguishes_fetch_shift_and_irq_edges_at_exclusive_cuts() {
    for part in PARTS {
        let mut live = session(part);
        let start = 25 * LINE_TICKS + 94 * DOT_TICKS;
        advance(&mut live, start);
        let before = inspect(&mut live).video;
        assert_eq!(before.mode, "CG2");
        assert_eq!(before.resolution, (128, 64));
        assert_eq!((before.beam.line, before.dot), (25, 94));
        assert_eq!(before.next_dot_tick, start);
        assert_eq!(before.fetch_offset, Some(0));
        assert_eq!(before.fetch.data, 0xc0);
        assert_eq!(before.fetch.pins, before.pins | 0x80);
        assert!(!before.active);
        advance(&mut live, start + 1);
        let after = inspect(&mut live).video;
        assert!(after.active);
        assert_eq!(after.dot, 95);
        assert_eq!(after.shifter, before.fetch);
        assert_eq!(after.fetch_offset, Some(1));
        assert_eq!(after.fetch.data, 0);
        assert_eq!(after.next_dot_tick, start + DOT_TICKS);
        let fs = 217 * LINE_TICKS;
        advance(&mut live, fs);
        assert_eq!(inspect(&mut live).irq1_release, None);
        advance(&mut live, fs + IRQ_TICKS);
        let pulse = inspect(&mut live);
        assert_eq!(pulse.irq1_release, Some(fs + IRQ_TICKS));
        assert!(pulse.video.sync_low[1]);
        assert_eq!(pulse.video.fetch_offset, None);
        advance(&mut live, fs + IRQ_TICKS + 1);
        assert_eq!(inspect(&mut live).irq1_release, None);
    }
}

#[test]
fn tvboy_inspected_and_unobserved_runs_match_through_timer_wrap_and_resume() {
    for part in PARTS {
        let mut live = session(part);
        let mut control = session(part);
        for machine in [&mut live, &mut control] {
            machine.push_event(event(PAD, 0x110)).unwrap();
            machine.push_event(event(PANEL_PATH, 4)).unwrap();
        }
        for field in 1..=6 {
            let plain = run(&mut control, RETAIN);
            let watched = run(&mut live, RETAIN);
            let view = inspect(&mut live);
            assert_eq!(view.at.edge, field * FIELD_TICKS);
            assert_eq!(view.ports.ddr, [0x63, 0, 0xff]);
            assert_eq!(view.input.contacts, 0x15);
            assert_ne!(view.input.stick_selected, view.input.action_selected);
            assert_eq!(
                view.input.returns,
                if view.input.stick_selected {
                    0x1c
                } else {
                    0x14
                }
            );
            assert!(view.sound.gate && view.sound.wave);
            assert_eq!(view.sound.level_q24, 1 << 24);
            assert_eq!(view.video.rgb[5], pixel(&live, 58, 25));
            if field >= 5 {
                // Both TOF and OCF1 are pending. Guest code never reads TCSR.
                assert_eq!(view.timer.tcsr & 0x60, 0x60);
            }
            let probe = live.probe().unwrap();
            let native = probe.field().unwrap();
            assert_eq!(native.info.end, view.at);
            assert_eq!(native.lines.len(), 262);
            assert_eq!(native.codes, control.capture.codes.as_slice());
            let mut ram = [0; 2];
            probe
                .peek(TVBOY_RAM, 0x80 - u64::from(part.ram_start()), &mut ram)
                .unwrap();
            assert_eq!(ram, [0xdc, 0xd4]);
            let mut vram = [0; 2048];
            probe.peek(TVBOY_VRAM, 0, &mut vram).unwrap();
            assert_eq!((vram[0], vram[2047]), (0xc0, 2));
            assert_eq!(plain.first, watched.first);
            assert_eq!(plain.frames, watched.frames);
            assert_eq!(live.capture.pcm.frames, plain.frames);
            assert_eq!(live.digests().unwrap(), control.digests().unwrap());
            assert_eq!(
                live.retained_picture().unwrap().pixels,
                control.retained_picture().unwrap().pixels
            );
            assert_eq!(live.state_hash().unwrap(), control.state_hash().unwrap());
            assert!(live.system().machine().board() == control.system().machine().board());
        }
        let file = live.save_bytes(StateContext::File).unwrap();
        live.load_bytes(StateContext::File, &file).unwrap();
        assert!(live.probe().unwrap().field().is_none());
        inspect(&mut live);
        assert_eq!(
            run(&mut live, RETAIN).frames,
            run(&mut control, RETAIN).frames
        );
        assert_eq!(live.digests(), control.digests());
        assert_eq!(live.state_hash().unwrap(), control.state_hash().unwrap());
    }
}
