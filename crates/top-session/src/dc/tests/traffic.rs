// SPDX-License-Identifier: MPL-2.0
//! A synthetic SH-4 program starts Maple DMA while the drive resets, then
//! sends a packet and PIO data. All log controls go through the public probe.

use top_host_api::{
    DC_MAX_LOG_ENTRIES, DC_SH4_BUS, DcCommand, DcGdCommand, DcMapleHeader, DcMapleTransfer,
    DcProbeExt, DebugError, FamilyCommand, WorkspaceCommand,
};

use super::*;

const DRIVE: u32 = 0xA05F_7000;
const ALT: u32 = DRIVE + 0x18;
const DATA: u32 = DRIVE + 0x80;
const COMMAND: u32 = DRIVE + 0x9C;
const MODE: [u8; 12] = [0x12, 0, 2, 0, 2, 0, 6, 7, 8, 9, 10, 11];

fn console() -> DcSession {
    let mut stores: Vec<_> = OFFSETS
        .map(|offset| REGS + offset)
        .into_iter()
        .zip(VGA)
        .collect();
    // Discover the controller, reuse its reply buffer for a poll, then
    // address the VMU with a protected buffer. Try an unknown command,
    // a bad length and an empty port.
    let mut table = vec![0, 0x0C00_2000, 0x0000_2001];
    table.extend([1, 0x0C00_2000, 0x0100_2009, 0x0100_0000]);
    table.extend([0, 0, 0x0000_0101]);
    table.extend([0, 0x0C00_2100, 0x0000_2073]);
    table.extend([0, 0x0C00_2200, 0x0100_2009]);
    table.extend([0x8003_0000, 0x0C00_2300, 0x00C0_E001]);
    stores.extend((0xAC00_0100..).step_by(4).zip(table));
    stores.extend([
        (0xA05F_6C8C, 0x6155_007F),
        (0xA05F_6C04, 0x0C00_0100),
        (0xA05F_6C14, 1),
        (0xA05F_6C18, 1),
        (COMMAND, 0xA1), // still in reset
        (DRIVE + 0x84, 0x83),
        (COMMAND, 0x08),
        (ALT, 0),
        (DRIVE + 0x88, 0x22),
        (DRIVE + 0x90, 0x34),
        (DRIVE + 0x94, 0x12),
        (COMMAND, 0xA0),
        (COMMAND, 0x90), // busy
        (ALT, 8),
    ]);
    for pair in MODE.chunks_exact(2) {
        stores.push((DATA, u16::from_le_bytes([pair[0], pair[1]]).into()));
    }
    // Set Mode data phase. The speed changes to 3.
    stores.extend([(DATA, 0xFFFF), (ALT, 8), (DATA, 3), (ALT, 0)]);
    let rom = program_with_access(&stores, &[], |code, address, value| match address {
        ALT => {
            // Poll BSY and DRQ without acknowledging the drive interrupt.
            let expected = u16::try_from(value).unwrap();
            code.extend([0x6010, 0xC988, 0x8800 | expected, 0x8BFB]);
        }
        DATA => code.push(0x2101),    // mov.w r0,@r1
        COMMAND => code.push(0x2100), // mov.b r0,@r1
        _ => code.push(0x2102),       // mov.l r0,@r1
    });
    let card = VmuConfig {
        path: DevicePath {
            port: 0,
            sockets: [1, 0, 0],
        },
        unit: [1; 32],
        flash: None,
    };
    let profile = ConsoleProfile {
        cable: Cable::Vga,
        ..ConsoleProfile::default()
    };
    DcSession::boot_with_vmus(setup(profile, rom), NonZeroU64::MIN, &Serial, &[card]).unwrap()
}

fn inspect(session: &mut DcSession) -> &dyn DcProbeExt {
    session.probe().unwrap().dc_ext().unwrap()
}

fn send(session: &mut DcSession, command: DcCommand) -> Result<(), DebugError> {
    let action = WorkspaceCommand::Family(FamilyCommand::Dc(command));
    assert!(!action.requires_pause());
    action.apply(session.probe().unwrap())
}

