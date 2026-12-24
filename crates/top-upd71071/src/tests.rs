// SPDX-License-Identifier: MPL-2.0
//! Register values and timing expectations follow NEC tables 3–8 and figures 12–31.

use super::*;

#[derive(Default)]
struct Bus {
    memory_read: Option<(u32, Width)>,
    memory_write: Option<(u32, Width, u16)>,
    device_read: Option<(u8, Width)>,
    device_write: Option<(u8, Width, u16)>,
}

impl DmaBus for Bus {
    fn read_mem8(&mut self, address: u32) -> u8 {
        self.memory_read = Some((address, Width::Byte));
        0xA6
    }

    fn read_mem16(&mut self, address: u32) -> u16 {
        self.memory_read = Some((address, Width::Word));
        0xB7A6
    }

    fn write_mem8(&mut self, address: u32, value: u8) {
        self.memory_write = Some((address, Width::Byte, u16::from(value)));
    }

    fn write_mem16(&mut self, address: u32, value: u16) {
        self.memory_write = Some((address, Width::Word, value));
    }

    fn read_io8(&mut self, channel: u8) -> u8 {
        self.device_read = Some((channel, Width::Byte));
        0x38
    }

    fn read_io16(&mut self, channel: u8) -> u16 {
        self.device_read = Some((channel, Width::Word));
        0x4938
    }

    fn write_io8(&mut self, channel: u8, value: u8) {
        self.device_write = Some((channel, Width::Byte, u16::from(value)));
    }

    fn write_io16(&mut self, channel: u8, value: u16) {
        self.device_write = Some((channel, Width::Word, value));
    }
}

fn program(dma: &mut DmaState, channel: u8, mode: u8, address: u32, count: u16) {
    dma.write(1, channel);
    for (register, value) in (2..).zip(count.to_le_bytes()) {
        dma.write(register, value);
    }
    for (register, value) in (4..=6).zip(address.to_le_bytes()) {
        dma.write(register, value);
    }
    dma.write(10, mode);
}

fn transfer(dma: &mut DmaState, bus: &mut Bus) -> Transfer {
    let Step::Transfer(result) = dma.step(bus) else {
        panic!("expected a transfer unit");
    };
    result
}

fn pointer(dma: &DmaState) -> u32 {
    u32::from_le_bytes([dma.peek(4), dma.peek(5), dma.peek(6), 0])
}

#[test]
fn register_map_and_width() {
    let mut dma = DmaState::new();
    assert_eq!(dma.peek16(2), None);
    assert!(!dma.write16(2, 0x5678));
    dma.write(0, 2);
    assert_eq!(dma.read(0), 0);
    for channel in 0..4 {
        dma.write(1, 0xF8 | channel);
        assert_eq!(dma.read(1), 1 << channel);
        dma.write(1, channel | 4);
        assert_eq!(dma.read(1), 0x10 | (1 << channel));
    }
    for register in 0..16 {
        let expected = matches!(register, 2 | 4 | 8 | 12);
        assert_eq!(dma.peek16(register).is_some(), expected);
        if !matches!(register, 2 | 4 | 8) {
            assert!(!dma.write16(register, 0xFFFF));
        }
    }

    assert!(dma.write16(2, 0x1234));
    assert!(dma.write16(4, 0x5678));
    dma.write(6, 0x9A);
    assert_eq!([dma.read(2), dma.read(3)], [0x34, 0x12]);
    assert_eq!(dma.read16(4), Some(0x5678));
    assert_eq!(pointer(&dma), 0x9A_5678);
    assert!(dma.write16(8, 0xFF35));
    assert_eq!(dma.read16(8), Some(0x0335));
    assert_eq!([dma.read(8), dma.read(9)], [0x35, 3]);
    dma.write(8, 0xA0);
    dma.write(9, 1);
    assert_eq!(dma.read16(8), Some(0x01A0));
    dma.write(10, 0xFF);
    assert_eq!(dma.read(10), 0xFD);
    dma.write(14, 0xF3);
    dma.write(15, 0xF5);
    assert_eq!(dma.read(14), 3);
    assert_eq!(dma.read(15), 5);
    for register in [7, 11, 12, 13] {
        dma.write(register, 0xFF);
        assert_eq!(dma.read(register), 0);
    }
    assert_eq!(dma.read16(12), Some(0));
}

