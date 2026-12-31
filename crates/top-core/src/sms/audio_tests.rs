// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};

use top_bus::av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span};
use top_time::Time;

use super::{
    Sms, SmsBoard, SmsExt, SmsMachine, SmsStateExt, System, TICK_RATE, Z, owner::KEY,
    system::capture_pcm, tests::hash,
};
use crate::{Play, RunOutcome};
use top_psg::Variant;

const SMS: SmsBoard = SmsBoard::Sms2ExportNtsc;
const GG: SmsBoard = SmsBoard::GameGear3155378Ntsc;

#[derive(Default)]
struct Pcm(Vec<(u64, [i16; 2])>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.0
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

fn boot(board: SmsBoard, program: &[u8]) -> System<Sms> {
    System::sms_direct_boot(board, program.into(), 1.try_into().unwrap()).unwrap()
}

fn out(program: &mut Vec<u8>, port: u8, value: u8) {
    program.extend([0x3e, value, 0xd3, port]); // LD A,n; OUT (n),A
}

fn run(
    system: &mut System<Sms>,
    recovery: &mut top_state::Slot<SmsMachine>,
    pcm: &mut Pcm,
    cut: u64,
) {
    assert!(matches!(
        system.run_with_audio(&mut Play, Time::md(cut), recovery, pcm),
        RunOutcome::Reached(at) if at == Time::md(cut)
    ));
}

#[test]
fn sms_family_live_seed_and_periodic_noise() {
    for board in [SMS, GG] {
        let mut system = boot(board, &[0x76]); // HALT
        let mut recovery = system.slot();
        let mut pcm = Pcm::default();
        let sound = &system.machine().audio;
        let view = sound.psg.view();
        assert_eq!(board.psg_config().variant, Variant::SegaVdp);
        assert_eq!(view.periods, [0; 3]);
        assert_eq!(view.counters, [1; 4]);
        assert_eq!(view.atten, [15; 4]);
        assert_eq!((view.latched, view.noise_ctrl, view.flags), (0, 0, 0));
        assert_eq!((view.gate, sound.psg.ticks_until_input()), (0, Z));
        assert_eq!(view.lfsr.reverse_bits(), 0x8000);
        assert_eq!(system.machine().bus.io.psg_routes(board), [0x0f; 2]);

        run(&mut system, &mut recovery, &mut pcm, 23 * Z);
        assert_eq!(system.machine().audio.psg.view().polarity, [false; 3]);
        run(&mut system, &mut recovery, &mut pcm, 23 * Z + 1);
        assert_eq!(system.machine().audio.psg.view().polarity, [true; 3]);

        // First fixed-rate rising shift at input clock 251, then one
        // every 512 inputs. The bit-14 left-shift output takes two more
        // input clocks to reach the output latch.
        for shift in 0..16 {
            let edge = (251 + 512 * u64::from(shift)) * Z;
            let before = 0x8000u16.rotate_right(shift);
            let after = before.rotate_right(1);
            run(&mut system, &mut recovery, &mut pcm, edge);
            assert_eq!(
                system.machine().audio.psg.view().lfsr.reverse_bits(),
                before
            );
            run(&mut system, &mut recovery, &mut pcm, edge + 1);
            assert_eq!(system.machine().audio.psg.view().lfsr.reverse_bits(), after);
            run(&mut system, &mut recovery, &mut pcm, edge + 2 * Z);
            assert_eq!(system.machine().audio.psg.noise_output(), before & 2 != 0);
            run(&mut system, &mut recovery, &mut pcm, edge + 2 * Z + 1);
            assert_eq!(system.machine().audio.psg.noise_output(), after & 2 != 0);
        }
        assert!(pcm.0.iter().all(|(_, frame)| *frame == [0; 2]));
    }
}

#[test]
fn sms_white_noise_seed_and_feedback_sequence() {
    let mut program = vec![];
    out(&mut program, 0x7f, 0xe4);
    program.push(0x76);
    let mut system = boot(SMS, &program);
    let mut recovery = system.slot();
    let mut pcm = Pcm::default();
    let mut sequence = vec![];
    let mut last = 0;
    for input in (64..=13_000).step_by(16) {
        run(&mut system, &mut recovery, &mut pcm, input * Z);
        let psg = &system.machine().audio.psg;
        assert_eq!(psg.view().noise_ctrl, 4);
        let register = psg.view().lfsr.reverse_bits();
        if register != last {
            sequence.push(register);
            last = register;
        }
    }
    let expected = [
        0x8000, 0x4000, 0x2000, 0x1000, 0x0800, 0x0400, 0x0200, 0x0100, 0x0080, 0x0040, 0x0020,
        0x0010, 0x0008, 0x8004, 0x4002, 0x2001, 0x9000, 0x4800, 0x2400, 0x1200, 0x0900, 0x0480,
        0x0240, 0x0120,
    ];
    assert_eq!(&sequence[..expected.len()], expected);
}

#[test]
fn gg_routes_each_channel_and_preserves_speaker_mix() {
    const END: u64 = 7224 * Z + 1; // All four solo fixtures are high here.
    for channel in 0..4 {
        let render = |mask| {
            let mut program = vec![];
            out(&mut program, 0x06, mask);
            out(&mut program, 0x7f, 0x90 | (channel << 5));
            program.extend([0xdb, 0x06, 0x32, 0x00, 0xc1, 0x76]); // Read $06 to WRAM.
            let mut system = boot(GG, &program);
            let mut recovery = system.slot();
            let mut pcm = Pcm::default();
            run(&mut system, &mut recovery, &mut pcm, END);
            assert_eq!(system.sms_wram()[0x100], 0xff);
            let speaker = system.sms_psg_mono_level();
            (pcm.0, speaker)
        };
        let (both, speaker) = render(0xff);
        let (left, left_speaker) = render(0x10 << channel);
        let (right, right_speaker) = render(1 << channel);
        let (muted, muted_speaker) = render(0);
        assert_eq!(speaker, 1000);
        assert_eq!([left_speaker, right_speaker, muted_speaker], [speaker; 3]);
        assert!(both.iter().any(|(_, frame)| frame[0] != 0));
        assert_eq!(both.len(), left.len());
        assert_eq!(both.len(), right.len());
        assert_eq!(both.len(), muted.len());
        for (i, (index, [level, other])) in both.into_iter().enumerate() {
            assert_eq!(level, other);
            assert_eq!(left[i], (index, [level, 0]));
            assert_eq!(right[i], (index, [0, level]));
            assert_eq!(muted[i], (index, [0; 2]));
        }
    }
}

fn stereo_program(first: u8, second: u8) -> Vec<u8> {
    let mut program = vec![];
    out(&mut program, 0x06, first);
    out(&mut program, 0x7e, 0x90);
    program.extend([0x06, 0, 0x03]); // LD B,0 (7T); INC BC (6T).
    program.extend([0; 9]); // 9 NOPs (36T).
    out(&mut program, 0x06, second); // Effect at (3*18+13+36)T.
    program.push(0x76);
    program
}

#[test]
fn gg_stereo_write_keeps_old_mask_through_coincident_clock() {
    const EDGE: u64 = 103 * Z; // The period-zero tone falls here.
    for (first, second, before, area) in [
        (0x10, 0x01, [1977, 0], [720_000, 0]),
        (0x01, 0x10, [0, 1977], [0, 720_000]),
    ] {
        let mut system = boot(GG, &stereo_program(first, second));
        let mut recovery = system.slot();
        let mut pcm = Pcm::default();
        run(&mut system, &mut recovery, &mut pcm, EDGE);
        assert_eq!(system.machine().bus.io.gg.stereo, first);
        assert!(system.machine().audio.psg.view().polarity[0]);
        run(&mut system, &mut recovery, &mut pcm, EDGE + 1);
        assert_eq!(system.machine().bus.io.gg.stereo, second);
        assert!(!system.machine().audio.psg.view().polarity[0]);
        let remainder = system.machine().audio.mixer.partial_area();
        run(&mut system, &mut recovery, &mut pcm, 6712);
        // Frame 1 sees 810 high ticks. Frame 2 sees 720 per side.
        assert_eq!(
            (remainder, pcm.0.as_slice()),
            (area, &[(0, [0; 2]), (1, before), (2, [1757; 2])][..])
        );
    }
}

#[test]
fn psg_register_write_follows_coincident_input_clock() {
    const EDGE: u64 = 97 * Z; // Register step while tone 0 is high.
    let mut program = vec![];
    out(&mut program, 0x7e, 0x90);
    program.extend([0x06, 0, 0x03]);
    program.extend([0; 12]);
    out(&mut program, 0x7f, 0x9f); // Effect at (2*18+13+48)T.
    program.push(0x76);
    let mut system = boot(GG, &program);
    let mut recovery = system.slot();
    let mut pcm = Pcm::default();
    run(&mut system, &mut recovery, &mut pcm, EDGE + 1);
    let attenuation_at_write = system.machine().audio.psg.view().atten[0];
    let remainder = system.machine().audio.mixer.partial_area();
    run(&mut system, &mut recovery, &mut pcm, 6712);
    assert_eq!(system.machine().audio.psg.view().atten[0], 15);
    // Applying the write before clock 97 would lose two high inputs
    // from frame 2. Clock 98 stages the byte, and clock 99 applies it.
    assert_eq!(
        (attenuation_at_write, remainder, pcm.0.as_slice()),
        (
            0,
            [450_000; 2],
            &[(0, [0; 2]), (1, [3515; 2]), (2, [1318; 2])][..]
        )
    );
}

#[test]
fn indexed_pcm_replays_across_slot_restore() {
    const EDGE: u64 = 103 * Z;
    const END: u64 = 20_000;
    let program = stereo_program(0x10, 0x01);
    let mut whole = boot(GG, &program);
    let mut recovery = whole.slot();
    let mut expected = Pcm::default();
    run(&mut whole, &mut recovery, &mut expected, END);
    assert_eq!(expected.0.len(), 6);
    assert_eq!(whole.sms_audio_position(), 6);
    let expected_hash = hash(&mut whole);

    for cut in [
        36 * Z + 1, // The volume byte is staged.
        3355,
        3356,
        EDGE - 1,
        EDGE,
        EDGE + 1,
        EDGE + 2,
    ] {
        let mut system = boot(GG, &program);
        let mut recovery = system.slot();
        let mut saved = system.slot();
        let mut actual = Pcm::default();
        run(&mut system, &mut recovery, &mut actual, cut);
        system.save(&mut saved).unwrap();
        let first = actual.0.len();
        assert_eq!(system.sms_audio_position(), u64::try_from(first).unwrap());
        run(&mut system, &mut recovery, &mut actual, END);
        assert_eq!(actual.0, expected.0);
        assert_eq!(hash(&mut system), expected_hash);

        system.load(&mut saved).unwrap();
        actual.0.clear();
        run(&mut system, &mut recovery, &mut actual, END);
        assert_eq!(actual.0, expected.0[first..]);
        assert_eq!(hash(&mut system), expected_hash);
    }
}

#[test]
fn stopped_pcm_keeps_only_the_retained_prefix() {
    const STOP: u64 = 10_000;
    const END: u64 = 20_000;
    let mut reference = boot(GG, &stereo_program(0x10, 0x01));
    let mut recovery = reference.slot();
    let mut expected = Pcm::default();
    run(&mut reference, &mut recovery, &mut expected, END);

    let mut system = boot(GG, &stereo_program(0x10, 0x01));
    let mut recovery = system.slot();
    let mut pcm = Pcm::default();
    system.save(&mut recovery).unwrap();
    let outcome = capture_pcm(&mut system, &mut Vec::new(), &mut pcm, |system| {
        assert!(matches!(
            system.run_until(&mut Play, Time::md(END), &mut recovery),
            RunOutcome::Reached(_)
        ));
        // Exercise the executor's restore-and-replay sequence. SMS does
        // not arm debugger stops in SESSION1.
        assert_ne!(system.machine().audio.output, Some(vec![]));
        system.access(&KEY).restore_recovery(&mut recovery).unwrap();
        // The replay repeats the same frames, so the published prefix alone
        // cannot show output left over from the first pass.
        assert_eq!(system.machine().audio.output, Some(vec![]));
        assert!(matches!(
            system.run_until(&mut Play, Time::md(STOP), &mut recovery),
            RunOutcome::Reached(_)
        ));
        RunOutcome::<()>::DeviceStopped {
            cut: Time::md(STOP),
            errors: vec![],
            stops: vec![],
        }
    });
    assert!(matches!(outcome, RunOutcome::DeviceStopped { cut, .. } if cut == Time::md(STOP)));
    let retained = usize::try_from(system.sms_audio_position()).unwrap();
    assert_eq!(pcm.0, expected.0[..retained]);
    run(&mut system, &mut recovery, &mut pcm, END);
    assert_eq!(pcm.0, expected.0);
}

const JAPAN: SmsBoard = SmsBoard::SmsJapanNtsc;

fn fm_program(route: u8) -> Vec<u8> {
    let mut program = Vec::new();
    out(&mut program, 0x3e, 0xaf); // Hide the controller ports.
    out(&mut program, 0xf2, 0xfc | route);
    program.extend([0xdb, 0xf2, 0x32, 0x00, 0xc1]); // Read the FM latch.
    out(&mut program, 0x7f, 0x90);
    for (addr, value) in [(0x30, 0x10), (0x10, 0xcd), (0x20, 0x1b)] {
        out(&mut program, 0xf0, addr);
        out(&mut program, 0xf1, value);
        program.extend([0; 17]); // Respect the 84-clock YM2413 data wait.
    }
    program.extend([0x06, 112, 0x10, 0xfe]); // Wait until C-Sync line 8.
    program.extend([0xdb, 0xf2, 0x32, 0x01, 0xc1]);
    program.push(0x76);
    program
}

#[test]
fn japanese_fm_control_selects_both_sources_and_reads_through_io_disable() {
    let pcm: [_; 4] = core::array::from_fn(|mode| {
        let mode = u8::try_from(mode).unwrap();
        let mut system = boot(JAPAN, &fm_program(mode));
        let mut recovery = system.slot();
        let mut pcm = Pcm::default();
        run(&mut system, &mut recovery, &mut pcm, 500_000);
        assert_eq!(&system.sms_wram()[0x100..0x102], &[mode, 0x20 | mode]);
        pcm.0
    });
    let [psg, fm, mute, both] = pcm;
    assert!(psg.iter().any(|(_, frame)| frame[0] != 0));
    assert!(fm.iter().any(|(_, frame)| frame[0] != 0));
    assert!(mute.iter().all(|(_, frame)| *frame == [0; 2]));
    for ((psg, fm), both) in psg.into_iter().zip(fm).zip(both) {
        assert_eq!((psg.0, fm.0), (both.0, both.0));
        assert_eq!(both.1[0], both.1[1]);
        assert!((psg.1[0] + fm.1[0]).abs_diff(both.1[0]) <= 1);
    }
}

#[test]
fn japanese_fm_pcm_and_state_resume_mid_sample_and_across_reset() {
    const CUT: u64 = 287_645;
    const END: u64 = 500_000;
    let program = fm_program(3);
    let mut system = boot(JAPAN, &program);
    let mut recovery = system.slot();
    let mut pcm = Pcm::default();
    run(&mut system, &mut recovery, &mut pcm, CUT);
    let mut saved = system.slot();
    system.save(&mut saved).unwrap();
    let mut positional = vec![0; system.sms_positional_len()];
    system
        .sms_encode(&mut positional, &mut system.state_scratch())
        .unwrap();
    let mut tools = system.sms_file_tools().unwrap();
    let mut file = vec![0; tools.size_bound()];
    let length = system.sms_save_file(&mut file, &mut tools).unwrap();

    let mut expected = Pcm::default();
    run(&mut system, &mut recovery, &mut expected, END);
    let expected_hash = hash(&mut system);
    for form in 0..3 {
        match form {
            0 => system.load(&mut saved).unwrap(),
            1 => system
                .sms_decode(&positional, &mut system.state_scratch())
                .unwrap(),
            _ => {
                system.sms_load_file(&file[..length], &mut tools).unwrap();
            }
        }
        pcm.0.clear();
        run(&mut system, &mut recovery, &mut pcm, END);
        assert_eq!(pcm.0, expected.0);
        assert_eq!(hash(&mut system), expected_hash);
    }

    // Two accepted resets at a single cut still preserve the old
    // signal up to that edge and restart the divider exactly once.
    system.load(&mut saved).unwrap();
    for _ in 0..2 {
        system
            .submit_input(Time::md(CUT), crate::sms::SmsInput::WarmReset)
            .unwrap();
    }
    run(&mut system, &mut recovery, &mut Pcm::default(), CUT + 1);
    assert!(system.machine().audio.fm.as_ref().unwrap().valid(CUT, CUT));
    assert_eq!(system.machine().bus.io.fm_control, 0);
    let first = CUT + u64::from(top_ym2413::STEPS) * u64::from(top_ym2413::CLOCKS_PER_STEP) * Z;
    assert_eq!(
        system.machine().audio.fm.as_ref().unwrap().next_sample(),
        first
    );
    run(&mut system, &mut recovery, &mut Pcm::default(), first);
    assert_eq!(
        system.machine().audio.fm.as_ref().unwrap().next_sample(),
        first
    );
    run(&mut system, &mut recovery, &mut Pcm::default(), first + 1);
    assert_eq!(
        system.machine().audio.fm.as_ref().unwrap().next_sample(),
        first + (first - CUT)
    );
}

#[test]
fn pal_tone_period_uses_the_master_divided_by_15_and_16() {
    let board = SmsBoard::Sms2ExportPal;
    let mut program = vec![];
    out(&mut program, 0x7f, 0x80);
    out(&mut program, 0x7f, 0x01); // Tone 0 period = 16.
    out(&mut program, 0x7f, 0x90);
    program.push(0x76);

    let mut system = boot(board, &program);
    let mut recovery = system.slot();
    let mut pcm = Pcm::default();
    let mut rises = vec![];
    let mut was_high = None;
    for input in 100..1500 {
        let at = input * Z;
        run(&mut system, &mut recovery, &mut pcm, at + 1);
        let psg = &system.machine().audio.psg;
        assert_eq!(psg.view().periods[0], 16);
        let high = psg.view().polarity[0];
        if high && was_high == Some(false) {
            rises.push(at);
        }
        was_high = Some(high);
    }
    assert!(rises.len() >= 2);
    for pair in rises.windows(2) {
        let period = pair[1] - pair[0];
        assert_eq!(period, 23_040);
        // Frequency = 53,203,424 / (15 × 16 × 16 × 2) Hz.
        assert_eq!(period * 53_203_424, board.ticks_per_second() * 7680);
    }
}

#[derive(Default)]
struct Pixels(Vec<(u16, u64, PixelCode)>);

impl FrameSink for Pixels {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.0.extend(
            codes
                .iter()
                .enumerate()
                .map(|(i, &code)| (span.raster, span.start + i as u64 * span.period, code)),
        );
    }
}

