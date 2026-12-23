// SPDX-License-Identifier: MPL-2.0
use top_time::{TdoStandard, TdoTimebase};

use super::{BIT_CLOCKS, LOAD_CLOCKS, TdoController, TdoPbusState, devices::pad_buttons};

const NTSC: TdoTimebase = TdoTimebase::new(TdoStandard::Ntsc);

#[test]
fn standard_pads_shift_msb_first_and_latch_at_load() {
    for (host, wire) in [
        (1 << 0, 0x0080),
        (1 << 1, 0x0100),
        (1 << 2, 0x0010),
        (1 << 3, 0x0020),
        (1 << 4, 0x0800),
        (1 << 5, 0x1000),
        (1 << 6, 0x0200),
        (1 << 7, 0x0400),
        (1 << 8, 0x0040),
        (1 << 9, 0x0000),
        (1 << 10, 0x0004),
        (1 << 11, 0x0008),
    ] {
        assert_eq!(pad_buttons(host), wire);
    }
    let mut link = TdoPbusState::power_on();
    assert!(link.set_controller(
        4,
        Some(TdoController::Pad {
            buttons: (1 << 0) | (1 << 10)
        }),
        NTSC
    ));
    assert!(!link.set_controller(8, None, NTSC));
    assert_eq!(link.exchange_word(0, 1, 0x6000_0000, false), u32::MAX);
    link.advance(LOAD_CLOCKS, 1);
    // Disconnect and change input after Load. The in-flight packets survive.
    assert!(link.set_controller(0, Some(TdoController::Pad { buttons: u16::MAX }), NTSC));
    assert!(link.set_controller(4, None, NTSC));
    for bit in 1..=32 {
        link.advance(LOAD_CLOCKS + bit * BIT_CLOCKS, 1);
        assert_eq!(u64::from(link.bits_shifted()), bit % 32);
    }
    let next = LOAD_CLOCKS + 32 * BIT_CLOCKS;
    assert_eq!(link.exchange_word(next, 1, 0x8000_0002, true), 0x8000_8084);
    for bit in 1..=32 {
        link.advance(next + bit * BIT_CLOCKS, 1);
    }
    let next = next + 32 * BIT_CLOCKS;
    assert_eq!(link.exchange_word(next, 1, 0, true), u32::MAX);
    link.advance(next + LOAD_CLOCKS, 1);
    assert_eq!(link.latched[0].packet[..2], [0x9F, 0xFC]);
    assert_eq!(link.output_command(0), Some(2));
    assert_eq!(link.output_command(4), None);
    assert!(link.validate(NTSC).is_ok());
}

#[test]
fn empty_chain_returns_pulled_up_bits() {
    let mut link = TdoPbusState::power_on();
    assert!(link.set_controller(0, None, NTSC));
    let _ = link.exchange_word(0, 1, 0, true);
    for _ in 0..33 {
        link.advance(link.next_edge().unwrap(), 1);
    }
    assert_eq!(link.next_edge(), None);
    assert_eq!(link.exchange_word(50_000, 1, 0, true), u32::MAX);
}

mod devices;
