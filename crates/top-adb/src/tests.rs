// SPDX-License-Identifier: MPL-2.0
//! Tests of the bus rules with a small device of our own.

use super::*;

/// A device with one pending word and one stored word.
struct Probe {
    link: Link,
    pending: Option<u16>,
    stored: u16,
    activator: bool,
    tests: u32,
}

impl Probe {
    fn new(seed: u16) -> Self {
        Self {
            link: Link::new(ADDRESS_MOUSE, 1, seed),
            pending: None,
            stored: 0,
            activator: false,
            tests: 0,
        }
    }
}

impl Device for Probe {
    fn link(&self) -> &Link {
        &self.link
    }

    fn link_mut(&mut self) -> &mut Link {
        &mut self.link
    }

    fn reset(&mut self) {
        self.pending = None;
        self.stored = 0;
    }

    fn flush(&mut self) {
        self.pending = None;
    }

    fn talk(&self, register: u8) -> Option<Data> {
        match register {
            0 => self.pending.map(Data::word),
            1 => Data::new(&[1, 2, 3, 4, 5, 6, 7, 8]),
            _ => Some(Data::word(self.stored)),
        }
    }

    fn sent(&mut self, register: u8) {
        if register == 0 {
            self.pending = None;
        }
    }

    fn listen(&mut self, register: u8, data: &Data) {
        if register == 2 {
            self.stored = data.first_word();
        }
    }

    fn wants_service(&self) -> bool {
        self.pending.is_some()
    }

    fn knows_handler(&self, handler: u8) -> bool {
        matches!(handler, 1 | 4)
    }

    fn activator_pressed(&self) -> bool {
        self.activator
    }

    fn self_test(&mut self) {
        self.tests += 1;
    }
}

const TALK_0: u8 = 0x3C;
const TALK_3: u8 = 0x3F;
const LISTEN_3: u8 = 0x3B;

fn word(outcome: Outcome) -> Option<u16> {
    outcome.data.map(|data| data.first_word())
}

#[test]
fn command_bytes() {
    assert_eq!(Command::from_byte(0x70), Command::SendReset);
    assert_eq!(Command::from_byte(0x21), Command::Flush { address: 2 });
    assert_eq!(
        Command::from_byte(0x2A),
        Command::Listen {
            address: 2,
            register: 2
        }
    );
    assert_eq!(
        Command::from_byte(TALK_0),
        Command::Talk {
            address: 3,
            register: 0
        }
    );
    for byte in [0x32, 0x33, 0x34, 0x37] {
        assert_eq!(Command::from_byte(byte), Command::Reserved);
    }
}

#[test]
fn data_has_two_to_eight_bytes() {
    assert_eq!(Data::new(&[1]), None);
    assert_eq!(Data::new(&[0; 9]), None);
    let data = Data::new(&[0x12, 0x34, 0x56]).expect("three bytes are allowed");
    assert_eq!(data.as_slice(), [0x12, 0x34, 0x56]);
    assert_eq!(data.first_word(), 0x1234);
}

#[test]
fn a_device_answers_only_with_new_data() {
    let mut probe = Probe::new(1);
    let mut devices: [&mut dyn Device; 1] = [&mut probe];
    assert_eq!(transact(&mut devices, TALK_0, None).data, None);
    probe.pending = Some(0x8081);
    let mut devices: [&mut dyn Device; 1] = [&mut probe];
    let outcome = transact(&mut devices, TALK_0, None);
    assert_eq!(word(outcome), Some(0x8081));
    assert!(!outcome.service_request);
    assert_eq!(transact(&mut devices, TALK_0, None).data, None);
    // Nobody lives at address 2.
    assert_eq!(transact(&mut devices, 0x2F, None).data, None);
}

#[test]
fn listen_and_flush_reach_the_device() {
    let mut probe = Probe::new(1);
    probe.pending = Some(5);
    let mut devices: [&mut dyn Device; 1] = [&mut probe];
    transact(&mut devices, 0x3A, Some(Data::word(0xBEEF)));
    assert_eq!(word(transact(&mut devices, 0x3E, None)), Some(0xBEEF));
    transact(&mut devices, 0x31, None);
    assert_eq!(transact(&mut devices, TALK_0, None).data, None);
}