#[test]
fn last_unit_reloads_base_or_masks_request() {
    for auto in [false, true] {
        let mut dma = DmaState::new();
        let mut bus = Bus::default();
        dma.write(0, 2);
        program(&mut dma, 2, if auto { 0x90 } else { 0x80 }, 0x12_3456, 1);
        dma.write(1, 6);
        dma.write(2, 7);
        assert!(dma.write16(4, 0xCDAB));
        dma.write(6, 0x56);
        assert_eq!(dma.peek16(2), Some(7));
        assert_eq!(pointer(&dma), 0x56_CDAB);
        dma.write(1, 2);
        assert_eq!(dma.peek16(2), Some(1));
        assert_eq!(pointer(&dma), 0x12_3456);
        dma.write(15, 0xB);
        dma.set_request(2, true);
        let first = transfer(&mut dma, &mut bus);
        assert_eq!(first.address, 0x12_3456);
        assert!(!first.terminal_count);
        assert_eq!(dma.peek16(2), Some(0));
        let last = transfer(&mut dma, &mut bus);
        assert_eq!(last.address, 0x12_3457);
        assert!(last.terminal_count);
        assert!(!last.external_end);
        assert!(!dma.bus_request());
        assert_eq!(dma.peek(11), 0x44);
        assert_eq!(dma.read(11), 0x44);
        assert_eq!(dma.read(11), 0x40);
        if auto {
            assert_eq!(dma.peek(15), 0xB);
            assert_eq!(dma.peek16(2), Some(7));
            assert_eq!(pointer(&dma), 0x56_CDAB);
        } else {
            assert_eq!(dma.peek(15), 0xF);
            assert_eq!(dma.peek16(2), Some(0xFFFF));
            assert_eq!(pointer(&dma), 0x12_3458);
        }
        assert!(bus.memory_read.is_none() && bus.memory_write.is_none());
        assert!(bus.device_read.is_none() && bus.device_write.is_none());
    }
}

#[test]
fn all_io_directions_and_widths() {
    for (mode, word_bus, width, direction) in [
        (0x84, true, Width::Byte, Direction::IoToMemory),
        (0x85, true, Width::Word, Direction::IoToMemory),
        (0x88, true, Width::Byte, Direction::MemoryToIo),
        (0x89, true, Width::Word, Direction::MemoryToIo),
        (0x85, false, Width::Byte, Direction::IoToMemory),
    ] {
        let mut dma = DmaState::new();
        let mut bus = Bus::default();
        dma.write(0, if word_bus { 2 } else { 0 });
        program(&mut dma, 3, mode, 0xFE_4321, 0);
        dma.write(14, 8);
        let result = transfer(&mut dma, &mut bus);
        let word = width == Width::Word;
        let address = if word { 0xFE_4320 } else { 0xFE_4321 };
        assert_eq!(
            result,
            Transfer {
                channel: 3,
                address,
                destination: None,
                direction,
                width,
                terminal_count: true,
                external_end: false,
                acknowledge_level: Some(false),
                clocks: 4,
            }
        );
        assert_eq!(pointer(&dma), 0xFE_4322);
        if direction == Direction::IoToMemory {
            assert_eq!(bus.device_read, Some((3, width)));
            assert_eq!(
                bus.memory_write,
                Some((address, width, if word { 0x4938 } else { 0x38 }))
            );
        } else {
            assert_eq!(bus.memory_read, Some((address, width)));
            assert_eq!(
                bus.device_write,
                Some((3, width, if word { 0xB7A6 } else { 0xA6 }))
            );
        }
    }
}

