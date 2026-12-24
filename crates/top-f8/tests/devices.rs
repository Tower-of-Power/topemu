// SPDX-License-Identifier: MPL-2.0
//! The 3851 and the 3853 against the *F8 User's Guide* (1976), abbreviated
//! UG: §3 (3851: ports, timer, interrupt logic) and §5 (3853).

use top_f8::{Psu3851, PsuMask, PsuPins, ROM_LEN, Romc, Smi3853, SmiPins};

/// UG Table 3-5: the timer contents for 0 to 254 counts.
#[rustfmt::skip]
const TIMER_COUNTS: [u8; 255] = [
    0x7f, 0xbf, 0x5f, 0x2f, 0x97, 0xcb, 0xe5, 0x72, 0x39, 0x1c, 0x0e, 0x87, 0x43, 0xa1, 0xd0, 0xe8,
    0xf4, 0x7a, 0x3d, 0x1e, 0x0f, 0x07, 0x03, 0x01, 0x00, 0x80, 0xc0, 0x60, 0xb0, 0xd8, 0xec, 0xf6,
    0x7b, 0xbd, 0x5e, 0xaf, 0xd7, 0x6b, 0x35, 0x1a, 0x0d, 0x06, 0x83, 0x41, 0xa0, 0x50, 0xa8, 0x54,
    0xaa, 0x55, 0x2a, 0x15, 0x8a, 0xc5, 0xe2, 0xf1, 0xf8, 0x7c, 0x3e, 0x9f, 0xcf, 0xe7, 0x73, 0xb9,
    0x5c, 0xae, 0x57, 0x2b, 0x95, 0xca, 0x65, 0x32, 0x99, 0xcc, 0x66, 0xb3, 0x59, 0x2c, 0x16, 0x0b,
    0x05, 0x02, 0x81, 0x40, 0x20, 0x10, 0x08, 0x84, 0xc2, 0x61, 0x30, 0x98, 0x4c, 0x26, 0x13, 0x89,
    0x44, 0x22, 0x11, 0x88, 0xc4, 0x62, 0xb1, 0x58, 0xac, 0x56, 0xab, 0xd5, 0x6a, 0xb5, 0x5a, 0xad,
    0xd6, 0xeb, 0x75, 0xba, 0xdd, 0x6e, 0xb7, 0x5b, 0x2d, 0x96, 0x4b, 0xa5, 0xd2, 0xe9, 0x74, 0x3a,
    0x9d, 0xce, 0x67, 0x33, 0x19, 0x8c, 0xc6, 0x63, 0x31, 0x18, 0x0c, 0x86, 0xc3, 0xe1, 0x70, 0x38,
    0x9c, 0x4e, 0x27, 0x93, 0xc9, 0xe4, 0xf2, 0x79, 0xbc, 0xde, 0xef, 0x77, 0xbb, 0x5d, 0x2e, 0x17,
    0x8b, 0x45, 0xa2, 0x51, 0x28, 0x14, 0x0a, 0x85, 0x42, 0x21, 0x90, 0x48, 0x24, 0x12, 0x09, 0x04,
    0x82, 0xc1, 0xe0, 0xf0, 0x78, 0x3c, 0x9e, 0x4f, 0xa7, 0xd3, 0x69, 0x34, 0x9a, 0x4d, 0xa6, 0x53,
    0x29, 0x94, 0x4a, 0x25, 0x92, 0x49, 0xa4, 0x52, 0xa9, 0xd4, 0xea, 0xf5, 0xfa, 0x7d, 0xbe, 0xdf,
    0x6f, 0x37, 0x1b, 0x8d, 0x46, 0x23, 0x91, 0xc8, 0x64, 0xb2, 0xd9, 0x6c, 0xb6, 0xdb, 0x6d, 0x36,
    0x9b, 0xcd, 0xe6, 0xf3, 0xf9, 0xfc, 0x7e, 0x3f, 0x1f, 0x8f, 0x47, 0xa3, 0xd1, 0x68, 0xb4, 0xda,
    0xed, 0x76, 0x3b, 0x1d, 0x8e, 0xc7, 0xe3, 0x71, 0xb8, 0xdc, 0xee, 0xf7, 0xfb, 0xfd, 0xfe,
];

const MASK: PsuMask = PsuMask {
    page: 0x02,
    port_group: 0x09,
    vector: 0x12b4,
};
const PORT_A: u8 = 0x24;
const PORT_B: u8 = 0x25;
const CONTROL: u8 = 0x26;
const TIMER: u8 = 0x27;
const EXTERNAL_ENABLED: u8 = 0b01;
const TIMER_ENABLED: u8 = 0b11;