#[test]
fn maple_records_frames_before_buffer_reuse_and_distinguishes_silence_from_errors() {
    let mut session = console();
    send(&mut session, DcCommand::MapleLog(Some(12))).unwrap();
    after(&mut session, 3);
    let log = inspect(&mut session).dc_maple_log().unwrap();
    assert_eq!((log.capacity, log.dropped, log.entries.len()), (12, 0, 12));
    let events = &log.entries;
    for pair in events.chunks_exact(2) {
        assert_eq!(pair[0].address, pair[1].address);
        assert_eq!(pair[0].port, pair[1].port);
        assert_eq!(pair[0].reply, pair[1].reply);
        assert!(pair[1].at.edge < session.cut().edge);
    }
    assert!(events.windows(2).all(|p| p[0].at.edge <= p[1].at.edge));
    assert_eq!(events[0].address, 0x0C00_0108);
    assert_eq!(events[0].reply, Some(0x0C00_2000));
    assert_eq!(events[0].at, events[1].at);
    let DcMapleTransfer::Reply { header, payload } = &events[1].transfer else {
        panic!("missing device status");
    };
    assert_eq!((header.command, header.sender, header.words), (5, 0x21, 28));
    assert_eq!(payload.len(), 28);
    assert_eq!(payload[0], 0x0100_0000);
    assert_eq!(
        events[2].transfer,
        DcMapleTransfer::Request {
            header: DcMapleHeader {
                command: 9,
                recipient: 0x20,
                sender: 0,
                words: 1,
            },
            words: 2,
            payload: Some(vec![0x0100_0000]),
        }
    );
    let DcMapleTransfer::Reply { header, payload } = &events[3].transfer else {
        panic!("missing condition");
    };
    assert_eq!((header.command, header.recipient), (8, 0));
    assert_eq!(payload, &[0x0100_0000, 0xFFFF, 0x8080_8080]);
    assert_eq!(events[5].reply, None);
    assert!(matches!(
        events[5].transfer,
        DcMapleTransfer::Reply {
            header: DcMapleHeader {
                command: 5,
                sender: 1,
                ..
            },
            ..
        }
    ));
    assert!(matches!(
        events[7].transfer,
        DcMapleTransfer::Reply {
            header: DcMapleHeader { command: 0xFD, .. },
            ..
        }
    ));
    assert!(matches!(
        events[8].transfer,
        DcMapleTransfer::Request {
            header: DcMapleHeader { words: 1, .. },
            words: 1,
            payload: None,
        }
    ));
    assert_eq!(events[10].port, 3);
    for i in [9, 11] {
        assert_eq!(events[i].transfer, DcMapleTransfer::Timeout);
        // 300 μs from send start, less the 40 bits already sent.
        assert_eq!(
            events[i].at.edge - events[i - 1].at.edge,
            560 * DcTimebase::MAPLE_BIT
        );
    }
    let ram = session.system().machine().main_memory();
    assert_eq!(ram[0x2000], 8);
    assert_eq!(&ram[0x2300..0x2304], &[0xFF; 4]);
    assert!(inspect(&mut session).dc_gdrom_log().is_none());
}

#[test]
fn drive_log_preserves_admission_task_file_and_packet_without_acknowledging_irq() {
    let mut session = console();
    send(&mut session, DcCommand::GdRomLog(Some(8))).unwrap();
    after(&mut session, 3);
    let drive = &session.system().machine().board().drive;
    assert_eq!(drive.read_speed(), 3);
    assert!(drive.interrupt());
    let status = drive.state().regs.status;
    let mut bytes = [0; 4];
    inspect(&mut session)
        .peek(DC_SH4_BUS, u64::from(COMMAND), &mut bytes)
        .unwrap();
    assert_eq!(bytes, [status, 0, 0, 0]);
    let log = inspect(&mut session).dc_gdrom_log().unwrap();
    let ata = |opcode, accepted| DcGdCommand::Ata { opcode, accepted };
    assert_eq!(
        log.entries
            .iter()
            .map(|event| event.command)
            .collect::<Vec<_>>(),
        [
            ata(0xA1, false),
            ata(8, true),
            ata(0xA0, true),
            ata(0x90, false),
            DcGdCommand::Packet(MODE),
        ]
    );
    let events = &log.entries;
    assert!(events.windows(2).all(|p| p[0].at.edge < p[1].at.edge));
    assert_eq!(events[1].features, 0x83);
    assert_eq!(events[2].features, 0);
    assert_eq!(events[3].status, 0x80);
    assert_eq!(events[4].status & 0x88, 8);
    assert_eq!(events[4].byte_count, 0x1234);
    assert_eq!(events[4].sector_count, 0x22);
    assert_eq!(inspect(&mut session).dc_gdrom_log().unwrap(), log);
    assert!(session.system().machine().board().drive.interrupt());
    assert!(inspect(&mut session).dc_maple_log().is_none());
}

