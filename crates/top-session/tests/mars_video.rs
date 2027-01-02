// SPDX-License-Identifier: MPL-2.0
//! Authored cartridge and firmware exercise the complete layer presentation path.
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, S32xView, VideoOut,
};

#[path = "support/mars_cartridge.rs"]
mod fixture;

struct Discard;
impl top_host_api::AudioSink for Discard {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}
impl top_host_api::EffectSink for Discard {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

#[test]
fn fast_cartridge_rom_binds_states() {
    use top_host_api::{EnhancementClass, StateContext, StateError, StateSource};
    use top_session::X32_FAST_CARTRIDGE_ROM_KEY as KEY;

    let open = |fast| {
        let mut settings = top_session::MdSettings::default();
        settings.add_s32x_hacks();
        settings
            .select(KEY, if fast { "on" } else { "off" })
            .unwrap();
        settings
            .load_s32x(
                &fixture::cartridge(),
                top_session::Format::Raw,
                Box::default(),
                fixture::firmware(),
                core::num::NonZeroU64::MIN,
                None,
            )
            .unwrap()
    };
    let mut normal = open(false);
    let mut enhanced = open(true);
    assert_eq!(
        top_session::fired_video_hack_titles(enhanced.reported_adapter_hacks())
            .map(|(key, _)| key)
            .collect::<Vec<_>>(),
        [KEY]
    );
    assert!(enhanced.integrity().hacks.iter().any(|key| key == KEY));
    assert!(
        enhanced
            .integrity()
            .enhancements
            .contains(&EnhancementClass::MachineAltering)
    );
    assert!(!normal.integrity().hacks.iter().any(|key| key == KEY));
    for fast in [true, false] {
        let (from, to) = if fast {
            (&mut enhanced, &mut normal)
        } else {
            (&mut normal, &mut enhanced)
        };
        let mut image = Saved::default();
        from.save_state(StateContext::File, &mut image).unwrap();
        let before = to.state_hash().unwrap();
        assert_eq!(
            to.load_state(StateContext::File, StateSource::Bytes(&image.0)),
            Err(StateError::Incompatible)
        );
        assert_eq!(to.state_hash().unwrap(), before);
    }

    let advance = |session: &mut top_session::NativeSession<top_core::S32x>| {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Discard,
        };
        assert!(matches!(
            session.run_frame(
                RunControl {
                    video: true,
                    audio: false,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Retained,
                },
                &mut out
            ),
            RunOutcome::FrameDone
        ));
    };
    advance(&mut enhanced);
    let file = enhanced.save_slot("fast cartridge").unwrap();
    assert_eq!(
        normal.load_state(StateContext::File, StateSource::Bytes(&file)),
        Err(StateError::Incompatible)
    );
    let mut restored = open(true);
    restored.load_slot(&file).unwrap();
    advance(&mut enhanced);
    advance(&mut restored);
    assert_eq!(
        enhanced.state_hash().unwrap(),
        restored.state_hash().unwrap()
    );
}

#[test]
fn fast_cartridge_rom_refuses_integrity_and_yields_to_strict() {
    use top_host_api::DebugError;
    use top_session::{IntegrityClaim, X32_FAST_CARTRIDGE_ROM_KEY as KEY};

    let open = |strict| {
        let mut settings = top_session::MdSettings::default();
        settings.add_s32x_hacks();
        settings.select(KEY, "on").unwrap();
        settings
            .select("md_strict_video", if strict { "on" } else { "off" })
            .unwrap();
        settings
            .load_s32x(
                &fixture::cartridge(),
                top_session::Format::Raw,
                Box::default(),
                fixture::firmware(),
                core::num::NonZeroU64::MIN,
                None,
            )
            .unwrap()
    };

    let mut enhanced = open(false);
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert!(matches!(
            enhanced.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(_))
        ));
    }
    assert!(matches!(
        enhanced.set_integrity_mode(true),
        Err(DebugError::IntegrityOption(_))
    ));
    assert!(!enhanced.integrity_mode());
    assert_eq!(enhanced.active_integrity_claim(), None);

    let strict = open(true).integrity();
    assert!(!strict.hacks.iter().any(|key| key == KEY));
    assert!(
        strict
            .options
            .iter()
            .any(|(key, value)| key == KEY && value == "off")
    );
}

#[test]
fn fast_cartridge_rom_refuses_exact() {
    use top_core::{HackId, Inspect, RenderError, Silent, TableKind, Time};
    let mut exact = top_core::System::<top_core::S32x>::load_cartridge(
        top_core::Board::EARLY_NTSC,
        top_session::Image::load(&fixture::cartridge(), top_session::Format::Raw).unwrap(),
        Box::default(),
        top_core::MdOptions {
            video_hacks: Some(
                top_core::MdOptions::DEFAULT_HACKS.with(HackId::X32FastCartridgeRom, true),
            ),
            ..top_core::MdOptions::default()
        },
        fixture::firmware(),
        core::num::NonZeroU64::MIN,
    )
    .unwrap();
    let mut recovery = exact.slot();
    assert!(matches!(
        exact.run_until(&mut Inspect::trace(Silent, TableKind::Exact), Time::md(100), &mut recovery),
        top_core::RunOutcome::DeviceStopped { cut, errors, .. }
            if cut == Time::md(0) && errors.iter().any(|(_, error)|
                matches!(error, RenderError::DisabledHacks(bits) if bits.used(HackId::X32FastCartridgeRom)))
    ));
}