/// A 3851 at the head of the priority chain with a recognisable ROM.
struct Psu {
    chip: Psu3851,
    rom: [u8; ROM_LEN],
    pins: PsuPins,
}

impl Psu {
    fn new() -> Self {
        let mut rom = [0; ROM_LEN];
        for (index, byte) in rom.iter_mut().enumerate() {
            *byte = index.to_le_bytes()[0] ^ (index.to_le_bytes()[1] << 6);
        }
        Self {
            chip: Psu3851::new(MASK),
            rom,
            pins: PsuPins {
                port: [0; 2],
                ext_int: false,
                priority_in: true,
            },
        }
    }

    /// One cycle of `phi` clocks. The device's byte wins over `data`.
    fn cycle(&mut self, romc: Romc, phi: u8, data: u8) -> Option<u8> {
        let driven = self.chip.drive(romc, &self.rom, self.pins);
        self.chip
            .commit(romc, phi, driven.unwrap_or(data), self.pins);
        driven
    }

    fn write_port(&mut self, port: u8, data: u8) {
        self.cycle(Romc::Idle, 6, port);
        self.cycle(Romc::PortWrite, 6, data);
    }

    fn read_port(&mut self, port: u8) -> Option<u8> {
        self.cycle(Romc::Idle, 6, port);
        self.cycle(Romc::PortRead, 6, 0xff)
    }

    fn int_req(&self) -> bool {
        self.chip.int_req(self.pins.priority_in)
    }

    /// Runs single clocks until INT REQ is pulled.
    fn wait_for_request(&mut self) {
        for _ in 0..8000 {
            if self.int_req() {
                return;
            }
            self.cycle(Romc::Idle, 1, 0);
        }
        panic!("no request");
    }

    /// The acknowledge sequence of UG Table 2-7; returns the vector.
    fn acknowledge(&mut self) -> Option<u16> {
        self.cycle(Romc::FreezeInterrupt, 4, 0xff);
        self.cycle(Romc::Idle, 6, 0xff);
        let low = self.cycle(Romc::InterruptVectorLow, 6, 0xff)?;
        let high = self.cycle(Romc::InterruptVectorHigh, 6, 0xff)?;
        Some(u16::from_be_bytes([high, low]))
    }
}

#[test]
fn the_rom_answers_only_its_own_page() {
    let mut psu = Psu::new();
    for address in 0..=u16::MAX {
        psu.chip.state_mut().address.pc0 = address;
        psu.chip.state_mut().address.dc0 = address;
        let inside = (0x0800..0x0c00).contains(&address);
        let byte = psu.rom[usize::from(address % 0x400)];
        for romc in [Romc::FetchOpcode, Romc::ReadData] {
            let driven = psu.chip.drive(romc, &psu.rom, psu.pins);
            assert_eq!(driven, inside.then_some(byte), "{address:04X}");
        }
        let driven = psu.chip.drive(Romc::DriveDc0High, &psu.rom, psu.pins);
        assert_eq!(driven, inside.then_some(address.to_be_bytes()[0]));
    }
}

#[test]
fn the_3851_has_no_second_data_counter() {
    let mut psu = Psu::new();
    psu.chip.state_mut().address.dc0 = 0x0812;
    psu.cycle(Romc::SwapDataCounters, 4, 0);
    assert_eq!(psu.chip.state().address.dc0, 0x0812);
    // The 3853 has one (UG §4.3.3).
    let mut smi = Smi3853::new();
    smi.state_mut().address.dc0 = 0x0812;
    smi.commit(Romc::SwapDataCounters, 4, 0, SmiPins::default());
    assert_eq!(smi.state().address.dc0, 0);
    assert_eq!(smi.state().address.dc1, 0x0812);
}

#[test]
fn io_ports_latch_writes_and_read_wired_with_the_outside() {
    let mut psu = Psu::new();
    psu.write_port(PORT_A, 0x41);
    psu.write_port(PORT_B, 0x0c);
    psu.pins.port = [0x18, 0x01];
    assert_eq!(psu.read_port(PORT_A), Some(0x59));
    assert_eq!(psu.read_port(PORT_B), Some(0x0d));
    // Another group's ports and the write-only ports stay silent.
    assert_eq!(psu.read_port(PORT_A + 4), None);
    assert_eq!(psu.read_port(CONTROL), None);
    assert_eq!(psu.read_port(TIMER), None);
    psu.write_port(PORT_A + 4, 0xff);
    assert_eq!(psu.chip.state().port, [0x41, 0x0c]);
}

