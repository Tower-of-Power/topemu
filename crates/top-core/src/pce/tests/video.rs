// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{FieldWriter, FrameSink, PixelCode, SourceId, SourceLine, SourceSpan, Span};
use top_time::{PceTimebase as Grid, Time};

use crate::{
    Play, RunOutcome, System,
    pce::{Pce, PceProfile, PceSpace, prelude::*, tests::tamper},
};

fn fixture() -> [u8; 8192] {
    let code = [
        0xa9, 0xff, 0x53, 0x04, // MPR2 = I/O.
        0x03, 0x00, 0x13, 0x00, 0x23, 0x00, // MAWR = 0.
        0x03, 0x02, 0x13, 0x5a, 0x23, 0x12, 0x23, 0x34, // Two VWR commits.
        0xa9, 1, 0x8d, 3, 0x44, // CTA high = 1 (border palette word).
        0xa9, 0x37, 0x8d, 4, 0x44, // Palette low lane.
        0xa9, 1, 0x8d, 5, 0x44, // Palette high lane.
        0xa9, 5, 0x8d, 0, 0x44, // 263 lines and /3 dot clock.
        0x80, 0xfe, // BRA to itself.
    ];
    let mut rom = [0; 8192];
    rom[..code.len()].copy_from_slice(&code);
    rom[8190..].copy_from_slice(&0xe000u16.to_le_bytes());
    rom
}

fn machine() -> System<Pce> {
    System::new_pce(PceProfile::default(), &fixture(), NonZeroU64::MIN).unwrap()
}

#[derive(Default)]
struct Pixels(Vec<(Span, PixelCode)>);

impl FrameSink for Pixels {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.0.extend(crate::pce::tests::dots(span, codes));
    }
}

#[test]
fn mapped_and_st_video_effects_feed_native_spans_and_debugger_spaces() {
    let mut sys = machine();
    let mut pixels = Pixels::default();
    let cut = Time::pce(1024 * Grid::MASTER);
    assert_eq!(
        sys.run_pce(&mut Play, cut, &mut pixels),
        RunOutcome::Reached(cut)
    );
    let view = sys.pce_video().unwrap();
    assert_eq!(view.vram[..2], [0x125a, 0x345a]);
    assert_eq!(view.bat_entry(0, 0), Some((0x25a, 1)));
    assert!(view.tile_row(0, 0).is_some());
    assert_eq!(view.sprite_entry(0), Some([0; 4]));
    assert_eq!(view.palette[0x100], 0x137);
    assert_eq!(view.raster.frame_lines, 263);
    assert_eq!(view.raster.divider, 3);
    let byte = sys.pce_peek_video(PceSpace::Vram, 1, 1).unwrap();
    assert_eq!(byte.value, 0x34);
    assert_eq!(byte.storage.unwrap().offset, 3);
    assert_eq!(
        sys.pce_peek_video(PceSpace::Palette, 0x100, 0)
            .unwrap()
            .value,
        0x37
    );
    assert!(
        sys.pce_spaces()
            .iter()
            .any(|space| space.id == PceSpace::Satb && space.len == 256)
    );
    let tag = SourceId::PceVce.pixel_tag();
    assert!(
        pixels
            .0
            .iter()
            .any(|(span, code)| span.period == Grid::DOT[0] && code.0 == tag | 0x037)
    );
    assert!(
        pixels
            .0
            .iter()
            .any(|(span, code)| span.period == Grid::DOT[1] && code.0 == tag | 0x137)
    );
}

#[test]
fn field_run_reconsiders_d2_written_after_its_initial_prediction() {
    let mut sys = machine();
    assert_eq!(sys.pce_field_end(), Some(Time::pce(262 * Grid::LINE)));
    let mut lines = vec![SourceLine::default(); 263];
    let mut spans = vec![SourceSpan::default(); 266];
    let mut codes = vec![PixelCode(0); 263 * 455];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let end = Time::pce(263 * Grid::LINE);
    assert_eq!(
        sys.run_pce_field(&mut Play, &mut writer),
        RunOutcome::Reached(end)
    );
    let info = sys.pce_field_info(Time::pce(0)).unwrap();
    let field = writer.finish_source(info, SourceId::PceVce, 0);
    assert!(field.info.complete);
    assert_eq!(field.lines.len(), 263);
    assert!(field.digest().is_some());
    assert_eq!(sys.pce_video().unwrap().raster.beam.line, 262);
    assert_eq!(sys.pce_field_end(), Some(Time::pce(526 * Grid::LINE)));
    let next = sys.pce_field_info(end).unwrap();
    assert_eq!((next.index, next.start, next.aligned), (1, end.edge, true));
}

