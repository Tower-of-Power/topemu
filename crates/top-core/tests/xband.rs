// SPDX-License-Identifier: MPL-2.0
//! Opt-in regression using the private retail pair described in `crates/top-cart/src/xband.rs`.
//! The modem image alone (`TOP_XBAND_ROM`) also pins the assembled pair's File
//! and picture with an authored game (ADR-0041 §4, second worked example).
#[path = "support/md_picture.rs"]
mod md_picture;

use md_picture::Picture;
use std::{env, num::NonZeroU64};
use top_bus::CycleKind;
use top_core::{
    Apply, Board, Event, Exec, Flow, Inspect, Md, MdOptions, MdOutput, Observer, Play, ProbeEvent,
    Rewind, RunOutcome, System, TableKind, Time, buttons,
    cartridge::{Format, Image},
};

fn mounted() -> Option<System<Md>> {
    let (Some(modem), Some(game)) = (
        env::var_os("TOP_XBAND_ROM"),
        env::var_os("TOP_XBAND_GAME_ROM"),
    ) else {
        return None;
    };
    let load = |path| Image::load(&std::fs::read(path).unwrap(), Format::Auto).unwrap();
    Some(
        System::load_xband(
            Board::EARLY_NTSC,
            load(modem),
            load(game),
            Box::new([]),
            MdOptions::default(),
            NonZeroU64::MIN,
        )
        .unwrap(),
    )
}

fn pulse(md: &mut System<Md>, at: u64, button: u16) {
    md.submit_input(
        Time::md(at),
        top_io::PortId::One,
        top_io::Event::Pad(button),
    )
    .unwrap();
    md.submit_input(
        Time::md(at + 22_000_000),
        top_io::PortId::One,
        top_io::Event::Pad(0),
    )
    .unwrap();
}

#[derive(Clone, Copy, Default)]
struct MenuReads {
    items: u8,
    phone_line_error: bool,
}

impl Rewind for MenuReads {
    type Mark = Self;
    fn mark(&mut self) -> Self {
        *self
    }
    fn rewind(&mut self, mark: &Self) {
        *self = *mark;
    }
}

impl Observer for MenuReads {
    type Reason = ();
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = top_core::bus_probes::NONE;

