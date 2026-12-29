// SPDX-License-Identifier: MPL-2.0
//! Fields from an authored SH-2 program and a controlled video bus.

use core::num::NonZeroU64;

use top_saturn::bus::{Access, Width};
use top_state::StateHash;
use top_vdp2::reg;

use super::*;
use crate::machine_tests::{START, video_rom};
use crate::{Area, Launch, Profile, SaturnExt};

fn launch(area: Area, mode: u16) -> System<Saturn> {
    let program = video_rom(mode);
    let launch = Launch {
        profile: Profile { area },
        boot_rom: &program,
        start: START,
        backup: None,
    };
    Saturn::power_on(launch, NonZeroU64::MIN).unwrap()
}

fn hash(system: &mut System<Saturn>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn row<'a>(field: &'a Field<'_>, raster: u16) -> &'a [PixelCode] {
    let line = field
        .lines
        .iter()
        .find(|line| line.raster == raster)
        .unwrap();
    assert_eq!(line.span_count, 1);
    let span = field.spans[line.first_span as usize];
    let start = span.first as usize;
    &field.codes[start..start + usize::from(span.count)]
}

#[test]
fn the_video_cut_precedes_the_interrupt_and_preserves_machine_state() {
    let mut system = launch(Area::Japan, 0);
    let mut recovery = system.slot();
    let mut video = Video::default();
    let time = system.machine().devices.time;
    let period = 4 * time.system_clock(SaturnClock::Dots320);
    let first = Time::saturn((223 * 427 + 347) * period);
    assert_eq!(system.saturn_next_field_cut(), first);
    let boot = system
        .run_saturn_field(0, &mut video, &mut recovery)
        .unwrap();
    assert_eq!(boot.info.end, first.edge);
    assert!(!boot.info.aligned);
    assert_eq!(boot.lines.len(), 224);
    assert_eq!(row(&boot, 8)[0], BLACK);

    let mut at_blank = system.slot();
    system.save(&mut at_blank).unwrap();
    let field = system
        .run_saturn_field(1, &mut video, &mut recovery)
        .unwrap();
    assert_eq!(field.source, SOURCE);
    assert_eq!(field.info.index, 1);
    assert!(field.info.aligned && field.info.complete);
    assert_eq!(field.info.parity, Parity::Progressive);
    assert_eq!(field.info.standard, VideoStandard::Ntsc);
    assert_eq!(field.info.start, first.edge);
    assert_eq!(field.info.end, first.edge + 263 * time.line());
    assert_eq!(system.cut().edge, field.info.end);
    assert_eq!(field.lines.len(), 263);
    for (n, (line, span)) in (0..).zip(field.lines.iter().zip(field.spans)) {
        assert_eq!(line.origin, first.edge + n * time.line());
        assert_eq!((span.start, span.period, span.count), (0, period, 427));
    }
    assert!(row(&field, 240).iter().all(|&code| code == BLANK));
    assert_eq!(row(&field, 0)[80], BLACK);
    let active = row(&field, 8);
    assert_eq!(active[79], BLANK);
    assert_eq!(active[80], PixelCode(0x27F8_0000));
    assert_eq!(active[81], PixelCode(0x2700_F800));
    assert_eq!(active[400], BLANK);
    assert_eq!(row(&field, 232)[80], BLACK);
    let digest = field.digest().unwrap();
    system.load(&mut at_blank).unwrap();
    let repeated = system
        .run_saturn_field(1, &mut video, &mut recovery)
        .unwrap();
    assert_eq!(repeated.digest(), Some(digest));

    let mut plain = launch(Area::Japan, 0);
    let mut slot = plain.slot();
    for cut in [first, Time::saturn(first.edge + 11), system.cut()] {
        assert_eq!(
            plain.run_until(&mut Play, cut, &mut slot),
            RunOutcome::Reached(cut)
        );
    }
    assert_eq!(hash(&mut system), hash(&mut plain));
}

#[test]
fn a_timing_write_keeps_the_predicted_cut_and_recovers_on_the_new_grid() {
    // The program changes TVMD during the first line but leaves the SMPC
    // clock at its power-on rate.
    let mut system = launch(Area::Japan, 3);
    let mut recovery = system.slot();
    let mut video = Video::default();
    let time = system.machine().devices.time;
    let period = 2 * time.system_clock(SaturnClock::Dots320);
    let predicted = system.saturn_next_field_cut();
    let short = system
        .run_saturn_field(0, &mut video, &mut recovery)
        .unwrap();
    assert_eq!(short.info.end, predicted.edge);
    assert!(!short.info.aligned);
    let rest = system
        .run_saturn_field(1, &mut video, &mut recovery)
        .unwrap();
    assert!(!rest.info.complete);
    assert_eq!(rest.info.end, (223 * 455 + 375) * 2 * period);
    let field = system
        .run_saturn_field(2, &mut video, &mut recovery)
        .unwrap();
    assert!(field.info.aligned && field.info.complete);
    assert_eq!(field.info.end - field.info.start, 263 * 910 * period);
    assert_eq!(field.spans[0].period, period);
    assert_eq!(row(&field, 8).len(), 910);
}

#[test]
fn mid_field_height_writes_keep_raster_numbers_and_only_the_true_blank_edge_aligns() {
    // Both runs open and close in 240-line mode. Only the second is in
    // 224-line mode when the line counter steps to 224.
    for (restore, aligned) in [(216, true), (230, false)] {
        let mut system = launch(Area::Japan, 0x10);
        let mut slot = system.slot();
        let mut video = Video::default();
        let time = system.machine().devices.time;
        let dot = 4 * time.system_clock(SaturnClock::Dots320);
        let first = Time::saturn((239 * 427 + 347) * dot);
        assert_eq!(
            system.run_until(&mut Play, first, &mut slot),
            RunOutcome::Reached(first)
        );
        let end = system.saturn_next_field_cut();
        assert_eq!(end.edge, first.edge + 263 * time.line());
        let capture = Capture::begin(&system, 1, end, mem::take(&mut video.storage));
        let mut machine = system.into_machine(&owner::KEY).unwrap();
        machine.devices.hw.capture = Some(capture);
        let tvmd = Access::write(0x05F8_0000, Width::Word);
        for (line, value) in [(210, 0x8000), (restore, 0x8010)] {
            let at = Time::saturn((263 + line) * time.line() + 40 * dot);
            machine.run_until(at).unwrap();
            let devices = &mut machine.devices;
            let clock = devices.hw.board.clock.origin().clock_at(at);
            assert!(devices.reach(clock, false));
            devices.transact(tvmd, value);
            assert_eq!(u64::from(devices.hw.vdp2.state().line), line);
        }
        machine.run_until(end).unwrap();
        let devices = &mut machine.devices;
        assert_eq!(devices.hw.at_vblank_in(end.edge), aligned);
        // A board access can have stepped through sync before publication.
        // Check the served edge too, including a few dots of its porch.
        let after = Time::saturn(end.edge + 7 * dot);
        let clock = devices.hw.board.clock.origin().clock_at(after);
        assert!(devices.reach(clock, false));
        assert_eq!(devices.hw.vdp2.state().line, 240);
        assert_eq!(devices.hw.vdp2.horizontal_sync_age(), Some(7));
        assert_eq!(devices.hw.at_vblank_in(end.edge), aligned);
        let capture = devices.hw.capture.take().unwrap();
        let field = capture.finish(&devices.hw, &mut video);
        assert_eq!(field.info.aligned, aligned);
        assert!(field.info.complete);
        assert_eq!(field.info.parity, Parity::Progressive);
        assert_eq!(field.info.end, end.edge);
        assert_eq!(field.lines.len(), 263);
        for (n, line) in (0_u16..).zip(field.lines) {
            assert_eq!(line.raster, (240 + n) % 263);
        }
        assert!(field.digest().is_some());
    }
}

#[test]
fn the_upper_pal_field_is_even_and_one_raster_shorter() {
    let mut system = launch(Area::EuropePal, 0xC2);
    let mut recovery = system.slot();
    let mut video = Video::default();
    let time = system.machine().devices.time;
    system
        .run_saturn_field(0, &mut video, &mut recovery)
        .unwrap();
    for (index, parity, lines) in [(1, Parity::Odd, 313), (2, Parity::Even, 312)] {
        let field = system
            .run_saturn_field(index, &mut video, &mut recovery)
            .unwrap();
        assert_eq!(field.info.standard, VideoStandard::Pal);
        assert!(field.info.aligned && field.info.complete);
        assert_eq!(field.info.parity, parity);
        assert_eq!(field.info.end - field.info.start, lines * time.line());
        assert_eq!(field.lines.len() as u64, lines);
        assert_eq!(
            field.spans[0].period,
            2 * time.system_clock(SaturnClock::Dots320)
        );
        assert_eq!(row(&field, 0)[160], BLACK);
        assert_eq!(row(&field, 287)[160], BLACK);
        assert_eq!(row(&field, 288)[160], BLANK);
        if index == 1 {
            assert_eq!(row(&field, 32)[160..162], [PixelCode(0x27F8_0000); 2]);
        }
    }
}

#[test]
fn clearing_disp_at_dot_one_blacks_the_second_pixel_after_the_live_porch() {
    let mut system = launch(Area::Japan, 0);
    let mut recovery = system.slot();
    let mut video = Video::default();
    system
        .run_saturn_field(0, &mut video, &mut recovery)
        .unwrap();
    let end = system.saturn_next_field_cut();
    let capture = Capture::begin(&system, 1, end, video.storage);
    let mut machine = system.into_machine(&owner::KEY).unwrap();
    machine.devices.hw.capture = Some(capture);
    let line = 263 * machine.devices.time.line();
    machine.run_until(Time::saturn(line + 1)).unwrap();
    let devices = &mut machine.devices;
    let dot_one = LocalTime::from_clocks(263 * 1708 + 4);
    assert!(devices.reach(dot_one, false));
    assert_eq!(devices.hw.vdp2.state().dot, 1);
    let capture = devices.hw.capture.as_ref().unwrap();
    let span = capture.storage.spans.last().unwrap();
    let first = span.first as usize + 80;
    assert_eq!(capture.row.as_ref().unwrap().dot_zero, line);
    assert_eq!(capture.storage.codes[first - 1], BLANK);
    assert_eq!(capture.storage.codes[first], PixelCode(0x27F8_0000));
    assert_eq!(capture.storage.codes[first + 1], PixelCode(0x2700_F800));

    devices.transact(Access::write(0x05F8_0000, Width::Word), 0);
    let capture = devices.hw.capture.as_ref().unwrap();
    assert!(capture.info.complete);
    assert_eq!(capture.storage.codes[first - 1], BLANK);
    assert_eq!(capture.storage.codes[first], PixelCode(0x27F8_0000));
    assert_eq!(capture.storage.codes[first + 1], BLACK);
}

#[test]
fn the_native_field_blends_direct_sprites_with_the_back_screen_before_offset() {
    let mut system = launch(Area::Japan, 0);
    let mut video = Video::default();
    let mut recovery = system.slot();
    system
        .run_saturn_field(0, &mut video, &mut recovery)
        .unwrap();
    system.access(&owner::KEY).drive(|machine| {
        let vdp2 = &mut machine.devices.hw.vdp2;
        vdp2.write(reg::SPCTL, 0x3020);
        vdp2.write(reg::CCCTL, 0x40);
        vdp2.write(reg::CCRSA, 15);
        vdp2.write(reg::BKTAL, 0x100);
        assert!(vdp2.write_vram(0x200, &0x7C00_u16.to_be_bytes()));
        vdp2.write(reg::CLOFEN, 0x40);
        vdp2.write(reg::COAB, 0x1FC);
    });
    let mut before_swap = system.slot();
    system.save(&mut before_swap).unwrap();
    let field = system
        .run_saturn_field(1, &mut video, &mut recovery)
        .unwrap();
    assert!(field.digest().is_some());
    let active = row(&field, 8);
    assert_eq!(active[80], PixelCode::rgb888(SOURCE, Some([124, 0, 120])));
    assert_eq!(active[81], PixelCode::rgb888(SOURCE, Some([0, 124, 120])));

    // Replay the same buffer swap with green line colour in place of blue BACK.
    system.load(&mut before_swap).unwrap();
    system.access(&owner::KEY).drive(|machine| {
        let vdp2 = &mut machine.devices.hw.vdp2;
        vdp2.write(reg::LNCLEN, 0x20);
        vdp2.write(reg::LCTAL, 0x120);
        assert!(vdp2.write_vram(0x240, &3_u16.to_be_bytes()));
        assert!(vdp2.write_colour_ram(6, 0x03E0));
    });
    let field = system
        .run_saturn_field(1, &mut video, &mut recovery)
        .unwrap();
    assert!(field.digest().is_some());
    let active = row(&field, 8);
    assert_eq!(active[80], PixelCode::rgb888(SOURCE, Some([124, 124, 0])));
    assert_eq!(active[81], PixelCode::rgb888(SOURCE, Some([0, 248, 0])));
}

#[test]
fn the_native_field_uses_sprite_gradation_in_preference_to_extended_calculation() {
    let mut system = launch(Area::Japan, 0);
    let mut video = Video::default();
    let mut recovery = system.slot();
    system
        .run_saturn_field(0, &mut video, &mut recovery)
        .unwrap();
    system.access(&owner::KEY).drive(|machine| {
        let vdp2 = &mut machine.devices.hw.vdp2;
        vdp2.write(reg::SPCTL, 0x3020);
        vdp2.write(reg::CCCTL, 0x8440);
        vdp2.write(reg::CCRSA, 31);
    });
    let field = system
        .run_saturn_field(1, &mut video, &mut recovery)
        .unwrap();
    assert!(field.digest().is_some());
    let active = row(&field, 8);
    assert_eq!(active[80], PixelCode::rgb888(SOURCE, Some([248, 0, 0])));
    assert_eq!(active[81], PixelCode::rgb888(SOURCE, Some([124, 124, 0])));
}

#[test]
fn unsupported_video_modes_suppress_the_digest_until_a_supported_field() {
    let mut system = launch(Area::Japan, 0);
    let mut recovery = system.slot();
    let mut video = Video::default();
    system
        .run_saturn_field(0, &mut video, &mut recovery)
        .unwrap();
    for (index, (tvmd, tvmr, bgon, ccctl)) in (1..).zip([
        (2, 0, 0, 0x0400), // high-resolution extended calculation
        (0, 0, 0, 0xB000), // reserved gradation screen
        (2, 0, 0x10, 0),   // high-resolution RBG0
        (0, 0, 0x20, 0),   // RBG1
        (0, 2, 0, 0),      // rotated word buffer
        (0, 3, 0, 0),      // rotated byte buffer
        (4, 0, 0, 0),      // exclusive monitor
        (0x40, 0, 0, 0),   // undefined interlace
    ]) {
        system.access(&owner::KEY).drive(|machine| {
            let hw = &mut machine.devices.hw;
            hw.vdp2.write(reg::TVMD, 0x8000 | tvmd);
            hw.vdp1.write(top_vdp1::reg::TVMR, tvmr);
            hw.vdp2.write(reg::BGON, bgon);
            hw.vdp2.write(reg::CCCTL, ccctl);
        });
        let field = system
            .run_saturn_field(index, &mut video, &mut recovery)
            .unwrap();
        assert!(field.info.aligned);
        assert!(!field.info.complete, "case {index}");
        assert_eq!(field.digest(), None);
    }
    system.access(&owner::KEY).drive(|machine| {
        let hw = &mut machine.devices.hw;
        hw.vdp2.write(reg::TVMD, 0x8000);
        hw.vdp2.write(reg::BGON, 0x10); // fixed-set RBG0 cells
        hw.vdp2.write(reg::CCCTL, 0x0062); // sprite, NBG1 and line colour
        hw.vdp2.write(reg::LNCLEN, 0x22);
    });
    let supported = system
        .run_saturn_field(10, &mut video, &mut recovery)
        .unwrap();
    assert!(supported.info.complete);
    assert!(supported.digest().is_some());
}

#[test]
fn wide_rows_use_the_board_clock_and_cached_pixels_obey_display_off() {
    let mut system = launch(Area::Japan, 0);
    let time = system.machine().devices.time;
    let clock = time.system_clock(SaturnClock::Dots352);
    let mut recovery = system.slot();
    let mut video = Video::default();
    system
        .run_saturn_field(0, &mut video, &mut recovery)
        .unwrap();
    let end = system.saturn_next_field_cut();
    let mut capture = Capture::begin(&system, 1, end, video.storage);
    // Use the active row latched by the running chips.
    let at = Time::saturn(263 * time.line() + 1);
    assert_eq!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    system.access(&owner::KEY).drive(|machine| {
        let hw = &mut machine.devices.hw;
        for (mode, width, clocks) in [(1, 352, 4), (3, 704, 2)] {
            hw.vdp2.write(reg::TVMD, 0x8000 | mode);
            let origin = capture.origin;
            let start = origin + 80 * 4 * clock;
            capture.line(start, clock, &hw.vdp1, &hw.vdp2);
            capture.display_off(start + 1);
            capture.sync(origin + time.line());
            let span = capture.storage.spans.last().unwrap();
            assert_eq!(span.period, clocks * clock);
            assert_eq!(u64::from(span.count) * span.period, time.line());
            let first = span.first as usize + usize::from(span.count) * 80 / 455;
            let dots = &capture.storage.codes[first..];
            assert_eq!(dots[0], PixelCode(0x27F8_0000));
            assert!(dots[1..width].iter().all(|&dot| dot == BLACK));
            assert_eq!(dots[width], BLANK);
        }
    });
}

#[test]
fn a_mid_line_capture_is_incomplete_then_recovers_at_vblank() {
    let mut system = launch(Area::Japan, 0);
    let mut recovery = system.slot();
    let mut video = Video::default();
    let at = Time::saturn(system.machine().devices.time.line() + 7);
    assert_eq!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    let partial = system
        .run_saturn_field(0, &mut video, &mut recovery)
        .unwrap();
    assert!(!partial.info.complete && !partial.info.aligned);
    let next = system
        .run_saturn_field(1, &mut video, &mut recovery)
        .unwrap();
    assert!(next.info.complete && next.info.aligned);
}
