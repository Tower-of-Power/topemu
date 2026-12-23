// SPDX-License-Identifier: MPL-2.0

use super::*;
use top_core::a5200::{
    LINE_TICKS,
    debug_bus::{Chip, Detail, Interrupt, Owner},
};
use top_host_api::{
    A5200_IRQ_POKEY, A5200_NMI_DLI, A5200_NMI_VBI, AccessFilter, AccessKind, AccessPhase,
    AccessSpace, BeamTarget, Rule, RuleHitCategory, RuleOptions, RuleSelector, RuleTrigger,
    StepUnit, StopDetail,
};

use crate::a5200::debug::{BUS, SALLY};

pub(super) fn stop(session: &mut A5200Session) -> StopReason {
    let mut pcm = Output::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut Output::default(),
    };
    let RunOutcome::Stopped(reason) = session.run_frame(CONTROL, &mut out) else {
        panic!("wanted a debugger stop");
    };
    reason
}

fn step(session: &mut A5200Session, unit: StepUnit) -> StopReason {
    let id = Probe::step(session, unit).unwrap();
    let reason = stop(session);
    assert_eq!(reason.stops[0].rule_id, id);
    assert_eq!(reason.stops[0].detail, StopDetail::Step(unit));
    reason
}

#[test]
fn conditional_rules_stop_on_the_real_access_with_an_exclusive_cut() {
    let mut session = fixture();
    let mut play = fixture();
    session.inspect(true, None).unwrap();
    let pc = session
        .set_rule(Rule {
            source: SALLY,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0xb003),
                options: RuleOptions {
                    condition: Some(
                        "cpu.A == $28 && frame == 0 && scanline == 0 && cycle > 0".into(),
                    ),
                    once: true,
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();
    let write = session.set_rule(Rule {
        source: SALLY,
        selector: RuleSelector::ConditionalAccess {
            access: AccessFilter {
                space: AccessSpace::Architectural(BUS),
                addresses: 0xc01a..=0xc01a,
                kind: AccessKind::Write,
                lanes: 1,
                phase: AccessPhase::Post,
                value: Some(0x28),
                status: None,
            },
            options: RuleOptions {
                condition: Some("address == gtia.COLBK && value == $28 && antic.NMIEN == $D40E && pokey.IRQST == $E80E".into()),
                ..RuleOptions::default()
            },
        },
    }).unwrap();
    let hit = stop(&mut session);
    assert_eq!(hit.stops[0].rule_id, pc);
    assert_eq!(hit.stops[0].detail, StopDetail::Instruction { pc: 0xb003 });
    assert_eq!(hit.cut.edge, hit.stops[0].at.edge + 1);
    assert!(session.rule_status(pc).unwrap().disabled);

    let hit = stop(&mut session);
    assert_eq!(hit.stops[0].rule_id, write);
    assert_eq!(hit.cut.edge, hit.stops[0].at.edge + 1);
    assert!(
        session
            .a5200_events()
            .iter()
            .any(|e| e.at == hit.stops[0].at
                && matches!(
                    e.detail,
                    Detail::Write {
                        address: 0xc01a,
                        value: 0x28,
                        register: Some((Chip::Gtia, 0x1a))
                    }
                ))
    );

    let read = session
        .set_rule(Rule {
            source: SALLY,
            selector: RuleSelector::ConditionalAccess {
                access: AccessFilter {
                    space: AccessSpace::Architectural(BUS),
                    addresses: 0x80..=0x80,
                    kind: AccessKind::Read,
                    lanes: 1,
                    phase: AccessPhase::Pre,
                    value: None,
                    status: None,
                },
                options: RuleOptions {
                    once: true,
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();
    let hit = stop(&mut session);
    assert_eq!(hit.stops[0].rule_id, read);
    assert!(hit.stops[0].pending);
    assert_eq!(hit.cut, hit.stops[0].at);
    play.advance_to(hit.cut).unwrap();
    assert_eq!(session.state_hash().unwrap(), play.state_hash().unwrap());

    play.inspect(true, None).unwrap();
    let (a, digests_a, pcm_a, _) = field(&mut session);
    let (b, digests_b, pcm_b, _) = field(&mut play);
    assert_eq!((a, digests_a, pcm_a.0), (b, digests_b, pcm_b.0));
}

#[test]
fn raster_steps_stop_at_the_exclusive_coordinate_and_publish_a_field_once() {
    let mut session = fixture();
    let line = step(&mut session, StepUnit::Line);
    assert_eq!(line.cut.edge, LINE_TICKS);
    assert_eq!(session.beam().unwrap().line, 1);
    assert_eq!(session.beam().unwrap().clock, 0);

    let beam = step(
        &mut session,
        StepUnit::Beam(BeamTarget::Position { line: 2, clock: 1 }),
    );
    assert_eq!(beam.cut.edge, 2 * LINE_TICKS + COLOUR_TICKS);
    assert_eq!(session.beam().unwrap().clock, 1);

    let frame = step(&mut session, StepUnit::Field);
    assert_eq!(frame.cut.edge, FIRST_FIELD_CUT);
    assert!(frame.field_finalized);
    assert_eq!(
        session.native_field().unwrap().info.end.edge,
        FIRST_FIELD_CUT
    );
    let (_, _, _, next) = field(&mut session);
    assert_eq!(next.start.edge, FIRST_FIELD_CUT);
}

pub(super) fn program(bytes: &[u8], nmi: u16) -> A5200Session {
    let mut image = [0xea; 4096];
    image[..bytes.len()].copy_from_slice(bytes);
    let mut bios = [0; 2048];
    let [low, high] = nmi.to_le_bytes();
    bios[0x7fa..].copy_from_slice(&[low, high, 0, 0xb0, low, high]);
    A5200Session::boot(
        &resolve(&image, None).unwrap(),
        Config::default(),
        FirmwareRole::Testboot,
        Some(&bios),
        A5200Seed::Default,
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn navigation_steps_across_a_jsr_and_real_rts() {
    // JSR $B006 / JMP $B003 / LDA #$11 / RTS
    let mut session = program(&[0x20, 6, 0xb0, 0x4c, 3, 0xb0, 0xa9, 0x11, 0x60], 0xb000);
    step(&mut session, StepUnit::Instruction { master: SALLY });
    assert_eq!(session.location(SALLY).unwrap().pc, 0xb006);
    step(&mut session, StepUnit::Out { master: SALLY });
    assert_eq!(session.location(SALLY).unwrap().pc, 0xb003);

    let mut over = program(&[0x20, 6, 0xb0, 0x4c, 3, 0xb0, 0xa9, 0x11, 0x60], 0xb000);
    over.set_rule(Rule {
        source: SALLY,
        selector: RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(0xb000),
            options: RuleOptions {
                once: true,
                ..RuleOptions::default()
            },
        },
    })
    .unwrap();
    stop(&mut over);
    step(&mut over, StepUnit::Over { master: SALLY });
    assert_eq!(over.location(SALLY).unwrap().pc, 0xb003);
    assert_eq!(over.machine().a5200_registers().a, 0x11);
}

#[test]
fn vbi_break_identifies_the_completed_entry_and_retains_the_pin_event() {
    // Set X to zero, enable VBI NMI and loop. The handler starts with INX.
    let mut session = program(
        &[0xa2, 0, 0xa9, 0x40, 0x8d, 0x0e, 0xd4, 0x4c, 7, 0xb0, 0xe8],
        0xb00a,
    );
    session.inspect(true, None).unwrap();
    let id = session
        .set_rule(Rule {
            source: SALLY,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Event {
                    kind: A5200_NMI_VBI,
                    claim: None,
                },
                options: RuleOptions::default(),
            },
        })
        .unwrap();
    field(&mut session); // The first field ends before the VBI pulse.
    let hit = stop(&mut session);
    assert_eq!(hit.stops[0].rule_id, id);
    assert!(matches!(
        hit.stops[0].detail,
        StopDetail::Event {
            kind: A5200_NMI_VBI,
            ..
        }
    ));
    assert_eq!(session.location(SALLY).unwrap().pc, 0xb00a);
    assert_eq!(session.machine().a5200_registers().x, 0);
    assert!(session.a5200_events().iter().any(|event| matches!(
        event.detail,
        Detail::NmiEdge {
            source: Interrupt::Vbi,
            ..
        }
    )));
    assert!(session.a5200_events().iter().any(|event| matches!(
        event.detail,
        Detail::InterruptEntry {
            source: Interrupt::Vbi,
            pc: 0xb00a
        }
    )));
    step(&mut session, StepUnit::Instruction { master: SALLY });
    assert_eq!(session.machine().a5200_registers().x, 1);
}

#[test]
fn bank_hotspots_publish_the_bus_value_and_change_the_listing_mapping() {
    let scheme = Scheme::SuperCart64;
    let mut image = vec![0; 16 + scheme.payload_len()];
    image[..4].copy_from_slice(b"CART");
    image[4..8].copy_from_slice(&scheme.cart_type().to_be_bytes());
    image[16] = 0xea;
    image[16 + 0x8000] = 0x1a; // Undocumented one-byte NOP.
    image[8..12].copy_from_slice(&0x104u32.to_be_bytes());
    let mut bios = [0xea; 2048];
    bios[..6].copy_from_slice(&[0xad, 0xfd, 0xbf, 0x4c, 3, 0xf8]);
    bios[0x7fc..0x7fe].copy_from_slice(&[0, 0xf8]);
    let mut session = A5200Session::boot(
        &resolve(&image, None).unwrap(),
        Config::default(),
        FirmwareRole::Testboot,
        Some(&bios),
        A5200Seed::Default,
        NonZeroU64::MIN,
    )
    .unwrap();
    session.inspect(true, None).unwrap();
    let before = session.listing(SALLY, 0x4000, 1).unwrap();
    assert_eq!(before[0].bytes, [0xea]);
    assert!(before[0].label.as_ref().unwrap().0.starts_with("Bank 0"));
    field(&mut session);
    let after = session.listing(SALLY, 0x4000, 1).unwrap();
    assert_eq!(after[0].bytes, [0x1a]);
    assert!(after[0].text.starts_with('*'));
    assert!(after[0].label.as_ref().unwrap().0.starts_with("Bank 1"));
    assert!(session.a5200_events().iter().any(|event| matches!(
        event.detail,
        Detail::Bank {
            address: 0xbffd,
            before: [0, 0],
            after: [1, 0]
        }
    )));
    assert!(session.a5200_events().iter().any(|event| matches!(
        event.detail,
        Detail::Read {
            address: 0xbffd,
            owner: Owner::Cpu,
            ..
        }
    )));
}

#[test]
fn dli_and_dma_are_classified_from_the_board_strobes() {
    let mut image = [0xea; 0x106];
    image[..24].copy_from_slice(&[
        0xa9, 0, 0x8d, 0x02, 0xd4, // DLISTL
        0xa9, 0xb1, 0x8d, 0x03, 0xd4, // DLISTH
        0xa9, 0x2e, 0x8d, 0x00, 0xd4, // Display and P/M DMA
        0xa9, 0x80, 0x8d, 0x0e, 0xd4, // DLI enable
        0x4c, 0x14, 0xb0, 0xea,
    ]);
    image[0x100..].copy_from_slice(&[0xc2, 0, 0x20, 0x41, 0, 0xb1]);
    let mut session = program(&image, 0xb017);
    session.inspect(true, None).unwrap();
    let id = session
        .set_rule(Rule {
            source: SALLY,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Event {
                    kind: A5200_NMI_DLI,
                    claim: None,
                },
                options: RuleOptions::default(),
            },
        })
        .unwrap();
    let hit = stop(&mut session);
    assert_eq!(hit.stops[0].rule_id, id);
    for kind in [
        Owner::Cpu,
        Owner::DisplayList,
        Owner::Lms,
        Owner::CharacterName,
        Owner::CharacterData,
        Owner::PlayerMissile,
        Owner::Refresh,
    ] {
        assert!(
            session
                .a5200_events()
                .iter()
                .any(|e| e.detail == Detail::Slot { owner: kind }),
            "{kind:?}"
        );
    }
    assert!(session.a5200_events().iter().any(|e| matches!(
        e.detail,
        Detail::Read {
            owner: Owner::DisplayList,
            address: 0xb100,
            value: 0xc2
        }
    )));
}

#[test]
fn pokey_irq_break_reports_handler_entry_before_its_first_instruction() {
    let mut session = program(
        &[
            0x78, // SEI
            0xa9, 3, 0x8d, 0x0f, 0xe8, // Release POKEY INIT
            0xa9, 0x40, 0x8d, 0x08, 0xe8, // Fast timer 1 with AUDF1 already zero
            0xa9, 1, 0x8d, 0x0e, 0xe8, // Enable timer 1 IRQ
            0x8d, 0x09, 0xe8, // STIMER
            0x58, // CLI
            0x4c, 0x14, 0xb0, 0xea,
        ],
        0xb017,
    );
    session.inspect(true, None).unwrap();
    let id = session
        .set_rule(Rule {
            source: SALLY,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Event {
                    kind: A5200_IRQ_POKEY,
                    claim: None,
                },
                options: RuleOptions::default(),
            },
        })
        .unwrap();
    let hit = stop(&mut session);
    assert_eq!(hit.stops[0].rule_id, id);
    assert!(matches!(
        hit.stops[0].detail,
        StopDetail::Event {
            kind: A5200_IRQ_POKEY,
            ..
        }
    ));
    assert_eq!(session.location(SALLY).unwrap().pc, 0xb017);
    assert!(session.a5200_events().iter().any(|event| matches!(
        event.detail,
        Detail::InterruptEntry {
            source: Interrupt::Pokey,
            pc: 0xb017
        }
    )));
}

#[test]
fn a_condition_that_cannot_be_evaluated_disables_the_rule() {
    let mut session = fixture();
    let start = session
        .save_bytes(StateContext::SameBinary)
        .unwrap()
        .to_vec();
    let id = session
        .set_rule(Rule {
            source: SALLY,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0xb006),
                options: RuleOptions {
                    condition: Some("cpu.A / 0 == 0".into()),
                    ..RuleOptions::default()
                },
            },
        })
        .unwrap();
    // The loop meets the address again, but the rule fails only once.
    for _ in 0..2 {
        field(&mut session);
        let status = session.rule_status(id).unwrap();
        assert!(status.disabled);
        assert_eq!((status.unavailable, status.matches), (1, 0));
        assert!(matches!(
            status.last.unwrap().category,
            RuleHitCategory::Unavailable {
                reason: "division by zero",
                ..
            }
        ));
        assert_eq!(session.rule_hits().len(), 1);
        assert!(!session.armed());
    }
    session
        .load_bytes(StateContext::SameBinary, &start)
        .unwrap();
    assert!(session.armed());
    assert!(session.rule_hits().is_empty());
    field(&mut session);
    assert_eq!(session.rule_status(id).unwrap().unavailable, 1);
}

#[test]
fn pending_stop_waivers_apply_only_to_the_rules_already_reported() {
    let mut session = fixture();
    let rule = Rule {
        source: SALLY,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(BUS),
            addresses: 0xc01a..=0xc01a,
            kind: AccessKind::Write,
            lanes: 1,
            phase: AccessPhase::Pre,
            value: None,
            status: None,
            action: top_host_api::RuleAction::Stop,
        },
    };
    let first_id = session.set_rule(rule.clone()).unwrap();
    let first = stop(&mut session);
    assert!(first.stops[0].pending);
    assert_eq!(first.stops[0].rule_id, first_id);
    let at_first = session.state_hash().unwrap();
    let second_id = session.set_rule(rule).unwrap();
    let second = stop(&mut session);
    assert_eq!(second.cut, first.cut);
    assert_eq!(second.stops.len(), 1);
    assert_eq!(second.stops[0].rule_id, second_id);
    assert_eq!(session.state_hash().unwrap(), at_first);
    field(&mut session);
    assert_eq!(session.rule_status(first_id).unwrap().actions, 1);
    assert_eq!(session.rule_status(second_id).unwrap().actions, 1);
}

#[test]
fn wsync_step_leaves_the_write_applied_and_records_the_held_slots() {
    // LDA #0 / STA WSYNC / JMP $B005
    let mut session = program(&[0xa9, 0, 0x8d, 0x0a, 0xd4, 0x4c, 5, 0xb0], 0xb000);
    session.inspect(true, None).unwrap();
    let hit = step(&mut session, StepUnit::Beam(BeamTarget::Wsync));
    assert_eq!(hit.cut.edge, hit.stops[0].at.edge + 1);
    assert!(session.beam().unwrap().held);
    step(&mut session, StepUnit::Line);
    assert!(!session.beam().unwrap().held);
    assert!(session.a5200_events().iter().any(|e| {
        e.detail
            == Detail::Slot {
                owner: Owner::Wsync,
            }
            && e.position.scanline == 0
    }));
}

#[test]
fn beam_step_follows_the_real_beam_after_a_queued_reset() {
    let mut session = fixture();
    session.advance_to(Time::md(COLOUR_TICKS + 1)).unwrap();
    session.reset(ResetKind::Soft).unwrap();
    let target = BeamTarget::Position { line: 0, clock: 0 };
    let hit = step(&mut session, StepUnit::Beam(target));
    assert_eq!(hit.cut.edge, 2 * COLOUR_TICKS + 1);
    assert_eq!(session.beam().unwrap().line, 0);
    assert_eq!(session.beam().unwrap().clock, 0);
}

/// Labels and listing rows for the loop of [`fixture`]: `lda`, `sta`, then
/// `inc` and `jmp` at `$B006`.
fn load_loop_symbols(session: &mut A5200Session) {
    let lab = "mads 2.1.0\nLabel table:\n00\tB001\tSTART\n00\tB006\tSPIN\n";
    let lst = "mads 2.1.0\n\
Source: game.asm\n\
     1 B001 A9 28\t\tlda #$28\n\
     2 B003 8D 1A C0\t\tsta colbk\n\
     3 B006 E6 80\t\tinc $80\n\
     4 B008 4C 06 B0\t\tjmp spin\n";
    let messages =
        session.load_symbol_files(&[("game.lab", lab.as_bytes()), ("game.lst", lst.as_bytes())]);
    assert!(messages.is_empty(), "{messages:?}");
    session.set_source_text(
        "game.asm",
        Ok("lda #$28\nsta colbk\ninc $80\njmp spin\n".into()),
    );
}

#[test]
fn labels_name_the_listing_and_bind_breakpoints() {
    let mut session = fixture();
    load_loop_symbols(&mut session);
    let rows = session.listing(SALLY, 0xb006, 2).unwrap();
    assert_eq!(rows[0].label, Some(("SPIN".into(), 0)));
    assert_eq!(rows[1].target, Some(("SPIN".into(), 0)));
    assert!(session.supports_labels(SALLY));

    let id = session.break_at_label("SPIN").unwrap();
    let hit = stop(&mut session);
    assert_eq!(hit.stops[0].rule_id, id);
    assert_eq!(hit.stops[0].detail, StopDetail::Instruction { pc: 0xb006 });
    assert!(session.break_at_label("NOWHERE").is_err());
}

#[test]
fn a_source_line_breakpoint_and_a_source_step_follow_the_listing() {
    let mut session = fixture();
    load_loop_symbols(&mut session);
    let id = session
        .set_rule(Rule {
            source: SALLY,
            selector: RuleSelector::SourceLine {
                file: "game.asm".into(),
                line: 2,
                bound_line: None,
            },
        })
        .unwrap();
    let hit = stop(&mut session);
    assert_eq!(hit.stops[0].rule_id, id);
    assert_eq!(hit.stops[0].detail, StopDetail::Instruction { pc: 0xb003 });
    session.clear_rule(id).unwrap();

    step(&mut session, StepUnit::Source { master: SALLY });
    assert_eq!(session.location(SALLY).unwrap().pc, 0xb006);
    let view = session.source_view(SALLY, Some(0xb006), true).unwrap();
    let top_host_api::SourceView::Excerpt {
        current_line,
        lines,
        diagnostic,
        ..
    } = view
    else {
        panic!("wanted an excerpt");
    };
    assert_eq!((current_line, diagnostic), (3, None));
    assert_eq!(lines[2].listing[0].pc, 0xb006);
}

#[test]
fn replacing_the_symbols_drops_the_breakpoints_bound_to_them() {
    let mut session = fixture();
    load_loop_symbols(&mut session);
    session.break_at_label("SPIN").unwrap();
    session.set_symbols(top_probe::a5200::A5200Symbols::default());
    assert!(session.rules().is_empty());
    assert!(session.source_view(SALLY, Some(0xb006), false).is_none());
}
