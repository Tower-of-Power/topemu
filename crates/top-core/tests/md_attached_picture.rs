// SPDX-License-Identifier: MPL-2.0
//! ADR-0041 §4, first worked example: a Mega Drive program with an idle 32X
//! attached. The adapter is never enabled, so every pixel is the console's.
//! The two compositions keep separate witnesses. A machine with the adapter
//! also records the MD transparency signal (YS) in each code, which the
//! console alone does not (`crates/top-core/src/x32/video/scanout.rs`).
#[path = "support/md_picture.rs"]
mod md_picture;

use std::{fmt::Debug, num::NonZeroU64};

use md_picture::{Picture, program};
use top_core::{
    Board, Exec, Inspect, Md, MdOptions, MdOutput, Observer, Play, Rewind, RunOutcome, S32x,
    S32xFirmware, Silent, System, TableKind, Time, cartridge::Image,
};

const FIELDS: u64 = 6;

fn console<X: Exec>(exec: &mut X, rom: &[u8]) -> Picture
where
    X::Obs: Rewind,
    <X::Obs as Observer>::Reason: Debug + PartialEq,
{
    let mut system = System::<Md>::power_on(
        Board::EARLY_NTSC,
        rom.into(),
        Box::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut slot = system.slot();
    let mut staging = MdOutput::default();
    Picture::capture(FIELDS, |index, writer| {
        let interval = system.predict_field().unwrap();
        let cut = Time::md(interval.end);
        let outcome = system.run_with_output(exec, cut, &mut slot, &mut staging, writer, &mut ());
        assert_eq!(outcome, RunOutcome::Reached(cut));
        system.field_info(index, interval)
    })
}

fn attached<X: Exec>(exec: &mut X, rom: &[u8]) -> Picture
where
    X::Obs: Rewind,
    <X::Obs as Observer>::Reason: Debug + PartialEq,
{
    // Both SH-2 boot ROMs idle in a branch to self.
    let boot = [0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xaf, 0xfe, 0x00, 0x09];
    let mut master = Box::new([0; 2048]);
    let mut slave = Box::new([0; 1024]);
    master[..boot.len()].copy_from_slice(&boot);
    slave[..boot.len()].copy_from_slice(&boot);
    let mut system = System::<S32x>::load_cartridge(
        Board::EARLY_NTSC,
        Image::from_raw(rom.into()),
        Box::default(),
        MdOptions::default(),
        S32xFirmware {
            overlay: Box::new([0; 256]),
            master,
            slave,
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut slot = system.slot();
    Picture::capture(FIELDS, |index, writer| {
        let interval = system.predict_field().unwrap();
        let cut = Time::md(interval.end);
        let (outcome, missing) =
            system.run_serial_video(exec, cut, &mut slot, writer, &mut (), None);
        assert_eq!(outcome, RunOutcome::Reached(cut));
        assert_eq!(missing, None);
        system.field_info(index, interval)
    })
}

#[test]
fn idle_32x_keeps_the_console_picture() {
    let mut rows = Vec::new();
    for (name, backdrop) in [("index 0", 0), ("index 1", 1)] {
        let rom = program(backdrop);
        let exact = || Inspect::trace(Silent, TableKind::Exact);
        for (machine, picture) in [
            ("console Play", console(&mut Play, &rom)),
            ("console Exact", console(&mut exact(), &rom)),
            ("32X Play", attached(&mut Play, &rom)),
            ("32X Exact", attached(&mut exact(), &rom)),
        ] {
            assert!(picture.codes.len() > 4, "blank picture: {picture:x?}");
            let last = picture.fields.len() - 1;
            assert_ne!(picture.fields[last], picture.fields[last - 1]);
            rows.push(format!("{name}, {machine}: {}", picture.row()));
        }
    }
    let expected = [
        "index 0, console Play: d10f6abc055b905f/d10f6abc055b905f",
        "index 0, console Exact: d10f6abc055b905f/d10f6abc055b905f",
        "index 0, 32X Play: b0c0d43bbd6fa9af/d10f6abc055b905f",
        "index 0, 32X Exact: b0c0d43bbd6fa9af/d10f6abc055b905f",
        "index 1, console Play: da9ae0bc40a6a0c6/da9ae0bc40a6a0c6",
        "index 1, console Exact: da9ae0bc40a6a0c6/da9ae0bc40a6a0c6",
        "index 1, 32X Play: 45fb2cf6c127a2d8/da9ae0bc40a6a0c6",
        "index 1, 32X Exact: 45fb2cf6c127a2d8/da9ae0bc40a6a0c6",
    ];
    assert!(
        rows.iter().eq(&expected),
        "witness moved, actual rows:\n{}",
        rows.join("\n")
    );
}