/// UG Table 3-5 and Fig. 3-8: the contents step down the table, and a load
/// with N counts times out 31 x N + 2 clocks later.
#[test]
fn the_timer_runs_through_the_documented_table() {
    for (counts, &load) in TIMER_COUNTS.iter().enumerate() {
        let mut psu = Psu::new();
        psu.write_port(TIMER, load);
        for clock in 1..=31 * counts + 2 {
            assert!(!psu.chip.state().interrupt.timer_sync, "{counts} counts");
            psu.cycle(Romc::Idle, 1, 0);
            let shifts = (clock + 29) / 31;
            // The counts continue at 254 after 0.
            let expected = TIMER_COUNTS[(counts + 255 - shifts) % 255];
            assert_eq!(psu.chip.state().interrupt.timer, expected);
        }
        assert!(psu.chip.state().interrupt.timer_sync, "{counts} counts");
    }
}

#[test]
fn the_timer_does_not_care_how_clocks_group_into_cycles() {
    let mut single = Psu::new();
    let mut long = Psu::new();
    single.write_port(TIMER, 0x5a);
    long.write_port(TIMER, 0x5a);
    for _ in 0..2000 {
        for _ in 0..6 {
            single.cycle(Romc::Idle, 1, 0);
        }
        long.cycle(Romc::Idle, 6, 0);
        let states = [single.chip.state(), long.chip.state()];
        assert_eq!(states[0].interrupt.timer, states[1].interrupt.timer);
        assert_eq!(states[0].interrupt.divider, states[1].interrupt.divider);
    }
}

#[test]
fn ff_stops_the_timer() {
    let mut psu = Psu::new();
    psu.write_port(CONTROL, TIMER_ENABLED);
    psu.write_port(TIMER, 0xff);
    for _ in 0..10_000 {
        psu.cycle(Romc::Idle, 6, 0);
    }
    assert_eq!(psu.chip.state().interrupt.timer, 0xff);
    assert!(!psu.int_req());
}

/// UG Figs. 3-11 and 3-12: three flip-flops between the event and INT REQ.
#[test]
fn a_request_reaches_the_line_two_cycles_after_its_event() {
    let mut psu = Psu::new();
    psu.write_port(CONTROL, EXTERNAL_ENABLED);
    psu.pins.ext_int = true;
    let mut line = Vec::new();
    for _ in 0..4 {
        psu.cycle(Romc::Idle, 4, 0);
        line.push(psu.int_req());
    }
    assert_eq!(line, [false, false, true, true]);

    let mut psu = Psu::new();
    psu.write_port(CONTROL, TIMER_ENABLED);
    psu.write_port(TIMER, TIMER_COUNTS[0]);
    let mut line = Vec::new();
    for _ in 0..4 {
        psu.cycle(Romc::Idle, 4, 0);
        line.push(psu.int_req());
    }
    assert_eq!(line, [false, false, true, true]);
}

#[test]
fn the_control_port_selects_one_source_and_the_vector_bit() {
    // Bits 1..0: 00 and 10 none, 01 external, 11 timer. The rest is ignored.
    for control in 0..=255_u8 {
        let mut psu = Psu::new();
        psu.write_port(CONTROL, control);
        psu.write_port(TIMER, TIMER_COUNTS[0]);
        psu.pins.ext_int = true;
        for _ in 0..8 {
            psu.cycle(Romc::Idle, 6, 0);
        }
        let vector = match control & 3 {
            1 => Some(0x12b4),
            3 => Some(0x1234),
            _ => None,
        };
        assert_eq!(psu.int_req(), vector.is_some(), "control {control:02X}");
        assert_eq!(psu.acknowledge(), vector, "control {control:02X}");
        assert!(!psu.int_req());
    }
}

#[test]
fn a_time_out_waits_for_its_source_to_be_enabled() {
    let mut psu = Psu::new();
    psu.write_port(TIMER, TIMER_COUNTS[0]);
    for _ in 0..4 {
        psu.cycle(Romc::Idle, 6, 0);
    }
    assert!(psu.chip.state().interrupt.timer_latch);
    assert!(!psu.int_req());
    psu.write_port(CONTROL, TIMER_ENABLED);
    psu.cycle(Romc::Idle, 4, 0);
    assert!(psu.int_req());
    // An edge of EXT INT is not remembered while its source is disabled.
    let mut psu = Psu::new();
    psu.pins.ext_int = true;
    for _ in 0..4 {
        psu.cycle(Romc::Idle, 6, 0);
    }
    psu.write_port(CONTROL, EXTERNAL_ENABLED);
    for _ in 0..4 {
        psu.cycle(Romc::Idle, 6, 0);
    }
    assert!(!psu.int_req());
}

