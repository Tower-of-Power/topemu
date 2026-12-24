// SPDX-License-Identifier: MPL-2.0
// Expected values: `consensus` for the machine identification, otherwise
// `single-source (Geartowns)`, and `single-source (FMT)` for `0028h`.
use alloc::vec::Vec;

use super::*;
use crate::map::Switches;
use crate::memory::Windows;
use crate::memory::tests::memory;

const LATER: u64 = ID_SETTLE;

struct NoWindows;

impl Windows for NoWindows {
    fn read(&mut self, location: crate::map::Location, _: bool) -> u16 {
        panic!("no device window expected: {location:?}")
    }

    fn write(&mut self, location: crate::map::Location, _: u16, _: bool) {
        panic!("no device window expected: {location:?}")
    }
}

fn system() -> System {
    System::new(blank_serial_rom())
}

#[test]
fn reset_cause_is_cleared_by_reading() {
    let (mut s, mut m) = (system(), memory());
    assert_eq!(s.read(0x0020, LATER, &m), Some(0));
    assert!(s.write(0x0020, 0x01, &mut m));
    assert!(s.take_reset(&mut m) && !s.take_reset(&mut m));
    assert_eq!(s.read(0x0020, LATER, &m), Some(1));
    assert_eq!(s.read(0x0020, LATER, &m), Some(0));
    s.request_reset(ResetCause::Shutdown);
    assert!(s.write(0x0020, 0x01, &mut m));
    assert_eq!(s.read(0x0020, LATER, &m), Some(3));
    // Reading the cause does not cancel the reset.
    assert!(s.take_reset(&mut m));
}

#[test]
fn both_resets_show_the_rom_again() {
    for software in [true, false] {
        let (mut s, mut m) = (system(), memory());
        for (port, value) in [(0x0404, 0x80), (0x0480, 0x02), (0x0486, 0x02)] {
            assert!(s.write(port, value, &mut m));
        }
        assert!(!s.take_reset(&mut m));
        assert_eq!(s.read(0x0404, LATER, &m), Some(0x80));
        if software {
            assert!(s.write(0x0020, 1, &mut m));
        } else {
            s.request_reset(ResetCause::Shutdown);
        }
        // The map changes with the reset, not with the request.
        assert!(m.latches.switches.boot_ram);
        assert!(s.take_reset(&mut m));
        let expected = Switches {
            backup_protect: 2,
            ..Switches::POWER_ON
        };
        assert_eq!(m.latches.switches, expected);
    }
}

#[test]
fn both_power_ports_switch_off() {
    for port in [0x0020, 0x0022] {
        let (mut s, mut m) = (system(), memory());
        assert!(s.write(port, 0xbe, &mut m) && !s.power_off());
        assert!(s.write(port, 0x40, &mut m) && s.power_off());
        assert!(!s.take_reset(&mut m));
        // Nothing switches it on again.
        assert!(s.write(port, 0x00, &mut m) && s.power_off());
    }
}

#[test]
fn control_port_protects_the_vector() {
    let (mut s, mut m) = (system(), memory());
    m.write(8, 0x1111, true, &mut NoWindows);
    assert!(s.write(0x0022, 0x80, &mut m) && !m.latches.protect_vector);
    assert!(s.write(0x0020, 0x88, &mut m));
    m.write(8, 0x2222, true, &mut NoWindows);
    assert_eq!(m.read(8, true, &mut NoWindows), 0x1111);
    assert_eq!(s.read(0x0020, LATER, &m), Some(0));
    assert!(s.write(0x0020, 0x00, &mut m));
    m.write(8, 0x2222, true, &mut NoWindows);
    assert_eq!(m.read(8, true, &mut NoWindows), 0x2222);
}