#[test]
fn isolated_mars_pixels_survive_through_bits_and_side_by_side() {
    for (view, priority) in [
        S32xView::Mars,
        S32xView::SideBySide,
        S32xView::SideBySideComposite,
    ]
    .into_iter()
    .flat_map(|view| [false, true].map(|priority| (view, priority)))
    {
        let mut session = top_session::MdSettings::default()
            .load_s32x(
                &if priority {
                    fixture::cartridge()
                } else {
                    fixture::cartridge_with_priority(false)
                },
                top_session::Format::Raw,
                Box::default(),
                fixture::firmware(),
                core::num::NonZeroU64::MIN,
                None,
            )
            .unwrap();
        session.set_video_view(view);
        for _ in 0..2 {
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut Discard,
                effects: &mut Discard,
            };
            assert!(matches!(
                session.run_frame(
                    RunControl {
                        video: true,
                        audio: false,
                        audio_never_needed: false,
                        phase: ExecutionPhase::Retained,
                    },
                    &mut out,
                ),
                RunOutcome::FrameDone
            ));
            let VideoOut::Software(frame) = out.video else {
                panic!("expected a software frame");
            };
            let pane_width = frame.width as usize / view.panes();
            let pane = usize::from(view.panes() >= 2);
            let pixels = frame
                .pixels
                .chunks_exact(frame.pitch as usize)
                .flat_map(|row| {
                    row[pane * pane_width * 4..(pane + 1) * pane_width * 4]
                        .chunks_exact(4)
                        .map(|p| u32::from_ne_bytes(p.try_into().unwrap()))
                });
            let pixels: Vec<_> = pixels.collect();
            assert!(pixels.contains(&0x00ff_0000), "opaque red in {view:?}");
            assert!(pixels.contains(&0x0000_ff00), "through green in {view:?}");
            if view == S32xView::SideBySideComposite {
                let composite: Vec<_> = frame
                    .pixels
                    .chunks_exact(frame.pitch as usize)
                    .flat_map(|row| row[2 * pane_width * 4..].chunks_exact(4))
                    .map(|p| u32::from_ne_bytes(p.try_into().unwrap()))
                    .collect();
                // The unchanged mux selects opposite bit states as PRI changes.
                let (selected, hidden) = if priority {
                    (0x00ff_0000, 0x0000_ff00)
                } else {
                    (0x0000_ff00, 0x00ff_0000)
                };
                assert!(composite.contains(&selected));
                assert!(!composite.contains(&hidden));
            }
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)] // One replay fixture covers all of the gate checks.
fn gate_p_conformance_s32x() {
    use top_host_api::{
        DebugError, EventError, HostEvent, HostEventKind, Probe, Rule, RuleSelector, StateContext,
        StateError, StateSink, StateSource, StateToken,
    };
    use top_session::{IntegrityClaim, S32X_VIDEO_VIEW_KEY, SH_MASTER};

    struct Bytes(Vec<u8>);
    impl StateSink for Bytes {
        fn write(&mut self, data: &[u8]) -> Result<(), StateError> {
            self.0.extend_from_slice(data);
            Ok(())
        }
    }

    // The opt-in peer contract retains the serial scheduler (ADR-0012).
    let load = || {
        top_session::MdSettings::default()
            .load_s32x_profile::<true>(
                &fixture::cartridge(),
                top_session::Format::Raw,
                Box::default(),
                fixture::firmware(),
                core::num::NonZeroU64::MIN,
                None,
            )
            .unwrap()
    };

    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut s = load();
        assert!(s.enable_rewind(16 * 1024 * 1024));
        s.probe()
            .unwrap()
            .set_rule(Rule {
                source: SH_MASTER,
                selector: RuleSelector::Instruction { pc: 0x0600_0000 },
            })
            .unwrap();
        s.enter_integrity_claim(claim).unwrap();
        assert_eq!(s.active_integrity_claim(), Some(claim));
        assert!(s.integrity_mode());
        assert!(s.probe().is_none());
        assert!(s.layers().is_none());
        assert_eq!(Probe::pause(&mut s), Err(DebugError::Refused));
        assert_eq!(Probe::registers(&s, SH_MASTER), Err(DebugError::Refused));
        assert!(matches!(
            top_host_api::MdProbeExt::md_sh2_trace(&s),
            Err(DebugError::Refused)
        ));
        let mut saved = Bytes(Vec::new());
        assert_eq!(
            s.save_state(StateContext::File, &mut saved),
            Ok(StateToken::Unmanaged)
        );
        assert_eq!(
            s.load_state(StateContext::File, StateSource::Bytes(&saved.0)),
            Err(StateError::Refused)
        );
        assert_eq!(s.rewind(1), Err(StateError::Refused));
        assert_eq!(
            s.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: S32X_VIDEO_VIEW_KEY.into(),
                    value: S32xView::Mars.key().into(),
                },
            }),
            Err(EventError::Refused)
        );
        assert_eq!(
            s.set_cheats(top_cheats::Patches::from_patches([
                top_cheats::Patch::RamByte {
                    address: 0xff_0000,
                    value: 1,
                },
            ])),
            top_cheats::Support {
                rom: false,
                ram: false,
            }
        );
        assert_eq!(s.active_integrity_claim(), Some(claim));

        s.leave_integrity_claim();
        assert_eq!(s.active_integrity_claim(), None);
        assert_eq!(
            s.enter_integrity_claim(claim),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
        s.load_state(StateContext::File, StateSource::Bytes(&saved.0))
            .unwrap();
        assert_eq!(s.active_integrity_claim(), None);
    }

    let mut split = load();
    split.set_video_view(S32xView::Mars);
    assert!(matches!(
        split.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityOption(_))
    ));
    split.set_integrity_mode(true).unwrap();
    assert!(split.integrity_mode());
    assert_eq!(split.active_integrity_claim(), None);

    let mut mode = load();
    mode.set_integrity_mode(true).unwrap();
    assert_eq!(
        mode.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );
    mode.set_integrity_mode(false).unwrap();
    assert_eq!(mode.active_integrity_claim(), None);
    assert_eq!(
        mode.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityRequiresColdBoot)
    );
}

/// The fixture with every line-table entry pointing at the last words of the page.
fn cartridge_past_page_end() -> Vec<u8> {
    let mut cart = fixture::cartridge();
    // The loader stores `MOVE.W #$0100,$A15188` one word at a time.
    let register = cart
        .windows(6)
        .position(|w| w == [0x33, 0xfc, 0x51, 0x88, 0, 0xff])
        .unwrap();
    let data = register - 14;
    assert_eq!(cart[data..data + 2], [1, 0]);
    cart[data..data + 2].copy_from_slice(&[0xff, 0xf0]);
    cart
}

/// The fixture in H32, which has no qualified 32X raster phase (U-0051), so no
/// active row has a 32X source.
fn cartridge_h32() -> Vec<u8> {
    let mut cart = fixture::cartridge();
    let mode4 = cart.windows(2).position(|w| w == [0x8c, 0x81]).unwrap();
    cart[mode4 + 1] = 0;
    cart
}

