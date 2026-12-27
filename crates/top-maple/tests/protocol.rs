// SPDX-License-Identifier: MPL-2.0
//! Frame header, addresses, status block and controller condition, checked
//! against the public protocol description (Comstedt, "Maple Bus").
use top_maple::device::ControllerCondition;
use top_maple::frame::{Address, Command, Header, TableEntry, TablePattern};
use top_maple::function::{DeviceInfo, FunctionSet, padded};

#[test]
fn addresses() {
    assert_eq!(Address::host(3).0, 0xC0);
    assert_eq!(Address::main(1).0, 0x60);
    assert_eq!(Address::socket(2, 1).0, 0x82);
    assert_eq!(Address(0x82).socket_index(), Some(1));
    // A main device reports its sockets next to its own bit.
    let main = Address(0x61);
    assert!(main.is_main());
    assert_eq!((main.port(), main.sockets()), (1, 1));
    assert_eq!(main.socket_index(), None);
    assert_eq!(Address(0x03).socket_index(), None);
}

#[test]
fn header_bytes_and_reply() {
    // Bytes in memory: command, recipient, sender, word count.
    let word = u32::from_le_bytes([9, 0x20, 0x00, 1]);
    let header = Header::from_word(word);
    assert_eq!(
        Command::from_byte(header.command),
        Some(Command::GetCondition)
    );
    assert_eq!(header.recipient, Address::main(0));
    assert_eq!((header.sender, header.words), (Address::host(0), 1));
    assert_eq!(header.to_word(), word);
    let reply = header.reply(Command::DataTransfer, 3);
    assert_eq!(reply.to_word().to_le_bytes(), [8, 0x00, 0x20, 3]);
}

#[test]
fn command_codes() {
    for byte in 0..=u8::MAX {
        if let Some(command) = Command::from_byte(byte) {
            assert_eq!(command.to_byte(), byte);
        }
    }
    for (command, code) in [
        (Command::NoResponse, -1),
        (Command::FunctionNotSupported, -2),
        (Command::UnknownCommand, -3),
        (Command::RequestResend, -4),
        (Command::FileError, -5),
        (Command::LcdError, -6),
        (Command::SetCondition, 14),
    ] {
        assert_eq!(command.to_byte().cast_signed(), code);
    }
    assert_eq!(Command::from_byte(0), None);
    assert_eq!(Command::from_byte(0x80), None);
}

#[test]
fn transfer_table_entry() {
    let last = TableEntry(0x8002_0001);
    assert!(last.is_last());
    assert_eq!((last.port(), last.words()), (2, 1));
    assert_eq!(last.pattern(), TablePattern::Normal);
    assert_eq!(TableEntry(0x0000_0200).pattern(), TablePattern::LightGun);
    assert_eq!(TableEntry(0x0000_0700).pattern(), TablePattern::Nop);
    assert_eq!(
        TableEntry(0x0000_0500).pattern(),
        TablePattern::Undefined(5)
    );
}

#[test]
fn device_status_layout() {
    let info = DeviceInfo {
        functions: FunctionSet::STORAGE
            .union(FunctionSet::LCD)
            .union(FunctionSet::TIMER),
        function_data: [0x1122_3344, 2, 3],
        area_code: 0xFF,
        connector_direction: 1,
        product_name: padded(b"NAME"),
        licence: padded(b"LICENCE"),
        standby_current: 0x0102,
        maximum_current: 0x0304,
    };
    let bytes: Vec<u8> = info
        .to_words()
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect();
    assert_eq!(bytes.len(), 112);
    assert_eq!(bytes[..4], [0, 0, 0, 0x0E]);
    assert_eq!(bytes[4..8], [0x11, 0x22, 0x33, 0x44]);
    assert_eq!(bytes[16..18], [0xFF, 1]);
    assert_eq!(bytes[18..23], *b"NAME ");
    assert_eq!(bytes[48..56], *b"LICENCE ");
    // The currents are little-endian, the function words big-endian.
    assert_eq!(bytes[108..], [0x02, 0x01, 0x04, 0x03]);
}

#[test]
fn function_words_on_the_wire() {
    assert_eq!(FunctionSet::CONTROLLER.to_wire(), 0x0100_0000);
    assert_eq!(
        FunctionSet::from_wire(0x0E00_0000),
        FunctionSet(0x0000_000E)
    );
    assert!(FunctionSet(0x0E).contains(FunctionSet::LCD));
    assert!(!FunctionSet(0x0E).contains(FunctionSet::VIBRATION));
}

#[test]
fn padding_fills_and_cuts() {
    assert_eq!(padded::<4>(b"AB"), *b"AB  ");
    assert_eq!(padded::<2>(b"ABC"), *b"AB");
}

#[test]
fn controller_condition_bytes() {
    let mut pad = ControllerCondition::idle();
    pad.buttons &= !(ControllerCondition::A | ControllerCondition::X);
    pad.triggers = [0x10, 0x20];
    pad.axes = [1, 2, 0x80, 0x80];
    let bytes = pad.to_words().map(u32::to_le_bytes);
    assert_eq!(bytes[0], [0, 0, 0, 1]);
    // Buttons (A is bit 2, X is bit 10), right trigger, left trigger.
    assert_eq!(bytes[1], [0xFB, 0xFB, 0x10, 0x20]);
    assert_eq!(bytes[2], [1, 2, 0x80, 0x80]);
}