#[test]
fn identification_settles_after_300_microseconds() {
    let (mut s, m) = (system(), memory());
    assert_eq!(s.read(0x0030, 0, &m), Some(0x03));
    assert_eq!(s.read(0x0031, 0, &m), Some(0xca));
    assert_eq!(s.read(0x0031, ID_SETTLE - 1, &m), Some(0xca));
    assert_eq!(s.read(0x0031, ID_SETTLE, &m), Some(0x4a));
}

#[test]
fn capability_ports() {
    let (mut s, mut m) = (system(), memory());
    assert_eq!(s.read(0x0024, LATER, &m), Some(0x2f));
    assert_eq!(s.read(0x0025, LATER, &m), Some(0x7f));
    assert_eq!(s.read(0x05ed, LATER, &m), Some(16));
    assert_eq!(s.read(0x0028, LATER, &m), Some(0xfe));
    assert!(s.write(0x0028, 0xff, &mut m) && s.write(0x0024, 0, &mut m));
    assert_eq!(s.read(0x0028, LATER, &m), Some(0xff));
    assert!(s.write(0x0028, 0xfe, &mut m));
    assert_eq!(s.read(0x0028, LATER, &m), Some(0xfe));
    assert_eq!(s.read(0x0024, LATER, &m), Some(0x2f));
}

/// Clock the whole ROM out: the first bit after the reset is bit 0.
fn serial_bits(s: &mut System, m: &mut Memory) -> Vec<u8> {
    assert!(s.write(0x0032, SERIAL_RESET, m) && s.write(0x0032, 0, m));
    (0..256)
        .map(|_| {
            let bit = s.read(0x0032, LATER, m).map(|v| v & 1);
            assert!(s.write(0x0032, SERIAL_CLOCK, m) && s.write(0x0032, 0, m));
            bit.unwrap_or(0xff)
        })
        .collect()
}

#[test]
fn serial_rom_reads_from_the_last_byte() {
    let mut rom = [0; SERIAL_ROM_SIZE];
    for (i, byte) in rom.iter_mut().enumerate() {
        *byte = (i as u8).wrapping_mul(37) ^ 0x5a;
    }
    let (mut s, mut m) = (System::new(rom), memory());
    let bits = serial_bits(&mut s, &mut m);
    for (i, bit) in bits.iter().enumerate() {
        assert_eq!(*bit, rom[31 - i / 8] >> (i % 8) & 1, "bit {i}");
    }
    // The bit number wraps after 256 clocks.
    assert_eq!(s.read(0x0032, LATER, &m), Some(bits[0]));
}

#[test]
fn serial_rom_ignores_clocks_when_it_should() {
    let (mut s, mut m) = (system(), memory());
    // Held in reset.
    for value in [0x80, 0xc0, 0x80, 0xc0, 0x80, 0x00] {
        assert!(s.write(0x0032, value, &mut m));
    }
    assert_eq!(s.state.serial_bit, 0);
    // One clock, then a falling edge.
    for value in [0x40, 0x00] {
        assert!(s.write(0x0032, value, &mut m));
    }
    assert_eq!(s.state.serial_bit, 1);
    // Not selected.
    for value in [0x20, 0x60, 0x20, 0xa0, 0x20] {
        assert!(s.write(0x0032, value, &mut m));
    }
    assert_eq!(s.state.serial_bit, 1);
    // The data line keeps the current bit: here the lowest two of the dump's
    // last byte differ.
    let mut dump = blank_serial_rom();
    dump[SERIAL_ROM_SIZE - 1] = 0x02;
    s.serial_rom = dump;
    assert_eq!(s.read(0x0032, LATER, &m), Some(0x01));
    // The two control bits read back.
    assert!(s.write(0x0032, 0xff, &mut m));
    assert_eq!(s.read(0x0032, LATER, &m).map(|v| v & 0xfe), Some(0xc0));
}

