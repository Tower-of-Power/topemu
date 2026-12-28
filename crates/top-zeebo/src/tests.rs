// SPDX-License-Identifier: MPL-2.0
//! Unit tests of the console profile.

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use crate::pad::{Control, is_system_control};
use crate::timing::{
    CPU_HZ, CPU_UNITS_PER_FIELD, FIELD_RATE, Hz, LINE_RATE, LINES_PER_FRAME, NTSC_SUBCARRIER,
    PAL_M_SUBCARRIER, field_edge_after,
};
use crate::video::{
    BLACK, DISPLAY_PIXELS, FULL_DISPLAY, PostError, PostedFrame, Rect, blue5, green6, red5, rgb888,
};

/// Whether `a * num / den` equals `b`.
fn is_multiple(a: Hz, num: u64, den: u64, b: Hz) -> bool {
    u128::from(a.num) * u128::from(num) * u128::from(b.den)
        == u128::from(b.num) * u128::from(a.den) * u128::from(den)
}

#[test]
fn television_rates_are_consistent() {
    // 262.5 lines per field; NTSC carrier is 455/2 lines, PAL-M carrier is 909/4 lines.
    assert!(is_multiple(
        FIELD_RATE,
        u64::from(LINES_PER_FRAME),
        2,
        LINE_RATE
    ));
    assert!(is_multiple(LINE_RATE, 455, 2, NTSC_SUBCARRIER));
    assert!(is_multiple(LINE_RATE, 909, 4, PAL_M_SUBCARRIER));
}

#[test]
fn zeebo_identity_and_last_field() {
    use top_time::ZeeboTimebase;

    assert_eq!(crate::MACHINE_TAG, *b"ZEBO");
    assert_eq!(ZeeboTimebase::REFERENCE_DOMAIN as u8, 30);
    assert_eq!(ZeeboTimebase::REVISION, 1);
    let last = (ZeeboTimebase::HORIZON - 1) / CPU_UNITS_PER_FIELD * CPU_UNITS_PER_FIELD;
    assert_eq!(field_edge_after(last - 1), last);
    assert_eq!(field_edge_after(last), u64::MAX);
    assert_eq!(field_edge_after(u64::MAX), u64::MAX);
}

#[test]
fn field_grid_is_exact() {
    assert_eq!(CPU_UNITS_PER_FIELD, 8_808_800);
    assert_eq!(
        CPU_UNITS_PER_FIELD * FIELD_RATE.num,
        CPU_HZ * FIELD_RATE.den
    );
    // A post on an edge waits for the next one.
    assert_eq!(field_edge_after(0), CPU_UNITS_PER_FIELD);
    assert_eq!(field_edge_after(1), CPU_UNITS_PER_FIELD);
    assert_eq!(
        field_edge_after(CPU_UNITS_PER_FIELD - 1),
        CPU_UNITS_PER_FIELD
    );
    assert_eq!(
        field_edge_after(CPU_UNITS_PER_FIELD),
        2 * CPU_UNITS_PER_FIELD
    );
}

#[test]
fn pixel_fields() {
    assert_eq!((red5(0xF800), green6(0xF800), blue5(0xF800)), (31, 0, 0));
    assert_eq!((red5(0x07E0), green6(0x07E0), blue5(0x07E0)), (0, 63, 0));
    assert_eq!((red5(0x001F), green6(0x001F), blue5(0x001F)), (0, 0, 31));
}

#[test]
fn home_is_the_only_system_control() {
    assert!(is_system_control(Control::Home));
    assert!(!is_system_control(Control::Button1));
}

#[test]
fn every_code_survives_eight_bits() {
    for code in 0..=u16::MAX {
        let [r, g, b] = rgb888(code).map(u16::from);
        assert_eq!((r >> 3) << 11 | (g >> 2) << 5 | b >> 3, code);
    }
    assert_eq!(rgb888(0), [0; 3]);
    assert_eq!(rgb888(u16::MAX), [255; 3]);
    // 16, 32 and 1.
    assert_eq!(rgb888(0x8401), [132, 130, 8]);
}

const fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn display(code: u16) -> Box<[u16; DISPLAY_PIXELS]> {
    vec![code; DISPLAY_PIXELS].try_into().unwrap()
}

/// The picture of a surface whose pixels have the codes 1, 2, 3 and so on.
fn composed(post: &PostedFrame) -> Result<Vec<u16>, PostError> {
    let count = u16::try_from(post.width * post.height).unwrap();
    let codes: Vec<u16> = (1..=count).collect();
    let mut display = display(0xAAAA);
    let result = post.compose(&codes, &mut display);
    if result.is_err() {
        assert!(display.iter().all(|code| *code == 0xAAAA));
    }
    result.map(|()| display.to_vec())
}

#[test]
fn a_whole_surface_is_shown_as_it_is() {
    let codes: Vec<u16> = (0..DISPLAY_PIXELS).map(|n| (n % 65_521) as u16).collect();
    let mut display = display(0);
    let post = PostedFrame::unscaled();
    assert_eq!(post.compose(&codes, &mut display), Ok(()));
    assert_eq!(display[..], codes[..]);
}

#[test]
fn a_part_is_scaled_to_a_part() {
    // Two rows of three pixels, of which the last two columns go to 4 × 6 display pixels.
    let post = PostedFrame {
        width: 3,
        height: 2,
        source: rect(1, 0, 2, 2),
        destination: rect(636, 474, 4, 6),
    };
    let display = composed(&post).unwrap();
    let row = |y: usize| &display[y * 640..][..640];
    for y in 0..480 {
        let want = match y {
            0..=473 => [BLACK; 4],
            474..=476 => [2, 2, 3, 3],
            _ => [5, 5, 6, 6],
        };
        assert_eq!(row(y)[636..], want, "row {y}");
        assert!(row(y)[..636].iter().all(|code| *code == BLACK), "row {y}");
    }
}

/// The centre decides, not the edge: of five columns in two, the second and the fourth stay.
#[test]
fn a_smaller_picture_takes_the_pixels_below_the_centres() {
    let post = PostedFrame {
        width: 5,
        height: 3,
        source: rect(0, 0, 5, 3),
        destination: rect(0, 0, 2, 1),
    };
    let display = composed(&post).unwrap();
    assert_eq!(display[..3], [7, 9, BLACK]);
    assert_eq!(display[640], BLACK);
}

#[test]
fn a_post_outside_is_refused() {
    let good = PostedFrame {
        width: 8,
        height: 6,
        source: rect(0, 0, 8, 6),
        destination: FULL_DISPLAY,
    };
    assert!(composed(&good).is_ok());
    for source in [
        rect(0, 0, 0, 6),
        rect(0, 0, 8, 0),
        rect(-1, 0, 8, 6),
        rect(0, -1, 8, 6),
        rect(1, 0, 8, 6),
        rect(0, 1, 8, 6),
        rect(i32::MAX, 0, u32::MAX, 6),
    ] {
        let post = PostedFrame { source, ..good };
        assert_eq!(composed(&post), Err(PostError::Source), "{source:?}");
    }
    for destination in [
        rect(0, 0, 0, 480),
        rect(1, 0, 640, 480),
        rect(0, -1, 640, 480),
        rect(0, 480, 1, 1),
    ] {
        let post = PostedFrame {
            destination,
            ..good
        };
        let refused = Err(PostError::Destination);
        assert_eq!(composed(&post), refused, "{destination:?}");
    }
    let mut display = display(0);
    assert_eq!(
        good.compose(&[0; 47], &mut display),
        Err(PostError::SurfaceSize)
    );
}
