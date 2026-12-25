// SPDX-License-Identifier: MPL-2.0
//! The shortcuts of the CEL engine against the full computation.

use super::{
    ccb_flags, crosses_twice, eval_pixc_channel, pixc_copies_source, pixc_half_reads_fb,
    scanline_next_span,
};

#[test]
fn a_copying_pixc_half_gives_the_source() {
    let mut copying = 0;
    for pixc in 0..=u16::MAX {
        if !pixc_copies_source(pixc) {
            continue;
        }
        copying += 1;
        assert!(!pixc_half_reads_fb(pixc));
        for flags in [
            0,
            ccb_flags::USEAV,
            ccb_flags::PXOR,
            ccb_flags::USEAV | ccb_flags::PXOR,
        ] {
            for source in 0..32 {
                for (fb, amv) in [(0, 1), (31, 8)] {
                    assert_eq!(eval_pixc_channel(source, fb, amv, pixc, flags), source);
                }
            }
        }
    }
    // Three factors, each with 32 values of the unused AV field.
    assert_eq!(copying, 96);
}

#[test]
fn only_a_line_that_four_edges_cross_has_a_second_span() {
    let flags = ccb_flags::ACW | ccb_flags::ACCW;
    let mut seed = 0x1234_5678_9ABC_DEF1_u64;
    let mut coordinate = |span: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        // Some corners on a scanline, some between two.
        let fraction = if seed % 4 == 0 { 0 } else { seed & 0xF_FFFF };
        i64::try_from(((seed >> 24) % span) << 20 | fraction).unwrap() - (4 << 20)
    };
    let mut second = 0;
    for _ in 0..20_000 {
        let corners = [(); 4].map(|()| (coordinate(48), coordinate(16)));
        for y in 0..12 {
            let Some((_, end, _)) = scanline_next_span(corners, i64::from(y), 0, 40, flags) else {
                continue;
            };
            let next = scanline_next_span(corners, i64::from(y), end, 40, flags);
            assert!(next.is_none() || crosses_twice(corners, y), "{corners:?}");
            second += u32::from(next.is_some());
        }
    }
    assert!(second > 1000, "{second} second spans");
}

#[test]
fn a_far_edge_divides_as_exactly_as_a_near_one() {
    // The product of the first shape needs more than 64 bits.
    for shift in [40, 4] {
        let far = 3_i64 << shift;
        let corners = [(0, 0), (far, 1 << 30), (far, 2 << 30), (0, 1 << 30)];
        let span = scanline_next_span(corners, 512, 0, 2047, ccb_flags::ACW | ccb_flags::ACCW);
        let x = i128::from(far) * (512 << 20) / (1 << 30);
        let want = u16::try_from((x + (1 << 20) - 1) >> 20).map_or(2048, |x| x.min(2048));
        assert_eq!(
            span.map(|(lo, hi, _)| (lo, hi)),
            (want > 0).then_some((0, want))
        );
    }
}