#[test]
fn log_commands_bound_each_history_independently_and_reject_invalid_limits_atomically() {
    use DcCommand::{ClearGdRomLog, ClearMapleLog, GdRomLog, MapleLog};

    let mut session = console();
    for clear in [ClearMapleLog, ClearGdRomLog] {
        assert_eq!(send(&mut session, clear), Err(DebugError::Unavailable));
    }
    send(&mut session, MapleLog(Some(1))).unwrap();
    send(&mut session, GdRomLog(Some(2))).unwrap();
    after(&mut session, 3);
    let maple = inspect(&mut session).dc_maple_log().unwrap();
    let drive = inspect(&mut session).dc_gdrom_log().unwrap();
    assert_eq!((maple.entries.len(), maple.dropped), (1, 11));
    assert_eq!(maple.entries[0].transfer, DcMapleTransfer::Timeout);
    assert_eq!((drive.entries.len(), drive.dropped), (2, 3));
    assert_eq!(drive.entries[1].command, DcGdCommand::Packet(MODE));
    let cut = session.cut();
    let hash = session.state_hash().unwrap();
    for limit in [0, DC_MAX_LOG_ENTRIES + 1, usize::MAX] {
        for command in [MapleLog(Some(limit)), GdRomLog(Some(limit))] {
            assert_eq!(send(&mut session, command), Err(DebugError::InvalidTarget));
        }
    }
    assert_eq!(inspect(&mut session).dc_maple_log().unwrap(), maple);
    send(&mut session, ClearMapleLog).unwrap();
    let empty = inspect(&mut session).dc_maple_log().unwrap();
    assert_eq!(
        (empty.capacity, empty.dropped, empty.entries.len()),
        (1, 0, 0)
    );
    assert_eq!(inspect(&mut session).dc_gdrom_log().unwrap(), drive);
    send(&mut session, ClearGdRomLog).unwrap();
    let empty = inspect(&mut session).dc_gdrom_log().unwrap();
    assert_eq!(
        (empty.capacity, empty.dropped, empty.entries.len()),
        (2, 0, 0)
    );
    send(&mut session, MapleLog(Some(DC_MAX_LOG_ENTRIES))).unwrap();
    send(&mut session, MapleLog(None)).unwrap();
    send(&mut session, GdRomLog(None)).unwrap();
    assert!(inspect(&mut session).dc_maple_log().is_none());
    assert!(inspect(&mut session).dc_gdrom_log().is_none());
    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), hash);
}

fn assert_empty(session: &mut DcSession) {
    let maple = inspect(session).dc_maple_log().unwrap();
    let drive = inspect(session).dc_gdrom_log().unwrap();
    assert_eq!(
        (maple.capacity, maple.dropped, maple.entries.len()),
        (16, 0, 0)
    );
    assert_eq!(
        (drive.capacity, drive.dropped, drive.entries.len()),
        (16, 0, 0)
    );
}

#[test]
fn speculative_traffic_stays_private_and_only_successful_timeline_changes_clear_logs() {
    let mut session = console();
    let context = StateContext::SameInstance;
    let start = session.save_bytes(context).unwrap();
    send(&mut session, DcCommand::MapleLog(Some(16))).unwrap();
    send(&mut session, DcCommand::GdRomLog(Some(16))).unwrap();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Heard(0, 0),
        effects: &mut NoEffects,
    };
    let speculative = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAIN
    };
    assert_eq!(
        session.run_frame(speculative, &mut out),
        RunOutcome::FrameDone
    );
    assert_empty(&mut session);

    session.load_bytes(context, &start).unwrap();
    after(&mut session, 3);
    let maple = inspect(&mut session).dc_maple_log().unwrap();
    let drive = inspect(&mut session).dc_gdrom_log().unwrap();
    assert_eq!((maple.entries.len(), drive.entries.len()), (12, 5));
    assert!(session.load_bytes(context, &start[..4]).is_err());
    assert_eq!(inspect(&mut session).dc_maple_log().unwrap(), maple);
    assert_eq!(inspect(&mut session).dc_gdrom_log().unwrap(), drive);
    session.load_bytes(context, &start).unwrap();
    assert_empty(&mut session);
    after(&mut session, 3);
    assert_eq!(inspect(&mut session).dc_maple_log().unwrap(), maple);
    assert_eq!(inspect(&mut session).dc_gdrom_log().unwrap(), drive);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_empty(&mut session);
}

#[test]
fn capturing_both_buses_leaves_state_files_hashes_and_output_unchanged() {
    let mut session = console();
    after(&mut session, 3);
    let cut = session.cut();
    let digests = session.digests().unwrap();
    let file = session.save_bytes(StateContext::File).unwrap();
    let hash = session.state_hash().unwrap();
    drop(session);

    let mut recorded = console();
    send(&mut recorded, DcCommand::MapleLog(Some(12))).unwrap();
    send(&mut recorded, DcCommand::GdRomLog(Some(5))).unwrap();
    after(&mut recorded, 3);
    assert_eq!(recorded.cut(), cut);
    assert_eq!(recorded.digests(), Some(digests));
    assert_eq!(recorded.state_hash().unwrap(), hash);
    let captured = recorded.save_bytes(StateContext::File).unwrap();
    assert_eq!(captured.len(), file.len());
    let difference = captured.iter().zip(&file).position(|(a, b)| a != b);
    assert_eq!(difference, None, "first differing state file offset");
}