#[test]
fn address_wraps_in_both_directions_at_both_widths() {
    for (mode, initial, addresses) in [
        (0x80, 0xFF_FFFF, [0xFF_FFFF, 0]),
        (0xA0, 0, [0, 0xFF_FFFF]),
        (0x81, 0xFF_FFFF, [0xFF_FFFE, 0]),
        (0xA1, 1, [0, 0xFF_FFFE]),
    ] {
        let mut dma = DmaState::new();
        let mut bus = Bus::default();
        dma.write(0, 2);
        program(&mut dma, 0, mode, initial, 1);
        dma.write(14, 1);
        for address in addresses {
            assert_eq!(transfer(&mut dma, &mut bus).address, address);
        }
    }
}

#[test]
fn single_releases_or_interleaves_in_hold_mode() {
    for hold in [false, true] {
        let mut dma = DmaState::new();
        let mut bus = Bus::default();
        for channel in 0..2 {
            program(&mut dma, channel, 0x40, 0, 2);
            dma.set_request(channel, true);
        }
        dma.write(15, 0xC);
        dma.write(9, u8::from(hold));
        assert_eq!(transfer(&mut dma, &mut bus).channel, 0);
        assert_eq!(dma.bus_request(), hold);
        if hold {
            assert_eq!(transfer(&mut dma, &mut bus).channel, 1);
            dma.set_request(1, false);
            assert_eq!(transfer(&mut dma, &mut bus).channel, 0);
        }
        assert!(!dma.bus_request());
        assert_eq!(dma.step(&mut bus), Step::Idle);
        assert!(dma.bus_request());
        assert_eq!(transfer(&mut dma, &mut bus).channel, 0);
    }
}

#[test]
fn demand_release_keeps_grant_and_hold_rearbitrates() {
    for hold in [false, true] {
        let mut dma = DmaState::new();
        let mut bus = Bus::default();
        program(&mut dma, 1, 0, 0, 4);
        program(&mut dma, 0, 0, 0, 4);
        dma.write(15, 0xC);
        dma.write(9, u8::from(hold));
        dma.set_request(1, true);
        assert_eq!(transfer(&mut dma, &mut bus).channel, 1);
        dma.set_request(0, true);
        assert_eq!(transfer(&mut dma, &mut bus).channel, u8::from(!hold));
        dma.set_request(1, false);
        if !hold {
            assert!(!dma.bus_request());
            assert_eq!(dma.step(&mut bus), Step::Idle);
        }
        assert_eq!(transfer(&mut dma, &mut bus).channel, 0);
    }
}

#[test]
fn block_ignores_request_changes_and_external_end_releases_or_switches() {
    for hold in [false, true] {
        let mut dma = DmaState::new();
        let mut bus = Bus::default();
        program(&mut dma, 1, 0x90, 0x1234, 4);
        program(&mut dma, 0, 0x80, 0, 4);
        dma.write(15, 0xC);
        dma.write(9, u8::from(hold));
        dma.set_request(1, true);
        assert_eq!(transfer(&mut dma, &mut bus).channel, 1);
        dma.set_request(1, false);
        dma.set_request(0, true);
        dma.set_end(false);
        let ended = transfer(&mut dma, &mut bus);
        assert_eq!(ended.channel, 1);
        assert_eq!(ended.address, 0x1235);
        assert!(ended.external_end);
        assert!(!ended.terminal_count);
        assert_eq!(dma.read(11), 0x12);
        assert_eq!(dma.peek(15), 0xC);
        dma.write(1, 1);
        assert_eq!(pointer(&dma), 0x1234);
        assert_eq!(dma.peek(2), 4);
        assert_eq!(dma.bus_request(), hold);
        if !hold {
            assert_eq!(dma.step(&mut bus), Step::Idle);
        }
        dma.set_end(true);
        assert_eq!(transfer(&mut dma, &mut bus).channel, 0);
    }
}