fn raster_program(board: SmsBoard) -> Vec<u8> {
    use super::tests::write_vdp_register as reg;

    let mut rom = vec![];
    for (index, value) in [(0, 0x16), (1, 0x20), (2, 15), (5, 0x7f), (6, 3), (10, 1)] {
        reg(&mut rom, index, value);
    }
    // Opaque pattern zero, row zero. Nine sprites at X=0 on line 11.
    out(&mut rom, 0xbf, 0);
    out(&mut rom, 0xbf, 0x40);
    out(&mut rom, 0xbe, 0xff);
    out(&mut rom, 0xbf, 0);
    out(&mut rom, 0xbf, 0x7f);
    for _ in 0..9 {
        out(&mut rom, 0xbe, 10);
    }
    out(&mut rom, 0xbe, 0xd0);
    reg(&mut rom, 1, 0x60);
    out(&mut rom, 0xbf, if board.is_gg() { 34 } else { 17 });
    out(&mut rom, 0xbf, 0xc0);
    out(&mut rom, 0xbe, 0x3f);
    if board.is_gg() {
        out(&mut rom, 0xbe, 0x0a);
        out(&mut rom, 6, 0x18); // Tone 0 left, noise right.
    }
    for value in [0x80, 1, 0x90, 0xe4, 0xf1] {
        out(&mut rom, 0x7f, value);
    }
    reg(&mut rom, 0, 0); // Cross a line latch in a legacy mode.
    rom.extend([0; 72]);
    reg(&mut rom, 0, 0x16);
    reg(&mut rom, 8, 5);
    rom.extend([0; 168]);
    rom.extend([0xdb, 0xbf]); // Clear any status left from setup.
    // Repeated memory reads and writes between raster events.
    rom.extend([0x21, 0, 0xc0, 0x34, 0x7e, 0x18, 0xfc]);
    rom
}

