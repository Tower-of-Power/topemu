// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};

use top_upd71071::Transfer;

use super::*;
use crate::map::{Location, Region};
use crate::memory::tests::memory;

const TO_MEMORY: u8 = 0x04;
const TO_DEVICE: u8 = 0x08;
const WORD: u8 = 0x01;

/// Video memory cycles.
#[derive(Default)]
struct Video(Vec<(Region, u32, u16, bool)>);

impl Windows for Video {
    fn read(&mut self, _: Location, _: bool) -> u16 {
        0x7788
    }

    fn write(&mut self, location: Location, value: u16, word: bool) {
        self.0.push((location.region, location.offset, value, word));
    }
}

/// Gives a rising sequence and records what it takes.
#[derive(Default)]
struct Ends {
    next: u8,
    taken: Vec<(Source, u16, bool)>,
    asked: Vec<Source>,
}

impl Devices for Ends {
    fn read(&mut self, source: Source, word: bool) -> u16 {
        self.asked.push(source);
        let low = self.next;
        self.next += 1 + u8::from(word);
        u16::from_le_bytes([low, if word { low + 1 } else { 0 }])
    }

    fn write(&mut self, source: Source, value: u16, word: bool) {
        self.taken.push((source, value, word));
    }
}

/// Program a channel through the ports, with a 32-bit address.
fn program(dma: &mut Dma, channel: u8, mode: u8, address: u32, units: u16) {
    dma.write(0xa0, 2);
    dma.write(0xa1, channel);
    dma.write(0xaa, mode);
    for (port, byte) in (0xa4..).zip(address.to_le_bytes()) {
        dma.write(port, byte);
    }
    let [low, high] = (units - 1).to_le_bytes();
    dma.write(0xa2, low);
    dma.write(0xa3, high);
    let mask = dma.peek(0xaf) & !(1 << channel);
    dma.write(0xaf, mask);
}

fn run(dma: &mut Dma, memory: &mut Memory, video: &mut Video, ends: &mut Ends) -> Vec<Transfer> {
    let mut units = Vec::new();
    while dma.bus_request() {
        match dma.step(memory, video, ends) {
            Step::Transfer(unit) => units.push(unit),
            step => panic!("{step:?}"),
        }
    }
    // The controller gives the bus back before it looks at the requests again.
    assert_eq!(dma.step(memory, video, ends), Step::Idle);
    units
}

#[test]
fn device_addresses_go_to_their_windows() {
    for (address, bus) in [
        (0x8000_1234, 0xa0_1234),
        (0x8010_1234, 0xb0_1234),
        (0x8100_0008, 0xc0_0008),
        (0x4000_0010, 0xc8_0010),
        (0xc000_0020, 0xd0_0020),
        (0xc0f0_0020, 0xd0_0020),
        (0xc208_0000, 0xe8_0000),
        (0xc214_0000, 0xf4_0000),
        (0xc220_0fff, 0xf8_0fff),
        // An offset stays in its window.
        (0x8108_0000, 0xc0_0000),
        (0x4008_0000, 0xc8_0000),
        (0xc228_1000, 0xf8_1000),
        (0xfffc_0000, 0xfc_0000),
        // No translation: 24 lines.
        (0x0012_3456, 0x12_3456),
        (0x8020_0000, 0x20_0000),
        (0x0512_3456, 0x12_3456),
    ] {
        assert_eq!(
            translate((address >> 24) as u8, address),
            bus,
            "{address:08x}"
        );
    }
}

#[test]
fn the_cd_fills_main_memory() {
    let (mut dma, mut memory) = (Dma::POWER_ON, memory());
    let (mut video, mut ends) = (Video::default(), Ends::default());
    program(&mut dma, 3, TO_MEMORY | WORD, 0x0001_2340, 4);
    assert!(!dma.bus_request());
    dma.set_request(Source::Cd, true);
    let units = run(&mut dma, &mut memory, &mut video, &mut ends);
    let ended: Vec<bool> = units.iter().map(|unit| unit.terminal_count).collect();
    assert_eq!(ended, [false, false, false, true]);
    let bytes: Vec<u8> = (0..9)
        .map(|i| memory.read(0x1_2340 + i, false, &mut video) as u8)
        .collect();
    assert_eq!(bytes, [0, 1, 2, 3, 4, 5, 6, 7, 0]);
    assert_eq!(ends.asked, [Source::Cd; 4]);
    // The end flag of channel 3 and its request; a read clears the flag.
    assert_eq!((dma.read(0xab), dma.read(0xab)), (0x88, 0x80));
}

#[test]
fn dma_crosses_into_the_card_only_when_fitted() {
    use crate::map::RamSize;

    for (ram, second) in [(RamSize::Standard, 0xffff), (RamSize::Expanded, 0x0302)] {
        let mut memory = crate::memory::tests::with_ram(ram);
        let (mut video, mut ends) = (Video::default(), Ends::default());
        let mut dma = Dma::POWER_ON;
        program(&mut dma, 3, TO_MEMORY | WORD, 0x1f_fffe, 2);
        dma.set_request(Source::Cd, true);
        run(&mut dma, &mut memory, &mut video, &mut ends);
        assert_eq!(memory.read(0x1f_fffe, true, &mut video), 0x0100);
        assert_eq!(memory.read(0x20_0000, true, &mut video), second);
        assert_eq!(memory.read(0, true, &mut video), 0);
    }
}

