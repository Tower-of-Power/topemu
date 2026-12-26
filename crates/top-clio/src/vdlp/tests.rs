// SPDX-License-Identifier: MPL-2.0

use super::{
    BACKGROUND_KEY, BYPASS, DIGITAL_OVERLAY, DITHER, FORCE_KEY, NULL, REPLICATE,
    TDO_CLIO_SOURCE_ID, V_INHIBIT, VdlCommand, VdlDmaControl, VdlHeader, Vdlp, VdlpDot, VdlpError,
    VdlpLine, VdlpState,
};
use crate::present::{PRESENTATION_LUT_VERSION, pixel_to_rgb8};
use top_bus::av::{
    Aperture, Field, FieldInfo, FieldWriter, FrameSink, Parity, PixelCode, SourceId, SourceLine,
    SourceSpan, Span, VideoStandard,
};
use top_state::{Pod, Put, StateError};

fn entry<const N: usize>(words: &mut [u32; N], bitmap: bool) {
    let count = u32::try_from(N - 4).unwrap();
    words[0] = (count << 9) | 1;
    if bitmap {
        words[0] |= VdlDmaControl::BITMAP;
    }
}

fn line(width: u16) -> VdlpLine {
    VdlpLine {
        width,
        double_horizontal: false,
        odd: false,
        blank: false,
    }
}

fn input(word: u16) -> VdlpDot {
    VdlpDot {
        current: [word; 3],
        previous: [word; 3],
        overlay: None,
    }
}

fn dot(vdlp: &mut Vdlp, input: VdlpDot) -> u32 {
    let code = vdlp.render_dot(input).unwrap();
    let [r, g, b] = code.rgb_components(TDO_CLIO_SOURCE_ID).unwrap();
    u32::from_be_bytes([0, r, g, b])
}

#[test]
fn decodes_header_and_command_tags() {
    let words = [
        0x07ff_8bff,
        0x0020_0002,
        0x0020_0800,
        0xffff_ffc0,
        0x1f12_3456,
        0x3f00_0078,
        0x8000_03ff,
        0xdfff_ffff,
        0xe111_2233,
    ];
    let (header, commands) = VdlHeader::parse(&words).unwrap();
    assert_eq!(header.current, 0x0020_0002);
    assert_eq!(header.previous, 0x0020_0800);
    assert_eq!(header.next, 0xffff_ffc0);
    for flag in [
        VdlDmaControl::DOUBLE_CLOCK,
        VdlDmaControl::CAPTURE,
        VdlDmaControl::BITMAP,
        VdlDmaControl::CAPTURE_COMMAND,
        VdlDmaControl::HIGH_VERTICAL,
        VdlDmaControl::RELATIVE_LINK,
        VdlDmaControl::ADVANCE_PREVIOUS,
        VdlDmaControl::LOAD_CURRENT,
        VdlDmaControl::LOAD_PREVIOUS,
    ] {
        assert!(header.dma.enabled(flag));
    }
    assert_eq!(header.dma.persistence(), 511);
    assert_eq!(header.dma.modulo_words(), None);
    assert_eq!(
        [0, 1, 2, 3, 4].map(|mode| VdlDmaControl(mode << 23).modulo_words()),
        [Some(320), Some(384), Some(512), Some(640), Some(1024)]
    );
    assert_eq!(
        VdlCommand::decode(commands[0]),
        VdlCommand::Clut {
            index: 31,
            mask: 7,
            rgb: [0x12, 0x34, 0x56],
        }
    );
    assert_eq!(
        VdlCommand::decode(commands[1]),
        VdlCommand::Clut {
            index: 31,
            mask: 4,
            rgb: [0, 0, 0x78],
        }
    );
    assert_eq!(VdlCommand::decode(commands[2]), VdlCommand::Encoder(1023));
    assert_eq!(
        VdlCommand::decode(commands[3]),
        VdlCommand::Display(0x1fff_ffff)
    );
    assert_eq!(VdlCommand::decode(commands[4]), VdlCommand::NoOp);
    assert_eq!(
        VdlCommand::decode(0xe001_0203),
        VdlCommand::Background([1, 2, 3])
    );
    for word in [0x8000_0400, 0x8100_0000, 0xaffe_ffff, 0xe200_0000, u32::MAX] {
        assert_eq!(VdlCommand::decode(word), VdlCommand::Reserved);
    }
    assert_eq!(VdlHeader::parse(&words[..3]), Err(VdlpError::EntryLength));
    assert_eq!(VdlHeader::parse(&words[..8]), Err(VdlpError::EntryLength));
    assert_eq!(VdlHeader::parse(&[0; 5]), Err(VdlpError::EntryLength));
}