#[test]
fn play_matches_exact_at_sprite_flags_palette_and_audio_edges() {
    use super::{DOT_TICKS, LINE_TICKS, SmsInput, SmsOutput, tests::Trace};
    use crate::{Inspect, TableKind};

    let line = u64::from(LINE_TICKS);
    for board in [SMS, GG, SmsBoard::Sms1ExportPal] {
        let rom = raster_program(board);
        let (mut play, mut exact) = (boot(board, &rom), boot(board, &rom));
        let (mut fast_slot, mut slow_slot) = (play.slot(), exact.slot());
        let (mut pixels, mut reference) = (Pixels::default(), Pixels::default());
        let (mut pcm, mut sound) = (Pcm::default(), Pcm::default());
        let mut output = SmsOutput::for_board(board);
        let mut inspect = Inspect::trace(Trace::default(), TableKind::Exact);
        let overflow = 10 * line + 320 * DOT_TICKS;
        let collision_dot = if board.is_gg() { 16 } else { 12 };
        let collision = 11 * line + collision_dot * DOT_TICKS;
        let edit = 11 * line + 20 * DOT_TICKS;
        for system in [&mut play, &mut exact] {
            system
                .submit_input(Time::md(edit), SmsInput::DebugColour { index: 17, word: 2 })
                .unwrap();
        }
        for cut in [
            2 * Z,
            2 * Z + 1,
            7 * Z,
            18 * Z,
            18 * Z + 1,
            overflow,
            overflow + 1,
            collision,
            collision + 1,
            12 * line,
            board.field_ticks() + 1,
        ] {
            let target = Time::md(cut);
            assert!(matches!(
                play.run_with_sms_output(
                    &mut Play, target, &mut fast_slot, &mut output, &mut pixels, &mut pcm,
                ),
                RunOutcome::Reached(at) if at == target
            ));
            assert!(matches!(
                exact.run_with_sms_output(
                    &mut inspect, target, &mut slow_slot, &mut output, &mut reference, &mut sound,
                ),
                RunOutcome::Reached(at) if at == target
            ));
            assert_eq!(hash(&mut play), hash(&mut exact), "{board:?} at {cut}");
            assert!(pixels.0 == reference.0, "{board:?} at {cut}");
            assert_eq!(pcm.0, sound.0, "{board:?} at {cut}");
            if (overflow..=collision + 1).contains(&cut) {
                let flags = play.machine().vdp.sega().unwrap().peek_status() & 0x60;
                assert_eq!(flags & 0x40 != 0, cut > overflow);
                assert_eq!(flags & 0x20 != 0, cut > collision);
            }
        }
        assert!(pixels.0.contains(&(11, edit, PixelCode(2))));
        assert!(pcm.0.iter().any(|(_, frame)| frame[0] != 0));
        assert_eq!(pcm.0.iter().any(|(_, [l, r])| l != r), board.is_gg());
    }
}

