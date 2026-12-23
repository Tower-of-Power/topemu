// SPDX-License-Identifier: MPL-2.0
use alloc::vec;

use top_mikey::{Mikey, UART_CHUNK};
use top_state::file::Error;

use super::{
    LynxExt, LynxStateExt, Pcm, armed, before_access, capture, check_tie, fixture, positional,
    receipt, tamper, until,
};
use crate::RunOutcome;

#[test]
fn lynx_tie_uart_bit_clock_rx_tx_and_cpu_serdat() {
    let make = || {
        // LDA SERDAT; BRA *.
        let mut s = fixture(&[0xad, 0x8d, 0xfd, 0x80, 0xfe]);
        let tick = before_access(&mut s, 0xfd8d);
        let steps = tick - s.cut().edge + 1;
        let mut chip = Mikey::power_on(true, 0);
        for _ in 0..(16 - steps % 16) % 16 {
            chip.tick_timers();
        }
        chip.write(0x8c, 0x44, false); // RX IRQ and external drive.
        chip.write(0x8d, 0x5a, false);
        chip.write(0x8d, 0xc3, false);
        // Prime the shifters up to the stop bit, leaving RX completion pending.
        // On the tied tick TX will stage the queued byte's low start bit.
        for _ in 0..8 * 11 {
            chip.tick_uart(chip.tx_pin_drive(), true);
        }
        chip.write(0x9c, 0x10, false);
        tamper(&mut s, |machine| machine.bus.mikey = chip);
        s
    };
    let tick = receipt(&make()).unwrap().2.effect.unwrap();
    check_tie(make, tick, |s, after| {
        assert_eq!(s.machine().bus.mikey.tx_pin_drive(), !after);
        assert_eq!(s.lynx_peek(0xfd80) & 0x10 != 0, after);
        assert_eq!(s.lynx_peek(0xfd8c) & 0x44, 0); // CPU popped RX, stop was high.
    });
    let mut system = make();
    until(&mut system, tick + 2);
    assert_eq!(system.lynx_registers().a, 0x5a);
}

#[test]
fn lynx_uart_mid_byte_stop_split_restore() {
    let make = || {
        // LDA SERCTL; BRA back to LDA.
        let mut s = fixture(&[0xad, 0x8c, 0xfd, 0x80, 0xfb]);
        tamper(&mut s, |machine| {
            let chip = &mut machine.bus.mikey;
            chip.write(0x8c, 0x45, false);
            chip.write(0x11, 0x18, false); // Timer 4 borrows every 16 master ticks.
            chip.write(0x8d, 0xd2, false);
            chip.write(0x8d, 0x31, false);
        });
        s
    };
    let mut split = make();
    until(&mut split, 600);
    let mut inspect = armed(Some((0xfd8c, false)));
    let mut pcm = Pcm::default();
    let RunOutcome::Stopped { cut, .. } = capture(&mut split, &mut inspect, 700, &mut pcm) else {
        panic!("watchpoint did not stop in mid-frame");
    };
    assert_eq!(split.lynx_peek(0xfd8c) & 0x60, 0);
    let mut straight = make();
    let end = 3200;
    until(&mut straight, cut.edge);
    let at_stop = positional(&straight);
    assert_eq!(positional(&split), at_stop);
    until(&mut straight, end);
    let expected = positional(&straight);
    assert_eq!(straight.lynx_peek(0xfd8d), 0x31);
    assert_eq!(straight.lynx_peek(0xfd8c) & 0x48, 0x48);

    let mut slot = split.slot();
    split.save(&mut slot).unwrap();
    let mut tools = split.lynx_file_tools().unwrap();
    let mut bytes = vec![0; tools.bound];
    let written = split.lynx_save_file(&mut bytes, &mut tools);

    until(&mut split, end);
    assert_eq!(positional(&split), expected);
    split.load(&mut slot).unwrap();
    assert_eq!(positional(&split), at_stop);
    until(&mut split, end);
    assert_eq!(positional(&split), expected);

    let mut scratch = split.state_scratch();
    assert!(
        split
            .lynx_decode(&at_stop[..at_stop.len() - 1], &mut scratch)
            .is_err()
    );
    assert_eq!(positional(&split), expected);
    split.lynx_decode(&at_stop, &mut scratch).unwrap();
    assert_eq!(positional(&split), at_stop);
    until(&mut split, end);
    assert_eq!(positional(&split), expected);

    match written {
        Ok(len) => {
            bytes[len - 1] ^= 0x80;
            assert!(split.lynx_load_file(&bytes[..len], &mut tools).is_err());
            assert_eq!(positional(&split), expected);
            bytes[len - 1] ^= 0x80;
            split.lynx_load_file(&bytes[..len], &mut tools).unwrap();
            assert_eq!(positional(&split), at_stop);
            until(&mut split, end);
            assert_eq!(positional(&split), expected);
        }
        // CORE1 and LXUA layouts are registered in the consolidated epic pass.
        Err(Error::SchemaDrift(key)) => {
            assert!(
                matches!(&key.tag, b"LXBD" | b"65SC" | b"MIKY" | b"SUZY" | b"LXCT")
                    || key.tag == UART_CHUNK
            );
        }
        Err(error) => panic!("unexpected File error: {error:?}"),
    }
}