#[test]
fn independent_channels_background_and_blue_position_bit() {
    let mut vdlp = Vdlp::power_on();
    let mut words = [
        0,
        0,
        0,
        0,
        0x01ff_ffff,
        0x6104_0000, // Red entry 1.
        0x4200_5600, // Green entry 2.
        0x2300_0078, // Blue entry 3.
        0x2400_009a, // Blue entry 4.
        0xe012_3456,
        0xe1aa_bbcc,
        0xc000_0020, // Blue bit 0 from framebuffer bit 0.
        0x8000_021b,
    ];
    entry(&mut words, true);
    vdlp.begin_line(line(4), Some(&words)).unwrap();
    assert_eq!(vdlp.encoder_control(), 0x21b);
    assert_eq!(dot(&mut vdlp, input(0)), 0x12_3456);
    assert_eq!(dot(&mut vdlp, input(0x443)), 0x04_5678);
    assert_eq!(dot(&mut vdlp, input(0x444)), 0x04_569a);
    assert_eq!(dot(&mut vdlp, input(1)), 0xff);

    // All six retain selectors preserve their previous effective values.
    let mut words = [0, 0, 0, 0, 0xc01f_83f0];
    entry(&mut words, true);
    vdlp.begin_line(line(1), Some(&words)).unwrap();
    assert_eq!(vdlp.display_control(), 0x20);
    assert_eq!(dot(&mut vdlp, input(0x443)), 0x04_5678);

    // With blue bit 0 disconnected from the pen, word 1 is background.
    let mut words = [0, 0, 0, 0, 0xc000_0000];
    entry(&mut words, true);
    vdlp.begin_line(line(1), Some(&words)).unwrap();
    assert_eq!(dot(&mut vdlp, input(1)), 0x12_3456);
}

#[test]
fn bypass_zero_replicated_and_dithered_low_bits() {
    let mut vdlp = Vdlp::power_on();
    let mut words = [0, 0, 0, 0, 0xc000_0000 | BYPASS | (2 << 15)];
    entry(&mut words, true);
    let sample = input(0xfe01); // Window, red 31, green 16, blue 1.
    vdlp.begin_line(line(2), Some(&words)).unwrap();
    assert_eq!(dot(&mut vdlp, sample), 0xf8_8008);
    assert_eq!(dot(&mut vdlp, input(0x7e01)), 0);

    words[4] |= REPLICATE;
    vdlp.begin_line(line(1), Some(&words)).unwrap();
    assert_eq!(dot(&mut vdlp, sample), 0xff_8408);

    words[4] |= DITHER;
    vdlp.seed_dither(1);
    vdlp.begin_line(line(2), Some(&words)).unwrap();
    assert_eq!(dot(&mut vdlp, sample), 0xf9_8408);
    assert_eq!(dot(&mut vdlp, sample), 0xf9_8008);
}

#[test]
fn horizontal_positions_choose_neighbors_and_disable_filter_at_edges() {
    let mut vdlp = Vdlp::power_on();
    let mut words = [
        0,
        0,
        0,
        0,
        0x0160_6000,
        0x02c0_c000,
        0x0330_3000,
        0xc000_0084, // H position from framebuffer bit 0, H interpolation.
    ];
    entry(&mut words, true);
    let mut settings = line(4);
    settings.double_horizontal = true;
    vdlp.begin_line(settings, Some(&words)).unwrap();
    let mut colors = [0; 8];
    let row = [0x0420, 0x0841, 0x0c60, 0x0420];
    for rgb in &mut colors {
        let x = usize::from(vdlp.source_column().unwrap());
        *rgb = dot(
            &mut vdlp,
            VdlpDot {
                current: [row[x.saturating_sub(1)], row[x], row[(x + 1).min(3)]],
                ..input(0)
            },
        );
    }
    assert_eq!(
        colors,
        [
            0x60_6000, 0x60_6000, 0xa0_a000, 0xc0_c000, // Left anchor is three slots away.
            0x30_3000, 0x48_4800, // Right anchor is two slots away.
            0x60_6000, 0x60_6000,
        ]
    );
}

