// SPDX-License-Identifier: MPL-2.0
//! Devices and the frame runner against references 1 and 2 of the crate
//! header.

use top_joybus::{
    Answer, CONTROLLER_PAK_BYTES, Connector, Controller, ControllerPak, Eeprom, Mouse,
    PIF_RAM_BYTES, Pak, Reply, Request, RumblePak, address_word, button, data_crc, marker, parse,
    run,
};

const EMPTY: Reply = [0; 63];

/// A pak that keeps one block and the last address.
#[derive(Default)]
struct Block {
    address: u16,
    data: [u8; 32],
}

impl Pak for Block {
    fn read(&mut self, address: u16, data: &mut [u8]) {
        self.address = address;
        data.copy_from_slice(&self.data);
    }

    fn write(&mut self, address: u16, data: &[u8]) {
        self.address = address;
        self.data.copy_from_slice(data);
    }
}

#[test]
fn controller_identity() {
    let (mut pad, mut reply) = (Controller::default(), EMPTY);
    let mut status = |pad: &mut Controller| {
        assert_eq!(pad.answer(&[0], &mut reply, &mut ()), Some(3));
        assert_eq!(reply[..2], [0x05, 0x00]);
        reply[2]
    };
    assert_eq!(status(&mut pad), 2);
    pad.set_pak(true);
    // A new pak is announced once.
    assert_eq!([status(&mut pad), status(&mut pad)], [3, 1]);
    pad.set_pak(false);
    assert_eq!(status(&mut pad), 2);
}

#[test]
fn recentre() {
    let mut pad = Controller {
        buttons: button::L | button::R | button::START | button::A,
        stick_x: 10,
        stick_y: 0xf0,
        ..Controller::default()
    };
    assert_eq!(pad.state(), [0x80, 0xb0, 0, 0]);
    pad.buttons = 0;
    (pad.stick_x, pad.stick_y) = (0, 0);
    assert_eq!(pad.state(), [0, 0, 0xf6, 0x10]);
    let mut reply = EMPTY;
    assert_eq!(pad.answer(&[0xff], &mut reply, &mut ()), Some(3));
    assert_eq!(pad.state(), [0; 4]);
}

#[test]
fn pak_access() {
    let (mut pad, mut pak, mut reply) = (Controller::default(), Block::default(), EMPTY);
    let mut write = [0x5a; 35];
    write[0] = 3;
    write[1..3].copy_from_slice(&address_word(0x8000).to_be_bytes());
    let crc = data_crc(&write[3..]);
    let mut read = write;
    read[0] = 2;

    // No pak, then a pak that is not announced: complemented checks.
    for present in [false, true] {
        pad.set_pak(present);
        assert_eq!(pad.answer(&write, &mut reply, &mut pak), Some(1));
        assert_eq!(reply[0], !crc);
        assert_eq!(pad.answer(&read[..3], &mut reply, &mut pak), Some(33));
        assert_eq!((reply[0], reply[31], reply[32]), (0, 0, 0xff));
    }
    assert_eq!(pak.data, [0; 32]);

    pad.answer(&[0], &mut reply, &mut pak);
    assert_eq!(pad.answer(&write, &mut reply, &mut pak), Some(1));
    assert_eq!((reply[0], pak.address), (crc, 0x8000));
    assert_eq!(pad.answer(&read[..3], &mut reply, &mut pak), Some(33));
    assert_eq!((reply[0], reply[31], reply[32]), (0x5a, 0x5a, crc));

    // A wrong address check shows in the next info answer.
    read[2] ^= 1;
    pad.answer(&read[..3], &mut reply, &mut pak);
    assert_eq!((reply[0], reply[32]), (0, 0xff));
    pad.answer(&[0], &mut reply, &mut pak);
    assert_eq!(reply[2], 5);
}

#[test]
fn unknown_commands_get_no_answer() {
    let mut reply = EMPTY;
    let mut pad = Controller::default();
    for sent in [&[4, 0][..], &[0x13, 0], &[9], &[], &[0, 0]] {
        assert_eq!(pad.answer(sent, &mut reply, &mut ()), None);
        assert_eq!(Mouse::default().answer(sent, &mut reply), None);
    }
    assert_eq!(
        Eeprom::default().answer(&[1], &mut reply, &mut [0; 512]),
        None
    );
}

