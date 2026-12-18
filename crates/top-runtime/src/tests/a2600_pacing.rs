// SPDX-License-Identifier: MPL-2.0
//! Fixed-vsync qualification with the real Atari 2600 session (ADR-0020,
//! output and pacing). The images are project-authored programs that hold a
//! steady field length with one VSYNC pulse per field.
use super::*;
use std::io;
use top_core::a2600::{Config, LINE_TICKS, VideoStandard};
use top_session::{A2600Session, A2600Settings};

const TIMEOUT: Duration = Duration::from_secs(20);

/// How a program's fields depart from a steady length.
#[derive(Clone, Copy)]
enum Wobble {
    /// Every field is the same length and falls at the same position.
    Steady,
    /// The VSYNC fall alternates by one CPU cycle, three colour clocks (135
    /// ticks), from field to field. The length of a field stays `lines` on
    /// average, and the pulse stays qualified.
    Fall,
    /// Every other field has one more scanline: 262 and 263, say.
    Line,
}

/// Assemble a 4 KiB image whose fields are `lines` scanlines: three VSYNC
/// lines, then `lines - 3` WSYNC strobes in a two-per-pass loop. `wobble`
/// adds a parity test of the RIOT RAM byte at `$80`, bumped once per field.
fn field_image(lines: u16, wobble: Wobble) -> Box<[u8]> {
    const VSYNC: u8 = 0x00;
    const WSYNC: u8 = 0x02;
    let body = lines - 3;
    let mut code = vec![
        0x78, 0xd8, // SEI, CLD
        0xa9, 0x02, 0x85, VSYNC, // LDA #2, STA VSYNC
        0x85, WSYNC, 0x85, WSYNC, 0x85, WSYNC, // three lines of VSYNC
    ];
    if matches!(wobble, Wobble::Fall) {
        // INC $80, LDA $80, AND #1, BNE +1, NOP: three cycles when the
        // branch is taken and four when it falls through to the NOP.
        code.extend([0xe6, 0x80, 0xa5, 0x80, 0x29, 0x01, 0xd0, 0x01, 0xea]);
    }
    code.extend([0xa9, 0x00, 0x85, VSYNC]); // LDA #0, STA VSYNC: the fall
    if body % 2 == 1 {
        code.extend([0x85, WSYNC]);
    }
    code.extend([0xa2, u8::try_from(body / 2).unwrap()]); // LDX #n
    code.extend([0x85, WSYNC, 0x85, WSYNC, 0xca, 0xd0, 0xf9]); // two lines per pass
    if matches!(wobble, Wobble::Line) {
        // INC $80, LDA $80, AND #1, BEQ +2, STA WSYNC: one more line on an
        // odd count.
        code.extend([0xe6, 0x80, 0xa5, 0x80, 0x29, 0x01, 0xf0, 0x02, 0x85, WSYNC]);
    }
    code.extend([0x4c, 0x02, 0xf0]); // JMP back to the LDA #2 that starts the next pulse
    image(&code)
}

/// A program that halts the CPU: no VSYNC ever, so every field ends at the
/// 675-line ceiling.
fn jammed_image() -> Box<[u8]> {
    image(&[0x02])
}

