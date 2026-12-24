// SPDX-License-Identifier: MPL-2.0
//! Unit tests of the console profile.

use crate::pad::{Control, is_system_control};
use crate::timing::{
    CPU_HZ, CPU_UNITS_PER_FIELD, FIELD_RATE, Hz, LINE_RATE, LINES_PER_FRAME, NTSC_SUBCARRIER,
    PAL_M_SUBCARRIER, next_field_boundary,
};
use crate::video::{blue5, green6, red5};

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
fn field_grid_is_exact() {
    assert_eq!(CPU_UNITS_PER_FIELD, 8_808_800);
    assert_eq!(
        CPU_UNITS_PER_FIELD * FIELD_RATE.num,
        CPU_HZ * FIELD_RATE.den
    );
    assert_eq!(next_field_boundary(0), 0);
    assert_eq!(next_field_boundary(1), CPU_UNITS_PER_FIELD);
    assert_eq!(
        next_field_boundary(CPU_UNITS_PER_FIELD),
        CPU_UNITS_PER_FIELD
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
