// SPDX-License-Identifier: MPL-2.0
//! Optional Atari XEGS stock boot. Provide raw firmware files in
//! `TOP_A8_FIRMWARE_DIR`. File selection uses SHA-1.

use core::{num::NonZeroU64, ops::RangeInclusive};
use std::{
    env, fs,
    io::{self, Write},
    path::Path,
};

use sha1::{Digest, Sha1};
use top_bus::{
    Apply, CycleKind, Event, Flow, Observer, ProbeEvent,
    av::{FrameSink, PixelCode, Span},
};
use top_cart::a8::{Scheme, resolve};
use top_core::{Inspect, Play, Rewind, RunOutcome, System, TableKind};
use top_machine_a8::{A8, A8Ext, Boot, Config, MissingGameRom, Region, RomImages};
use top_time::Time;

const FIRMWARE: &str = "TOP_A8_FIRMWARE_DIR";
const COMBINED_SHA1: &str = "0e0625ab2473f8431640df3ac8af61925760b9b9";
const OS_SHA1: &str = "decde89fbae90adb591ad2fc553d35f49030c129";
const BASIC_SHA1: &str = "3693c9cb9bf3b41bae1150f7a8264992468fc8c0";
const GAME_SHA1: &str = "a107db7f16a1129cf9d933c9cf4f013b068c9e82";

fn find_image(directory: &Path, sha1: &str, len: u64) -> Option<Vec<u8>> {
    for entry in fs::read_dir(directory).expect("read firmware directory") {
        let path = entry.expect("firmware directory entry").path();
        if path.is_file() && fs::metadata(&path).expect("firmware metadata").len() == len {
            let bytes = fs::read(path).expect("read candidate firmware");
            if format!("{:x}", Sha1::digest(&bytes)) == sha1 {
                return Some(bytes);
            }
        }
    }
    None
}

fn images(directory: &Path) -> RomImages {
    if let Some(combined) = find_image(directory, COMBINED_SHA1, 0x8000) {
        return RomImages {
            game: Some(combined[..0x2000].into()),
            basic: Some(combined[0x2000..0x4000].into()),
            os: Some(combined[0x4000..].into()),
        };
    }
    let required = |sha1, len| {
        find_image(directory, sha1, len).unwrap_or_else(|| {
            panic!("{FIRMWARE} does not contain a {len}-byte file with SHA-1 {sha1}")
        })
    };
    RomImages {
        os: Some(required(OS_SHA1, 0x4000).into()),
        basic: Some(required(BASIC_SHA1, 0x2000).into()),
        game: Some(required(GAME_SHA1, 0x2000).into()),
    }
}

struct EntryProbe {
    range: RangeInclusive<u32>,
    fetched: bool,
}

impl Observer for EntryProbe {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<()> {
        if let ProbeEvent::After {
            addr,
            kind: CycleKind::Fetch,
            ..
        } = event
        {
            self.fetched |= self.range.contains(addr);
        }
        Flow::Continue
    }
}

impl Rewind for EntryProbe {
    type Mark = bool;

    fn mark(&mut self) -> bool {
        self.fetched
    }

    fn rewind(&mut self, fetched: &bool) {
        self.fetched = *fetched;
    }
}

#[derive(Default)]
struct Screen {
    first_colour: Option<u32>,
    varied: bool,
    rows: u16,
    last_row: Option<u16>,
}

impl FrameSink for Screen {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        for code in codes {
            if code.0 & PixelCode::SOURCE_BLANK != 0 {
                continue;
            }
            if self.last_row != Some(span.raster) {
                self.last_row = Some(span.raster);
                self.rows += 1;
            }
            let colour = code.0 & 0x0fff;
            self.varied |= colour != *self.first_colour.get_or_insert(colour);
        }
    }
}

fn boot_to_window(
    images: RomImages,
    boot: Boot,
    instance: NonZeroU64,
    window: RangeInclusive<u16>,
) -> System<A8> {
    let config = Config {
        boot,
        ..Config::default()
    };
    let system = A8::power_on(config, images, instance).unwrap();
    run_to_window(system, window)
}