#[test]
fn compressed_timing_requires_a_continuing_service_and_unchanged_upper_address() {
    for (mode, hold, start, clocks) in [
        (0x80, 0, 0x01FE, [4, 3, 4, 3]),
        (0xA0, 1, 0x0201, [4, 3, 4, 3]),
        (0x00, 0, 0x01FE, [4, 3, 4, 3]),
        (0x00, 1, 0x01FE, [4; 4]),
    ] {
        let mut dma = DmaState::new();
        let mut bus = Bus::default();
        program(&mut dma, 0, mode, start, 8);
        dma.write(8, 8);
        dma.write(9, hold);
        dma.write(15, 0xE);
        dma.set_request(0, true);
        for expected in clocks {
            assert_eq!(transfer(&mut dma, &mut bus).clocks, expected);
        }
    }
}

#[test]
fn software_requests_bypass_mask_and_respect_release_or_hold() {
    for hold in [false, true] {
        let mut dma = DmaState::new();
        let mut bus = Bus::default();
        program(&mut dma, 0, 0, 0x12, 3);
        program(&mut dma, 1, 0x40, 0x34, 3);
        dma.write(9, u8::from(hold));
        dma.write(14, 3);
        assert_eq!(dma.peek(11), 0);
        assert_eq!(dma.peek(15), 15);
        assert_eq!(transfer(&mut dma, &mut bus).address, 0x12);
        assert_eq!(dma.peek(14), if hold { 2 } else { 0 });
        assert_eq!(dma.bus_request(), hold);
        if hold {
            assert_eq!(transfer(&mut dma, &mut bus).address, 0x34);
            assert_eq!(dma.peek(14), 0);
        }
    }
}

#[test]
fn rotation_and_cascade() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    for channel in 0..4 {
        program(&mut dma, channel, 0x40, 0, 6);
        dma.set_request(channel, true);
    }
    dma.write(15, 0);
    dma.write(8, 0x10);
    dma.write(9, 1);
    for expected in [0, 1, 2, 3, 0] {
        assert_eq!(transfer(&mut dma, &mut bus).channel, expected);
    }
    dma.write(1, 1);
    dma.write(10, 0xC0);
    dma.write(8, 0x90);
    dma.write(14, 8);
    for _ in 0..2 {
        assert_eq!(
            dma.step(&mut bus),
            Step::Cascade {
                channel: 1,
                acknowledge_level: true
            }
        );
        assert_eq!(dma.peek(2), 5);
    }
    dma.set_request(1, false);
    assert!(!dma.bus_request());
    assert_eq!(dma.step(&mut bus), Step::Idle);
    assert_eq!(dma.peek(14), 0);
    assert_eq!(transfer(&mut dma, &mut bus).channel, 2);
}

#[test]
fn polarity_dma_disable_initialize_and_reset() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    dma.write(0, 2);
    program(&mut dma, 0, 0x84, 0xFF_3456, 0);
    dma.write(15, 0xE);
    dma.write(8, 0xC4);
    for channel in 1..4 {
        dma.set_request(channel, true);
    }
    assert_eq!(dma.peek(11), 0x10);
    assert!(!dma.bus_request());
    assert_eq!(dma.step(&mut bus), Step::Idle);
    dma.write(8, 0xC0);
    assert!(dma.bus_request());
    let result = transfer(&mut dma, &mut bus);
    assert_eq!(result.acknowledge_level, Some(true));
    assert!(result.terminal_count);
    dma.write(14, 8);
    dma.write(0, 1);
    assert_eq!(dma.peek(1), 1);
    assert_eq!(dma.peek(10), 0);
    assert_eq!(dma.peek16(8), Some(0));
    assert_eq!(dma.peek(11) & 0xF, 0);
    assert_eq!(dma.peek(14), 0);
    assert_eq!(dma.peek(15), 15);
    assert_eq!(dma.peek16(2), Some(0xFFFF));
    assert_eq!(pointer(&dma), 0xFF_3457);
    dma.reset();
    assert_eq!(dma.peek16(2), None);
    assert_eq!(pointer(&dma), 0xFF_3457);
}