#[test]
fn vertical_parity_previous_bank_and_one_line_inhibit() {
    let mut vdlp = Vdlp::power_on();
    let mut words = [0, 0, 0, 0, 0x0108_1828, 0xc000_0008];
    entry(&mut words, true);
    vdlp.begin_line(line(1), Some(&words)).unwrap();
    let sample = input(0x0422);
    assert_eq!(dot(&mut vdlp, sample), 0x08_1800);

    words[4] = 0x0148_5868;
    let mut odd = line(1);
    odd.odd = true;
    vdlp.begin_line(odd, Some(&words)).unwrap();
    assert_eq!(dot(&mut vdlp, sample), 0x28_3800);

    words[4] = 0x0188_98a8;
    words[5] |= V_INHIBIT;
    vdlp.begin_line(odd, Some(&words)).unwrap();
    assert_eq!(dot(&mut vdlp, sample), 0x88_9800);
    vdlp.begin_line(odd, None).unwrap();
    assert_eq!(vdlp.display_control(), 8);
    assert_eq!(dot(&mut vdlp, sample), 0x88_9800);
}

#[test]
fn vertical_filter_uses_independent_previous_sample() {
    let mut vdlp = Vdlp::power_on();
    let mut words = [
        0,
        0,
        0,
        0,
        0x0108_1800,
        0x0248_5800,
        0xc000_0208, // V position from framebuffer bit 15, with V interpolation.
    ];
    entry(&mut words, true);
    vdlp.begin_line(line(1), Some(&words)).unwrap();
    assert_eq!(dot(&mut vdlp, input(0x0420)), 0x08_1800);
    let mut odd = line(1);
    odd.odd = true;
    vdlp.begin_line(odd, None).unwrap();
    let sample = VdlpDot {
        previous: [0x8840; 3],
        ..input(0x0420)
    };
    assert_eq!(dot(&mut vdlp, sample), 0x1d_2d00);
}

#[test]
fn window_uses_its_own_positions_and_horizontal_filter() {
    let mut vdlp = Vdlp::power_on();
    // Window swaps H/V, sources H from the swapped bit and enables H filtering.
    // Normal mode has H filtering disabled.
    let mut words = [
        0,
        0,
        0,
        0,
        0x1ff8_0000,
        0xc000_0000 | BYPASS | (1 << 21) | (2 << 17) | (1 << 13),
    ];
    entry(&mut words, true);
    let settings = VdlpLine {
        double_horizontal: true,
        ..line(3)
    };
    vdlp.begin_line(settings, Some(&words)).unwrap();
    let sample = VdlpDot {
        current: [0x7c00, 0x9001, 0],
        ..input(0)
    };
    dot(&mut vdlp, sample);
    dot(&mut vdlp, sample);
    assert_eq!(dot(&mut vdlp, sample), 0x68_0000); // (32 * 2 + 248) / 3.
    assert_eq!(dot(&mut vdlp, sample), 0x20_0000);
}

#[test]
fn overlay_and_blanking_produce_native_rgb() {
    let mut vdlp = Vdlp::power_on();
    let mut words = [
        0,
        0,
        0,
        0,
        0xe011_2233,
        0x0104_5678,
        0xc000_0020 | DIGITAL_OVERLAY | BACKGROUND_KEY,
    ];
    entry(&mut words, true);
    vdlp.begin_line(line(3), Some(&words)).unwrap();
    let keyed = VdlpDot {
        overlay: Some([0x89, 0xab, 0xcd]),
        ..input(0)
    };
    assert_eq!(dot(&mut vdlp, keyed), 0x89_abcd);
    assert_eq!(dot(&mut vdlp, input(0)), 0x11_2233);
    assert_eq!(
        dot(
            &mut vdlp,
            VdlpDot {
                current: [0x0421; 3],
                ..keyed
            }
        ),
        0x04_5678
    );

    words[6] |= FORCE_KEY;
    vdlp.begin_line(line(1), Some(&words)).unwrap();
    assert_eq!(
        dot(
            &mut vdlp,
            VdlpDot {
                current: [0x0421; 3],
                ..keyed
            }
        ),
        0x89_abcd
    );
    let mut blank = line(1);
    blank.blank = true;
    vdlp.begin_line(blank, None).unwrap();
    assert_eq!(vdlp.render_dot(keyed), Some(PixelCode(0x8e00_0000)));

    words[6] |= NULL;
    vdlp.begin_line(line(1), Some(&words)).unwrap();
    assert_eq!(vdlp.render_dot(keyed), Some(PixelCode(0x8e00_0000)));
    words[6] = 0xc000_0000;
    entry(&mut words, false);
    vdlp.begin_line(line(1), Some(&words)).unwrap();
    assert_eq!(dot(&mut vdlp, input(0x0421)), 0x11_2233);
}

