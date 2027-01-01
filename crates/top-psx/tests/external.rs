// SPDX-License-Identifier: MPL-2.0
//! The lines that an arcade board takes out of the processor package: the
//! bit-serial pins, the external interrupt and the DMA addresses.

use top_psx::{
    ByteShift, ClockEdge, ControllerPort, InterruptController, Source,
    dma::{self, Device, Dma},
    sio0::control,
};
use top_state::{Pod, Put};

const MIB: u32 = 1 << 20;

/// A device that puts out a bit on each falling edge and reads one on each
/// rising edge while it is selected.
struct Chip {
    selected: bool,
    output: u8,
    level: bool,
    input: u8,
}

impl Chip {
    const fn new(output: u8) -> Self {
        Self {
            selected: true,
            output,
            level: true,
            input: 0,
        }
    }

    /// Takes one edge and returns the level of the shared data line.
    fn edge(&mut self, edge: ClockEdge, line: bool) -> bool {
        if !self.selected {
            return true;
        }
        match edge {
            ClockEdge::Fall { .. } => {
                self.level = self.output & 1 != 0;
                self.output >>= 1;
            }
            ClockEdge::Rise => self.input = (self.input >> 1) | (u8::from(line) << 7),
        }
        self.level
    }
}

/// A port that sends at this reload value.
fn port(baud: u16) -> ControllerPort {
    let mut port = ControllerPort::new();
    port.write_baud(baud);
    port.write_control(control::TRANSMIT | control::SELECT);
    port
}

/// Moves one byte through the pins. `meanwhile` runs after every edge with
/// the count of edges so far. Returns what the port received, the clocks
/// that passed, and the clock of every edge.
fn exchange(
    port: &mut ControllerPort,
    sent: u8,
    chip: &mut Chip,
    mut meanwhile: impl FnMut(usize, &mut ControllerPort, &mut Chip),
) -> (u8, u32, Vec<u32>) {
    port.write_data(sent);
    let byte = port.start().expect("the byte starts");
    let mut shift = ByteShift::new(byte, port.clocks_per_bit());
    let mut line = true;
    let mut clock = 0;
    let mut times = Vec::new();
    loop {
        while let Some(edge) = shift.edge() {
            if let ClockEdge::Fall { data } = edge {
                line = data;
            }
            let input = chip.edge(edge, line);
            if edge == ClockEdge::Rise {
                shift.sample(input);
            }
            times.push(clock);
            meanwhile(times.len(), port, chip);
        }
        let end = port.wait().expect("the byte still moves");
        let clocks = end.min(shift.wait().unwrap_or(u32::MAX));
        shift.step(clocks);
        clock += clocks;
        if port.step(clocks) {
            break;
        }
    }
    assert_eq!(shift.wait(), None, "every edge came before the end");
    port.finish(shift.received());
    (port.read_data(), clock, times)
}

#[test]
fn a_byte_crosses_the_pins_in_the_time_of_the_port() {
    for baud in [1, 2, 3, 0x22, 0x88] {
        let mut port = port(baud);
        let bit = port.clocks_per_bit();
        for (sent, answer) in [(0x01, 0x5a), (0x42, 0x80), (0xff, 0x00), (0x00, 0xff)] {
            let mut chip = Chip::new(answer);
            let (received, clocks, times) = exchange(&mut port, sent, &mut chip, |_, _, _| {});
            assert_eq!((received, chip.input), (answer, sent), "{baud:#x}");
            assert_eq!(clocks, bit * 8);
            let expected: Vec<u32> = (0..8)
                .flat_map(|index| [index * bit, index * bit + bit / 2])
                .collect();
            assert_eq!(times, expected, "{baud:#x}");
        }
    }
}

#[test]
fn a_chip_that_leaves_the_line_stops_answering_in_the_same_bit() {
    // The chip is deselected after each edge in turn.
    for last in 0..=16_usize {
        let mut port = port(0x88);
        let mut chip = Chip::new(0x00);
        chip.selected = last > 0;
        let (received, _, _) = exchange(&mut port, 0x00, &mut chip, |count, _, chip| {
            chip.selected &= count < last;
        });
        // A bit counts only if the chip still drives it at the rising edge.
        let bits = u32::try_from(last / 2).unwrap();
        assert_eq!(received, 0xff_u8.checked_shl(bits).unwrap_or(0), "{last}");
    }
}

#[test]
fn a_new_bit_rate_waits_for_the_next_byte() {
    let mut port = port(0x88);
    let mut chip = Chip::new(0x33);
    let (received, clocks, _) = exchange(&mut port, 0x55, &mut chip, |count, port, _| {
        if count == 3 {
            port.write_baud(0x22);
        }
    });
    assert_eq!((received, clocks), (0x33, 0x88 * 8));
    let (_, clocks, _) = exchange(&mut port, 0x55, &mut Chip::new(0), |_, _, _| {});
    assert_eq!(clocks, 0x22 * 8);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn a_byte_goes_on_after_a_save_between_any_two_edges() {
    for cut in 0..=16 {
        let mut shift = ByteShift::new(0xa5, 6);
        let mut seen = Vec::new();
        for index in 0..=16 {
            if index == cut {
                let mut bytes = Bytes(Vec::new());
                shift.put(&mut bytes);
                shift = ByteShift::new(0, 1);
                shift.get(&mut bytes.0.as_slice()).unwrap();
            }
            assert_eq!(shift.clock_high(), index % 2 == 0);
            let Some(wait) = shift.wait() else { break };
            shift.step(wait);
            let edge = shift.edge().unwrap();
            if let ClockEdge::Fall { data } = edge {
                seen.push(data);
            } else {
                shift.sample(seen.len().is_multiple_of(3));
            }
        }
        let sent = (0..8).map(|bit| (0xa5 >> bit) & 1 != 0);
        assert_eq!(seen, sent.collect::<Vec<_>>());
        assert_eq!(shift.received(), 0b0010_0100);
    }
}

#[test]
fn the_expansion_line_interrupts_once_while_it_is_held() {
    let mut interrupts = InterruptController::new();
    assert_eq!(Source::EXPANSION.bit(), 1 << 10);
    interrupts.write_mask(1 << 10);
    interrupts.set_line(Source::EXPANSION, true);
    assert!(interrupts.cpu_line());

    // The program clears the latch before it serves the device.
    interrupts.write_stat(!(1 << 10));
    interrupts.set_line(Source::EXPANSION, true);
    assert_eq!(interrupts.read_stat(), 0);
    assert!(!interrupts.cpu_line());

    // Then the device lets go and asks again.
    interrupts.set_line(Source::EXPANSION, false);
    assert!(!interrupts.cpu_line());
    interrupts.set_line(Source::EXPANSION, true);
    assert!(interrupts.cpu_line());
}

#[test]
fn dma_addresses_reach_the_last_word_of_sixteen_mebibytes() {
    let top = 16 * MIB - 4;
    let mut dma = Dma::new();
    dma.set_address(Device::OrderingTable, top);
    assert_eq!(dma.channel(Device::OrderingTable).madr(), top);

    // A list may have a node in the last word. Only the marker ends it, and
    // the marker is no address of a word.
    assert!(!dma::list_ends(top));
    assert!(dma::list_ends(dma::LIST_END));
    assert_eq!(dma::list_header(0x0300_0000 | top), (top, 3));
    assert_eq!(dma::ordering_table_word(top, false), top - 4);
}