#[test]
fn copies_use_two_cycles_and_the_temporary_register() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    dma.write(0, 2);
    program(&mut dma, 0, 0x01, 0x1234, 1);
    program(&mut dma, 1, 0x21, 0x5678, 1);
    dma.write(8, 0x0B);
    dma.write(14, 0x9);
    for (destination, terminal_count) in [(0x5678, false), (0x5676, true)] {
        assert_eq!(
            transfer(&mut dma, &mut bus),
            Transfer {
                channel: 0,
                address: 0x1234,
                destination: Some(destination),
                direction: Direction::MemoryToMemory,
                width: Width::Word,
                terminal_count,
                external_end: false,
                acknowledge_level: None,
                clocks: 8,
            }
        );
        assert_eq!(bus.memory_read, Some((0x1234, Width::Word)));
        assert_eq!(bus.memory_write, Some((destination, Width::Word, 0xB7A6)));
        assert_eq!(dma.peek16(12), Some(0xB7A6));
        assert_eq!([dma.peek(12), dma.peek(13)], [0xA6, 0xB7]);
    }
    assert_eq!(dma.peek(14), 8);
    assert_eq!(dma.read(11), 3);
    assert!(bus.device_read.is_none() && bus.device_write.is_none());
}

#[test]
fn byte_copy_uses_matching_lanes_and_end_masks_the_pair() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    dma.write(0, 2);
    program(&mut dma, 0, 0xC0, 0x1235, 2);
    program(&mut dma, 1, 0, 0x5678, 2);
    dma.write(8, 1);
    dma.write(14, 1);
    assert_eq!(dma.step(&mut bus), Step::Unsupported { channel: 0 });
    assert_eq!(dma.step(&mut bus), Step::Idle);
    dma.write(4, 0x79);
    dma.write(15, 0);
    dma.set_request(0, true);
    dma.set_end(false);
    let result = transfer(&mut dma, &mut bus);
    assert!(!result.terminal_count);
    assert!(result.external_end);
    assert_eq!(bus.memory_write, Some((0x5679, Width::Byte, 0xA6)));
    assert_eq!(dma.peek16(12), Some(0xA600));
    assert_eq!(dma.peek(15), 3);
}

#[test]
fn hold_yields_before_restarting_an_auto_initialized_demand_channel() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    program(&mut dma, 0, 0x10, 0x1234, 0);
    dma.write(9, 1);
    dma.write(15, 0xE);
    dma.set_request(0, true);
    assert!(transfer(&mut dma, &mut bus).terminal_count);
    assert!(!dma.bus_request());
    assert_eq!(dma.step(&mut bus), Step::Idle);
    assert!(dma.bus_request());
    assert_eq!(transfer(&mut dma, &mut bus).address, 0x1234);
}

#[test]
fn memory_copy_auto_initializes_both_channels() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    program(&mut dma, 0, 0x10, 0x1234, 0);
    program(&mut dma, 1, 0x10, 0x5678, 0);
    dma.write(8, 1);
    dma.write(15, 0xC);
    dma.set_request(0, true);
    let result = transfer(&mut dma, &mut bus);
    assert!(result.terminal_count);
    assert_eq!(result.destination, Some(0x5678));
    assert_eq!(dma.peek(15), 0xC);
    assert_eq!(dma.step(&mut bus), Step::Idle);
    assert_eq!(transfer(&mut dma, &mut bus), result);
}