#[test]
fn transparent_neighbor_extends_opaque_color_without_external_sample() {
    let mut vdlp = Vdlp::power_on();
    let mut words = [
        0,
        0,
        0,
        0,
        0xe012_3456,
        0x0104_5678,
        0xc000_0024 | BACKGROUND_KEY | DIGITAL_OVERLAY,
    ];
    entry(&mut words, true);
    vdlp.begin_line(
        VdlpLine {
            double_horizontal: true,
            ..line(3)
        },
        Some(&words),
    )
    .unwrap();
    for _ in 0..3 {
        dot(&mut vdlp, input(0));
    }
    let keyed = VdlpDot {
        current: [0, 0, 0x0421],
        ..input(0)
    };
    assert_eq!(dot(&mut vdlp, keyed), 0x04_5678);
    assert_eq!(dot(&mut vdlp, keyed), 0x12_3456);
}

#[test]
fn line_update_is_atomic_and_expires_at_the_expected_dot() {
    let mut vdlp = Vdlp::power_on();
    let mut words = [0, 0, 0, 0, 0xe012_3456];
    entry(&mut words, false);
    vdlp.begin_line(line(2), Some(&words)).unwrap();
    assert_eq!(dot(&mut vdlp, input(0)), 0x12_3456);
    let cut = *vdlp.state();
    words[4] = 0xe0fe_dcba;
    assert_eq!(
        vdlp.begin_line(line(1), Some(&words)),
        Err(VdlpError::LineInProgress)
    );
    assert_eq!(*vdlp.state(), cut);
    assert_eq!(dot(&mut vdlp, input(0)), 0x12_3456);
    let cut = *vdlp.state();
    assert_eq!(vdlp.render_dot(input(0)), None);
    assert_eq!(
        vdlp.begin_line(line(1), Some(&words[..4])),
        Err(VdlpError::EntryLength)
    );
    assert_eq!(
        vdlp.begin_line(line(u16::MAX), Some(&words)),
        Err(VdlpError::InvalidWidth)
    );
    assert_eq!(*vdlp.state(), cut);
    vdlp.begin_line(line(1), Some(&words)).unwrap();
    assert_eq!(dot(&mut vdlp, input(0)), 0xfe_dcba);
}

