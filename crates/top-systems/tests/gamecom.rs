// SPDX-License-Identifier: MPL-2.0
//! ADR-0052 §§1–3 through the public assembly facade alone.

use std::num::NonZeroU64;

use top_systems::{
    Composition, Play, RunOutcome, Time,
    av::{PixelLayout, SourceId},
    gamecom::{
        FIRMWARE, Gamecom, GamecomExt, GamecomTimebase, LCD_SOURCE, MACHINE_TAG, Media, Model,
        NOMINAL_FIELD_TICKS, ROWS, SCREEN_HEIGHT, SCREEN_WIDTH, Sink, TICKS_PER_SECOND, lcd_pixels,
    },
    observe::{domain_from_u8, domain_tag},
};

/// Put all four pixel values in the first byte of page zero, set the
/// nominal line and blank lengths, enable the panel and halt.
fn panel_program(control: u8) -> Media {
    let program = [
        0x58, 0x07, 0x31, // LCH
        0x58, 0x27, 0x32, // LCV
        0xc1, 0x1b, // MOV R1, #1Bh
        0x39, 0x88, 0xa0, 0x00, // MOV @A000h, R1
        0x58, control, 0x30, // LCC
        0xf1, // HALT
    ];
    let mut internal = vec![0; FIRMWARE[0].len];
    internal[0x20..][..program.len()].copy_from_slice(&program);
    Media {
        internal_rom: internal.into(),
        system_rom: vec![0; FIRMWARE[1].len].into(),
        cartridges: [None, None],
    }
}

#[derive(Default)]
struct Panel {
    starts: Vec<(u64, [u32; 4])>,
    columns: usize,
}

impl Sink for Panel {
    fn column(&mut self, tick: u64, column: usize, levels: &[u8; ROWS]) {
        assert!(column < usize::from(SCREEN_WIDTH));
        if column == 0 {
            let pixels = lcd_pixels(levels);
            for pixel in pixels {
                assert_eq!(pixel.source_tag(), 24);
                assert!(!pixel.is_blank(LCD_SOURCE));
            }
            self.starts
                .push((tick, std::array::from_fn(|i| pixels[i].0)));
        }
        self.columns += 1;
    }
}

#[test]
fn gamecom_facade_exposes_the_assigned_clock_and_native_lcd_on_both_models() {
    assert_eq!(MACHINE_TAG, *b"GCOM");
    assert_eq!(domain_tag(Gamecom::REFERENCE_DOMAIN), 19);
    assert_eq!(domain_from_u8(19), Some(Time::gamecom(0).domain));
    assert_eq!(Gamecom::REFERENCE_DOMAIN, GamecomTimebase::REFERENCE_DOMAIN);
    assert_eq!(TICKS_PER_SECOND, 22_118_400);
    assert_eq!(NOMINAL_FIELD_TICKS, 264_960);
    assert_eq!((SCREEN_WIDTH, SCREEN_HEIGHT), (200, 160));
    assert_eq!(ROWS, 160);
    assert_eq!(LCD_SOURCE, SourceId::GamecomLcd);
    assert_eq!(LCD_SOURCE.layout(), PixelLayout::Native);

    // Two gradation settings exercise all five possible drive levels.
    for (model, control, levels) in [
        (Model::Original, 0x80, [0, 1, 2, 4]),
        (Model::PocketPro, 0xb0, [0, 2, 3, 4]),
    ] {
        let mut system = Gamecom::power_on(model, panel_program(control), NonZeroU64::MIN).unwrap();
        let mut recovery = system.slot();
        let warm = Time::gamecom(524_288);
        assert_eq!(
            system.run_until(&mut Play, warm, &mut recovery),
            RunOutcome::Reached(warm)
        );
        let mut panel = Panel::default();
        let end = Time::gamecom(warm.edge + 3 * NOMINAL_FIELD_TICKS);
        assert_eq!(
            system.run_gamecom_with_output(&mut Play, end, &mut recovery, &mut panel),
            RunOutcome::Reached(end)
        );
        assert_eq!(panel.columns, 600);
        assert_eq!(panel.starts.len(), 3);
        let first = panel.starts[0].0;
        let words = levels.map(|level| 0x1800_0000_u32 | level);
        for (frame, (tick, pixels)) in (0..).zip(panel.starts) {
            assert_eq!(tick, first + frame * NOMINAL_FIELD_TICKS);
            assert_eq!(pixels, words);
        }
    }
}