#[test]
fn pal_restore_keeps_bus_irq_pixels_pcm_and_hash_across_the_field_wrap() {
    // At input 97 write attenuation during a high tone. At input 98
    // the PSG stages the byte on a VDP dot edge.
    let mut program = vec![];
    out(&mut program, 0x7f, 0x90);
    program.extend([0x06, 0, 0x03]);
    program.extend([0; 12]);
    out(&mut program, 0x7f, 0x9f);
    program.extend([0x06, 0]); // LD B,0 (7T).
    out(&mut program, 0x7f, 0x90); // T122: CPU write, VDP dot and PSG input coincide.
    program.push(0x76);

    let board = SmsBoard::Sms2ExportPal;
    let cut = 97 * Z + 1;
    let end = 3_211_380 + u64::from(super::LINE_TICKS);
    let compare = |split| {
        let mut system = boot(board, &program);
        let mut recovery = system.slot();
        let mut saved = system.slot();
        let mut output = super::SmsOutput::for_board(board);
        let mut exec =
            crate::Inspect::trace(super::tests::Trace::default(), crate::TableKind::Exact);
        let mut video = Pixels::default();
        let mut pcm = Pcm::default();
        let mut advance = |system: &mut System<Sms>, to, exec: &mut _| {
            assert!(matches!(
                system.run_with_sms_output(
                    exec, Time::md(to), &mut recovery, &mut output, &mut video, &mut pcm,
                ),
                RunOutcome::Reached(at) if at == Time::md(to)
            ));
        };
        let mut trace_mark = 0;
        if split {
            advance(&mut system, cut, &mut exec);
            trace_mark = exec.obs.0.len();
            let audio = &system.machine().audio;
            assert_eq!(audio.psg.view().atten[0], 0);
            assert_ne!(audio.mixer.partial_area(), [0; 2]);
            system.save(&mut saved).unwrap();
        }
        advance(&mut system, end, &mut exec);
        let result = (exec.obs.0, video.0, pcm.0, hash(&mut system));
        (system, saved, result, trace_mark)
    };

    let (_, _, expected, _) = compare(false);
    let (mut restored, mut saved, split, trace_mark) = compare(true);
    assert_eq!(split, expected);
    assert!(expected.0.iter().any(|entry| matches!(entry,
        super::tests::Entry::Apply(crate::sms::bus::VDP_IRQ_RESOURCE, apply)
        if apply.written == 1
    )));
    assert!(expected.0.iter().any(|entry| matches!(entry,
        super::tests::Entry::Event(top_bus::Event::Cycle {
            kind: top_bus::CycleKind::IoWrite, effect, ..
        }) if *effect == 122 * Z
    )));
    assert_eq!(expected.1.last().unwrap().0, 0);
    restored.load(&mut saved).unwrap();
    let mut exec = crate::Inspect::trace(super::tests::Trace::default(), crate::TableKind::Exact);
    let mut video = Pixels::default();
    let mut pcm = Pcm::default();
    let first = usize::try_from(restored.sms_audio_position()).unwrap();
    let mut recovery = restored.slot();
    assert!(matches!(
        restored.run_with_sms_output(
            &mut exec, Time::md(end), &mut recovery, &mut super::SmsOutput::for_board(board),
            &mut video, &mut pcm,
        ),
        RunOutcome::Reached(at) if at == Time::md(end)
    ));
    assert_eq!(exec.obs.0, expected.0[trace_mark..]);
    assert_eq!(
        video.0,
        expected.1[expected.1.partition_point(|pixel| pixel.1 < cut)..]
    );
    assert_eq!(pcm.0, expected.2[first..]);
    assert_eq!(hash(&mut restored), expected.3);
}

