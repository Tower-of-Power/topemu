// SPDX-License-Identifier: MPL-2.0
//! The Pocket as the desktop runs it: the store behind a worker, the writer's
//! jobs pumped every pass of the core loop, and a close that waits for the
//! confirmed images. Project-authored bytes only: the paired reset stub and a
//! tiny guest program, no firmware and no game. Two tests also run the stock
//! BIOS images when `NGP_BIOS_DIR` names a folder that holds them.
use sha1::{Digest, Sha1};
use std::{thread, time::Duration};
use top_core::ngp::persist::ProfileBody;
use top_host_api::{
    AudioSink, Effect, EffectSink, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind,
    MemoryMap, PcmBatch, ResetKind, RunControl, RunOutcome, VideoOut,
    clock::{CivilTime, ClockChoice},
};
use top_runtime::{
    ConsoleOff, NgpDesktop, NgpLaunch, RuntimeSession,
    ngp_desktop::{FIXED_CLOCK, cartridge},
    ngp_store::NgpStore,
};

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
        clock: FIXED_CLOCK,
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
fn the_first_field_of_an_entered_date_is_saved_with_the_hosts_time() {
    let dir = tempfile::tempdir().unwrap();
    let seconds = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    };
    let before = seconds();
    let mut start = launch(cart(0x5a));
    start.clock = ClockChoice::Entered(CivilTime::Y2000);
    let mut desktop = NgpDesktop::open(dir.path(), start).unwrap();
    // The field is confirmed before the core loop polls for the first time.
    field(&mut desktop);
    desktop.commit_durable().unwrap();
    drop(desktop);

    let launch = launch(cart(0x5a));
    let loaded = NgpStore::open(dir.path())
        .unwrap()
        .load(launch.model, launch.cartridge.as_ref())
        .unwrap();
    let (body, _) = ProfileBody::open(&loaded.profile.unwrap()).unwrap();
    assert!((before..=seconds()).contains(&body.anchor));
}

/// A cartridge that stores `$A5` at `$4000`, feeds the watchdog and calls the
/// BIOS shutdown (`SWI 1`, call 0) when `$6F85` asks for it, after clearing
/// `$4000`, so that the next launch starts without the mark. B clears it too.
fn cooperative_cart() -> Vec<u8> {
    let program = [
        0xf1, 0x6f, 0x00, 0x00, 0x4e, // LD (006Fh),4Eh
        0x06, 0x00, // EI 0
        0xf1, 0x00, 0x40, 0x00, 0xa5, // LD (4000h),A5h
        0xf1, 0x6f, 0x00, 0x00, 0x4e, // loop: LD (006Fh),4Eh
        0xc1, 0x82, 0x6f, 0x3f, 0x20, // CP (6F82h),20h: only B is down
        0x6e, 0x05, // JR NZ,+5
        0xf1, 0x00, 0x40, 0x00, 0x00, // LD (4000h),0
        0xc1, 0x85, 0x6f, 0x3f, 0x00, // CP (6F85h),0
        0x66, 0x0a, // JR Z,+10
        0xf1, 0x00, 0x40, 0x00, 0x00, // LD (4000h),0
        0xc7, 0x31, 0x03, 0x00, // LD RW3,0
        0xf9, // SWI 1
        0x68, 0xdc, // JR loop
    ];
    let mut image = cart(0);
    image[64..64 + program.len()].copy_from_slice(&program);
    image
}

/// The default `RetroPad` A bit, which the Pocket reads as its A button.
const PAD_A: u16 = 1 << 8;
/// The same for B.
const PAD_B: u16 = 1;

fn pad(desktop: &mut NgpDesktop, buttons: u16) {
    desktop
        .core()
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad { port: 0, buttons },
        })
        .unwrap();
}

/// Fields until the cartridge runs, tapping A once a second if `answer`.
fn fields_to_cartridge(desktop: &mut NgpDesktop, answer: bool, limit: u64) -> Option<u64> {
    for n in 0..limit {
        if answer && n % 60 == 0 {
            pad(desktop, PAD_A);
        } else if answer && n % 60 == 6 {
            pad(desktop, 0);
        }
        field(desktop);
        desktop.poll_durable();
        if work_ram_first_byte(desktop) == 0xa5 {
            return Some(n);
        }
    }
    None
}

/// #2175: a launch with a stock BIOS and an empty store reaches the setup
/// screens and then the cartridge, and the next launch skips the setup.
fn stock_launch(model: top_content::firmware::ngp::Role, sha1: &str) {
    let Some(folder) = std::env::var_os("NGP_BIOS_DIR") else {
        println!("SKIPPED {sha1}: NGP_BIOS_DIR is not set");
        return;
    };
    let bios = std::fs::read_dir(folder)
        .unwrap()
        .filter_map(|entry| std::fs::read(entry.unwrap().path()).ok())
        .find(|bytes| format!("{:x}", Sha1::digest(bytes)) == sha1)
        .expect("NGP_BIOS_DIR holds the image");
    let start = || NgpLaunch {
        model,
        bios: Some(bios.clone().into()),
        cartridge: Some(cartridge(cooperative_cart())),
        clock: FIXED_CLOCK,
        factory: false,
    };
    let dir = tempfile::tempdir().unwrap();
    let mut desktop = NgpDesktop::open(dir.path(), start()).unwrap();
    let setup = fields_to_cartridge(&mut desktop, true, 3_000);
    assert!(setup.is_some(), "the setup leads to the cartridge");
    for _ in 0..120 {
        field(&mut desktop);
        desktop.poll_durable();
    }
    desktop.finish_console().unwrap();
    assert_eq!(desktop.console_off(), Some(ConsoleOff::PoweredOff));
    drop(desktop);

    let mut again = NgpDesktop::open(dir.path(), start()).unwrap();
    assert_eq!(work_ram_first_byte(&again), 0);
    let direct = fields_to_cartridge(&mut again, false, 1_200);
    assert!(direct.is_some(), "the setup is not asked for again");

    // Nor after the host's reset.
    pad(&mut again, PAD_B);
    for _ in 0..4 {
        field(&mut again);
    }
    pad(&mut again, 0);
    assert_eq!(work_ram_first_byte(&again), 0);
    again
        .core()
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(ResetKind::Soft),
        })
        .unwrap();
    let reset = fields_to_cartridge(&mut again, false, 1_200);
    assert!(reset.is_some(), "a reset keeps the setup");
    println!("{sha1}: fields to the cartridge: {setup:?}, {direct:?}, {reset:?}");
}

#[test]
fn a_stock_color_bios_launches_and_keeps_its_setup() {
    stock_launch(
        top_content::firmware::ngp::Role::Ngpc,
        "edc13192054a59be49c6d55f83b70e2510968e86",
    );
}

#[test]
fn a_stock_monochrome_bios_launches_and_keeps_its_setup() {
    stock_launch(
        top_content::firmware::ngp::Role::Ngp,
        "470781ddb614d4eca11e5a3d8a97be0e04314af6",
    );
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