#[test]
fn file_restore_restores_video_blocks_and_midline_span_continuation() {
    let mut sys = machine();
    let mut restored = machine();
    let cut = Time::pce(709 * Grid::MASTER + 1);
    let end = Time::pce(1500 * Grid::MASTER);
    sys.run_pce(&mut Play, cut, &mut ());
    let mut tools = sys.pce_file_tools().unwrap();
    let mut image = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut image, &mut tools).unwrap();
    restored.pce_load_file(&image[..len], &mut tools).unwrap();
    assert_eq!(
        sys.pce_video().unwrap().vram,
        restored.pce_video().unwrap().vram
    );
    assert_eq!(
        sys.pce_video().unwrap().palette,
        restored.pce_video().unwrap().palette
    );
    let mut before = Pixels::default();
    let mut after = Pixels::default();
    sys.run_pce(&mut Play, end, &mut before);
    restored.run_pce(&mut Play, end, &mut after);
    assert_eq!(before.0, after.0);
}

#[test]
fn inspection_leaves_cpu_vram_prefetch_wait_armed() {
    use top_huc6270::Port;

    let mut sys = machine();
    tamper(&mut sys, |dev| {
        let video = dev.video.chips_mut().unwrap();
        video.vdc.write(Port::ControlWord, 1).unwrap();
        video.vdc.write(Port::DataWord, 0).unwrap();
    });
    let first = sys.pce_video().unwrap().status;
    assert_eq!(first, 0x40);
    assert_eq!(
        sys.pce_peek_video(PceSpace::VdcRegisters, 1, 0)
            .unwrap()
            .value,
        0
    );
    assert_eq!(sys.pce_video().unwrap().status, first);
}

#[test]
fn hds_vblank_is_unadmitted_at_its_cut_then_visible_to_status_reads() {
    use top_huc6270::Port;
    use top_huc6280::Read;

    let mut rom = [0; 8192];
    rom[..2].copy_from_slice(&[0x80, 0xfe]);
    rom[8190..].copy_from_slice(&0xe000u16.to_le_bytes());
    let mut sys = System::new_pce(PceProfile::default(), &rom, NonZeroU64::MIN).unwrap();
    sys.run_pce(&mut Play, Time::pce(1), &mut ());
    tamper(&mut sys, |dev| {
        let video = dev.video.chips_mut().unwrap();
        for (index, word) in [(5, 0x88), (0x0a, 0x0200), (0x0b, 0x7f1f)] {
            video.vdc.write(Port::ControlWord, index).unwrap();
            video.vdc.write(Port::DataWord, word).unwrap();
        }
    });
    let edge = 260 * Grid::LINE + 92 * Grid::MASTER;
    sys.run_pce(&mut Play, Time::pce(edge), &mut ());
    assert!(!sys.pce_cpu().irq_pins.irq1);
    sys.run_pce(&mut Play, Time::pce(edge + 1), &mut ());
    assert!(sys.pce_cpu().irq_pins.irq1);
    assert_eq!(sys.pce_peek_physical(0x1f_e000).value, Read::Driven(0x20));
    assert!(sys.pce_cpu().irq_pins.irq1);
    let status = tamper(&mut sys, |dev| dev.read(0x1f_e000, edge));
    assert_eq!(status.value, Read::Driven(0x20));
    assert!(!sys.pce_cpu().irq_pins.irq1);
}

fn supergrafx(code: &[u8]) -> System<Pce> {
    let mut rom = [0; 8192];
    rom[..code.len()].copy_from_slice(code);
    rom[8190..].copy_from_slice(&0xe000u16.to_le_bytes());
    System::new_pce(PceProfile::supergrafx(), &rom, NonZeroU64::MIN).unwrap()
}

#[test]
fn supergrafx_first_aperture_mirrors_its_own_index_latch() {
    let mut sys = supergrafx(&[0x80, 0xfe]);
    // The ST target cannot redirect ordinary memory-mapped traffic.
    tamper(&mut sys, |devices| {
        devices.write(0x1f_e00e, 1, 0);
        devices.write(0x1f_e024, 5, 0);
        devices.write(0x1f_e006, 0x88, 0);
    });
    assert_eq!(sys.pce_vdc(0).unwrap().registers[5], 0x88);
    assert_eq!(sys.pce_vdc(1).unwrap().selected, 0);
}

#[test]
fn supergrafx_second_aperture_mirrors_its_own_index_latch() {
    let mut sys = supergrafx(&[0x80, 0xfe]);
    tamper(&mut sys, |devices| {
        devices.write(0x1f_e034, 5, 0);
        devices.write(0x1f_e016, 0x81, 0);
    });
    assert_eq!(sys.pce_vdc(1).unwrap().registers[5], 0x81);
    assert_eq!(sys.pce_vdc(0).unwrap().selected, 0);
    assert_eq!(
        sys.pce_peek_physical(0x1f_e018).value,
        top_huc6280::Read::Driven(0xff)
    );
}

#[test]
fn supergrafx_st_opcodes_follow_the_current_vpc_target() {
    let mut sys = supergrafx(&[
        0xa9, 0xff, 0x53, 0x04, // MPR2 = I/O.
        0xa9, 1, 0x8d, 0x0e, 0x40, // ST target = VDC1.
        0x03, 0x08, 0x13, 0xa5, 0x23, 0x01, // ST0/1/2: VDC1 BYR = $1a5.
        0xa9, 0, 0x8d, 0x0e, 0x40, // ST target = VDC0.
        0x03, 0x08, 0x13, 0x5a, 0x23, 0x00, // ST0/1/2: VDC0 BYR = $05a.
        0x80, 0xfe,
    ]);
    sys.run_pce(&mut Play, Time::pce(1024 * Grid::MASTER), &mut ());
    assert_eq!(sys.pce_vdc(0).unwrap().registers[8], 0x05a);
    assert_eq!(sys.pce_vdc(1).unwrap().registers[8], 0x1a5);
    assert_eq!(sys.pce_vpc().unwrap().st_target, 0);
}