fn configured(board: SmsBoard, program: &[u8], enabled: bool) -> System<Sms> {
    System::sms_boot_configured(
        board,
        program.into(),
        None,
        None,
        None,
        enabled,
        core::num::NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn disabled_enhancement_keeps_sms_and_gg_pcm_and_state() {
    for (board, expected) in [
        (SMS, [[1977, 1977], [3514, 3514]]),
        (GG, [[1977, 0], [1757, 1757]]),
    ] {
        let program = stereo_program(0x10, 0x01);
        let mut default = boot(board, &program);
        let mut explicit = configured(board, &program, false);
        let mut pcm = Pcm::default();
        let mut actual = Pcm::default();
        let mut recovery = default.slot();
        let mut explicit_recovery = explicit.slot();
        run(&mut default, &mut recovery, &mut pcm, 6712);
        run(&mut explicit, &mut explicit_recovery, &mut actual, 6712);
        assert!(explicit.machine().audio.enhanced.is_none());
        assert_eq!(default.sms_positional_len(), explicit.sms_positional_len());
        assert_eq!(actual.0, [(0, [0; 2]), (1, expected[0]), (2, expected[1])]);
        assert_eq!(actual.0, pcm.0);
        assert_eq!(hash(&mut explicit), hash(&mut default));
    }
}

#[test]
fn enhanced_state_resumes_at_opening_and_mid_attack_and_echo() {
    let mut program = vec![];
    out(&mut program, 0x06, 0x12);
    out(&mut program, 0x7f, 0xa0);
    out(&mut program, 0x7f, 0x10); // Tone 1 period 256.
    out(&mut program, 0x7f, 0xb6);
    out(&mut program, 0x7f, 0x00); // Continuation loudens tone 1.
    // LD BC,1200; DEC BC; LD A,B; OR C; JR NZ,loop
    program.extend([0x01, 0xb0, 0x04, 0x0b, 0x78, 0xb1, 0x20, 0xfb]);
    out(&mut program, 0x7f, 0xbf);
    program.push(0x76);

    let grid = |index| top_audio::grid_tick(index, TICK_RATE);
    let mut system = configured(GG, &program, true);
    let mut recovery = system.slot();
    let mut file_tools = system.sms_file_tools().unwrap();
    let mut scratch = system.state_scratch();
    let mut baseline = configured(GG, &program, false);
    assert_eq!(
        system.sms_positional_len(),
        baseline.sms_positional_len() + 8935
    );
    let mut baseline_tools = baseline.sms_file_tools().unwrap();

    for (cut, end, frame, side) in [
        (grid(100) + 1, grid(104) + 1, 101, 1),
        (grid(200) + 1500, grid(204) + 1, 201, 1),
        (grid(4700) + 1500, grid(4704) + 1, 4701, 0),
    ] {
        run(&mut system, &mut recovery, &mut Pcm::default(), cut);
        let mut slot = system.slot();
        let mut file = vec![0; file_tools.size_bound()];
        let mut bytes = vec![0; system.sms_positional_len()];
        system.save(&mut slot).unwrap();
        let len = system.sms_save_file(&mut file, &mut file_tools).unwrap();
        system.sms_encode(&mut bytes, &mut scratch).unwrap();

        let original_off = hash(&mut baseline);
        assert!(matches!(
            baseline.sms_load_file(&file[..len], &mut baseline_tools),
            Err(top_state::file::Error::Identity("Enhanced PSG"))
        ));
        assert_eq!(
            baseline.sms_decode(&bytes, &mut baseline.state_scratch()),
            Err(top_state::StateError::IncompatibleOption("Enhanced PSG"))
        );
        // An image from before the last epoch still names the option.
        let mut older = bytes.clone();
        older[10..14].copy_from_slice(&20_u32.to_be_bytes());
        assert_eq!(
            baseline.sms_decode(&older, &mut baseline.state_scratch()),
            Err(top_state::StateError::IncompatibleOption("Enhanced PSG"))
        );
        assert_eq!(hash(&mut baseline), original_off);
        let mut expected = Pcm::default();
        run(&mut system, &mut recovery, &mut expected, end);
        assert!(
            expected
                .0
                .iter()
                .any(|(i, pcm)| *i >= frame && pcm[side] != 0)
        );
        assert!(expected.0.iter().all(|(_, pcm)| pcm[1 - side] == 0));
        let expected_hash = hash(&mut system);

        for form in 0..3 {
            match form {
                0 => system.load(&mut slot).unwrap(),
                1 => system.sms_decode(&bytes, &mut scratch).unwrap(),
                _ => {
                    system.sms_load_file(&file[..len], &mut file_tools).unwrap();
                }
            }
            let mut actual = Pcm::default();
            run(&mut system, &mut recovery, &mut actual, cut + 11);
            run(&mut system, &mut recovery, &mut actual, end - 124);
            run(&mut system, &mut recovery, &mut actual, end);
            assert_eq!(actual.0, expected.0);
            assert_eq!(hash(&mut system), expected_hash);
        }
    }
}

struct Bytes(Vec<u8>);

impl top_state::Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// The Enhanced PSG state as its positional block stores it.
fn enhanced_bytes(system: &System<Sms>) -> Vec<u8> {
    let mut bytes = Bytes(vec![]);
    let effects = system.machine().audio.enhanced.as_deref().unwrap();
    top_state::Pod::put(effects, &mut bytes);
    bytes.0
}

/// PCM intervals since tone 0 was last articulated.
fn tone_0_age(system: &System<Sms>) -> u16 {
    let bytes = enhanced_bytes(system);
    u16::from_le_bytes([bytes[8], bytes[9]])
}

/// Play tone 0 at attenuation 6, then write `value` to `port`.
fn articulation_program(port: u8, value: u8) -> Vec<u8> {
    let mut program = vec![];
    out(&mut program, 0x7f, 0x80);
    out(&mut program, 0x7f, 0x10); // Tone 0 period 256.
    out(&mut program, 0x7f, 0x96);
    // LD BC,400; DEC BC; LD A,B; OR C; JR NZ,loop. About 139 PCM intervals.
    program.extend([0x01, 0x90, 0x01, 0x0b, 0x78, 0xb1, 0x20, 0xfb]);
    out(&mut program, port, value);
    program.push(0x76);
    program
}

#[test]
fn psg_writes_from_every_port_reach_the_enhanced_observer() {
    for board in [SMS, GG] {
        for port in [0x40, 0x41, 0x7e, 0x7f] {
            // A latch byte and a continuation byte loudening by six steps
            // articulate the tone. Two steps do not.
            for (value, articulates) in [(0x90, true), (0x00, true), (0x94, false)] {
                let mut system = configured(board, &articulation_program(port, value), true);
                let mut recovery = system.slot();
                let mut restarts = vec![];
                let mut last = 0;
                for index in 1..=200 {
                    let cut = top_audio::grid_tick(index, TICK_RATE) + 1;
                    run(&mut system, &mut recovery, &mut Pcm::default(), cut);
                    let age = tone_0_age(&system);
                    if last > 100 && age < last {
                        restarts.push(age);
                    }
                    last = age;
                }
                let case = (board, port, value);
                assert_eq!(
                    system.machine().audio.psg.view().atten[0],
                    value & 15,
                    "{case:?}"
                );
                assert_eq!(restarts.len(), usize::from(articulates), "{case:?}");
                assert!(restarts.iter().all(|&age| age <= 1), "{case:?}");
            }
        }
    }
}

#[test]
fn warm_reset_clears_the_enhanced_observer() {
    for board in [SMS, GG] {
        let mut system = configured(board, &articulation_program(0x7f, 0x90), true);
        let mut recovery = system.slot();
        let mut pcm = Pcm::default();
        let mut boot_state = enhanced_bytes(&system);
        let cut = top_audio::grid_tick(100, TICK_RATE) + 1500;
        run(&mut system, &mut recovery, &mut pcm, cut);
        assert!(tone_0_age(&system) > 50);
        system
            .submit_input(Time::md(cut), crate::sms::SmsInput::WarmReset)
            .unwrap();
        run(&mut system, &mut recovery, &mut pcm, cut + 1);
        let mut state = enhanced_bytes(&system);
        // The last byte schedules the next evaluation and follows the PCM phase.
        assert_eq!((boot_state.pop(), state.pop()), (Some(1), Some(0)));
        assert_eq!(state, boot_state);
    }
}

#[test]
fn enhancement_preserves_fm_only_and_tone2_clocked_noise() {
    let render = |board, program: &[u8], enabled| {
        let mut system = configured(board, program, enabled);
        let mut recovery = system.slot();
        let mut pcm = Pcm::default();
        run(&mut system, &mut recovery, &mut pcm, 500_000);
        pcm.0
    };
    let mut noise = vec![];
    for value in [0xc5, 0x00, 0xe7, 0xf0] {
        out(&mut noise, 0x7f, value);
    }
    noise.push(0x76);
    for (board, program) in [(JAPAN, fm_program(1)), (SMS, noise)] {
        let baseline = render(board, &program, false);
        assert!(baseline.iter().any(|(_, frame)| *frame != [0; 2]));
        assert_eq!(render(board, &program, true), baseline);
    }
}

#[test]
fn sms2_delivers_mono_to_both_pcm_sides() {
    let mut system = boot(SMS, &stereo_program(0x10, 0x01));
    let mut recovery = system.slot();
    let mut pcm = Pcm::default();
    run(&mut system, &mut recovery, &mut pcm, 6712);
    assert_eq!(top_audio::grid_tick(2, TICK_RATE), 6711);
    assert_eq!(pcm.0, [(0, [0; 2]), (1, [1977; 2]), (2, [3514; 2])]);
}