#[derive(Default)]
struct Saved(Vec<u8>);
impl top_host_api::StateSink for Saved {
    fn write(&mut self, bytes: &[u8]) -> Result<(), top_host_api::StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

type Session<const PEER: bool = true> =
    top_session::NativeSession<top_core::S32xProfile<false, true, PEER>>;

fn open<const PEER: bool>(cart: &[u8]) -> Session<PEER> {
    open_with_firmware(cart, fixture::firmware())
}

fn open_with_firmware<const PEER: bool>(
    cart: &[u8],
    firmware: top_session::S32xFirmware,
) -> Session<PEER> {
    top_session::MdSettings::default()
        .load_s32x_profile::<PEER>(
            cart,
            top_session::Format::Raw,
            Box::default(),
            firmware,
            core::num::NonZeroU64::MIN,
            None,
        )
        .unwrap()
}

fn run_field(session: &mut impl CoreSession) -> RunOutcome {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Discard,
        effects: &mut Discard,
    };
    let control = RunControl {
        video: true,
        audio: false,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    session.run_frame(control, &mut out)
}

/// A session whose last field finished without a qualified 32X source.
fn unqualified_field<const PEER: bool>(mut session: Session<PEER>) -> Session<PEER> {
    assert!(!session.slot_ready(), "no picture yet");
    assert!(session.configure_rewind(64 * 1024 * 1024, 8));
    for _ in 0..4 {
        assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
    }
    let info = *session.picture().unwrap().field.unwrap();
    assert!(info.aligned && !info.complete, "{info:?}");
    assert_eq!(session.digests(), None);
    session
}

#[test]
fn rows_crossing_the_page_end_wrap_and_complete_the_field() {
    let mut session = open::<false>(&cartridge_past_page_end());
    for _ in 0..4 {
        assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
    }
    assert!(session.picture().unwrap().field.unwrap().complete);
    assert!(session.digests().is_some());
    // Words $FFF0-$FFFF are clear and show entry 0. From pixel 32 the row reads
    // the line table, whose bytes $FF and $F0 select unset (black) entries.
    let frame = session.native_composite().unwrap();
    assert_eq!(frame.width, 320);
    for row in frame.pixels.chunks_exact(frame.pitch as usize) {
        let row: Vec<_> = row.chunks_exact(row.len() / 320).collect();
        assert!(row[..32].iter().all(|p| *p == row[0]));
        assert!(row[32..].iter().all(|p| *p == row[32]));
        assert_ne!(row[0], row[32]);
    }
}

#[test]
fn a_field_without_a_qualified_source_saves_a_slot_that_continues() {
    let load = || open::<false>(&cartridge_h32());
    let mut session = unqualified_field(load());
    let mut unsaved = unqualified_field(load());
    assert!(session.slot_ready());
    let file = session.save_slot("no 32X source").unwrap();
    let mut restored = load();
    restored.load_slot(&file).unwrap();
    for _ in 0..3 {
        let expected = unsaved.state_hash().unwrap();
        for live in [&mut session, &mut restored] {
            assert_eq!(live.state_hash().unwrap(), expected);
            assert_eq!(run_field(live), RunOutcome::FrameDone);
        }
        assert_eq!(run_field(&mut unsaved), RunOutcome::FrameDone);
    }
}

#[test]
fn rewind_keeps_a_field_without_a_qualified_source_and_its_picture() {
    let mut session = unqualified_field(open::<false>(&cartridge_h32()));
    let state = session.state_hash().unwrap();
    let info = *session.picture().unwrap().field.unwrap();
    let shown = session.native_composite().unwrap().pixels.to_vec();
    let before = session.rewind_storage().0;
    assert!(session.capture_rewind().unwrap().is_some());
    assert_eq!(session.rewind_storage().0, before + 1);

    assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
    assert_ne!(session.state_hash().unwrap(), state);
    session.rewind(1).unwrap();
    assert_eq!(session.state_hash().unwrap(), state);
    assert_eq!(session.picture().unwrap().field, Some(&info));
    assert_eq!(*session.native_composite().unwrap().pixels, *shown);
    assert!(session.slot_ready());
}

#[test]
fn a_stop_inside_a_field_still_refuses_slots_and_rewind() {
    use top_host_api::{Rule, RuleSelector, StateContext, StateError, StateSource};

    // Keep the master retiring instructions after the 68000 enters STOP.
    // The serial board never fetches a breakpoint on a sleeping SH-2.
    let load = || open_with_firmware::<true>(&cartridge_h32(), paced_firmware(1));
    let mut session = unqualified_field(load());
    let start = session.cut();
    let rule = Rule {
        source: top_session::SH_MASTER,
        selector: RuleSelector::Instruction { pc: 0x14 },
    };
    let id = session.probe().unwrap().set_rule(rule).unwrap();
    let RunOutcome::Stopped(stop) = run_field(&mut session) else {
        panic!("master SH-2 did not reach its loop");
    };
    assert_eq!(stop.stops[0].rule_id, id);
    assert!(start.edge < stop.cut.edge && stop.cut.edge < stop.field_target.edge);
    session.probe().unwrap().clear_rule(id).unwrap();
    assert!(!session.slot_ready());
    assert_eq!(session.save_slot("inside"), Err(StateError::Invalid));
    assert!(session.capture_rewind().unwrap().is_none());
    let mut inside = Saved::default();
    session.save_state(StateContext::File, &mut inside).unwrap();

    // The stopped session kept the first part of its picture.
    assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
    assert!(session.slot_ready());

    // A session opened inside the field only ever sees its end.
    let mut suffix = load();
    suffix
        .load_state(StateContext::File, StateSource::Bytes(&inside.0))
        .unwrap();
    assert_eq!(run_field(&mut suffix), RunOutcome::FrameDone);
    assert_eq!(suffix.cut(), session.cut());
    let info = suffix.picture().unwrap().field.unwrap();
    assert!(!info.aligned && !info.complete, "{info:?}");
    assert!(!suffix.slot_ready());
    assert_eq!(run_field(&mut suffix), RunOutcome::FrameDone);
    assert!(suffix.slot_ready());
}

/// Firmware whose master SH-2 counts `delay` down and then loops on NOPs, both
/// from its cache, so that nearly every SH clock retires an instruction.
fn paced_firmware(delay: u32) -> top_session::S32xFirmware {
    let mut firmware = fixture::firmware();
    let code: [u16; 16] = [
        0x910e, // $08 MOV.W @($28,PC),R1   CCR address
        0xe011, // $0A MOV #$11,R0          purge and enable the cache
        0x2100, // $0C MOV.B R0,@R1
        0xd007, // $0E MOV.L @($2C,PC),R0   delay
        0x4010, // $10 DT R0
        0x8bfd, // $12 BF $10
        0x0009, 0x0009, 0x0009, 0x0009, // $14 the loop the test stops in
        0x0009, 0x0009, 0x0009, 0x0009, 0xaff6, // $24 BRA $14
        0x0009, // $26 NOP
    ];
    for (i, word) in code.into_iter().enumerate() {
        firmware.master[8 + i * 2..][..2].copy_from_slice(&word.to_be_bytes());
    }
    firmware.master[0x28..0x2a].copy_from_slice(&[0xfe, 0x92]);
    firmware.master[0x2c..0x30].copy_from_slice(&delay.to_be_bytes());
    firmware
}

/// ADR-0013 requires a CPU stop at the field end to publish that field
/// exactly once. Continuing starts the next field.
///
/// A field is 384,017 SH clocks and one tick, so its end moves by one tick
/// against the SH clock on every field. A stop's cut is one tick after a clock
/// edge, so one field in seven can tie. The delay brings the SH-2 close to the
/// end of each candidate and steps cover the rest.
#[test]
fn a_cpu_stop_on_the_field_end_finalizes_the_field_once() {
    use top_host_api::{Rule, RuleSelector, StepUnit, StopReason};

    const FIELD: u64 = 262 * 3420 * 3;
    const SH_CLOCK: u64 = 7;
    const SHORT: u64 = 1_000;
    let master = top_session::SH_MASTER;
    let load = |delay: u64| -> Session {
        open_with_firmware(
            &fixture::cartridge(),
            paced_firmware(delay.try_into().unwrap()),
        )
    };
    // Run to the end of the delay, and leave the rule behind.
    let reach_loop = |delay: u64| -> (Session, StopReason, usize) {
        let mut session = load(delay);
        let selector = RuleSelector::Instruction { pc: 0x14 };
        let rule = Rule {
            source: master,
            selector,
        };
        let id = session.probe().unwrap().set_rule(rule).unwrap();
        for fields in 0..12 {
            if let RunOutcome::Stopped(stop) = run_field(&mut session) {
                assert_eq!(stop.stops[0].rule_id, id);
                session.probe().unwrap().clear_rule(id).unwrap();
                return (session, stop, fields);
            }
        }
        panic!("the SH-2 never left its delay");
    };
    let (mut settled, short, _) = reach_loop(SHORT);
    let (_, long, _) = reach_loop(2 * SHORT);
    let per_thousand = long.cut.edge - short.cut.edge;
    assert!(per_thousand > 0);
    // The boot changes the raster after the end of field 0 is promised, so
    // only the end of field 1 has the phase of the later fields.
    for _ in 0..2 {
        assert_eq!(run_field(&mut settled), RunOutcome::FrameDone);
    }
    let field_1_end = settled.cut().edge;

    let mut tie = None;
    'fields: for field in 2..10 {
        let target = field_1_end + (field - 1) * FIELD;
        let near = target - 100 * SH_CLOCK;
        let delay = SHORT + (near - short.cut.edge) * SHORT / per_thousand;
        let (mut session, stop, fields) = reach_loop(delay);
        if stop.field_target.edge != target {
            continue; // The delay ended just past this field.
        }
        for _ in 0..1_000 {
            let unit = StepUnit::Instruction { master };
            let id = session.probe().unwrap().step(unit).unwrap();
            let RunOutcome::Stopped(stop) = run_field(&mut session) else {
                continue 'fields; // The clocks do not meet in this field.
            };
            assert_eq!(stop.stops[0].rule_id, id);
            assert!(!stop.step_pending);
            assert_eq!(stop.field_finalized, stop.cut == stop.field_target);
            assert_eq!(stop.field_target.edge, target);
            if stop.cut == stop.field_target {
                tie = Some((session, fields, delay));
                break 'fields;
            }
        }
        panic!("a thousand steps did not cross the last hundred SH clocks");
    }
    let (mut session, fields, delay) = tie.expect("no SH-2 stop met a field end");
    let mut reference = load(delay);
    for _ in 0..=fields {
        assert_eq!(run_field(&mut reference), RunOutcome::FrameDone);
    }
    // Compare the tied field immediately, then advance both sessions once.
    let tied = session.cut().edge;
    for offset in [0, FIELD] {
        if offset != 0 {
            assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
            assert_eq!(run_field(&mut reference), RunOutcome::FrameDone);
        }
        assert_eq!(session.cut().edge, tied + offset);
        assert_eq!(session.cut(), reference.cut());
        assert_eq!(
            session.picture().unwrap().field.unwrap().index,
            reference.picture().unwrap().field.unwrap().index
        );
        assert!(reference.digests().is_some());
        assert_eq!(session.digests(), reference.digests());
        assert_eq!(
            session.state_hash().unwrap(),
            reference.state_hash().unwrap()
        );
    }
}

