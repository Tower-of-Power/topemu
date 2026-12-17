// SPDX-License-Identifier: MPL-2.0
//! Fixed-vsync qualification with the real Atari 2600 session (ADR-0020,
//! output and pacing). The images are project-authored programs that hold a
//! steady field length with one VSYNC pulse per field.
use super::*;
use std::io;
use top_core::a2600::{Config, LINE_TICKS, VideoStandard};
use top_session::{A2600Session, A2600Settings};

const TIMEOUT: Duration = Duration::from_secs(20);

/// Assemble a 4 KiB image whose every field is `lines` scanlines: three
/// VSYNC lines, then `lines - 3` WSYNC strobes in a two-per-pass loop.
fn steady_field_image(lines: u16) -> Box<[u8]> {
    const VSYNC: u8 = 0x00;
    const WSYNC: u8 = 0x02;
    let body = lines - 3;
    let mut code = vec![
        0x78, 0xd8, // SEI, CLD
        0xa9, 0x02, 0x85, VSYNC, // LDA #2, STA VSYNC
        0x85, WSYNC, 0x85, WSYNC, 0x85, WSYNC, // three lines of VSYNC
        0xa9, 0x00, 0x85, VSYNC, // LDA #0, STA VSYNC
    ];
    if body % 2 == 1 {
        code.extend([0x85, WSYNC]);
    }
    code.extend([0xa2, u8::try_from(body / 2).unwrap()]); // LDX #n
    code.extend([0x85, WSYNC, 0x85, WSYNC, 0xca, 0xd0, 0xf9]); // two lines per pass
    code.extend([0x4c, 0x02, 0xf0]); // JMP back to the first VSYNC write
    let mut image = vec![0xea; 4096];
    image[..code.len()].copy_from_slice(&code);
    image[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
    image.into()
}

fn spawn(standard: VideoStandard, lines: u16) -> (Runtime, FrameReceiver) {
    let config = Config {
        standard,
        ..Config::default()
    };
    Runtime::spawn_with(
        VirtualClock::default(),
        None,
        RuntimeOptions::default(),
        move |_| {
            A2600Session::new(
                A2600Settings::new(config),
                steady_field_image(lines),
                None,
                NonZeroU64::MIN,
            )
            .map_err(|error| io::Error::other(format!("{error:?}")))
        },
    )
    .unwrap()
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
    let (runtime, _frames) = spawn(VideoStandard::Ntsc, 262);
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
    let (runtime, _frames) = spawn(VideoStandard::Pal, 312);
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
    let (runtime, _frames) = spawn(VideoStandard::Secam, 312);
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
    let (runtime, _frames) = spawn(VideoStandard::Secam, 262);
    runtime.set_vsync(Some(ratio(50, 1))).unwrap();
    runtime.send(1, Command::Resume).unwrap();
    let status = wait_for(&runtime, |status| status.cut.edge >= 60 * 262 * LINE_TICKS);
    assert!(status.cut.edge >= 60 * 262 * LINE_TICKS, "{status:?}");
    assert_eq!(status.pacing, PacingMode::Timer, "{status:?}");
}
