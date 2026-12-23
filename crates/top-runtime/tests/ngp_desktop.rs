// SPDX-License-Identifier: MPL-2.0
//! The Pocket as the desktop runs it: the store behind a worker, the writer's
//! jobs pumped every pass of the core loop, and a close that waits for the
//! confirmed images. Project-authored bytes only: the paired reset stub and a
//! tiny guest program, no firmware and no game.
use std::{thread, time::Duration};
use top_host_api::{
    AudioSink, Effect, EffectSink, ExecutionPhase, FrameOutputs, MemoryMap, PcmBatch, RunControl,
    RunOutcome, VideoOut,
};
use top_runtime::{
    ConsoleOff, NgpDesktop, NgpLaunch, RuntimeSession,
    ngp_desktop::{FIXED_CALENDAR, cartridge},
};
use top_session::NgpRtcChoice;

const BIOS_LEN: usize = 0x1_0000;

/// The paired reset stub of the synthetic fixtures. It sets up the stack and
/// the interrupt table, clears the first work RAM byte and starts the cartridge.
fn bios() -> Vec<u8> {
    let mut bios = vec![0xff; BIOS_LEN];
    let reset = [
        6, 7, 0x47, 0, 0x6c, 0, 0, 0x08, 0x3c, 0x20, 0x08, 0x3d, 0xff, 0x08, 0x3e, 0x80, 0x08,
        0x3f, 0x7f, 0x08, 0x5c, 0xff, 0x08, 0x5d, 0xff, 0x08, 0x68, 0x17, 0x08, 0x69, 0x17, 0x08,
        0x6a, 0x10, 0xf1, 0, 0x40, 0, 0, 0xe2, 0x1c, 0, 0x20, 0x20, 0xb0, 0xd8,
    ];
    bios[..reset.len()].copy_from_slice(&reset);
    bios[0xff00..0xff04].copy_from_slice(&[0, 0, 0xff, 0]);
    bios
}

/// A licensed colour cartridge whose program stores `value` at `$4000` and
/// loops.
fn cart(value: u8) -> Vec<u8> {
    let mut cart = vec![0xff; 0x8_0000];
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU GAME1");
    let program = [0xf1, 0, 0x40, 0, value, 0x68, 0xfe];
    cart[64..64 + program.len()].copy_from_slice(&program);
    cart
}

fn launch(image: Vec<u8>) -> NgpLaunch {
    NgpLaunch {
        model: top_content::firmware::ngp::Role::Ngpc,
        bios: Some(bios().into()),
        cartridge: Some(cartridge(image)),
        rtc: NgpRtcChoice::Fixed(FIXED_CALENDAR),
        factory: false,
    }
}

struct Mute;

impl AudioSink for Mute {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

struct Discard;

impl EffectSink for Discard {
    fn stage(&mut self, _: Effect) {}
}

/// One retained field, as the core loop runs it.
fn field(desktop: &mut NgpDesktop) {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Mute,
        effects: &mut Discard,
    };
    let outcome = desktop.core().run_frame(
        RunControl {
            video: false,
            audio: false,
            audio_never_needed: true,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    );
    assert_eq!(outcome, RunOutcome::FrameDone);
}

fn work_ram_first_byte(desktop: &NgpDesktop) -> u8 {
    desktop.session().view(0).expect("work RAM")[0]
}

#[test]
fn a_close_the_guest_ignores_ends_abruptly_and_keeps_the_confirmed_profile() {
    let dir = tempfile::tempdir().unwrap();
    let mut desktop = NgpDesktop::open(dir.path(), launch(cart(0xa5))).unwrap();
    assert_eq!(work_ram_first_byte(&desktop), 0, "a virgin console");
    for _ in 0..4 {
        field(&mut desktop);
        desktop.poll_durable();
    }
    assert_eq!(work_ram_first_byte(&desktop), 0xa5);
    assert_eq!(desktop.console_off(), None, "the game is still running");

    // Quitting presses Power; this guest never shuts down, so the close ends
    // when its budget is spent and the last confirmed images stand.
    desktop.finish_console().unwrap();
    assert_eq!(desktop.console_off(), Some(ConsoleOff::Abrupt));
    assert_eq!(desktop.console_off(), None, "reported once");
    drop(desktop);

    let again = NgpDesktop::open(dir.path(), launch(cart(0xa5))).unwrap();
    assert_eq!(
        work_ram_first_byte(&again),
        0xa5,
        "the profile was durable before the close"
    );
}

#[test]
fn a_hold_waits_for_the_confirmed_images_and_the_game_keeps_running() {
    let dir = tempfile::tempdir().unwrap();
    let mut desktop = NgpDesktop::open(dir.path(), launch(cart(0x5a))).unwrap();
    for _ in 0..4 {
        field(&mut desktop);
    }
    desktop.commit_durable().unwrap();
    // The images are in the store while the game is still the live session.
    let manifest = dir.path().join("ngp-saves.manifest");
    for _ in 0..50 {
        if manifest.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(manifest.exists(), "the hold published the profile");
    field(&mut desktop);
    assert_eq!(desktop.console_off(), None);
}

#[test]
fn the_desktop_session_applies_ram_cheats() {
    let dir = tempfile::tempdir().unwrap();
    let codes = top_cheats::Patches::from_patches([top_cheats::Patch::RamByte {
        address: 0x4010,
        value: 0x5a,
    }]);
    let mut desktop = NgpDesktop::open(dir.path(), launch(cart(0xa5))).unwrap();
    assert!(desktop.set_cheats(codes).ram);
    field(&mut desktop);
    field(&mut desktop);
    assert_eq!(desktop.session().view(0).expect("work RAM")[0x10], 0x5a);
}