/// A cartridge session whose master SH-2 runs `code` from `$08`, with `data`
/// after it.
fn sh2_session(code: &[u16], data: &[(usize, &[u8])]) -> Session {
    let mut firmware = fixture::firmware();
    for (i, word) in code.iter().enumerate() {
        firmware.master[8 + i * 2..][..2].copy_from_slice(&word.to_be_bytes());
    }
    for (offset, bytes) in data {
        firmware.master[*offset..][..bytes.len()].copy_from_slice(bytes);
    }
    open_with_firmware(&fixture::cartridge(), firmware)
}

fn sh2_watch(kind: top_host_api::AccessKind, address: u64) -> top_host_api::Rule {
    use top_host_api::{AccessPhase, AccessSpace, Rule, RuleAction, RuleSelector};
    Rule {
        source: top_session::SH_MASTER,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(top_session::SH_MASTER_SPACE),
            addresses: address..=address,
            kind,
            lanes: 0xf,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

#[test]
fn sh2_watches_report_uncached_reads_and_writes() {
    use top_host_api::{AccessKind, StopDetail};

    let mut session = sh2_session(
        &[
            0xd107, // $08 MOV.L @($28,PC),R1  uncached SDRAM
            0xe05a, // $0A MOV #$5A,R0
            0x2102, // $0C MOV.L R0,@R1
            0x6212, // $0E MOV.L @R1,R2
            0xaffc, // $10 BRA $0C
            0x0009, // $12 NOP
        ],
        &[(0x28, &[0x26, 0x00, 0x10, 0x00])],
    );
    for kind in [AccessKind::Write, AccessKind::Read] {
        // The last byte of the long.
        let rule = sh2_watch(kind, 0x2600_1003);
        let id = session.probe().unwrap().set_rule(rule).unwrap();
        let RunOutcome::Stopped(stop) = run_field(&mut session) else {
            panic!("no {kind:?} stop");
        };
        assert_eq!(stop.stops[0].rule_id, id);
        let StopDetail::Access {
            address,
            kind: seen,
            value: Some(value),
            ..
        } = stop.stops[0].detail
        else {
            panic!("an access stop, got {:?}", stop.stops[0].detail);
        };
        assert!((0x2600_1000..=0x2600_1003).contains(&address));
        assert_eq!((seen, value), (kind, 0x5a));
        session.probe().unwrap().clear_rule(id).unwrap();
    }
}

#[test]
fn sh2_read_watch_reports_a_cache_hit() {
    use top_host_api::{AccessKind, StopDetail};

    let mut session = sh2_session(
        &[
            0x910e, // $08 MOV.W @($28,PC),R1   CCR address
            0xe011, // $0A MOV #$11,R0          purge and enable the cache
            0x2100, // $0C MOV.B R0,@R1
            0xd107, // $0E MOV.L @($2C,PC),R1   cached SDRAM
            0x6212, // $10 MOV.L @R1,R2
            0xaffd, // $12 BRA $10
            0x0009, // $14 NOP
        ],
        &[(0x28, &[0xfe, 0x92]), (0x2c, &[0x06, 0x00, 0x10, 0x00])],
    );
    // The line is in the cache by now.
    for _ in 0..2 {
        assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
    }
    let probe = session.probe().unwrap();
    let id = probe
        .set_rule(sh2_watch(AccessKind::Read, 0x0600_1000))
        .unwrap();
    let RunOutcome::Stopped(stop) = run_field(&mut session) else {
        panic!("the loop reads the watched long from its cache");
    };
    assert_eq!(stop.stops[0].rule_id, id);
    assert!(matches!(
        stop.stops[0].detail,
        StopDetail::Access {
            address: 0x0600_1000,
            kind: AccessKind::Read,
            lanes: 0xf,
            ..
        }
    ));
    session.probe().unwrap().clear_rule(id).unwrap();
    assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
}

#[test]
fn sh2_trace_lists_the_loop_and_leaves_the_field_alone() {
    use top_host_api::TraceConfig;

    let load = || sh2_session(&[0x7001, 0xaffd, 0x0009], &[]); // ADD #1,R0; BRA back; NOP
    let (mut traced, mut plain) = (load(), load());
    let probe = traced.probe().unwrap();
    let mask = probe.trace_cpu_choices()[0].0;
    probe
        .set_trace_logging(Some(TraceConfig {
            capacity: 6,
            ..TraceConfig::for_cpus(mask)
        }))
        .unwrap();
    assert!(!probe.armed());
    for _ in 0..2 {
        assert_eq!(run_field(&mut traced), RunOutcome::FrameDone);
        assert_eq!(run_field(&mut plain), RunOutcome::FrameDone);
    }
    assert_eq!(traced.state_hash().unwrap(), plain.state_hash().unwrap());
    assert_eq!(traced.digests(), plain.digests());

    let probe = traced.probe().unwrap();
    let log = probe.trace_log().unwrap();
    assert_eq!(log.entries.len(), 6);
    assert!(log.dropped > 0);
    for pair in log.entries.windows(2) {
        assert!(pair[0].cut.edge < pair[1].cut.edge);
        assert_eq!(pair[1].seq, pair[0].seq + 1);
    }
    for entry in &log.entries {
        assert_eq!(entry.source, top_session::SH_MASTER);
        let expected: &[u8] = match entry.pc {
            8 => &[0x70, 0x01],
            10 => &[0xaf, 0xfd],
            12 => &[0x00, 0x09],
            pc => panic!("${pc:X} is outside the loop"),
        };
        assert_eq!(entry.instruction_bytes(), expected);
        assert!(probe.disassemble_trace(entry).is_some());
    }
    probe.set_trace_logging(None).unwrap();
    assert!(probe.trace_config().is_none());
}

#[test]
fn sh2_memory_writes_reach_sdram_the_cache_and_the_drawn_page() {
    use top_host_api::DebugError;

    let mut session = sh2_session(
        &[
            0x910e, // $08 MOV.W @($28,PC),R1   CCR address
            0xe011, // $0A MOV #$11,R0          purge and enable the cache
            0x2100, // $0C MOV.B R0,@R1
            0xd107, // $0E MOV.L @($2C,PC),R1   cached SDRAM
            0x6212, // $10 MOV.L @R1,R2
            0xaffd, // $12 BRA $10
            0x0009, // $14 NOP
        ],
        &[(0x28, &[0xfe, 0x92]), (0x2c, &[0x06, 0x00, 0x10, 0x00])],
    );
    for _ in 0..2 {
        assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
    }
    let space = top_session::SH_MASTER_SPACE;
    let outside = session.outside_writes();
    let probe = session.probe().unwrap();
    // The master holds this line. The uncached write must reach its copy too.
    probe
        .edit_memory(space, 0x2600_1000, &[1, 2, 3, 4])
        .unwrap();
    for (space, address) in [
        (space, 0x0600_1000),
        (space, 0x2600_1000),
        (top_session::SH_SLAVE_SPACE, 0x0600_1000),
    ] {
        let mut read = [0; 4];
        probe.peek(space, address, &mut read).unwrap();
        assert_eq!(read, [1, 2, 3, 4]);
    }
    probe.edit_memory(space, 0x2400_0010, &[0x5a]).unwrap();
    let mut read = [0];
    probe.peek(space, 0x2402_0010, &mut read).unwrap();
    assert_eq!(read, [0x5a], "the overwrite image shows the same byte");
    for refused in [0x2402_0010, 0x0000_0008, 0x2000_4000, 0xc000_0000] {
        assert!(matches!(
            probe.edit_memory(space, refused, &[0]),
            Err(DebugError::RefusedBecause(_))
        ));
    }
    assert_eq!(session.outside_writes(), outside + 2);

    // The loop loads the new value from its cache.
    assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
    let registers = session
        .probe()
        .unwrap()
        .registers(top_session::SH_MASTER)
        .unwrap();
    let r2 = registers.iter().find(|register| register.name == "R2");
    assert_eq!(r2.unwrap().value, 0x0102_0304);
}

#[derive(Debug, Eq, PartialEq)]
struct FrameSnapshot {
    width: u32,
    height: u32,
    pitch: u32,
    aspect: top_host_api::Ratio,
    field: Option<top_host_api::FieldInfo>,
    pixels: Vec<u8>,
}

impl FrameSnapshot {
    fn of(frame: top_host_api::FrameRef<'_>) -> Self {
        Self {
            width: frame.width,
            height: frame.height,
            pitch: frame.pitch,
            aspect: frame.aspect,
            field: frame.field.copied(),
            pixels: frame.pixels.to_vec(),
        }
    }

    fn assert_matches(&self, expected: &Self, context: &str) {
        assert_eq!(self.width, expected.width, "{context}: width");
        assert_eq!(self.height, expected.height, "{context}: height");
        assert_eq!(self.pitch, expected.pitch, "{context}: pitch");
        assert_eq!(self.aspect, expected.aspect, "{context}: aspect");
        assert_eq!(self.field, expected.field, "{context}: field");
        assert!(self.pixels == expected.pixels, "{context}: pixels");
    }
}

fn load_s32x_fixture() -> top_session::NativeSession<top_core::S32x> {
    top_session::MdSettings::default()
        .load_s32x(
            &fixture::cartridge(),
            top_session::Format::Raw,
            Box::default(),
            fixture::firmware(),
            core::num::NonZeroU64::MIN,
            None,
        )
        .unwrap()
}

fn advance_s32x(session: &mut top_session::NativeSession<top_core::S32x>) -> FrameSnapshot {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Discard,
        effects: &mut Discard,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: false,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        ),
        RunOutcome::FrameDone,
    );
    let VideoOut::Software(frame) = out.video else {
        panic!("expected a software frame");
    };
    FrameSnapshot::of(frame)
}