#[test]
fn software_only_cascade_grants_once_in_hold_mode() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    program(&mut dma, 2, 0xC0, 0x1234, 4);
    dma.write(14, 4);
    assert!(!dma.bus_request());
    dma.write(9, 1);
    assert!(dma.bus_request());
    assert_eq!(
        dma.step(&mut bus),
        Step::Cascade {
            channel: 2,
            acknowledge_level: false
        }
    );
    assert!(!dma.bus_request());
    assert_eq!(dma.step(&mut bus), Step::Idle);
    assert_eq!(dma.peek(14), 0);
    assert_eq!(dma.peek(2), 4);
    assert_eq!(pointer(&dma), 0x1234);
}

#[test]
fn reserved_direction_does_not_transfer() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    program(&mut dma, 0, 0x8C, 0x1234, 0);
    dma.write(14, 1);
    assert_eq!(dma.step(&mut bus), Step::Unsupported { channel: 0 });
    assert_eq!(pointer(&dma), 0x1234);
    assert_eq!(dma.peek(2), 0);
    assert_eq!(dma.peek(11), 0);
    assert_eq!(dma.peek(14), 0);
}

#[test]
fn disabled_idle_boundary_completes_pending_release() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    program(&mut dma, 0, 0x40, 0, 1);
    dma.write(15, 0xE);
    dma.set_request(0, true);
    assert!(!transfer(&mut dma, &mut bus).terminal_count);
    assert!(!dma.bus_request());
    dma.write(8, 4);
    assert_eq!(dma.step(&mut bus), Step::Idle);
    assert!(!dma.bus_request());
    dma.write(8, 0);
    assert!(dma.bus_request());
    assert!(transfer(&mut dma, &mut bus).terminal_count);
}

#[test]
fn snapshot_round_trip_continues_compressed_block() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    program(&mut dma, 2, 0x80, 0xAB_1234, 2);
    dma.write(8, 8);
    dma.write(14, 4);
    assert_eq!(transfer(&mut dma, &mut bus).clocks, 4);

    let restored = round_trip(&dma);
    assert_eq!(restored, dma);
    assert!(restored.valid());
    let mut restored = restored;
    assert!(restored.bus_request());
    let result = transfer(&mut restored, &mut bus);
    assert_eq!(result.channel, 2);
    assert_eq!(result.address, 0xAB_1235);
    assert_eq!(result.clocks, 3);
    assert!(!result.terminal_count);
    assert!(transfer(&mut restored, &mut bus).terminal_count);
    assert!(restored.valid());
}

#[test]
fn snapshot_validation_rejects_reserved_mode_bits_and_impossible_grants() {
    let mut bad_mode = DmaState::new();
    bad_mode.channels[3].mode = 0x02;
    for invalid in [
        bad_mode,
        DmaState {
            active: 2,
            release: true,
            excluded: 1,
            ..DmaState::new()
        },
        DmaState {
            active: 2,
            excluded: 1,
            ..DmaState::new()
        },
        DmaState {
            release: true,
            ..DmaState::new()
        },
    ] {
        assert!(!round_trip(&invalid).valid());
    }
}

fn round_trip(state: &DmaState) -> DmaState {
    extern crate std;
    use std::vec::Vec;
    use top_state::{Pod, Put};

    #[derive(Default)]
    struct Writer(Vec<u8>);

    impl Put for Writer {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    let mut restored = DmaState::new();
    let mut writer = Writer::default();
    state.put(&mut writer);
    let mut input = writer.0.as_slice();
    restored.get(&mut input).unwrap();
    assert!(input.is_empty());
    writer.0.clear();
    state.put_file(&mut writer);
    let mut input = writer.0.as_slice();
    let mut restored_file = DmaState::new();
    restored_file.get_file(&mut input).unwrap();
    assert!(input.is_empty());
    assert_eq!(restored_file, restored);
    restored
}

#[test]
fn channel_one_external_request_still_serves_its_device_with_copy_enabled() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    program(&mut dma, 0, 0, 0x1234, 4);
    program(&mut dma, 1, 0x48, 0x5678, 0);
    dma.write(8, 1);
    dma.write(15, 0xD);
    dma.set_request(1, true);
    let result = transfer(&mut dma, &mut bus);
    assert_eq!(result.channel, 1);
    assert_eq!(result.direction, Direction::MemoryToIo);
    assert_eq!(result.address, 0x5678);
    assert_eq!(result.destination, None);
    assert_eq!(result.acknowledge_level, Some(false));
    assert_eq!(bus.device_write, Some((1, Width::Byte, 0xA6)));
    assert!(bus.memory_write.is_none());
    dma.write(1, 0);
    assert_eq!(pointer(&dma), 0x1234);
    assert_eq!(dma.peek(2), 4);
    assert_eq!(dma.peek(12), 0);
}