    fn event(&mut self, master: u8, event: &Event) {
        if master != 0 {
            return;
        }
        let Event::Cycle {
            addr,
            kind: CycleKind::Read,
            ..
        } = *event
        else {
            return;
        };
        // These are reads of the labels by the menu renderer, and of the
        // phone-line error resource by the registration dialog (`crates/top-cart/src/xband.rs`, behaviour note 15).
        match addr & 0xff_ffff {
            0x26_4310..=0x26_4318 => self.items |= 1, // Challenge
            0x26_434a..=0x26_4354 => self.items |= 2, // Player List
            0x26_432e..=0x26_4334 => self.items |= 4, // Mailbox
            0x24_e858..=0x24_e85a => self.phone_line_error = true,
            _ => {}
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

fn run_to<X: Exec>(md: &mut System<Md>, exec: &mut X, million_ticks: u64)
where
    X::Obs: Rewind,
{
    let target = Time::md(million_ticks * 1_000_000);
    let reached = md.run_until(exec, target, &mut md.slot());
    assert!(matches!(reached, RunOutcome::Reached(at) if at == target));
}

#[test]
#[ignore = "requires TOP_XBAND_ROM and TOP_XBAND_GAME_ROM"]
fn xband_mortal_kombat_offline_menu() {
    let Some(mut md) = mounted() else {
        eprintln!("skipped: supply the private images with TOP_XBAND_ROM and TOP_XBAND_GAME_ROM");
        return;
    };

    // From blank SRAM, enter the first slot and create a local player with
    // the pad alone. Timings are in millions of reference ticks.
    for (time, button) in [
        (1280, buttons::A),
        (1900, buttons::A),
        (2250, buttons::A),
        (2500, buttons::DOWN),
        (2540, buttons::A),
        (2580, buttons::RIGHT),
        (2620, buttons::A),
        (2660, buttons::RIGHT),
        (2700, buttons::A),
        (2740, buttons::START),
        (3050, buttons::DOWN),
        (3090, buttons::DOWN),
        (3130, buttons::LEFT),
        (3170, buttons::LEFT),
        (3210, buttons::LEFT),
        (3250, buttons::A),
    ]
    .into_iter()
    .chain((3540..4100).step_by(40).map(|time| (time, buttons::RIGHT)))
    .chain([
        (4100, buttons::A),
        (4400, buttons::A),
        (4670, buttons::A),
        (5220, buttons::A),
    ]) {
        pulse(&mut md, time * 1_000_000, button);
        run_to(&mut md, &mut Play, time + 23);
    }
    assert!(
        md.take_xband_offline_firing(),
        "modem initialization never read status"
    );

    let mut trace = Inspect::trace(MenuReads::default(), TableKind::Fast);
    pulse(&mut md, 5_620_000_000, buttons::A);
    run_to(&mut md, &mut trace, 6280);
    assert_eq!(trace.obs.items, 7, "the XBAND main menu did not open");

    for (time, button) in [
        (6350, buttons::A),
        (6770, buttons::LEFT),
        (6820, buttons::A),
    ] {
        pulse(&mut md, time * 1_000_000, button);
    }
    run_to(&mut md, &mut trace, 8400);
    assert!(
        trace.obs.phone_line_error,
        "registration did not reach the no-line dialog"
    );
}

/// Fields of the modem's own boot, before any input.
const BOOT_FIELDS: u64 = 240;

#[test]
fn xband_authored_game_file_and_boot_picture() {
    let Some(path) = env::var_os("TOP_XBAND_ROM") else {
        eprintln!("skipped: supply the private modem image with TOP_XBAND_ROM");
        return;
    };
    let mut game = md_picture::program(0);
    // Battery RAM on the game's own board: 16 odd bytes at $200001.
    game[0x1b0..0x1b4].copy_from_slice(b"RA\xf8\x20");
    game[0x1b4..0x1b8].copy_from_slice(&0x20_0001_u32.to_be_bytes());
    game[0x1b8..0x1bc].copy_from_slice(&0x20_001f_u32.to_be_bytes());
    let mut md = System::load_xband(
        Board::EARLY_NTSC,
        Image::load(&std::fs::read(path).unwrap(), Format::Auto).unwrap(),
        Image::from_raw(game.into()),
        Box::new([]),
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    let game_save = md.xband_game_save().expect("the game keeps its save").len();
    let modem_save = md.export_save().unwrap().len();

    let mut slot = md.slot();
    let mut staging = MdOutput::default();
    let picture = Picture::capture(BOOT_FIELDS, |index, writer| {
        let interval = md.predict_field().unwrap();
        let cut = Time::md(interval.end);
        let outcome = md.run_with_output(&mut Play, cut, &mut slot, &mut staging, writer, &mut ());
        assert_eq!(outcome, RunOutcome::Reached(cut));
        md.field_info(index, interval)
    });
    let mut tools = md.file_tools(0).unwrap();
    let mut file = vec![0; tools.size_bound()];
    let len = md.save_file(&mut file, &mut tools).unwrap();
    let rows = [
        format!("saves modem={modem_save} game={game_save}"),
        format!(
            "identity {:032x}",
            u128::from_be_bytes(md.configuration_fingerprint())
        ),
        format!("file {:016x}", top_state::xxh64(0, &file[..len])),
        format!("picture {}", picture.row()),
        format!("last field codes {}", picture.codes.len()),
    ];
    let expected = [
        "saves modem=65536 game=16",
        "identity 9c213e704648fdcecbb6a1567b05ce9c",
        "file 03229ca5f82a5908",
        "picture aebccb01febb8c91/aebccb01febb8c91",
        "last field codes 2",
    ];
    assert!(
        rows.iter().eq(&expected),
        "witness moved, actual rows:\n{}",
        rows.join("\n")
    );
}