fn set_s32x_view(session: &mut top_session::NativeSession<top_core::S32x>, view: S32xView) {
    session
        .push_event(top_host_api::HostEvent {
            at: None,
            kind: top_host_api::HostEventKind::Option {
                key: top_session::S32X_VIDEO_VIEW_KEY.into(),
                value: view.key().into(),
            },
        })
        .unwrap();
}

#[test]
fn held_picture_matches_active_view_across_all_four_views() {
    // Part 1: for each of the four views, reading the held picture equals the
    // last shown frame without advancing the machine.
    let mut expected = Vec::new();
    let mut layered = None;
    for view in S32xView::ALL {
        let mut session = load_s32x_fixture();
        session.set_video_view(view);
        let _ = advance_s32x(&mut session);
        let shown = advance_s32x(&mut session);
        let cut = session.cut();
        let state = session.state_hash().unwrap();
        let held = FrameSnapshot::of(
            session
                .video_view_picture()
                .expect("held picture for active view"),
        );
        held.assert_matches(&shown, view.key());
        assert_eq!(session.cut(), cut);
        assert_eq!(session.state_hash().unwrap(), state);
        expected.push((view, shown));
        if view == S32xView::SideBySide {
            layered = Some(session);
        }
    }
    let snapshot_for = |view: S32xView| {
        &expected
            .iter()
            .find(|(candidate, _)| *candidate == view)
            .unwrap()
            .1
    };

    let md = snapshot_for(S32xView::MegaDrive);
    let mars = snapshot_for(S32xView::Mars);
    let side = snapshot_for(S32xView::SideBySide);
    assert!(md.pixels != mars.pixels, "MD and 32X panes must differ");
    assert_eq!(side.pitch, 2 * md.pitch);
    for ((pair, md_row), mars_row) in side
        .pixels
        .chunks_exact(side.pitch as usize)
        .zip(md.pixels.chunks_exact(md.pitch as usize))
        .zip(mars.pixels.chunks_exact(mars.pitch as usize))
    {
        assert!(
            pair.split_at(md.pitch as usize) == (md_row, mars_row),
            "side-by-side row must match MD and 32X panes"
        );
    }

    // Part 2: switching between all four views while paused (including back out
    // of Composite) redraws the held field without running the machine.
    let mut session = layered.unwrap();
    let cut = session.cut();
    let state = session.state_hash().unwrap();
    let digests = session.digests().unwrap();
    let native = session.native_composite().unwrap().pixels.to_vec();
    for view in [
        S32xView::Composite,
        S32xView::MegaDrive,
        S32xView::Mars,
        S32xView::SideBySide,
        S32xView::Composite,
        S32xView::MegaDrive,
    ] {
        set_s32x_view(&mut session, view);
        let held = FrameSnapshot::of(
            session
                .video_view_picture()
                .expect("held picture after paused switch"),
        );
        held.assert_matches(snapshot_for(view), view.key());
        assert_eq!(session.cut(), cut);
        assert_eq!(session.state_hash().unwrap(), state);
        assert_eq!(session.digests(), Some(digests));
        assert!(
            session
                .native_composite()
                .unwrap()
                .pixels
                .iter()
                .eq(&native)
        );
    }

    // A subsequent Composite field drops stale layers and skips capture.
    set_s32x_view(&mut session, S32xView::Composite);
    let after = advance_s32x(&mut session);
    set_s32x_view(&mut session, S32xView::Mars);
    assert!(session.video_view_picture().is_none());
    FrameSnapshot::of(session.picture().unwrap()).assert_matches(&after, "preserved composite");

    // Part 3: a session that only ran in Composite keeps its picture intact
    // when a layer view is requested while paused and returns it again on
    // switching back to Composite.
    let mut composite_only = load_s32x_fixture();
    let _ = advance_s32x(&mut composite_only);
    let shown = advance_s32x(&mut composite_only);
    FrameSnapshot::of(composite_only.video_view_picture().unwrap())
        .assert_matches(&shown, "composite");
    set_s32x_view(&mut composite_only, S32xView::Mars);
    assert!(composite_only.video_view_picture().is_none());
    FrameSnapshot::of(composite_only.picture().unwrap()).assert_matches(&shown, "preserved");
    set_s32x_view(&mut composite_only, S32xView::Composite);
    FrameSnapshot::of(composite_only.video_view_picture().unwrap())
        .assert_matches(&shown, "restored");
}