#[test]
fn eeprom_blocks() {
    for (size, id, same) in [(512, 0x80, true), (2048, 0xc0, false)] {
        let mut data = vec![0; size];
        let (mut chip, mut reply) = (Eeprom::default(), EMPTY);
        chip.answer(&[0], &mut reply, &mut data);
        assert_eq!(reply[..3], [0, id, 0]);

        let write = [5, 0x41, 1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(chip.answer(&write, &mut reply, &mut data), Some(1));
        assert_eq!(reply[0], 0);
        // Busy: the identity shows it and a second write is refused.
        chip.answer(&[0], &mut reply, &mut data);
        assert_eq!(reply[2], 0x80);
        chip.answer(&[5, 0x41, 9, 9, 9, 9, 9, 9, 9, 9], &mut reply, &mut data);
        assert_eq!(reply[0], 0x80);
        chip.busy = false;

        // The small chip repeats its 64 blocks.
        assert_eq!(chip.answer(&[4, 0x41], &mut reply, &mut data), Some(8));
        assert_eq!(reply[..8], [1, 2, 3, 4, 5, 6, 7, 8]);
        chip.answer(&[4, 1], &mut reply, &mut data);
        assert_eq!(reply[7] == 8, same);
        assert_eq!(chip.answer(&[4, 0xff], &mut reply, &mut data), Some(8));
    }
}

#[test]
fn mouse_movement() {
    let mut mouse = Mouse {
        buttons: 0xffff,
        moved: [-3, 200],
    };
    let mut reply = EMPTY;
    mouse.answer(&[0], &mut reply);
    assert_eq!(reply[..2], [0x02, 0x00]);
    assert_eq!(mouse.answer(&[1], &mut reply), Some(4));
    assert_eq!(reply[..4], [0xc0, 0x00, 0xfd, 0x7f]);
    mouse.answer(&[1], &mut reply);
    assert_eq!(reply[2..4], [0, 0]);
}

#[test]
fn a_frame_runs_from_the_last_channel() {
    let mut ram = [0; PIF_RAM_BYTES];
    // Channel 0 state, 1 asks too much, 2 empty, 3 reset marker, 4 skipped.
    let bytes = [
        1, 0xc4, 1, 0, 0, 0, 0, // channel 0, with old error flags
        1, 3, 0, 0, 0, 0, // channel 1
        1, 1, 0, 0,    // channel 2
        0xfd, // channel 3
        0x81, 1, 0, 0x77, // channel 4
        0xfe,
    ];
    ram[..bytes.len()].copy_from_slice(&bytes);
    let mut asked = Vec::new();
    run(&parse(&ram), &mut ram.clone(), |channel, request, _| {
        asked.push((channel, request == Request::Reset));
        Answer::NoDevice
    });
    assert_eq!(asked, [(3, true), (2, false), (1, false), (0, false)]);

    let frame = parse(&ram);
    run(&frame, &mut ram, |channel, _, reply| {
        *reply = [0x11; 63];
        match channel {
            0 => Answer::Bytes(9),
            1 => Some(2).into(),
            _ => Answer::NoDevice,
        }
    });
    assert_eq!(ram[..7], [1, 4, 1, 0x11, 0x11, 0x11, 0x11]);
    assert_eq!(ram[7..13], [1, 3 | marker::TIMEOUT, 0, 0x11, 0x11, 0]);
    assert_eq!(ram[13..17], [1, 1 | marker::NO_DEVICE, 0, 0]);
    assert_eq!(ram[21], 0x77);
}

#[test]
fn flags_and_lengths_are_read_when_the_frame_runs() {
    let mut ram = [0; PIF_RAM_BYTES];
    ram[..6].copy_from_slice(&[1, 3, 0, 0, 0, 0]);
    ram[6..9].copy_from_slice(&[1, 0, 0]);
    ram[9] = marker::END;
    let frame = parse(&ram);

    // The reset flag sends no command and leaves the receive length alone.
    ram[0] |= marker::RESET_FLAG;
    ram[1] |= marker::NO_DEVICE;
    // The other transfer now asks for more than there is room for.
    ram[7] = 0x3f;
    let mut asked = Vec::new();
    run(&frame, &mut ram, |channel, request, reply| {
        asked.push((channel, request == Request::Reset));
        *reply = [0; 63];
        reply[54] = 0x55;
        Answer::Bytes(55)
    });
    assert_eq!(asked, [(1, false), (0, true)]);
    // The answer starts at byte 9 and goes on at the start of the RAM.
    assert_eq!(ram[63], 0x55);
    assert_eq!(ram[1], marker::NO_DEVICE | 3);
    assert_eq!(ram[7], 0x3f | marker::TIMEOUT);
    run(&frame, &mut ram, |_, _, reply| {
        *reply = [0x80; 63];
        Answer::Bytes(63)
    });
    assert_eq!(ram[..2], [0x80; 2]);
}

/// Runs a pak command and returns the answer without its check byte.
fn pak_command(sent: &[u8], connector: &mut Connector<'_>) -> Vec<u8> {
    let mut pad = Controller {
        pak_present: true,
        ..Controller::default()
    };
    let mut reply = EMPTY;
    let length = pad.answer(sent, &mut reply, connector);
    reply[..length.expect("an answer") - 1].to_vec()
}

fn pak_read(address: u16, connector: &mut Connector<'_>) -> Vec<u8> {
    let [high, low] = address_word(address).to_be_bytes();
    pak_command(&[2, high, low], connector)
}

fn pak_write(address: u16, data: [u8; 32], connector: &mut Connector<'_>) {
    let [high, low] = address_word(address).to_be_bytes();
    let mut sent = vec![3, high, low];
    sent.extend(data);
    pak_command(&sent, connector);
}

#[test]
fn controller_pak() {
    let mut pak = ControllerPak::default();
    let mut memory = vec![0; CONTROLLER_PAK_BYTES];
    pak_write(
        0x7fe0,
        [7; 32],
        &mut Connector::Memory(&mut pak, &mut memory),
    );
    pak_write(
        0x8000,
        [9; 32],
        &mut Connector::Memory(&mut pak, &mut memory),
    );
    assert_eq!(
        pak_read(0x7fe0, &mut Connector::Memory(&mut pak, &mut memory)),
        [7; 32]
    );
    assert_eq!(
        pak_read(0x8000, &mut Connector::Memory(&mut pak, &mut memory)),
        [0; 32]
    );
    assert_eq!(
        pak_read(0xffe0, &mut Connector::Memory(&mut pak, &mut memory)),
        [0; 32]
    );
    assert_eq!(pak.bank, 0);
    assert_eq!(memory[0x7fe0..], [7; 32]);
    assert!(memory[..0x7fe0].iter().all(|byte| *byte == 0));
}

#[test]
fn controller_pak_switches_between_multiple_banks() {
    let mut pak = ControllerPak::default();
    let mut memory = vec![0; 2 * CONTROLLER_PAK_BYTES];

    // Write distinct blocks to bank 0 and bank 1.
    pak_write(
        0x0020,
        [0x11; 32],
        &mut Connector::Memory(&mut pak, &mut memory),
    );
    pak_write(
        0x8000,
        [1; 32],
        &mut Connector::Memory(&mut pak, &mut memory),
    );
    assert_eq!(pak.bank, 1);
    pak_write(
        0x0020,
        [0x22; 32],
        &mut Connector::Memory(&mut pak, &mut memory),
    );
    pak_write(
        0x7fe0,
        [0x33; 32],
        &mut Connector::Memory(&mut pak, &mut memory),
    );

    // Reads above 0x7FFF return zero without changing banks.
    assert_eq!(
        pak_read(0x8000, &mut Connector::Memory(&mut pak, &mut memory)),
        [0; 32]
    );
    assert_eq!(
        pak_read(0x0020, &mut Connector::Memory(&mut pak, &mut memory)),
        [0x22; 32]
    );
    assert_eq!(
        pak_read(0x7fe0, &mut Connector::Memory(&mut pak, &mut memory)),
        [0x33; 32]
    );

    // Out-of-range bank numbers and writes above 0x8000 are ignored (ares, U-5182).
    pak_write(
        0x8000,
        [2; 32],
        &mut Connector::Memory(&mut pak, &mut memory),
    );
    assert_eq!(pak.bank, 1);
    pak_write(
        0x8020,
        [0; 32],
        &mut Connector::Memory(&mut pak, &mut memory),
    );
    assert_eq!(pak.bank, 1);

    // Switch back to bank 0 and confirm both banks stayed separate.
    pak_write(
        0x8000,
        [0; 32],
        &mut Connector::Memory(&mut pak, &mut memory),
    );
    assert_eq!(pak.bank, 0);
    assert_eq!(
        pak_read(0x0020, &mut Connector::Memory(&mut pak, &mut memory)),
        [0x11; 32]
    );
    assert_eq!(
        pak_read(0x7fe0, &mut Connector::Memory(&mut pak, &mut memory)),
        [0; 32]
    );
    assert_eq!(&memory[0x0020..0x0040], &[0x11; 32]);
    assert_eq!(
        &memory[CONTROLLER_PAK_BYTES + 0x0020..CONTROLLER_PAK_BYTES + 0x0040],
        &[0x22; 32]
    );
}

#[test]
fn rumble_pak() {
    let mut pak = RumblePak::default();
    let mut connector = Connector::Rumble(&mut pak);
    assert_eq!(pak_read(0x8000, &mut connector), [0; 32]);
    pak_write(0x8000, [0x80; 32], &mut connector);
    assert_eq!(pak_read(0xbfe0, &mut connector), [0x80; 32]);
    pak_write(0xc000, [1; 32], &mut connector);
    assert_eq!(pak_read(0xc000, &mut connector), [1; 32]);
    pak_write(0x8000, [0xfe; 32], &mut connector);
    assert_eq!(pak_read(0x8000, &mut connector), [0; 32]);
    assert!(pak.motor && !pak.unlocked);
    pak_write(0xffe0, [0; 32], &mut Connector::Rumble(&mut pak));
    assert!(!pak.motor);
}