#[test]
fn supergrafx_irq_stays_asserted_after_only_one_status_read() {
    use top_huc6270::Port;
    use top_huc6280::Read;

    let mut sys = supergrafx(&[0x80, 0xfe]);
    sys.run_pce(&mut Play, Time::pce(1), &mut ());
    tamper(&mut sys, |dev| {
        let chips = dev.video.chips_mut().unwrap();
        // Display neither chip, but enable vblank IRQ on both.
        chips.secondary.as_mut().unwrap().vpc.write(9, 0);
        for vdc in [&mut chips.vdc, &mut chips.secondary.as_mut().unwrap().vdc] {
            for (index, word) in [(5, 0x88), (0x0a, 0x0200), (0x0b, 0x7f1f)] {
                vdc.write(Port::ControlWord, index).unwrap();
                vdc.write(Port::DataWord, word).unwrap();
            }
        }
    });
    let edge = 260 * Grid::LINE + 92 * Grid::MASTER;
    sys.run_pce(&mut Play, Time::pce(edge + 1), &mut ());
    assert!(sys.pce_cpu().irq_pins.irq1);
    tamper(&mut sys, |devices| {
        assert_eq!(devices.read(0x1f_e004, edge).value, Read::Driven(0x20));
        assert!(devices.lines().irq1);
        assert_eq!(devices.read(0x1f_e014, edge).value, Read::Driven(0x20));
        assert!(!devices.lines().irq1);
    });
}

#[test]
fn supergrafx_window_write_changes_following_spans() {
    let mut sys = supergrafx(&[0x80, 0xfe]);
    // Power-on reset runs at the first edge and clears the board.
    sys.run_pce(&mut Play, Time::pce(1), &mut ());
    tamper(&mut sys, |devices| {
        for (offset, data) in [
            (0x403, 1),
            (0x404, 0x37),
            (9, 1), // Only window 1 forwards the border index.
            (10, 0x11),
        ] {
            devices.write(0x1f_e000 + offset, data, 0);
        }
    });
    let mut pixels = Pixels::default();
    sys.run_pce(&mut Play, Time::pce(2 * Grid::DOT[0]), &mut pixels);
    tamper(&mut sys, |dev| {
        dev.write(0x1f_e00a, 0x13, 2 * Grid::DOT[0] - 1)
    });
    sys.run_pce(&mut Play, Time::pce(4 * Grid::DOT[0]), &mut pixels);
    let tag = SourceId::PceVce.pixel_tag();
    let codes: Vec<_> = pixels.0.iter().map(|(_, code)| code.0).collect();
    // The first edge already emitted dot 0. Dot 1 is outside the 1-dot window;
    // the new width covers dot 2 and ends before dot 3.
    assert_eq!(codes, [tag | 0x400, tag | 0x37, tag | 0x400]);
}

#[test]
fn supergrafx_wram_and_video_restore_at_a_midline_cut() {
    let mut sys = supergrafx(&[0x80, 0xfe]);
    let mut restored = supergrafx(&[0x80, 0xfe]);
    // Power-on reset runs at the first edge and clears the board.
    sys.run_pce(&mut Play, Time::pce(1), &mut ());
    tamper(&mut sys, |devices| {
        for page in 0..4 {
            devices.write(0x1f_0000 + page * 0x2000, page.to_le_bytes()[0] + 1, 0);
        }
        devices.write(0x1f_e010, 8, 0);
        devices.write(0x1f_e012, 0x34, 0);
        devices.write(0x1f_e00a, 0xff, 0);
        devices.write(0x1f_e00b, 0xff, 0);
        devices.write(0x1f_e00e, 1, 0);
    });
    let cut = Time::pce(709 * Grid::MASTER + 1);
    sys.run_pce(&mut Play, cut, &mut ());
    let mut tools = sys.pce_file_tools().unwrap();
    let mut image = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut image, &mut tools).unwrap();
    restored.pce_load_file(&image[..len], &mut tools).unwrap();
    assert_eq!(restored.pce_vpc(), sys.pce_vpc());
    assert_eq!(restored.pce_vpc().unwrap().widths, [0x3ff, 0]);
    assert_eq!(restored.pce_vdc(1).unwrap().registers[8], 0x34);
    for page in 0..4 {
        assert_eq!(
            restored.pce_peek_physical(0x1f_0000 + page * 0x2000).value,
            top_huc6280::Read::Driven(page.to_le_bytes()[0] + 1)
        );
    }
    let mut before = Pixels::default();
    let mut after = Pixels::default();
    let end = Time::pce(1500 * Grid::MASTER);
    sys.run_pce(&mut Play, end, &mut before);
    restored.run_pce(&mut Play, end, &mut after);
    assert_eq!(before.0, after.0);
}