fn run_to_window(mut system: System<A8>, window: RangeInclusive<u16>) -> System<A8> {
    let mut slot = system.slot();
    let probe = EntryProbe {
        range: u32::from(*window.start())..=u32::from(*window.end()),
        fetched: false,
    };
    let mut inspect = Inspect::trace(probe, TableKind::Exact);
    let second = system.machine().profile().video().ticks_per_second();
    for elapsed in 1..=12 {
        let target = Time::md(elapsed * second);
        assert!(
            matches!(system.run_until(&mut inspect, target, &mut slot), RunOutcome::Reached(cut) if cut == target)
        );
        if inspect.obs.fetched {
            return system;
        }
    }
    panic!("the stock firmware did not execute from {window:x?}");
}

fn assert_screen(system: &mut System<A8>) {
    let mut slot = system.slot();
    let first_cut = system.a8_field_target().unwrap().target;
    assert!(
        matches!(system.run_until(&mut Play, first_cut, &mut slot), RunOutcome::Reached(cut) if cut == first_cut)
    );
    for _ in 0..60 {
        let field = system.a8_field_target().unwrap();
        let mut screen = Screen::default();
        assert!(matches!(
            system.run_a8_with_output(&mut Play, field.target, &mut slot, &mut screen),
            RunOutcome::Reached(cut) if cut == field.target
        ));
        if screen.varied && screen.rows >= 8 && system.a8_field_info(field).unwrap().complete {
            return;
        }
    }
    panic!("no aligned screen with nonblank rows and varied pixels after entering firmware");
}

/// The firmware in `TOP_A8_FIRMWARE_DIR`, or a printed SKIP.
fn stock_images() -> Option<RomImages> {
    let Some(directory) = env::var_os(FIRMWARE) else {
        // Written to the handle, because the test harness hides `eprintln!` of a passing test.
        let mut stderr = io::stderr();
        writeln!(stderr, "SKIP Atari XEGS stock boot: set {FIRMWARE} to the directory holding combined XEGS firmware ({COMBINED_SHA1}) or its OS, BASIC and game slices").unwrap();
        return None;
    };
    Some(images(Path::new(&directory)))
}

#[test]
fn stock_xegs_reaches_the_builtin_screen_and_self_test() {
    let Some(images) = stock_images() else {
        return;
    };

    let mut game = boot_to_window(images.clone(), Boot::Game, NonZeroU64::MIN, 0xa000..=0xbfff);
    assert_eq!(
        game.machine().peek(game.cut().edge, 0xa000).region,
        Region::Game(0)
    );
    assert_screen(&mut game);

    let mut test = boot_to_window(
        images,
        Boot::BasicOff,
        NonZeroU64::new(2).unwrap(),
        0x5000..=0x57ff,
    );
    assert_eq!(
        test.machine().peek(test.cut().edge, 0x5000).region,
        Region::SelfTest(0x1000)
    );
    assert_screen(&mut test);
}

#[test]
fn stock_xegs_starts_basic_or_a_cartridge_without_the_builtin_game() {
    let Some(mut images) = stock_images() else {
        return;
    };
    images.game = None;

    let basic = boot_to_window(
        images.clone(),
        Boot::Basic,
        NonZeroU64::new(3).unwrap(),
        0xa000..=0xbfff,
    );
    assert_eq!(basic.machine().warning(), Some(MissingGameRom));
    assert_eq!(
        basic.machine().peek(basic.cut().edge, 0xa000).region,
        Region::Basic(0)
    );

    // The firmware calls the start address of a cartridge with $BFFC clear
    // and bit 2 of $BFFD set, after it calls the initialization address.
    let mut bytes = vec![0xea; 0x2000];
    bytes[..3].copy_from_slice(&[0x4c, 0x00, 0xa0]); // Loop at $A000.
    bytes[0x10] = 0x60; // Initialization returns.
    bytes[0x1ffa..].copy_from_slice(&[0x00, 0xa0, 0x00, 0x04, 0x10, 0xa0]);
    let cart = resolve(&bytes, Some(Scheme::Standard8.cart_type()), &[]).unwrap();
    let system = A8::power_on_with_cartridge(
        Config::default(),
        images,
        &cart,
        NonZeroU64::new(4).unwrap(),
    )
    .unwrap();
    let system = run_to_window(system, 0xa000..=0xa002);
    assert_eq!(system.machine().warning(), Some(MissingGameRom));
    assert!(matches!(
        system.machine().peek(system.cut().edge, 0xa000).region,
        Region::Cartridge(_)
    ));
}