struct Bytes<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Bytes<N> {
    fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl<const N: usize> Put for Bytes<N> {
    fn put(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        self.bytes[self.len..end].copy_from_slice(bytes);
        self.len = end;
    }
}

#[test]
fn checkpoint_round_trips_at_the_second_dot_of_a_pixel() {
    let mut source = Vdlp::power_on();
    let mut words = [
        0,
        0,
        0,
        0,
        0xc000_0000 | BYPASS | DITHER | (2 << 15) | (1 << 13),
    ];
    entry(&mut words, true);
    source
        .begin_line(
            VdlpLine {
                double_horizontal: true,
                ..line(3)
            },
            Some(&words),
        )
        .unwrap();
    let sample = VdlpDot {
        current: [0x8421, 0xfe01, 0xfc1b],
        ..input(0)
    };
    for _ in 0..3 {
        dot(&mut source, sample);
    }
    let state = *source.state();
    let mut positional = Bytes::<{ VdlpState::WIRE_LEN }>::new();
    let mut file = Bytes::<{ VdlpState::FILE_LEN }>::new();
    state.put(&mut positional);
    state.put_file(&mut file);
    let mut positional_input = positional.as_slice();
    let mut file_input = file.as_slice();
    let mut positional_restored = VdlpState::power_on();
    let mut file_restored = VdlpState::power_on();
    positional_restored.get(&mut positional_input).unwrap();
    file_restored.get_file(&mut file_input).unwrap();
    assert!(positional_input.is_empty() && file_input.is_empty());
    assert_eq!(positional_restored, state);
    assert_eq!(file_restored, state);
    let mut resumed = Vdlp::from_state(positional_restored).unwrap();
    let mut loaded = Vdlp::power_on();
    loaded.load_state(file_restored).unwrap();
    assert_eq!(resumed.source_column(), Some(1));
    for _ in 0..4 {
        let expected = source.render_dot(sample);
        assert_eq!(resumed.render_dot(sample), expected);
        assert_eq!(loaded.render_dot(sample), expected);
    }
    assert_eq!(resumed.source_column(), None);
    assert_eq!(resumed.state(), source.state());
    assert_eq!(loaded.state(), source.state());
}

#[test]
fn malformed_checkpoints_are_rejected_without_changing_live_state() {
    let mut vdlp = Vdlp::power_on();
    let original = *vdlp.state();
    let mutants: [fn(&mut VdlpState); 8] = [
        |s| s.line.width = u16::MAX,
        |s| s.line.odd = true,
        |s| s.dot = 1,
        |s| s.encoder = 0x400,
        |s| s.random = 0,
        |s| s.display = 1 << 29,
        |s| s.display = 3 << 4,
        |s| s.previous_display = V_INHIBIT,
    ];
    for mutate in mutants {
        let mut bad = original;
        mutate(&mut bad);
        assert!(matches!(
            Vdlp::from_state(bad),
            Err(StateError::InvalidScalar)
        ));
        assert_eq!(vdlp.load_state(bad), Err(StateError::InvalidScalar));
        assert_eq!(*vdlp.state(), original);
    }
    let mut decoded = original;
    let mut invalid = [0; VdlpState::WIRE_LEN];
    // The final bytes are width, three canonical booleans, then the dot cursor.
    invalid[VdlpState::WIRE_LEN - 3] = 2;
    assert!(decoded.get(&mut invalid.as_slice()).is_err());
    assert!(decoded.get(&mut &[0; 1][..]).is_err());
}

#[test]
fn vid2_serializes_source_and_unmodified_rgb_payload() {
    let mut vdlp = Vdlp::power_on();
    let mut words = [0, 0, 0, 0, 0xe004_5678];
    entry(&mut words, false);
    vdlp.begin_line(line(1), Some(&words)).unwrap();
    let code = vdlp.render_dot(input(0)).unwrap();
    assert_eq!(code.0, 0x0e04_5678);
    assert!(!code.is_blank(TDO_CLIO_SOURCE_ID));
    assert_eq!(pixel_to_rgb8(TDO_CLIO_SOURCE_ID, PixelCode(0)), None);
    assert_eq!(
        pixel_to_rgb8(TDO_CLIO_SOURCE_ID, PixelCode(0x1e04_5678)),
        None
    );
    assert_eq!(PRESENTATION_LUT_VERSION, 1);
    assert_eq!(
        pixel_to_rgb8(TDO_CLIO_SOURCE_ID, code),
        Some([4, 0x56, 0x78])
    );
    assert_eq!(pixel_to_rgb8(SourceId::GbPpu, code), None);
    let field = Field {
        info: FieldInfo {
            index: 0,
            complete: true,
            aperture: Aperture::FullRaster,
            standard: VideoStandard::Ntsc,
            start: 0,
            end: 1,
            parity: Parity::Even,
            aligned: true,
            start_cut: None,
        },
        source: TDO_CLIO_SOURCE_ID,
        lines: &[SourceLine {
            raster: 0,
            origin: 0,
            first_span: 0,
            span_count: 1,
        }],
        spans: &[SourceSpan {
            start: 0,
            period: 1,
            count: 1,
            first: 0,
        }],
        codes: &[code],
        select: &[],
    };
    let driven = PixelCode::rgb888(TDO_CLIO_SOURCE_ID, Some([0; 3]));
    let blank = PixelCode::rgb888(TDO_CLIO_SOURCE_ID, None);
    assert_eq!(pixel_to_rgb8(TDO_CLIO_SOURCE_ID, blank), Some([0; 3]));
    assert_ne!(
        Field {
            codes: &[driven],
            ..field
        }
        .digest(),
        Field {
            codes: &[blank],
            ..field
        }
        .digest()
    );
    let mut lines = [SourceLine::default()];
    let mut spans = [SourceSpan::default()];
    let mut codes = [PixelCode(0); 2];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    for (start, sample) in [(0, driven), (1, blank)] {
        writer.span(
            Span {
                raster: 0,
                start,
                period: 1,
            },
            &[sample],
        );
    }
    let merged = writer.finish_source(
        FieldInfo {
            end: 2,
            ..field.info
        },
        TDO_CLIO_SOURCE_ID,
        0,
    );
    assert!(merged.info.complete);
    assert_eq!(merged.spans.len(), 1);
    assert_eq!(merged.codes, [driven, blank]);
    let mut bytes = Bytes::<64>::new();
    assert_eq!(field.write_vid2(&mut bytes), Some(()));
    assert_eq!(
        bytes.as_slice(),
        &[
            b'V', b'I', b'D', b'2', 1, 1, 0, 0, 0, 1, 14, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1,
            0, 0, 0, 1, 14, 4, 0x56, 0x78, 0, 0, 0, 0,
        ]
    );
}

#[test]
fn dot_runs_match_single_dots_for_every_display_control() {
    let mut seed = 0x1357_9bdfu32;
    let mut next = || {
        seed = crate::regs::next_rand(seed);
        seed
    };
    for round in 0..600u32 {
        // Fields that enable a path stay likely; reserved selector 3 retains.
        let mut display = next() & 0x0fff_ffff;
        if round % 5 != 0 {
            display &= !DIGITAL_OVERLAY;
        }
        if round % 40 == 0 {
            display |= NULL;
        }
        let mut words = [0u32; 12];
        entry(&mut words, round % 17 != 0);
        for word in &mut words[4..9] {
            *word = next() & 0x7fff_ffff;
        }
        words[9] = 0xe000_0000 | (next() & 0x00ff_ffff);
        words[10] = 0xc000_0000 | display;
        words[11] = 0xc000_0000 | (next() & 0x0fff_ffff);
        // The second line sees the first one's palette and controls as previous.
        let width = [1, 2, 3, 17, 320][usize::try_from(round % 5).unwrap()];
        let geometry = VdlpLine {
            width,
            double_horizontal: next() & 1 != 0,
            odd: next() & 1 != 0,
            blank: round % 97 == 0,
        };
        let row_pixels = if round % 11 == 0 { 1 } else { width };
        let mut rows = [[0u16; 320]; 2];
        for word in rows.iter_mut().flatten() {
            // Small pens make color zero and equal neighbors common.
            let value = next().to_le_bytes();
            *word = u16::from_le_bytes([value[0], value[1]]);
            if value[2].is_multiple_of(4) {
                *word &= 0x8021;
            }
        }
        let mut single = Vdlp::power_on();
        single.seed_dither(next());
        single.begin_line(line(1), Some(&words)).unwrap();
        let _ = single.render_dot(input(0));
        words[4] ^= 0x00ff_ffff;
        words.swap(10, 11);
        single.begin_line(geometry, Some(&words)).unwrap();
        let mut run = single.state;

        let mut left = geometry.dots();
        while left != 0 {
            // Short runs split columns and blocks, long ones span whole blocks.
            let longest = if next() & 1 == 0 { 90 } else { 640 };
            let count = (1 + u16::try_from(next() % longest).unwrap()).min(left);
            left -= count;
            let mut output = [PixelCode::rgb888(TDO_CLIO_SOURCE_ID, None); 640];
            let output = &mut output[..usize::from(count)];
            run.render_dots(output, row_pixels, |x, previous| {
                rows[usize::from(previous)][usize::from(x)]
            });
            for &code in output.iter() {
                let x = single.source_column().unwrap();
                let columns = [x.saturating_sub(1), x, (x + 1).min(row_pixels - 1)];
                let [current, previous] = rows.map(|row| columns.map(|x| row[usize::from(x)]));
                let expected = single.render_dot(VdlpDot {
                    current,
                    previous,
                    overlay: None,
                });
                assert_eq!(Some(code), expected, "round {round}, column {x}");
            }
            assert_eq!(run, single.state, "round {round}");
        }
    }
}

#[test]
fn packed_thirds_match_per_channel_division() {
    for near in 0..=255u32 {
        for far in 0..=255u32 {
            let third = |a: u32, b: u32| (2 * a + b) / 3;
            // Different neighbors in each channel expose carries between lanes.
            let (near_g, far_g) = (255 - near, far ^ 0x55);
            let got = super::blend_third(
                near << 16 | near_g << 8 | far,
                far << 16 | far_g << 8 | near,
            );
            let want = third(near, far) << 16 | third(near_g, far_g) << 8 | third(far, near);
            assert_eq!(got, want);
        }
    }
}

#[test]
fn block_thirds_are_exact_for_every_sum() {
    for sum in 0..=3 * 255 {
        assert_eq!(super::block::third(sum), sum / 3);
    }
}