#[test]
fn cartridge_probe_reads_the_palette_and_both_framebuffers_by_name() {
    use top_host_api::DebugError;

    let mut session = open::<true>(&fixture::cartridge());
    for _ in 0..3 {
        assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
    }
    let before = session.save_slot("before").unwrap();
    let probe = session.probe().unwrap();
    let read = |name: &str, len: u64, address: u64, expected: &[u8]| {
        let &(space, _) = probe
            .address_spaces()
            .iter()
            .find(|&&(_, n)| n == name)
            .unwrap();
        assert_eq!(probe.memory_len(space), Some(len), "{name}");
        let mut bytes = vec![0xcd; expected.len()];
        probe.peek(space, address, &mut bytes).unwrap();
        assert_eq!(bytes, expected, "{name}");
        assert_eq!(
            probe.peek(space, len - 1, &mut [0; 2]),
            Err(DebugError::InvalidTarget),
            "{name}"
        );
    };
    // The fixture writes two colours, and a stripe to the page it draws on.
    read("32X palette", 512, 0, &[0x00, 0x1f, 0x83, 0xe0]);
    read("32X framebuffer 0", 0x2_0000, 0x200, &[0, 0]);
    read("32X framebuffer 1", 0x2_0000, 0x200, &[1, 1]);
    assert_eq!(session.save_slot("before").unwrap(), before);
}