fn image(code: &[u8]) -> Box<[u8]> {
    let mut image = vec![0xea; 4096];
    image[..code.len()].copy_from_slice(code);
    image[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
    image.into()
}

fn config(standard: VideoStandard) -> Config {
    Config {
        standard,
        ..Config::default()
    }
}

fn spawn(standard: VideoStandard, image: Box<[u8]>) -> (Runtime, FrameReceiver) {
    Runtime::spawn_with(
        VirtualClock::default(),
        None,
        RuntimeOptions::default(),
        move |_| {
            A2600Session::new(
                A2600Settings::new(config(standard)),
                image,
                None,
                NonZeroU64::MIN,
            )
            .map_err(|error| io::Error::other(format!("{error:?}")))
        },
    )
    .unwrap()
}

struct Quiet;

impl AudioSink for Quiet {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Quiet {
    fn stage(&mut self, _: Effect) {}
}

/// The length in ticks of each of `fields` consecutive fields the session
/// completes, as the runtime's cadence window sees them.
fn field_ticks(standard: VideoStandard, image: Box<[u8]>, fields: usize) -> Vec<u64> {
    let mut session = A2600Session::new(
        A2600Settings::new(config(standard)),
        image,
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    (0..fields)
        .map(|_| {
            let outcome = {
                let mut out = FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut Quiet,
                    effects: &mut Quiet,
                };
                session.run_frame(
                    RunControl {
                        video: false,
                        audio: false,
                        audio_never_needed: false,
                        phase: ExecutionPhase::Retained,
                    },
                    &mut out,
                )
            };
            assert_eq!(outcome, RunOutcome::FrameDone);
            let field = session.take_last_field().unwrap();
            field.end.edge - field.start.edge
        })
        .collect()
}

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

/// Wait for the status to satisfy `done`, or the timeout.
fn wait_for(runtime: &Runtime, done: impl Fn(&Status) -> bool) -> Status {
    let start = std::time::Instant::now();
    loop {
        let status = runtime.status();
        if done(&status) || start.elapsed() > TIMEOUT {
            return status;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn the_ntsc_image_has_a_steady_cadence_that_locks_to_a_60_hz_display() {
    let (runtime, _frames) = spawn(VideoStandard::Ntsc, field_image(262, Wobble::Steady));
    let declared = runtime.status().content_rate.unwrap();
    // 262 lines of 10,260 ticks on the NTSC console clock: 59.923 Hz.
    assert_eq!(
        u128::from(declared.numerator) * u128::from(10_260_u64 * 262),
        u128::from(declared.denominator.get()) * u128::from(161_079_525_u64)
    );
    runtime.set_vsync(Some(ratio(60, 1))).unwrap();
    runtime.send(1, Command::Resume).unwrap();
    let status = wait_for(&runtime, |status| status.pacing == PacingMode::Vsync);
    assert_eq!(status.pacing, PacingMode::Vsync, "{status:?}");
    // Parked on the first present, after a full window of qualified fields
    // (the partial field from power-on does not count).
    let fields = status.cut.edge / (262 * LINE_TICKS);
    assert!((16..=19).contains(&fields), "{fields} fields");
}

#[test]
fn the_pal_image_never_locks_to_a_50_hz_display_and_the_timer_paces_it() {
    // 312 lines on the PAL clock run at 49.86 Hz: 0.279 % off 50 Hz.
    let (runtime, _frames) = spawn(VideoStandard::Pal, field_image(312, Wobble::Steady));
    runtime.set_vsync(Some(ratio(50, 1))).unwrap();
    runtime.send(1, Command::Resume).unwrap();
    let status = wait_for(&runtime, |status| status.cut.edge >= 60 * 312 * LINE_TICKS);
    assert!(status.cut.edge >= 60 * 312 * LINE_TICKS, "{status:?}");
    assert_eq!(status.pacing, PacingMode::Timer, "{status:?}");
    assert_eq!(status.slips, 0);
}

#[test]
fn the_secam_image_locks_to_a_50_hz_display() {
    // SECAM 312 lines fit 50 Hz at 0.160 %.
    let (runtime, _frames) = spawn(VideoStandard::Secam, field_image(312, Wobble::Steady));
    runtime.set_vsync(Some(ratio(50, 1))).unwrap();
    runtime.send(1, Command::Resume).unwrap();
    let status = wait_for(&runtime, |status| status.pacing == PacingMode::Vsync);
    assert_eq!(status.pacing, PacingMode::Vsync, "{status:?}");
}

#[test]
fn a_field_far_from_the_declared_length_never_locks() {
    // The program runs 262 lines against a declared 312: the length test
    // fails on every field, so the lock never forms even on a display that
    // suits the declared rate.
    let (runtime, _frames) = spawn(VideoStandard::Secam, field_image(262, Wobble::Steady));
    runtime.set_vsync(Some(ratio(50, 1))).unwrap();
    runtime.send(1, Command::Resume).unwrap();
    let status = wait_for(&runtime, |status| status.cut.edge >= 60 * 262 * LINE_TICKS);
    assert!(status.cut.edge >= 60 * 262 * LINE_TICKS, "{status:?}");
    assert_eq!(status.pacing, PacingMode::Timer, "{status:?}");
}

#[test]
fn a_262_line_guest_alternating_the_fall_by_three_colour_clocks_still_locks() {
    const NOMINAL: u64 = 262 * LINE_TICKS;
    // The program really does move the fall by one CPU cycle each field.
    let ticks = field_ticks(VideoStandard::Ntsc, field_image(262, Wobble::Fall), 12);
    for pair in ticks[2..].windows(2) {
        assert_eq!(pair[0].abs_diff(NOMINAL), 135, "{ticks:?}");
        assert_eq!(pair[1].abs_diff(NOMINAL), 135, "{ticks:?}");
        assert_ne!(pair[0], pair[1], "{ticks:?}");
    }
    // Each field sits inside the half-line tolerance and the window sums to
    // exactly sixteen nominal fields, so the lock forms as for a steady one.
    let (runtime, _frames) = spawn(VideoStandard::Ntsc, field_image(262, Wobble::Fall));
    runtime.set_vsync(Some(ratio(60, 1))).unwrap();
    runtime.send(1, Command::Resume).unwrap();
    let status = wait_for(&runtime, |status| status.pacing == PacingMode::Vsync);
    assert_eq!(status.pacing, PacingMode::Vsync, "{status:?}");
    let fields = status.cut.edge / NOMINAL;
    assert!((16..=19).contains(&fields), "{fields} fields");
}

#[test]
fn a_fixed_263_line_guest_and_a_262_263_alternation_stay_on_the_timer() {
    // 263 lines against a declared 262 miss the length test on every field.
    // The 262/263 alternation misses on every other field, so a window of
    // sixteen qualified fields never forms.
    for (wobble, lines) in [(Wobble::Steady, 263), (Wobble::Line, 262)] {
        let (runtime, _frames) = spawn(VideoStandard::Ntsc, field_image(lines, wobble));
        runtime.set_vsync(Some(ratio(60, 1))).unwrap();
        runtime.send(1, Command::Resume).unwrap();
        let target = 60 * 263 * LINE_TICKS;
        let status = wait_for(&runtime, |status| status.cut.edge >= target);
        assert!(status.cut.edge >= target, "{status:?}");
        assert_eq!(status.pacing, PacingMode::Timer, "{status:?}");
        assert_eq!(status.slips, 0, "the timer paces the actual cut edges");
    }
    // The alternation is exactly one line from field to field.
    let ticks = field_ticks(VideoStandard::Ntsc, field_image(262, Wobble::Line), 12);
    for pair in ticks[2..].windows(2) {
        assert_eq!(pair[0].abs_diff(pair[1]), LINE_TICKS, "{ticks:?}");
    }
}

#[test]
fn repeated_forced_cuts_never_lock_and_the_timer_follows_the_actual_edges() {
    // A program without VSYNC is cut at the 675-line ceiling, again and
    // again. Those fields are unaligned, so they never qualify.
    for (standard, refresh) in [
        (VideoStandard::Ntsc, ratio(60, 1)),
        (VideoStandard::Secam, ratio(50, 1)),
    ] {
        let (runtime, _frames) = spawn(standard, jammed_image());
        runtime.set_vsync(Some(refresh)).unwrap();
        runtime.send(1, Command::Resume).unwrap();
        let target = 24 * 675 * LINE_TICKS;
        let status = wait_for(&runtime, |status| status.cut.edge >= target);
        assert!(status.cut.edge >= target, "{status:?}");
        assert_eq!(status.pacing, PacingMode::Timer, "{status:?}");
        assert_eq!(status.slips, 0, "{status:?}");
        // The ring never holds more than its capacity.
        assert!(status.audio.fill <= status.audio.capacity, "{status:?}");
    }
}

/// Run `fields` fields of a scripted fixed-vsync session on the timer. A
/// field with a `stall` costs that much host time. Returns the final status
/// and the digest of every field.
fn scripted(fields: u64, stall: Option<(u64, Duration)>) -> (Status, Vec<u64>) {
    let rig = Rig::fixed_vsync();
    rig.command(Command::Resume);
    for field in 0..fields {
        let cost = match stall {
            Some((at, cost)) if at == field => cost,
            _ => Duration::ZERO,
        };
        rig.run(field, cost);
    }
    assert_eq!(rig.entered.recv().unwrap(), fields);
    let digests = rig.digests.lock().unwrap().clone();
    (rig.runtime.status(), digests)
}

#[test]
fn a_host_stall_over_fifty_milliseconds_re_anchors_and_leaves_the_guest_alone() {
    const FIELDS: u64 = 40;
    let (steady, baseline) = scripted(FIELDS, None);
    assert_eq!(steady.slips, 0, "{steady:?}");
    assert_eq!(baseline.len(), usize::try_from(FIELDS).unwrap());
    // 80 ms is over the 50 ms limit even after the field's own period.
    let (stalled, digests) = scripted(FIELDS, Some((20, Duration::from_millis(80))));
    assert_eq!(stalled.slips, 1, "{stalled:?}");
    assert_eq!(stalled.pacing, PacingMode::Timer);
    assert!(stalled.audio.fill <= stalled.audio.capacity, "{stalled:?}");
    // The stall costs host time only: guest time and PCM are the same
    // fields, and so is the run of a session that reports no cadence.
    assert_eq!(stalled.cut, steady.cut);
    assert_eq!(digests, baseline);
    // A stall under the limit is absorbed by the next deadline.
    let (short, digests) = scripted(FIELDS, Some((20, Duration::from_millis(40))));
    assert_eq!(short.slips, 0, "{short:?}");
    assert_eq!(digests, baseline);
}

#[test]
fn pacing_disabled_and_cadence_reports_leave_the_digests_identical() {
    const FIELDS: u64 = 40;
    let (_, baseline) = scripted(FIELDS, None);
    // The same script on a session that declares no variable cadence.
    let plain = Rig::new();
    plain.command(Command::Resume);
    for field in 0..FIELDS {
        plain.run(field, Duration::ZERO);
    }
    assert_eq!(plain.entered.recv().unwrap(), FIELDS);
    assert_eq!(*plain.digests.lock().unwrap(), baseline);
    // Reports that break the window every field change pacing, not the guest.
    let broken = Rig::fixed_vsync();
    broken.runtime.set_vsync(Some(ratio(60, 1))).unwrap();
    broken.command(Command::Resume);
    for field in 0..FIELDS {
        *broken.cadence.lock().unwrap() = FieldCadence {
            ticks: if field % 2 == 0 { 2 * FIELD } else { FIELD },
            aligned: field % 3 != 0,
        };
        broken.run(field, Duration::ZERO);
    }
    assert_eq!(broken.entered.recv().unwrap(), FIELDS);
    assert_eq!(broken.runtime.status().pacing, PacingMode::Timer);
    assert_eq!(*broken.digests.lock().unwrap(), baseline);
}