#[test]
fn software_block_runs_to_terminal_count_in_both_bus_modes() {
    for hold in [false, true] {
        let mut dma = DmaState::new();
        let mut bus = Bus::default();
        program(&mut dma, 0, 0x80, 0x1234, 2);
        program(&mut dma, 1, 0x40, 0xABCD, 0);
        dma.write(9, u8::from(hold));
        dma.write(14, 3);
        for (address, terminal_count) in [(0x1234, false), (0x1235, false), (0x1236, true)] {
            assert!(dma.bus_request());
            assert_eq!(dma.peek(14), 3);
            let result = transfer(&mut dma, &mut bus);
            assert_eq!(result.channel, 0);
            assert_eq!(result.address, address);
            assert_eq!(result.terminal_count, terminal_count);
        }
        assert_eq!(dma.peek(14), if hold { 2 } else { 0 });
        assert_eq!(dma.bus_request(), hold);
        if hold {
            assert_eq!(transfer(&mut dma, &mut bus).channel, 1);
        }
    }
}

#[test]
fn initialize_clears_a_nonzero_temporary_register() {
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    dma.write(0, 2);
    program(&mut dma, 0, 1, 0x1234, 0);
    program(&mut dma, 1, 1, 0x5678, 0);
    dma.write(8, 1);
    dma.write(14, 1);
    assert!(transfer(&mut dma, &mut bus).terminal_count);
    assert_eq!(dma.read16(12), Some(0xB7A6));
    dma.write(0, 1);
    assert_eq!(dma.read16(12), Some(0));
}

#[test]
fn next_channel_names_the_channel_of_the_next_step() {
    for hold in [false, true] {
        let mut dma = DmaState::new();
        let mut bus = Bus::default();
        program(&mut dma, 0, 0x44, 0x1234, 1);
        program(&mut dma, 3, 0x44, 0x5678, 1);
        dma.write(9, u8::from(hold));
        dma.write(15, 0);
        assert_eq!(dma.next_channel(), None);
        dma.set_request(0, true);
        dma.set_request(3, true);
        let mut served = 0;
        for _ in 0..12 {
            let next = dma.next_channel();
            assert_eq!(next.is_some(), dma.bus_request());
            match (dma.step(&mut bus), next) {
                (Step::Transfer(unit), Some(channel)) => {
                    assert_eq!(unit.channel, channel);
                    served += 1;
                }
                (Step::Idle, None) => {}
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(served, 4);
    }
    // Bus hold: channel 0 takes a demand transfer over between two units.
    let mut dma = DmaState::new();
    let mut bus = Bus::default();
    program(&mut dma, 0, 4, 0x1234, 1);
    program(&mut dma, 3, 4, 0x5678, 1);
    dma.write(9, 1);
    dma.write(15, 0);
    dma.set_request(3, true);
    assert_eq!(transfer(&mut dma, &mut bus).channel, 3);
    assert_eq!(dma.next_channel(), Some(3));
    dma.set_request(0, true);
    assert_eq!(dma.next_channel(), Some(0));
    assert_eq!(transfer(&mut dma, &mut bus).channel, 0);
}