#[test]
fn mars_memory_search_finds_a_stored_byte_and_ends_with_the_timeline() {
    use top_host_api::{
        AddressSpace, DebugError, MemorySearchEndian, MemorySearchFormat, MemorySearchInitial,
        MemorySearchRefinement, MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth,
        Probe, ResetKind,
    };

    fn check_cleared(
        s: &mut Session,
        request: MemorySearchRequest,
        action: impl FnOnce(&mut Session),
    ) {
        s.probe().unwrap().memory_search_start(request).unwrap();
        action(s);
        assert_eq!(
            s.probe().unwrap().memory_search_page(0, 1),
            Err(DebugError::Unavailable)
        );
    }

    let mut session = sh2_session(
        &[
            0xd107, // $08 MOV.L @($28,PC),R1  uncached SDRAM
            0xe05a, // $0A MOV #$5A,R0
            0x2102, // $0C MOV.L R0,@R1
            0xaffd, // $0E BRA $0C
            0x0009, // $10 NOP
        ],
        &[(0x28, &[0x26, 0x00, 0x10, 0x00])],
    );
    let probe = session.probe().unwrap();
    let spaces = probe.address_spaces().to_vec();
    let space = |name| spaces.iter().find(|&&(_, n)| n == name).unwrap().0;
    let (sdram, work_ram, save_ram) = (space("SH-2 SDRAM"), space("68000 work RAM"), space("SRAM"));
    assert_eq!(
        probe.searchable_spaces(),
        spaces.iter().map(|&(id, _)| id).collect::<Vec<_>>()
    );
    assert!(probe.editable_spaces().is_empty());
    assert_eq!(probe.memory_len(sdram), Some(0x4_0000));
    assert_eq!(probe.memory_len(work_ram), Some(0x1_0000));
    assert!(probe.memory_len(save_ram).is_some_and(|len| len != 0));
    assert_eq!(probe.memory_search_page(0, 1), Err(DebugError::Unavailable));
    let request = MemorySearchRequest {
        space: sdram,
        address: 0x1000,
        len: 0x10,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Big,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    let bad = MemorySearchRequest {
        space: AddressSpace(99),
        ..request
    };
    assert_eq!(
        probe.memory_search_start(bad),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(probe.memory_search_start(request).unwrap().total, 16);
    assert!(!probe.armed());

    assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
    let probe = session.probe().unwrap();
    let refined = probe
        .memory_search_refine(MemorySearchRefinement::Changed)
        .unwrap();
    assert_eq!(refined.total, 1);
    let page = probe.memory_search_page(0, 8).unwrap();
    assert_eq!((page.rows[0].address, page.rows[0].value), (0x1003, 0x5a));
    let mut byte = [0];
    probe.peek(sdram, 0x1003, &mut byte).unwrap();
    assert_eq!(byte, [0x5a]);
    assert_eq!(
        probe.freeze_memory_search_result(&refined.revision, 0x1003),
        Err(DebugError::Unsupported)
    );
    probe.memory_search_clear().unwrap();
    assert_eq!(probe.memory_search_page(0, 1), Err(DebugError::Unavailable));

    let slot = session.save_slot("search").unwrap();
    check_cleared(&mut session, request, |s| {
        s.load_slot(&slot).unwrap();
    });
    assert!(session.configure_rewind(64 << 20, 10));
    assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
    session.capture_rewind().unwrap().unwrap();
    assert_eq!(run_field(&mut session), RunOutcome::FrameDone);
    check_cleared(&mut session, request, |s| s.rewind(1).unwrap());
    check_cleared(&mut session, request, |s| {
        s.set_integrity_mode(true).unwrap();
        assert!(s.probe().is_none());
        assert_eq!(Probe::memory_search_page(s, 0, 1), Err(DebugError::Refused));
        s.set_integrity_mode(false).unwrap();
    });
    check_cleared(&mut session, request, |s| s.reset(ResetKind::Soft).unwrap());
}

#[test]
fn strict_video_refuses_explicit_cooperative_cartridge_selection() {
    let mut settings = top_session::MdSettings::default();
    settings.select("md_strict_video", "on").unwrap();
    let cart = fixture::cartridge();
    let result = settings.load_s32x_profile::<false>(
        &cart,
        top_session::Format::Raw,
        Box::default(),
        fixture::firmware(),
        core::num::NonZeroU64::MIN,
        None,
    );
    assert!(matches!(
        result,
        Err(top_session::MdLoadError::NeedsProfile)
    ));
    let serial = settings
        .load_s32x_profile::<true>(
            &cart,
            top_session::Format::Raw,
            Box::default(),
            fixture::firmware(),
            core::num::NonZeroU64::MIN,
            None,
        )
        .unwrap();
    assert_eq!(
        serial.execution(),
        Some(top_host_api::ExecutionReport::EXACT)
    );
    assert!(serial.lighter_execution().is_none());
}

#[test]
fn serial_cartridge_repeats_a_port_change_from_a_file() {
    use top_host_api::{StateContext, StateSource};

    let cart = fixture::cartridge();
    let mut record = open::<true>(&cart);
    let mut replay = open::<true>(&cart);
    record
        .ports()
        .set_device(1, top_session::MD_SEGA_MOUSE)
        .unwrap();
    let mut start = Saved::default();
    record.save_state(StateContext::File, &mut start).unwrap();
    assert_eq!(run_field(&mut record), RunOutcome::FrameDone);
    record
        .ports()
        .set_device(0, top_session::MD_SEGA_MOUSE)
        .unwrap();
    replay
        .load_state(StateContext::File, StateSource::Bytes(&start.0))
        .unwrap();
    assert_eq!(run_field(&mut replay), RunOutcome::FrameDone);
    replay
        .ports()
        .set_device(0, top_session::MD_SEGA_MOUSE)
        .unwrap();
    assert_eq!(record.state_hash().unwrap(), replay.state_hash().unwrap());
    assert_eq!(run_field(&mut record), RunOutcome::FrameDone);
    assert_eq!(run_field(&mut replay), RunOutcome::FrameDone);
    assert_eq!(record.state_hash().unwrap(), replay.state_hash().unwrap());
}

#[test]
fn cartridge_sound_ram_needs_an_admitted_probe() {
    use top_host_api::{DebugError, MdProbeExt};

    let cart = fixture::cartridge();
    let mut serial = open::<true>(&cart);
    let cut = serial.cut();
    let probe = serial.probe().unwrap();
    let (at, ram) = probe.md_ext().unwrap().md_sound_ram().unwrap();
    assert_eq!((at, ram.len()), (cut, 8192));
    assert!(probe.md_ext_mut().is_some());
    assert_eq!(serial.cut(), cut);
    serial.set_integrity_mode(true).unwrap();
    assert_eq!(serial.md_sound_ram(), Err(DebugError::Refused));
    assert_eq!(
        open::<false>(&cart).md_sound_ram(),
        Err(DebugError::Refused)
    );
}

#[test]
fn cartridge_profiles_reject_each_others_states_before_mutation() {
    use top_host_api::{ExecutionReport, StateContext, StateSource};

    let cart = fixture::cartridge();
    let mut serial = open::<true>(&cart);
    let mut cooperative = open::<false>(&cart);
    assert_eq!(serial.execution(), Some(ExecutionReport::EXACT));
    let offer = serial.lighter_execution().unwrap();
    assert_eq!(offer.report.selected, top_host_api::ExecutionProfile::Fast);
    assert_eq!(offer.report.identity.tag(), "32x-play");
    assert_eq!(offer.differences, ["execution-fast-note-s32x"]);
    assert_eq!(cooperative.execution(), Some(offer.report));
    assert!(cooperative.lighter_execution().is_none());
    let initial = (
        serial.state_hash().unwrap(),
        cooperative.state_hash().unwrap(),
    );
    assert!(!cooperative.caps().probe);
    assert!(cooperative.probe().is_none());
    assert!(top_host_api::Probe::md_ext(&cooperative).is_none());
    assert!(top_host_api::Probe::cpus(&cooperative).is_empty());
    assert_eq!(
        top_host_api::Probe::pause(&mut cooperative),
        Err(top_host_api::DebugError::Refused)
    );
    assert_eq!(
        cooperative.save_state(StateContext::Netplay, &mut Saved::default()),
        Err(top_host_api::StateError::Refused)
    );
    assert_eq!(
        cooperative.load_state(StateContext::Netplay, StateSource::Bytes(&[])),
        Err(top_host_api::StateError::Refused)
    );
    for form in [StateContext::File, StateContext::SameBinary] {
        let mut a = Saved::default();
        let mut b = Saved::default();
        serial.save_state(form, &mut a).unwrap();
        cooperative.save_state(form, &mut b).unwrap();
        assert!(serial.load_state(form, StateSource::Bytes(&b.0)).is_err());
        assert!(
            cooperative
                .load_state(form, StateSource::Bytes(&a.0))
                .is_err()
        );
        assert_eq!(serial.state_hash().unwrap(), initial.0);
        assert_eq!(cooperative.state_hash().unwrap(), initial.1);
    }
}

#[test]
fn legacy_cooperative_cartridge_cannot_claim_exact() {
    use top_host_api::{
        DebugError, EnhancementClass, ExecutionProfile, IntegrityClaim, entry_list, refused_class,
    };
    let mut session = top_session::MdSettings::default()
        .load_s32x(
            &fixture::cartridge(),
            top_session::Format::Raw,
            Box::default(),
            fixture::firmware(),
            core::num::NonZeroU64::MIN,
            None,
        )
        .unwrap();
    let report = session.execution().unwrap();
    assert_eq!(report.selected, ExecutionProfile::Fast);
    assert_eq!(report.identity.tag(), "32x-play");
    let before = session.state_hash().unwrap();
    let integrity = session.integrity();
    let entries = entry_list(session.options().schema(), &integrity);
    assert_eq!(
        session.set_integrity_mode(true),
        Err(DebugError::IntegrityOption(
            top_session::execution::EXACT_REQUIRED
        ))
    );
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert_eq!(
            refused_class(claim, &entries),
            Some(EnhancementClass::MachineAltering)
        );
        assert_eq!(
            session.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(
                top_session::execution::EXACT_REQUIRED
            ))
        );
        assert_eq!(session.active_integrity_claim(), None);
        assert!(!session.integrity_mode());
        assert_eq!(session.state_hash().unwrap(), before);
    }
}