#[test]
fn port_writes_clear_the_documented_flip_flops() {
    // The timer load clears the interrupt flip-flop, not the request.
    let mut psu = Psu::new();
    psu.write_port(CONTROL, TIMER_ENABLED);
    psu.write_port(TIMER, TIMER_COUNTS[0]);
    psu.wait_for_request();
    psu.write_port(TIMER, 0xff);
    assert!(!psu.chip.state().interrupt.timer_latch);
    assert!(psu.int_req());
    // The control port clears the request.
    psu.write_port(CONTROL, TIMER_ENABLED);
    psu.cycle(Romc::Idle, 6, 0);
    assert!(!psu.int_req());
}

#[test]
fn the_chain_serves_the_first_device_and_freezes_during_an_acknowledge() {
    let mut first = Psu::new();
    let mut second = Psu::new();
    for psu in [&mut first, &mut second] {
        psu.write_port(CONTROL, EXTERNAL_ENABLED);
    }
    second.pins.ext_int = true;
    let mut vectors = Vec::new();
    let sequence = [
        Romc::Idle,
        Romc::Idle,
        Romc::Idle,
        Romc::FreezeInterrupt,
        Romc::Idle,
        Romc::InterruptVectorLow,
        Romc::InterruptVectorHigh,
        Romc::FetchOpcode,
    ];
    for (index, romc) in sequence.into_iter().enumerate() {
        // The first device's event reaches its latch as the freeze begins.
        first.pins.ext_int = index >= 2;
        second.pins.priority_in = first.chip.priority_out(true);
        let answers = [first.cycle(romc, 6, 0), second.cycle(romc, 6, 0)];
        if matches!(romc, Romc::InterruptVectorLow | Romc::InterruptVectorHigh) {
            vectors.push(answers);
        }
        if (3..7).contains(&index) {
            assert!(!first.int_req(), "frozen in cycle {index}");
        }
    }
    assert_eq!(vectors, [[None, Some(0xb4)], [None, Some(0x12)]]);
    // Once the acknowledge is over the first device gets its turn.
    assert!(first.int_req());
    assert!(!second.int_req());
    assert_eq!(first.acknowledge(), Some(0x12b4));
}

/// UG §5.1.3: ports 0C to 0F of the 3853.
#[test]
fn the_3853_has_a_programmable_vector_and_the_same_timer() {
    let pins = SmiPins {
        ext_int: false,
        priority_in: true,
    };
    let mut smi = Smi3853::new();
    let everywhere = |_: u16| true;
    let write = |smi: &mut Smi3853, port: u8, data: u8| {
        smi.commit(Romc::Idle, 6, port, pins);
        smi.commit(Romc::PortWrite, 6, data, pins);
    };
    write(&mut smi, 0x0c, 0x34);
    write(&mut smi, 0x0d, 0xd6);
    for (port, value) in [
        (0x0c, Some(0x34)),
        (0x0d, Some(0xd6)),
        (0x0e, None),
        (0x0f, None),
        (0x04, None),
    ] {
        smi.commit(Romc::Idle, 6, port, pins);
        assert_eq!(smi.drive(Romc::PortRead, pins, everywhere), value);
        smi.commit(Romc::PortRead, 6, value.unwrap_or(0), pins);
    }
    write(&mut smi, 0x0e, TIMER_ENABLED);
    write(&mut smi, 0x0f, TIMER_COUNTS[3]);
    let mut clocks = 0;
    while !smi.int_req(true) {
        smi.commit(Romc::Idle, 1, 0, pins);
        clocks += 1;
        assert!(clocks < 200);
    }
    assert_eq!(clocks, 31 * 3 + 2 + 2);
    smi.commit(Romc::FreezeInterrupt, 4, 0, pins);
    let low = smi.drive(Romc::InterruptVectorLow, pins, everywhere);
    smi.commit(Romc::InterruptVectorLow, 6, 0x56, pins);
    let high = smi.drive(Romc::InterruptVectorHigh, pins, everywhere);
    // Bit 7 of the low byte is the source, whatever the program wrote.
    assert_eq!((high, low), (Some(0x34), Some(0x56)));
    smi.commit(Romc::InterruptVectorHigh, 6, 0x34, pins);
    assert!(!smi.int_req(true));
}

#[test]
fn the_3853_leaves_memory_to_the_board_and_reads_registers_back() {
    let pins = SmiPins::default();
    let mut smi = Smi3853::new();
    smi.state_mut().address.dc0 = 0x2812;
    for (romc, value) in [(Romc::DriveDc0High, 0x28), (Romc::DriveDc0Low, 0x12)] {
        let inside = smi.drive(romc, pins, |address| address == 0x2812);
        assert_eq!(inside, Some(value));
        assert_eq!(smi.drive(romc, pins, |_| false), None);
    }
    assert_eq!(smi.drive(Romc::ReadData, pins, |_| true), None);
}