#[test]
fn a_high_byte_sends_the_data_to_video_memory() {
    let (mut dma, mut memory) = (Dma::POWER_ON, memory());
    let (mut video, mut ends) = (Video::default(), Ends::default());
    program(&mut dma, 3, TO_MEMORY | WORD, 0x8010_0100, 2);
    dma.set_request(Source::Cd, true);
    run(&mut dma, &mut memory, &mut video, &mut ends);
    assert_eq!(
        video.0,
        [
            (Region::VramOneLayer, 0x100, 0x0100, true),
            (Region::VramOneLayer, 0x102, 0x0302, true),
        ]
    );
}

#[test]
fn the_floppy_works_in_both_directions() {
    let (mut dma, mut memory) = (Dma::POWER_ON, memory());
    let (mut video, mut ends) = (Video::default(), Ends::default());
    ends.next = 0x50;
    dma.set_request(Source::Floppy, true);
    program(&mut dma, 0, TO_MEMORY, 0x2001, 3);
    run(&mut dma, &mut memory, &mut video, &mut ends);
    program(&mut dma, 0, TO_DEVICE, 0x2001, 3);
    run(&mut dma, &mut memory, &mut video, &mut ends);
    let taken = [0x50, 0x51, 0x52].map(|value| (Source::Floppy, value, false));
    assert_eq!(ends.taken, taken);
    // The device address applies to reads of memory too.
    program(&mut dma, 0, TO_DEVICE, 0x8000_0000, 1);
    run(&mut dma, &mut memory, &mut video, &mut ends);
    assert_eq!(ends.taken.last(), Some(&(Source::Floppy, 0x88, false)));
}

#[test]
fn a_channel_without_a_device_never_transfers() {
    let mut dma = Dma::POWER_ON;
    for channel in [1, 2] {
        assert_eq!(Source::on(channel), None);
        program(&mut dma, channel, TO_MEMORY, 0x3000, 4);
    }
    for source in [Source::Floppy, Source::Cd] {
        assert_eq!(Source::on(source.channel()), Some(source));
        dma.set_request(source, true);
    }
    // The two devices request, but their channels are masked.
    assert!(!dma.bus_request());
    assert_eq!(dma.peek(0xab), 0x90);
}

#[test]
fn the_request_polarity_does_not_start_a_channel_without_a_device() {
    let mut dma = Dma::POWER_ON;
    for channel in [1, 2] {
        program(&mut dma, channel, TO_MEMORY, 0x3000, 4);
    }
    // Active low: only the two lines that a device holds low request.
    dma.write(0xa8, 0x40);
    assert_eq!(dma.peek(0xab), 0x90);
    assert!(!dma.bus_request() && dma.valid());
    // Back to active high, by the control register and by a software reset.
    dma.write(0xa8, 0);
    assert_eq!(dma.peek(0xab), 0);
    dma.write(0xa8, 0x40);
    dma.write(0xa0, 1);
    dma.write(0xaf, 0);
    assert_eq!(dma.peek(0xab), 0);
    assert!(!dma.bus_request() && dma.valid());
}

#[test]
fn a_software_request_without_a_device_reads_open_bus() {
    let (mut dma, mut memory) = (Dma::POWER_ON, memory());
    let (mut video, mut ends) = (Video::default(), Ends::default());
    program(&mut dma, 1, TO_MEMORY, 0x3000, 1);
    dma.write(0xae, 2);
    assert_eq!(run(&mut dma, &mut memory, &mut video, &mut ends).len(), 1);
    assert_eq!(memory.read(0x3000, true, &mut video), 0x00ff);
    assert_eq!(ends.asked, vec![]);
}

#[test]
fn a_copy_uses_the_high_byte_of_each_channel() {
    let (mut dma, mut memory) = (Dma::POWER_ON, memory());
    let (mut video, mut ends) = (Video::default(), Ends::default());
    program(&mut dma, 0, 0, 0x8000_0000, 1);
    program(&mut dma, 1, 0, 0x8100_0000, 1);
    dma.write(0xa8, 1);
    dma.write(0xae, 1);
    assert!(matches!(
        dma.step(&mut memory, &mut video, &mut ends),
        Step::Transfer(Transfer {
            destination: Some(0),
            ..
        })
    ));
    assert_eq!(memory.sprite_ram()[..2], [0x88, 0]);
}

#[test]
fn every_channel_keeps_its_high_byte() {
    let mut dma = Dma::POWER_ON;
    for channel in 0..4 {
        dma.write(0xa1, channel);
        dma.write(0xa7, 0x80 + channel);
    }
    // A software reset keeps them, as it keeps the addresses.
    dma.write(0xa0, 1);
    for channel in 0..4 {
        // Also with the base registers selected.
        dma.write(0xa1, channel | 4);
        assert_eq!(
            (dma.peek(0xa7), dma.read(0xa7)),
            (0x80 + channel, 0x80 + channel)
        );
    }
    assert!(dma.valid());
}

#[test]
fn a_channel_that_takes_the_bus_over_uses_its_own_high_byte() {
    let (mut dma, mut memory) = (Dma::POWER_ON, memory());
    let (mut video, mut ends) = (Video::default(), Ends::default());
    program(&mut dma, 3, TO_MEMORY, 0x8000_0000, 4);
    program(&mut dma, 0, TO_MEMORY, 0x8010_0000, 4);
    // Bus hold: a channel of higher priority interrupts a demand transfer.
    dma.write(0xa9, 1);
    dma.set_request(Source::Cd, true);
    dma.step(&mut memory, &mut video, &mut ends);
    dma.set_request(Source::Floppy, true);
    dma.step(&mut memory, &mut video, &mut ends);
    let regions = [video.0[0].0, video.0[1].0];
    assert_eq!(regions, [Region::VramTwoLayers, Region::VramOneLayer]);
    assert_eq!(ends.asked, [Source::Cd, Source::Floppy]);
}