fn self_modifying_sh2_session() -> Session {
    sh2_session(
        &[
            0xd107, 0xd208, 0xd308, 0xd409, // R1..4 from $28..$34
            0x2122, 0x1141, // store both longs of code at R1
            0x412b, 0x0009, // JMP @R1 and its delay slot
        ],
        &[
            (0x28, &0x2600_1000_u32.to_be_bytes()),
            (0x2c, &[0xe0, 0x2a, 0x21, 0x32]), // MOV #42,R0 then overwrite both instructions
            (0x30, &[0, 9, 0, 9]),             // replacement NOPs
            (0x34, &[0, 0x1b, 0, 9]),          // SLEEP
        ],
    )
}

#[test]
fn sh2_trace_keeps_executed_sdram_across_rewrite_and_stop_replay() {
    use top_host_api::{
        Rule, RuleSelector, TraceConfig,
        observe::{CycleKind, Sh2TraceKind},
    };
    use top_session::{SH_MASTER, SH_MASTER_SPACE};

    const PC: u32 = 0x2600_1000;
    let load = self_modifying_sh2_session;
    let (mut plain, mut traced, mut split) = (load(), load(), load());
    for session in [&mut traced, &mut split] {
        let probe = session.probe().unwrap();
        let mask = probe.trace_cpu_choices()[0].0;
        probe
            .set_trace_logging(Some(TraceConfig::for_cpus(mask)))
            .unwrap();
    }
    let id = split
        .probe()
        .unwrap()
        .set_rule(Rule {
            source: SH_MASTER,
            selector: RuleSelector::Instruction { pc: PC },
        })
        .unwrap();
    let RunOutcome::Stopped(stop) = run_field(&mut split) else {
        panic!("no stop before the SDRAM instruction");
    };
    let probe = split.probe().unwrap();
    assert_eq!(stop.stops[0].rule_id, id);
    let prefix = probe.trace_log().unwrap();
    assert!(prefix.entries.iter().all(|e| e.pc != PC));
    let journal = probe.md_ext().unwrap().md_sh2_trace().unwrap();
    assert!(journal.events.iter().all(|e| e.at < stop.cut.edge));
    probe.clear_rule(id).unwrap();

    for session in [&mut plain, &mut traced, &mut split] {
        assert_eq!(run_field(session), RunOutcome::FrameDone);
    }
    for session in [&mut traced, &mut split] {
        assert_eq!(session.cut(), plain.cut());
        assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
        assert_eq!(session.digests(), plain.digests());
    }
    let probe = traced.probe().unwrap();
    let resumed = split.probe().unwrap();
    let log = probe.trace_log().unwrap();
    assert_eq!(log, resumed.trace_log().unwrap());
    let mut bytes = [0; 4];
    probe
        .peek(SH_MASTER_SPACE, u64::from(PC), &mut bytes)
        .unwrap();
    assert_eq!(bytes, [0, 9, 0, 9]);
    let executed: Vec<_> = log
        .entries
        .iter()
        .filter(|e| (PC..PC + 4).contains(&e.pc))
        .map(top_host_api::TraceEntry::instruction_bytes)
        .collect();
    assert_eq!(executed, [&[0xe0, 0x2a][..], &[0x21, 0x32][..]]);
    let journal = probe.md_ext().unwrap().md_sh2_trace().unwrap();
    let replay = resumed.md_ext().unwrap().md_sh2_trace().unwrap();
    assert_eq!(journal.events, replay.events);
    assert_eq!((journal.dropped, replay.dropped), (0, 0));
    assert!(
        journal
            .events
            .iter()
            .any(|e| e.pc == 0x16 && e.slot_target == Some(PC))
    );
    assert_eq!(
        journal
            .events
            .iter()
            .filter(|e| e.pc == PC + 2
                && matches!(
                    e.kind,
                    Sh2TraceKind::Operand {
                        address: PC,
                        kind: CycleKind::Write,
                        data: 0x0009_0009,
                        ..
                    }
                ))
            .count(),
        1
    );
}

#[test]
fn clearing_a_stopped_peer_trace_keeps_the_uninterrupted_suffix() {
    use top_host_api::{Rule, RuleSelector, TraceConfig};
    use top_session::SH_MASTER;

    let mut direct = self_modifying_sh2_session();
    let mut stopped = self_modifying_sh2_session();
    for session in [&mut direct, &mut stopped] {
        let probe = session.probe().unwrap();
        let mask = probe.trace_cpu_choices()[0].0;
        probe
            .set_trace_logging(Some(TraceConfig::for_cpus(mask)))
            .unwrap();
    }
    let id = stopped
        .probe()
        .unwrap()
        .set_rule(Rule {
            source: SH_MASTER,
            selector: RuleSelector::Instruction { pc: 0x16 },
        })
        .unwrap();
    let RunOutcome::Stopped(stop) = run_field(&mut stopped) else {
        panic!("no stop in the delay slot");
    };
    let probe = stopped.probe().unwrap();
    probe.clear_rule(id).unwrap();
    assert!(!probe.trace_log().unwrap().entries.is_empty());
    probe.clear_trace_log().unwrap();
    assert!(
        probe
            .md_ext()
            .unwrap()
            .md_sh2_trace()
            .unwrap()
            .events
            .is_empty()
    );
    for session in [&mut direct, &mut stopped] {
        assert_eq!(run_field(session), RunOutcome::FrameDone);
    }
    let full = direct.probe().unwrap();
    let resumed = stopped.probe().unwrap();
    let expected = full.md_ext().unwrap().md_sh2_trace().unwrap();
    let actual = resumed.md_ext().unwrap().md_sh2_trace().unwrap();
    assert!(!actual.events.is_empty());
    assert!(
        actual
            .events
            .iter()
            .eq(expected.events.iter().filter(|e| e.at >= stop.cut.edge))
    );
    let log = full.trace_log().unwrap();
    let tail = resumed.trace_log().unwrap();
    assert!(
        tail.entries
            .iter()
            .eq(log.entries.iter().filter(|e| e.cut.edge >= stop.cut.edge))
    );
}
