// SPDX-License-Identifier: MPL-2.0
//! Task file decode, reset signature and packet fields.
use top_gdrom::packet::{PacketCommand, address, field16, field24, toc_selects_high_density};
use top_gdrom::regs::{
    AtaCommand, CONTROL_NIEN, DiscFormat, DriveStatus, GdRomState, Register, sector_number,
};

#[test]
fn register_offsets() {
    let expected = [
        (0x18, Register::AlternateStatus),
        (0x80, Register::Data),
        (0x84, Register::ErrorFeatures),
        (0x88, Register::ReasonCount),
        (0x8C, Register::SectorNumber),
        (0x90, Register::ByteCountLow),
        (0x94, Register::ByteCountHigh),
        (0x98, Register::DriveSelect),
        (0x9C, Register::StatusCommand),
    ];
    for (offset, register) in expected {
        // A byte or halfword access inside the word selects the same register.
        for lane in 0..4 {
            assert_eq!(Register::from_offset(offset + lane), Some(register));
        }
    }
    let decoded = (0..0x100)
        .step_by(4)
        .filter(|offset| Register::from_offset(*offset).is_some())
        .count();
    assert_eq!(decoded, expected.len());
}

#[test]
fn reset_signature_is_the_packet_device_one() {
    // ATA packet devices leave 01, 01, 14, EB in the task file.
    let state = GdRomState::reset();
    assert_eq!((state.sector_count, state.reason), (1, 1));
    assert_eq!(state.byte_count.to_le_bytes(), [0x14, 0xEB]);
    assert_eq!((state.status, state.error, state.drive_select), (0, 1, 0));
}

#[test]
fn sector_number_combines_status_and_format() {
    assert_eq!(sector_number(DriveStatus::Pause, DiscFormat::GdRom), 0x81);
    assert_eq!(
        sector_number(DriveStatus::Standby, DiscFormat::CdRomXa),
        0x22
    );
}

#[test]
fn interrupt_output_follows_the_control_mask() {
    let mut state = GdRomState::reset();
    assert!(!state.interrupt_out());
    state.interrupt = true;
    assert!(state.interrupt_out());
    state.control = CONTROL_NIEN;
    assert!(!state.interrupt_out());
}

#[test]
fn command_bytes() {
    // Codes of the ATA packet interface.
    assert_eq!(AtaCommand::from_byte(0xA0), Some(AtaCommand::Packet));
    assert_eq!(
        AtaCommand::from_byte(0xA1),
        Some(AtaCommand::IdentifyDevice)
    );
    assert_eq!(AtaCommand::from_byte(0xEF), Some(AtaCommand::SetFeatures));
    assert_eq!(AtaCommand::from_byte(0x20), None);
    assert_eq!(PacketCommand::from_byte(0x30), Some(PacketCommand::Read));
    assert_eq!(
        PacketCommand::from_byte(0x71),
        Some(PacketCommand::DiscCheck(0x71))
    );
    let known = (0..=u8::MAX)
        .filter(|byte| PacketCommand::from_byte(*byte).is_some())
        .count();
    assert_eq!(known, 16);
}

#[test]
fn packet_fields_are_big_endian() {
    let packet = [0x14, 1, 0x00, 0xB0, 0x5E, 0, 0, 0, 0x01, 0x02, 0x03, 0];
    assert_eq!(field24(&packet, 2), 45_150);
    assert_eq!(field24(&packet, 8), 0x01_0203);
    assert_eq!(field16(&packet, 9), 0x0203);
    assert!(toc_selects_high_density(&packet));
}

#[test]
fn positions_are_frames_or_binary_time() {
    let packet = [0x30, 0, 10, 2, 0, 0, 0, 0, 0, 60, 74, 0];
    assert_eq!(address(&packet, 2, false), Some(0x0A_0200));
    // 10 minutes and 2 seconds is the start of the high-density area.
    assert_eq!(address(&packet, 2, true), Some(45_150));
    assert_eq!(address(&packet, 8, true), None);
}