#[test]
fn blank_serial_rom_names_maker_and_machine() {
    let rom = blank_serial_rom();
    let nibbles: Vec<u8> = rom.iter().flat_map(|b| [b >> 4, b & 15]).collect();
    let name: Vec<u8> = nibbles[1..15]
        .chunks(2)
        .map(|pair| pair[0] << 4 | pair[1])
        .collect();
    assert_eq!((nibbles[0], name.as_slice()), (0, b"FUJITSU".as_slice()));
    assert!(nibbles[15..42].iter().all(|n| *n == 15));
    assert_eq!(rom[21..], [0, 0, 0x4a, 0x03, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn console_latches_store_their_bits() {
    let (mut s, mut m) = (system(), memory());
    for (port, stored) in [(0x0487, 0x0f), (0x0488, 1), (0x0494, 3), (0x0496, 0xf0)] {
        assert_eq!(s.read(port, LATER, &m), Some(0));
        assert!(s.write(port, 0xff, &mut m));
        assert_eq!(s.read(port, LATER, &m), Some(stored), "{port:04x}");
    }
    assert!(s.state.validate().is_ok());
    s.state.latches[1] = 2;
    assert!(s.state.validate().is_err());
    s.state = SystemState {
        reset_cause: 4,
        ..SystemState::POWER_ON
    };
    assert!(s.state.validate().is_err());
}

#[test]
fn mapping_ports_drive_the_map() {
    let (mut s, mut m) = (system(), memory());
    for (port, value, read) in [
        (0x0404, 0xff, 0x80),
        (0x0480, 0xff, 0x03),
        (0x0484, 0xff, 0x0f),
        (0x0486, 0xff, 0x0e),
    ] {
        assert!(s.write(port, value, &mut m));
        assert_eq!(s.read(port, LATER, &m), Some(read), "{port:04x}");
    }
    assert_eq!(
        m.latches.switches,
        Switches {
            main_ram: true,
            boot_ram: true,
            dictionary: true,
            dictionary_bank: 15,
            backup_protect: 14,
        }
    );
}

#[test]
fn expansion_mask_keeps_one_bit() {
    let (mut s, mut m) = (system(), memory());
    assert_eq!(s.read(0x05c0, LATER, &m), Some(0));
    assert!(s.write(0x05c0, 0xff, &mut m) && s.write(0x05c2, 0xff, &mut m));
    assert_eq!(s.read(0x05c0, LATER, &m), Some(8));
    assert_eq!(s.read(0x05c2, LATER, &m), Some(0));
}

#[test]
fn settings_are_one_storage() {
    let (mut s, mut m) = (system(), memory());
    for (i, port) in (0x3000..0x4000).step_by(2).enumerate() {
        assert!(s.write(port, (i % 251) as u8, &mut m));
    }
    for i in 0..0x800 {
        let byte = m.read(0xf4_0000 + i, false, &mut NoWindows);
        assert_eq!(u32::from(byte), i % 251, "{i:03x}");
    }
    m.write(0xf4_07ff, 0x99, false, &mut NoWindows);
    assert_eq!(s.read(0x3ffe, LATER, &m), Some(0x99));
    // The odd ports are not decoded, and the ports stop at 2 KiB.
    assert!(s.write(0x3001, 0x55, &mut m));
    assert_eq!(s.read(0x3001, LATER, &m), Some(0xff));
    assert_eq!(m.read(0xf4_0800, false, &mut NoWindows), 0);
}

#[test]
fn unmapped_ports_read_ones_and_devices_are_left_alone() {
    let (mut s, mut m) = (system(), memory());
    for port in [
        0x0022, 0x0034, 0x0a00, 0x0a0a, 0x0a0b, 0x0c30, 0x05e2, 0x05e8, 0x8000,
    ] {
        assert_eq!(s.read(port, LATER, &m), Some(0xff), "{port:04x}");
        assert!(s.write(port, 0, &mut m));
    }
    for port in [
        0x0000, 0x0026, 0x0060, 0x006c, 0x00a0, 0x0200, 0x04c0, 0xfda0,
    ] {
        assert_eq!(s.read(port, LATER, &m), None, "{port:04x}");
        assert!(!s.write(port, 0, &mut m));
    }
}