#[test]
fn a_waiting_device_asks_while_another_is_addressed() {
    let mut probe = Probe::new(1);
    probe.pending = Some(5);
    let mut devices: [&mut dyn Device; 1] = [&mut probe];
    assert!(transact(&mut devices, 0x2C, None).service_request);
    // Keep the address, forbid the request.
    transact(&mut devices, LISTEN_3, Some(Data::word(0x0300)));
    assert!(!transact(&mut devices, 0x2C, None).service_request);
    assert_eq!(probe.link.identity().first_word() & 0xF0FF, 0x4001);
}

#[test]
fn register_3_changes_handler_and_address() {
    let mut probe = Probe::new(1);
    let listen = |probe: &mut Probe, value| {
        transact(&mut [probe], LISTEN_3, Some(Data::word(value)));
    };
    listen(&mut probe, 0x6904);
    assert_eq!((probe.link.address, probe.link.handler), (3, 4));
    listen(&mut probe, 0x6952);
    assert_eq!(probe.link.handler, 4);
    listen(&mut probe, 0x69FF);
    assert_eq!((probe.tests, probe.link.address), (1, 3));
    listen(&mut probe, 0x69FD);
    assert_eq!(probe.link.address, 3);
    probe.activator = true;
    listen(&mut probe, 0x69FD);
    assert_eq!((probe.link.address, probe.link.handler), (9, 4));

    transact(&mut [&mut probe], 0x00, None);
    assert_eq!((probe.link.address, probe.link.handler), (3, 1));
}

#[test]
fn the_smaller_answer_wins_and_the_other_keeps_its_data() {
    let mut first = Probe::new(1);
    let mut second = Probe::new(2);
    first.pending = Some(0x8100);
    second.pending = Some(0x80FF);
    let mut devices: [&mut dyn Device; 2] = [&mut first, &mut second];
    assert_eq!(word(transact(&mut devices, TALK_0, None)), Some(0x80FF));
    assert_eq!(word(transact(&mut devices, TALK_0, None)), Some(0x8100));
    assert_eq!(transact(&mut devices, TALK_0, None).data, None);
}

#[test]
fn the_host_separates_equal_devices() {
    let mut first = Probe::new(0x1234);
    let mut second = Probe::new(0x4321);
    let mut devices: [&mut dyn Device; 2] = [&mut first, &mut second];
    let mut free = 0x0F_u16;
    // Two equal random numbers can move both at once; the seeds avoid it.
    while transact(&mut devices, TALK_3, None).data.is_some() {
        transact(&mut devices, LISTEN_3, Some(Data::word(free << 8 | 0xFE)));
        free -= 1;
    }
    assert_eq!(free, 0x0D);
    let mut addresses = [first.link.address, second.link.address];
    addresses.sort_unstable();
    assert_eq!(addresses, [0x0E, 0x0F]);
}

#[test]
fn equal_answers_move_together() {
    let mut first = Probe::new(7);
    let mut second = Probe::new(7);
    let mut devices: [&mut dyn Device; 2] = [&mut first, &mut second];
    assert!(transact(&mut devices, TALK_3, None).data.is_some());
    transact(&mut devices, LISTEN_3, Some(Data::word(0x0FFE)));
    assert_eq!((first.link.address, second.link.address), (15, 15));
}

#[test]
fn nominal_times() {
    let mut probe = Probe::new(1);
    let mut devices: [&mut dyn Device; 1] = [&mut probe];
    let command = 800 + 65 + 800 + 65;
    assert_eq!(
        transact(&mut devices, TALK_0, None).duration_us(),
        command + 260
    );
    assert_eq!(transact(&mut devices, 0x31, None).duration_us(), command);
    assert_eq!(
        transact(&mut devices, TALK_3, None).duration_us(),
        command + 200 + 1700 + 65
    );
    probe.pending = Some(0);
    let mut devices: [&mut dyn Device; 1] = [&mut probe];
    assert_eq!(
        transact(&mut devices, 0x2C, None).duration_us(),
        command - 65 + 300 + 260
    );
}
