// SPDX-License-Identifier: MPL-2.0
//! Protocol-level Visual Memory Unit (`FT1` storage, `FT2` LCD, `FT3` clock,
//! buttons and buzzer, `RequestResend`, and `ADR-0078` `AuxPart` contract).

use top_bus::DevicePath;
use top_bus::av::{AuxAudioBuffer, AuxPart, AuxPixelFormat, AuxRotation, AuxScreenRef};
use top_maple::frame::{Command, MAX_PAYLOAD_WORDS};
use top_maple::function::FunctionSet;
use top_maple::vmu::{
    AUDIO_RATE, BLOCK_BYTES, Buttons, CERAMIC_CYCLES_PER_SAMPLE, CERAMIC_TICK, ERR_BLOCK,
    ERR_LENGTH, ERR_PARTITION, ERR_PHASE, ERR_VERIFY, FLASH_LEN, FlashStorage, ICON_FLASH,
    LCD_BYTES, LCD_DEFINITION, PHASE_BYTES, SCREEN_DESC, STORAGE_DEFINITION, State,
    TIMER_DEFINITION, Vmu, format_default_flash,
};
use top_state::{Pod, StateError};
use top_time::DcTimebase;
use top_time::civil::{Civil, CivilTime};

const VMU_PATH: DevicePath = DevicePath {
    port: 0,
    sockets: [1, 0, 0],
};

fn ft1() -> u32 {
    FunctionSet::STORAGE.to_wire()
}

fn ft2() -> u32 {
    FunctionSet::LCD.to_wire()
}

fn ft3() -> u32 {
    FunctionSet::TIMER.to_wire()
}

fn location(partition: u8, phase: u8, block: u16) -> u32 {
    let [hi, lo] = block.to_be_bytes();
    u32::from_le_bytes([partition, phase, hi, lo])
}

fn ask(vmu: &mut Vmu, flash: &mut [u8], command: Command, payload: &[u32]) -> (Command, Vec<u32>) {
    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    let reply = vmu.request_with_flash(command.to_byte(), payload, &mut out, flash);
    (reply.command, out[..usize::from(reply.words)].to_vec())
}

fn words_to_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn running_vmu() -> (Vmu, Vec<u8>) {
    let mut vmu = Vmu::power_on(0, CivilTime::Y2000);
    let mut flash = vec![0u8; FLASH_LEN];
    assert!(format_default_flash(flash.as_mut_slice()));
    let (cmd, _) = ask(&mut vmu, &mut flash, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    (vmu, flash)
}

fn encode_state(state: &State) -> Vec<u8> {
    struct Buf(Vec<u8>);
    impl top_state::Put for Buf {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }
    let mut buf = Buf(Vec::new());
    state.put_file(&mut buf);
    assert_eq!(buf.0.len(), State::FILE_LEN);
    buf.0
}

fn decode_state(bytes: &[u8]) -> Result<State, StateError> {
    let mut state = State::default();
    let mut cursor = bytes;
    state.get_file(&mut cursor)?;
    assert!(cursor.is_empty());
    Ok(state)
}

fn field_value_offset(id: u16) -> usize {
    let mut offset = 0;
    for field in State::FIELDS {
        if field.id == id {
            return offset + 7;
        }
        offset += 7 + field.len;
    }
    panic!("missing State field id {id}");
}

/// Independent cycle-accurate reference for `T1L` piezo PWM over `cycles`
/// 6 MHz ceramic ticks (`6 MHz / 6 = 1 MHz` `T1L`).
fn ref_pwm_cycles(
    period: u8,
    compare_off: u8,
    counter: &mut u8,
    div: &mut u8,
    cycles: usize,
) -> i32 {
    let reload = 255 - period;
    let compare = reload.saturating_add(compare_off);
    let mut sum = 0i32;
    for _ in 0..cycles {
        sum += if *counter >= compare { 1 } else { -1 };
        *div += 1;
        if *div == 6 {
            *div = 0;
            *counter = if *counter == u8::MAX {
                reload
            } else {
                *counter + 1
            };
        }
    }
    sum
}

#[test]
fn device_status_all_status_and_lifecycle() {
    let mut vmu = Vmu::power_on(0, CivilTime::Y2000);
    let mut flash = vec![0u8; FLASH_LEN];
    for cmd in [
        Command::AllStatusRequest,
        Command::DeviceReset,
        Command::DeviceKill,
        Command::GetCondition,
        Command::GetMediaInfo,
        Command::RequestResend,
    ] {
        let (reply, data) = ask(&mut vmu, &mut flash, cmd, &[ft3()]);
        assert_eq!((reply, data), (Command::NoResponse, Vec::new()));
    }
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::DeviceRequest, &[0]).0,
        Command::RequestResend
    );
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::GetCondition, &[ft3()]).0,
        Command::NoResponse
    );

    let (cmd, words) = ask(&mut vmu, &mut flash, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    assert_eq!(words.len(), 28);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[0..4], [0x00, 0x00, 0x00, 0x0E]);
    assert_eq!(bytes[4..8], TIMER_DEFINITION.to_be_bytes());
    assert_eq!(bytes[8..12], LCD_DEFINITION.to_be_bytes());
    assert_eq!(bytes[12..16], STORAGE_DEFINITION.to_be_bytes());
    assert_eq!(bytes[16..18], [0xFF, 0x00]);
    assert_eq!(&bytes[18..48], b"Visual Memory                 ");
    assert!(bytes[48..108].starts_with(b"Produced By or Under License From SEGA ENTERPRISES,LTD."));
    assert_eq!(bytes[108..112], [0x7C, 0x00, 0x82, 0x00]);

    let (all_cmd, all_words) = ask(&mut vmu, &mut flash, Command::AllStatusRequest, &[]);
    assert_eq!(all_cmd, Command::DeviceAllStatus);
    assert_eq!(all_words.len(), 48);
    assert_eq!(all_words[..28], words[..]);
    let all_bytes = words_to_bytes(&all_words);
    assert!(
        all_bytes[112..].starts_with(b"Version 1.005,1999/10/26,315-6208-05,SEGA Visual Memory")
    );

    assert_eq!(
        ask(&mut vmu, &mut flash, Command::DeviceReset, &[]).0,
        Command::DeviceReply
    );
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::GetCondition, &[ft3()]).0,
        Command::NoResponse
    );
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );

    assert_eq!(
        ask(&mut vmu, &mut flash, Command::DeviceKill, &[]).0,
        Command::DeviceReply
    );
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::DeviceRequest, &[]).0,
        Command::NoResponse
    );
    vmu.port_reset();
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
}

#[test]
fn ft1_media_info_reads_formatted_root_defaults_and_fat_chain() {
    let (mut vmu, mut flash) = running_vmu();

    // Independently check the FAT block (254) chain formatted by `format_default_flash`.
    let fat = &flash[254 * BLOCK_BYTES..255 * BLOCK_BYTES];
    let fat_entry = |block: usize| u16::from_le_bytes([fat[block * 2], fat[block * 2 + 1]]);
    assert_eq!(fat_entry(255), 0xFFFA);
    assert_eq!(fat_entry(254), 0xFFFA);
    for block in 242..=253 {
        assert_eq!(fat_entry(block), u16::try_from(block - 1).unwrap());
    }
    assert_eq!(fat_entry(241), 0xFFFA);
    for block in 0..=240 {
        assert_eq!(fat_entry(block), 0xFFFC);
    }

    let (cmd, words) = ask(&mut vmu, &mut flash, Command::GetMediaInfo, &[ft1(), 0]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(words.len(), 7);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[..4], [0x00, 0x00, 0x00, 0x02]);
    let halfwords: Vec<u16> = bytes[4..]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    assert_eq!(
        halfwords,
        vec![255, 0, 255, 254, 1, 253, 13, 0, 200, 31, 0, 128]
    );

    let root = 255 * BLOCK_BYTES;
    flash[root + 0x50..root + 0x52].copy_from_slice(&196u16.to_le_bytes());
    let (cmd, words) = ask(&mut vmu, &mut flash, Command::GetMediaInfo, &[ft1(), 0]);
    assert_eq!(cmd, Command::DataTransfer);
    let bytes = words_to_bytes(&words);
    assert_eq!(u16::from_le_bytes([bytes[4 + 16], bytes[4 + 17]]), 196);

    flash[root] = 0x00;
    let (cmd, words) = ask(&mut vmu, &mut flash, Command::GetMediaInfo, &[ft1(), 0]);
    assert_eq!(cmd, Command::DataTransfer);
    let bytes = words_to_bytes(&words);
    assert_eq!(u16::from_le_bytes([bytes[4 + 16], bytes[4 + 17]]), 200);

    let (cmd, words) = ask(&mut vmu, &mut flash, Command::GetMediaInfo, &[ft1(), 1]);
    assert_eq!(cmd, Command::FileError);
    assert_eq!(words, vec![u32::from_le_bytes([0, 0, 0, ERR_PARTITION])]);
}

#[test]
fn ft1_four_phase_write_commits_only_on_command_13() {
    let (mut vmu, mut flash) = running_vmu();
    let block_num: u16 = 37;
    let block_offset = usize::from(block_num) * BLOCK_BYTES;
    let pattern: Vec<u8> = (0..BLOCK_BYTES)
        .map(|index| u8::try_from((index * 13 + 7) & 0xFF).unwrap())
        .collect();

    for phase in 0..4u8 {
        let mut payload = vec![ft1(), location(0, phase, block_num)];
        let slice = &pattern[usize::from(phase) * PHASE_BYTES..][..PHASE_BYTES];
        for chunk in slice.chunks_exact(4) {
            payload.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        let (cmd, words) = ask(&mut vmu, &mut flash, Command::BlockWrite, &payload);
        assert_eq!((cmd, words), (Command::DeviceReply, Vec::new()));
        assert_eq!(vmu.icons() & ICON_FLASH, ICON_FLASH);
        assert!(
            flash[block_offset..block_offset + BLOCK_BYTES]
                .iter()
                .all(|&byte| byte == 0),
            "phase {phase} must not commit before command 13"
        );
    }

    let final_loc = location(0, 4, block_num);
    assert_eq!(final_loc.to_le_bytes(), [0x00, 0x04, 0x00, 0x25]);
    let (cmd, words) = ask(
        &mut vmu,
        &mut flash,
        Command::GetLastError,
        &[ft1(), final_loc],
    );
    assert_eq!((cmd, words), (Command::DeviceReply, Vec::new()));
    assert_eq!(vmu.icons() & ICON_FLASH, 0);
    assert_eq!(
        &flash[block_offset..block_offset + BLOCK_BYTES],
        &pattern[..]
    );

    let read_loc = location(0, 0, block_num);
    let (cmd, words) = ask(&mut vmu, &mut flash, Command::BlockRead, &[ft1(), read_loc]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(words.len(), 130);
    assert_eq!(words[0], ft1());
    assert_eq!(words[1], read_loc);
    assert_eq!(words_to_bytes(&words[2..]), pattern);
}

/// US v1.05 firmware (`single-source` [7]): deferred error reporting and
/// cross-function media-info interleaving preserve flash.
#[test]
fn ft1_write_errors_and_interleaved_queries_preserve_flash() {
    let (mut vmu, mut flash) = running_vmu();
    let block_num: u16 = 37;
    let block_offset = usize::from(block_num) * BLOCK_BYTES;
    flash[block_offset..block_offset + BLOCK_BYTES].fill(0xA5);
    let original = flash[block_offset..block_offset + BLOCK_BYTES].to_vec();
    let final_loc = location(0, 4, block_num);

    // Out-of-order phase: phase 0 then phase 2 acks, then Command 13 reports ERR_PHASE.
    let mut bad = vec![ft1(), location(0, 0, block_num)];
    bad.extend([0xDEAD_BEEF_u32; 32]);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::BlockWrite, &bad).0,
        Command::DeviceReply
    );
    bad[1] = location(0, 2, block_num);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::BlockWrite, &bad).0,
        Command::DeviceReply
    );
    let (cmd, words) = ask(
        &mut vmu,
        &mut flash,
        Command::GetLastError,
        &[ft1(), final_loc],
    );
    assert_eq!(cmd, Command::FileError);
    assert_eq!(words, vec![u32::from_le_bytes([0, 0, 0, ERR_PHASE])]);
    assert_eq!(flash[block_offset..block_offset + BLOCK_BYTES], original);

    // Interleaving FT2 (LCD) GetMediaInfo resets expected_phase and clears ICON_FLASH.
    bad[1] = location(0, 0, block_num);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::BlockWrite, &bad).0,
        Command::DeviceReply
    );
    assert_eq!(vmu.icons(), ICON_FLASH);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::GetMediaInfo, &[ft2(), 0]).0,
        Command::DataTransfer
    );
    assert_eq!(vmu.icons(), 0);
    for phase in 1..4u8 {
        bad[1] = location(0, phase, block_num);
        assert_eq!(
            ask(&mut vmu, &mut flash, Command::BlockWrite, &bad).0,
            Command::DeviceReply
        );
    }
    let (cmd, words) = ask(
        &mut vmu,
        &mut flash,
        Command::GetLastError,
        &[ft1(), final_loc],
    );
    assert_eq!(cmd, Command::FileError);
    assert_ne!(words[0].to_le_bytes()[3] & ERR_PHASE, 0);
    assert_eq!(flash[block_offset..block_offset + BLOCK_BYTES], original);

    // Malformed phase length (short, missing location) and block change fail cleanly.
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::BlockWrite, &[ft1()]).0,
        Command::DeviceReply
    );
    let (cmd, words) = ask(
        &mut vmu,
        &mut flash,
        Command::GetLastError,
        &[ft1(), final_loc],
    );
    assert_eq!(cmd, Command::FileError);
    assert_ne!(words[0].to_le_bytes()[3] & ERR_LENGTH, 0);

    let (cmd, words) = ask(
        &mut vmu,
        &mut flash,
        Command::BlockRead,
        &[ft1(), location(1, 2, 300)],
    );
    assert_eq!(cmd, Command::FileError);
    assert_eq!(
        words[0].to_le_bytes()[3],
        ERR_PARTITION | ERR_PHASE | ERR_BLOCK
    );
}

#[test]
fn ft1_failed_flash_backend_reports_verify_error() {
    struct FailingFlash(Vec<u8>);
    impl FlashStorage for FailingFlash {
        fn bytes(&self) -> &[u8] {
            &self.0
        }
        fn write_bytes(&mut self, _: usize, _: &[u8]) -> bool {
            false
        }
        fn clear_all(&mut self) -> bool {
            false
        }
    }

    let (mut vmu, raw) = running_vmu();
    let mut failing = FailingFlash(raw);
    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    for phase in 0..4u8 {
        let mut payload = vec![ft1(), location(0, phase, 5)];
        payload.extend([0xCAFE_BABE_u32; 32]);
        let reply = vmu.request_with_flash(
            Command::BlockWrite.to_byte(),
            &payload,
            &mut out,
            &mut failing,
        );
        assert_eq!(reply.command, Command::DeviceReply);
    }
    let reply = vmu.request_with_flash(
        Command::GetLastError.to_byte(),
        &[ft1(), location(0, 4, 5)],
        &mut out,
        &mut failing,
    );
    assert_eq!(reply.command, Command::FileError);
    assert_eq!(reply.words, 1);
    assert_eq!(out[0], u32::from_le_bytes([0, 0, 0, ERR_VERIFY]));
    assert_eq!(vmu.icons(), 0);
}

#[test]
fn ft2_lcd_media_info_write_errors_and_aux1_screen() {
    let (mut vmu, mut flash) = running_vmu();
    let (cmd, words) = ask(&mut vmu, &mut flash, Command::GetMediaInfo, &[ft2(), 0]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(
        words,
        vec![ft2(), u32::from_le_bytes([0x2F, 0x1F, 0x10, 0x02])]
    );
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::BlockRead, &[ft2(), 0]).0,
        Command::FunctionNotSupported
    );

    let (cmd, words) = ask(
        &mut vmu,
        &mut flash,
        Command::BlockWrite,
        &[ft2(), location(1, 1, 2), 0],
    );
    assert_eq!(cmd, Command::LcdError);
    assert_eq!(
        words[0].to_le_bytes()[3],
        ERR_PARTITION | ERR_PHASE | ERR_BLOCK | ERR_LENGTH
    );

    // Asymmetric orientation vector: (row 0, col 1) = bit 6 of byte 0; (row 31, col 46) = bit 1 of byte 191.
    let mut bitmap = [0u8; LCD_BYTES];
    bitmap[0] = 0x40;
    bitmap[LCD_BYTES - 1] = 0x02;
    let mut payload = vec![ft2(), 0];
    for chunk in bitmap.chunks_exact(4) {
        payload.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::BlockWrite, &payload),
        (Command::DeviceReply, Vec::new())
    );
    assert_eq!(vmu.lcd_raw(), &bitmap);

    let screen: AuxScreenRef<'_> = vmu.screen(VMU_PATH);
    assert_eq!(screen.desc, SCREEN_DESC);
    assert_eq!(screen.desc.format, AuxPixelFormat::Mono);
    assert_eq!(screen.desc.mounting, AuxRotation::R180);
    assert!(screen.is_valid());
    assert_eq!(screen.pixels[0], 0);
    assert_eq!(screen.pixels[1], 1);
    assert_eq!(screen.pixels[31 * 48 + 46], 1);
    assert_eq!(screen.pixels[31 * 48 + 47], 0);
    let before = screen.digest().unwrap();

    vmu.port_reset();
    let after = vmu.screen(VMU_PATH).digest().unwrap();
    assert_ne!(before, after);
    assert!(vmu.screen(VMU_PATH).pixels.iter().all(|&dot| dot == 0));
}

#[test]
fn panel_notifications_follow_writes_and_icon_edges_without_entering_state() {
    let (mut vmu, mut flash) = running_vmu();
    let original = vmu.clone();
    let blank = vmu.take_screen_update(VMU_PATH).unwrap().digest();
    assert_eq!(vmu, original);
    assert!(vmu.take_screen_update(VMU_PATH).is_none());
    // Both writes repeat the power-on bitmap. Each still updates the panel.
    let mut lcd = [0; 50];
    lcd[0] = ft2();
    for _ in 0..2 {
        ask(&mut vmu, &mut flash, Command::BlockWrite, &lcd);
        assert_eq!(vmu.take_screen_update(VMU_PATH).unwrap().digest(), blank);
    }
    ask(&mut vmu, &mut flash, Command::RequestResend, &[]);
    ask(&mut vmu, &mut flash, Command::BlockWrite, &lcd[..49]);
    assert!(vmu.take_screen_update(VMU_PATH).is_none());

    let mut write = [0; 34];
    write[0] = ft1();
    ask(&mut vmu, &mut flash, Command::BlockWrite, &write);
    let lit = vmu.take_screen_update(VMU_PATH).unwrap();
    assert_eq!(lit.icons, u32::from(ICON_FLASH));
    write[1] = location(0, 1, 0);
    ask(&mut vmu, &mut flash, Command::BlockWrite, &write);
    assert!(vmu.take_screen_update(VMU_PATH).is_none());
    ask(&mut vmu, &mut flash, Command::GetMediaInfo, &[ft2(), 0]);
    assert_eq!(vmu.take_screen_update(VMU_PATH).unwrap().digest(), blank);
    vmu.port_reset();
    assert_eq!(vmu.take_screen_update(VMU_PATH).unwrap().digest(), blank);
    let mut restored = Vmu::from_state(vmu.state()).unwrap();
    assert_eq!(
        restored.take_screen_update(VMU_PATH).unwrap().digest(),
        blank
    );
}

#[test]
fn ft3_calendar_buttons_and_power_cycle_retention() {
    let (mut vmu, mut flash) = running_vmu();

    vmu.set_buttons(Buttons(!(Buttons::UP | Buttons::A)));
    let (cmd, words) = ask(&mut vmu, &mut flash, Command::GetCondition, &[ft3()]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(
        words,
        vec![
            ft3(),
            u32::from_le_bytes([!(Buttons::UP | Buttons::A) | 0xC0, 0, 0, 0])
        ]
    );

    let set_words = [
        ft3(),
        0,
        u32::from_le_bytes([0xE8, 0x07, 2, 29]),
        u32::from_le_bytes([23, 59, 58, 5]),
    ];
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::BlockWrite, &set_words).0,
        Command::DeviceReply
    );
    let bad_date = [
        ft3(),
        0,
        u32::from_le_bytes([0xE8, 0x07, 2, 30]),
        u32::from_le_bytes([0, 0, 0, 0]),
    ];
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::BlockWrite, &bad_date).0,
        Command::RequestResend
    );
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::BlockRead, &[ft3(), 1]).0,
        Command::RequestResend
    );

    // Advance 2.6 seconds, power-cycle, then advance 0.5 seconds: leap rollover must preserve phase.
    vmu.advance_to(
        VMU_PATH,
        2 * DcTimebase::TICKS_PER_SECOND + (DcTimebase::TICKS_PER_SECOND * 6) / 10,
        &mut (),
    );
    let mut cycled = vmu.power_cycled();
    assert_eq!(cycled.state().at(), 0);
    assert_eq!(
        ask(&mut cycled, &mut flash, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
    cycled.advance_to(VMU_PATH, (DcTimebase::TICKS_PER_SECOND * 5) / 10, &mut ());
    let (cmd, words) = ask(&mut cycled, &mut flash, Command::BlockRead, &[ft3(), 0]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(
        words,
        vec![
            ft3(),
            u32::from_le_bytes([0xE8, 0x07, 3, 1]),
            u32::from_le_bytes([0, 0, 1, 0])
        ]
    );
    assert_eq!(
        cycled.calendar(),
        CivilTime::from_civil(&Civil {
            year: 2024,
            month: 3,
            day: 1,
            weekday: 0,
            hour: 0,
            minute: 0,
            second: 1,
        })
        .unwrap()
    );
}

/// US v1.05 firmware (`single-source` [7]): host `RequestResend` (`FC`) rebuilds
/// the previous reply without repeating write side effects and survives savestates.
#[test]
fn host_request_resend_rebuilds_previous_reply_without_side_effects() {
    let (mut vmu, mut flash) = running_vmu();
    let status = ask(&mut vmu, &mut flash, Command::DeviceRequest, &[]);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::RequestResend, &[]),
        status
    );

    let all_status = ask(&mut vmu, &mut flash, Command::AllStatusRequest, &[]);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::RequestResend, &[]),
        all_status
    );

    // Resending after an FT1 phase write must NOT advance expected_phase or break commit.
    let mut phase = vec![ft1(), location(0, 0, 9)];
    phase.extend([0x5566_7788_u32; 32]);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::BlockWrite, &phase),
        (Command::DeviceReply, Vec::new())
    );
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::RequestResend, &[]),
        (Command::DeviceReply, Vec::new())
    );
    for idx in 1..4u8 {
        phase[1] = location(0, idx, 9);
        assert_eq!(
            ask(&mut vmu, &mut flash, Command::BlockWrite, &phase).0,
            Command::DeviceReply
        );
    }
    assert_eq!(
        ask(
            &mut vmu,
            &mut flash,
            Command::GetLastError,
            &[ft1(), location(0, 4, 9)]
        ),
        (Command::DeviceReply, Vec::new())
    );
    // Resending after Command 13 still returns ACK rather than ERR_PHASE.
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::RequestResend, &[]),
        (Command::DeviceReply, Vec::new())
    );

    // Resend preserves BlockRead data, FT3 snapshots after mutations, errors, and savestate round-trip.
    let read_reply = ask(
        &mut vmu,
        &mut flash,
        Command::BlockRead,
        &[ft1(), location(0, 0, 9)],
    );
    assert_eq!(read_reply.0, Command::DataTransfer);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::RequestResend, &[]),
        read_reply
    );

    let cal_reply = ask(&mut vmu, &mut flash, Command::BlockRead, &[ft3(), 0]);
    vmu.advance_to(VMU_PATH, 5 * DcTimebase::TICKS_PER_SECOND, &mut ());
    let encoded = encode_state(vmu.state());
    let mut restored = Vmu::from_state(&decode_state(&encoded).unwrap()).unwrap();
    assert_eq!(
        ask(&mut restored, &mut flash, Command::RequestResend, &[]),
        cal_reply
    );

    let err_reply = ask(&mut restored, &mut flash, Command::BlockWrite, &[ft2(), 1]);
    assert_eq!(err_reply.0, Command::LcdError);
    assert_eq!(
        ask(&mut restored, &mut flash, Command::RequestResend, &[]),
        err_reply
    );
}

/// US v1.05 firmware (`single-source` [7]): host `RequestResend` (`FC`) also
/// rebuilds FT1/FT2 media info, failed Command 13 `FileError`, and captured FT3
/// button snapshots after subsequent button changes.
#[test]
fn host_request_resend_covers_media_info_file_error_and_buttons() {
    let (mut vmu, mut flash) = running_vmu();

    let ft1_info = ask(&mut vmu, &mut flash, Command::GetMediaInfo, &[ft1(), 0]);
    assert_eq!(ft1_info.0, Command::DataTransfer);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::RequestResend, &[]),
        ft1_info
    );

    let ft2_info = ask(&mut vmu, &mut flash, Command::GetMediaInfo, &[ft2(), 0]);
    assert_eq!(ft2_info.0, Command::DataTransfer);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::RequestResend, &[]),
        ft2_info
    );

    // Failed Command 13 (no active write) returns FileError(ERR_PHASE) and resends identically.
    let file_err = ask(
        &mut vmu,
        &mut flash,
        Command::GetLastError,
        &[ft1(), location(0, 4, 9)],
    );
    assert_eq!(file_err.0, Command::FileError);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::RequestResend, &[]),
        file_err
    );

    // Captured FT3 button condition stays stable on RequestResend even after buttons change.
    vmu.set_buttons(Buttons(!(Buttons::LEFT | Buttons::B)));
    let cond = ask(&mut vmu, &mut flash, Command::GetCondition, &[ft3()]);
    assert_eq!(cond.0, Command::DataTransfer);
    vmu.set_buttons(Buttons::IDLE);
    assert_eq!(ask(&mut vmu, &mut flash, Command::RequestResend, &[]), cond);
}

#[test]
fn ft3_buzzer_pwm_is_split_and_rollback_invariant() {
    let (vmu, mut flash) = running_vmu();
    let start_tick = 100 * DcTimebase::HOST_SAMPLE;
    let end_tick = start_tick + 600 * DcTimebase::HOST_SAMPLE;
    let beep = u32::from_le_bytes([200, 100, 0, 0]);

    let mut straight = vmu.clone();
    straight.advance_to(VMU_PATH, start_tick, &mut ());
    assert_eq!(
        ask(
            &mut straight,
            &mut flash,
            Command::SetCondition,
            &[ft3(), beep]
        )
        .0,
        Command::DeviceReply
    );
    assert!(straight.buzzer_active());
    let mut straight_buf = AuxAudioBuffer::new();
    straight.advance_to(VMU_PATH, end_tick, &mut straight_buf);
    let mut straight_digest = Vec::new();
    let mut sample_count = 0usize;
    let mut saw_pos = false;
    let mut saw_neg = false;
    assert!(straight_buf.drain_ordered(|batch| {
        assert_eq!(batch.path, VMU_PATH);
        assert_eq!(batch.rate, AUDIO_RATE);
        sample_count += batch.samples.len();
        saw_pos |= batch.samples.iter().any(|&sample| sample > 0);
        saw_neg |= batch.samples.iter().any(|&sample| sample < 0);
        straight_digest.push((batch.first, batch.digest().unwrap()));
    }));
    assert_eq!(sample_count, 600);
    assert!(saw_pos && saw_neg, "buzzer must oscillate symmetrically");

    let mut split = vmu;
    split.advance_to(VMU_PATH, start_tick, &mut ());
    assert_eq!(
        ask(
            &mut split,
            &mut flash,
            Command::SetCondition,
            &[ft3(), beep]
        )
        .0,
        Command::DeviceReply
    );
    let mut split_buf = AuxAudioBuffer::new();
    let mid = start_tick + 173 * DcTimebase::HOST_SAMPLE + 123_456;
    split.advance_to(VMU_PATH, mid, &mut split_buf);
    let saved_state = *split.state();
    let mark = split_buf.mark();
    split.advance_to(VMU_PATH, mid + 95 * DcTimebase::HOST_SAMPLE, &mut split_buf);
    split = Vmu::from_state(&saved_state).unwrap();
    split_buf.resume(mark);
    for step in [250, 411, 600] {
        split.advance_to(
            VMU_PATH,
            start_tick + step * DcTimebase::HOST_SAMPLE,
            &mut split_buf,
        );
    }
    let mut split_digest = Vec::new();
    assert!(split_buf.drain_ordered(|batch| {
        split_digest.push((batch.first, batch.digest().unwrap()));
    }));
    assert_eq!(split_digest, straight_digest);
    assert_eq!(split, straight);

    assert_eq!(
        ask(&mut split, &mut flash, Command::SetCondition, &[ft3(), 0]).0,
        Command::DeviceReply
    );
    assert!(!split.buzzer_active());
    let mut silent_buf = AuxAudioBuffer::new();
    split.advance_to(
        VMU_PATH,
        end_tick + 100 * DcTimebase::HOST_SAMPLE,
        &mut silent_buf,
    );
    assert!(silent_buf.is_empty());
}

#[test]
fn ft3_buzzer_off_grid_start_stop_reprogram_and_restore_match_exact_pcm() {
    let (mut vmu, mut flash) = running_vmu();
    let mut buf = AuxAudioBuffer::new();

    // 1. Start mid-sample after 45 silent ceramic cycles (+ sub-ceramic offset 1_234).
    let t_start = 45 * CERAMIC_TICK + 1_234;
    vmu.advance_to(VMU_PATH, t_start, &mut buf);
    assert!(buf.is_empty());
    assert_eq!(
        ask(
            &mut vmu,
            &mut flash,
            Command::SetCondition,
            &[ft3(), u32::from_le_bytes([40, 10, 0, 0])]
        )
        .0,
        Command::DeviceReply
    );

    // 2. Reprogram mid-sample at cycle 95, save/restore right there, then finish sample 0.
    let t_reprog = 95 * CERAMIC_TICK + 999;
    vmu.advance_to(VMU_PATH, t_reprog, &mut buf);
    assert!(buf.is_empty(), "incomplete sample must not emit early");
    assert_eq!(
        ask(
            &mut vmu,
            &mut flash,
            Command::SetCondition,
            &[ft3(), u32::from_le_bytes([30, 20, 0, 0])]
        )
        .0,
        Command::DeviceReply
    );
    let encoded = encode_state(vmu.state());
    vmu = Vmu::from_state(&decode_state(&encoded).unwrap()).unwrap();

    // 3. Complete sample 0 and stop mid-sample 1 at cycle 50 of sample 1, then run to sample 4.
    let t_stop = DcTimebase::HOST_SAMPLE + 50 * CERAMIC_TICK;
    vmu.advance_to(VMU_PATH, t_stop, &mut buf);
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::SetCondition, &[ft3(), 0]).0,
        Command::DeviceReply
    );
    vmu.advance_to(VMU_PATH, 4 * DcTimebase::HOST_SAMPLE, &mut buf);

    let mut c1 = 255 - 40;
    let mut d1 = 0u8;
    let sum0_a = ref_pwm_cycles(40, 10, &mut c1, &mut d1, 50);
    let mut c2 = 255 - 30;
    let mut d2 = 0u8;
    let sum0_b = ref_pwm_cycles(30, 20, &mut c2, &mut d2, 30);
    let sum1 = ref_pwm_cycles(30, 20, &mut c2, &mut d2, 50);
    let span = i32::from(CERAMIC_CYCLES_PER_SAMPLE);
    let expected = [
        i16::try_from(((sum0_a + sum0_b) * 4_096) / span).unwrap(),
        i16::try_from((sum1 * 4_096) / span).unwrap(),
    ];

    let mut emitted = Vec::new();
    assert!(buf.drain_ordered(|batch| {
        assert_eq!(batch.first, 0);
        emitted.extend_from_slice(batch.samples);
    }));
    assert_eq!(emitted, expected);

    // 4. Port reset mid-sample also preserves the partial pre-reset contribution.
    let mut pr_vmu = running_vmu().0;
    let mut pr_flash = vec![0u8; FLASH_LEN];
    let mut pr_buf = AuxAudioBuffer::new();
    assert_eq!(
        ask(
            &mut pr_vmu,
            &mut pr_flash,
            Command::SetCondition,
            &[ft3(), u32::from_le_bytes([30, 20, 0, 0])]
        )
        .0,
        Command::DeviceReply
    );
    pr_vmu.advance_to(VMU_PATH, 37 * CERAMIC_TICK, &mut pr_buf);
    pr_vmu.port_reset();
    assert!(!pr_vmu.buzzer_active());
    pr_vmu.advance_to(VMU_PATH, 2 * DcTimebase::HOST_SAMPLE, &mut pr_buf);
    let mut pr_c = 255 - 30;
    let mut pr_d = 0u8;
    let pr_sum = ref_pwm_cycles(30, 20, &mut pr_c, &mut pr_d, 37);
    let mut pr_emitted = Vec::new();
    assert!(pr_buf.drain_ordered(|batch| {
        assert_eq!(batch.first, 0);
        pr_emitted.extend_from_slice(batch.samples);
    }));
    assert_eq!(
        pr_emitted,
        [i16::try_from((pr_sum * 4_096) / span).unwrap()]
    );
}

#[test]
fn state_pod_round_trip_and_invalid_state_rejection() {
    let (mut vmu, mut flash) = running_vmu();
    let mut bitmap = [0u8; LCD_BYTES];
    bitmap[5] = 0xAA;
    let mut payload = vec![ft2(), 0];
    for chunk in bitmap.chunks_exact(4) {
        payload.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    assert_eq!(
        ask(&mut vmu, &mut flash, Command::BlockWrite, &payload).0,
        Command::DeviceReply
    );
    assert_eq!(
        ask(
            &mut vmu,
            &mut flash,
            Command::SetCondition,
            &[ft3(), u32::from_le_bytes([100, 40, 0, 0])]
        )
        .0,
        Command::DeviceReply
    );
    vmu.advance_to(VMU_PATH, 50 * CERAMIC_TICK + 777, &mut ());

    let original = *vmu.state();
    let encoded = encode_state(&original);
    let decoded = decode_state(&encoded).unwrap();
    assert_eq!(decoded, original);
    assert_eq!(Vmu::from_state(&decoded).unwrap(), vmu);
    assert!(original.is_valid_at(50 * CERAMIC_TICK + 777));
    assert!(!original.is_valid_at(50 * CERAMIC_TICK + 778));

    let reject = |mutate: &dyn Fn(&mut [u8])| {
        let mut bytes = encoded.clone();
        mutate(&mut bytes);
        let state = decode_state(&bytes).expect("mutation must stay within field wire ranges");
        assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));
    };

    // 1. Mismatched next_sample (field 3).
    reject(&|b| b[field_value_offset(3) + 7] ^= 0x01);
    // 2. Killed mode (2) with active buzzer still set (field 1).
    reject(&|b| b[field_value_offset(1)] = 2);
    // 3. Forced-released button bits cleared (field 6).
    reject(&|b| b[field_value_offset(6)] = 0x3F);
    // 4. Unpowered panel (field 7).
    reject(&|b| b[field_value_offset(7)] = 0);
    // 5. ICON_FLASH set without write_active (field 8).
    reject(&|b| b[field_value_offset(8)] = ICON_FLASH);
    // 6. write_active without ICON_FLASH (field 16).
    reject(&|b| b[field_value_offset(16)] = 1);
    // 7. Invalid write_errors bit (ERR_VERIFY on open write, fields 8, 16, 19).
    reject(&|b| {
        b[field_value_offset(8)] = ICON_FLASH;
        b[field_value_offset(16)] = 1;
        b[field_value_offset(19)] = ERR_VERIFY;
    });
    // 8. Running mode with LastReplyKind::None (field 21).
    reject(&|b| b[field_value_offset(21)] = 0);
    // 9. sample_active true at cycle 0 (`at = 0`, `next_sample = 0`, fields 2 & 3).
    reject(&|b| {
        b[field_value_offset(2)..field_value_offset(2) + 8].fill(0);
        b[field_value_offset(3)..field_value_offset(3) + 8].fill(0);
    });
    // 10. Waiting mode with active 4-phase staging (fields 1, 8, 10..=13, 16, 17, 21).
    reject(&|b| {
        b[field_value_offset(1)] = 0;
        b[field_value_offset(8)] = ICON_FLASH;
        b[field_value_offset(10)] = 0;
        b[field_value_offset(11)] = 0;
        b[field_value_offset(12)] = 0;
        b[field_value_offset(13)] = 0;
        b[field_value_offset(16)] = 1;
        b[field_value_offset(17)] = 4;
        b[field_value_offset(21)] = 0;
    });
}

#[test]
fn state_rejects_active_write_paired_with_staging_clearing_replies() {
    let (mut open_vmu, mut open_flash) = running_vmu();
    let mut phase0 = vec![ft1(), location(0, 0, 7)];
    phase0.extend([0x1234_5678_u32; 32]);
    assert_eq!(
        ask(&mut open_vmu, &mut open_flash, Command::BlockWrite, &phase0).0,
        Command::DeviceReply
    );
    let open_encoded = encode_state(open_vmu.state());
    for (kind, w0) in [
        (1u8, 0u32),               // DeviceStatus
        (2, 0),                    // DeviceAllStatus
        (4, 0),                    // Ft1MediaInfo
        (5, location(0, 0, 7)),    // Ft1BlockRead
        (6, 0),                    // Ft2MediaInfo
        (9, u32::from(ERR_PHASE)), // FileError
    ] {
        let mut bytes = open_encoded.clone();
        bytes[field_value_offset(21)] = kind;
        let w0_off = field_value_offset(22);
        bytes[w0_off..w0_off + 4].copy_from_slice(&w0.to_be_bytes());
        let state = decode_state(&bytes).expect("mutation stays in wire range");
        assert_eq!(
            Vmu::from_state(&state),
            Err(StateError::InvalidScalar),
            "active write + LastReplyKind({kind}) must be rejected"
        );
    }

    // Active write at expected_phase == 0 with out-of-range block (256) and only ERR_LENGTH
    // (missing ERR_BLOCK) must be rejected.
    let mut bad_block = open_encoded.clone();
    bad_block[field_value_offset(17)] = 0;
    bad_block[field_value_offset(18)..field_value_offset(18) + 2]
        .copy_from_slice(&256u16.to_be_bytes());
    bad_block[field_value_offset(19)] = ERR_LENGTH;
    bad_block[field_value_offset(20)..field_value_offset(20) + BLOCK_BYTES].fill(0);
    let state = decode_state(&bad_block).expect("out-of-range block mutation stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));

    // Active write at expected_phase == 0 with an in-range block and only ERR_BLOCK is unreachable.
    let mut phase0_block_only = open_encoded;
    phase0_block_only[field_value_offset(17)] = 0;
    phase0_block_only[field_value_offset(19)] = ERR_BLOCK;
    phase0_block_only[field_value_offset(20)..field_value_offset(20) + BLOCK_BYTES].fill(0);
    let state =
        decode_state(&phase0_block_only).expect("phase-0 ERR_BLOCK mutation stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));

    // FileError combining ERR_VERIFY with a protocol flag (ERR_PHASE) is unreachable and rejected.
    let (mut err_vmu, mut err_flash) = running_vmu();
    let _ = ask(
        &mut err_vmu,
        &mut err_flash,
        Command::GetLastError,
        &[ft1(), location(0, 4, 7)],
    );
    let mut bad_verify = encode_state(err_vmu.state());
    let w0_off = field_value_offset(22);
    bad_verify[w0_off..w0_off + 4]
        .copy_from_slice(&u32::from(ERR_VERIFY | ERR_PHASE).to_be_bytes());
    let state = decode_state(&bad_verify).expect("combined FileError flags stay in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));
}

#[test]
fn state_validates_ft1_phase_error_transitions() {
    // Reachable phase-0 error state combining ERR_LENGTH and ERR_BLOCK validates cleanly.
    let (mut zero_vmu, mut zero_flash) = running_vmu();
    let _ = ask(
        &mut zero_vmu,
        &mut zero_flash,
        Command::BlockWrite,
        &[ft1(), location(0, 0, 7)],
    );
    let mut changed_block = vec![ft1(), location(0, 0, 8)];
    changed_block.extend([0u32; 32]);
    let _ = ask(
        &mut zero_vmu,
        &mut zero_flash,
        Command::BlockWrite,
        &changed_block,
    );
    let zero_decoded = decode_state(&encode_state(zero_vmu.state())).unwrap();
    assert_eq!(Vmu::from_state(&zero_decoded).unwrap(), zero_vmu);

    // Active write at expected_phase == 4 rejects ERR_BLOCK or ERR_PARTITION without ERR_PHASE,
    // while accepting standalone ERR_LENGTH (missing location) and ERR_PHASE | ERR_BLOCK.
    let (mut four_vmu, mut four_flash) = running_vmu();
    for phase in 0..4u8 {
        let mut req = vec![ft1(), location(0, phase, 7)];
        req.extend([u32::from(phase); 32]);
        assert_eq!(
            ask(&mut four_vmu, &mut four_flash, Command::BlockWrite, &req).0,
            Command::DeviceReply
        );
    }
    let four_encoded = encode_state(four_vmu.state());
    for bad_errs in [ERR_BLOCK, ERR_PARTITION, ERR_BLOCK | ERR_LENGTH] {
        let mut bytes = four_encoded.clone();
        bytes[field_value_offset(19)] = bad_errs;
        let state = decode_state(&bytes).expect("phase-4 error mutation stays in wire range");
        assert_eq!(
            Vmu::from_state(&state),
            Err(StateError::InvalidScalar),
            "phase-4 write_errors={bad_errs:#x} without ERR_PHASE must be rejected"
        );
    }
    let mut four_len_vmu = four_vmu.clone();
    let _ = ask(
        &mut four_len_vmu,
        &mut four_flash,
        Command::BlockWrite,
        &[ft1()],
    );
    let len_decoded = decode_state(&encode_state(four_len_vmu.state())).unwrap();
    assert_eq!(Vmu::from_state(&len_decoded).unwrap(), four_len_vmu);
    let mut extra_write = vec![ft1(), location(0, 4, 8)];
    extra_write.extend([0u32; 32]);
    let _ = ask(
        &mut four_vmu,
        &mut four_flash,
        Command::BlockWrite,
        &extra_write,
    );
    let phase_decoded = decode_state(&encode_state(four_vmu.state())).unwrap();
    assert_eq!(Vmu::from_state(&phase_decoded).unwrap(), four_vmu);
}

#[test]
fn state_validates_pwm_mandatory_cycles() {
    // Partial sample at ceramic cycle 1 with period=40, compare=20, counter=215, div=1
    // necessarily contributed -1 with sample_active=true: 0, +1, sample_active=false and
    // offset > total_cycles must all be rejected.
    let (mut buzz_vmu, mut buzz_flash) = running_vmu();
    assert_eq!(
        ask(
            &mut buzz_vmu,
            &mut buzz_flash,
            Command::SetCondition,
            &[ft3(), u32::from_le_bytes([40, 20, 0, 0])]
        )
        .0,
        Command::DeviceReply
    );
    buzz_vmu.advance_to(VMU_PATH, CERAMIC_TICK, &mut ());
    let buzz_encoded = encode_state(buzz_vmu.state());
    for bad_accum in [0i16, 1i16] {
        let mut bytes = buzz_encoded.clone();
        bytes[field_value_offset(14)..field_value_offset(14) + 2]
            .copy_from_slice(&bad_accum.to_be_bytes());
        let state = decode_state(&bytes).expect("accumulator mutation stays in wire range");
        assert_eq!(
            Vmu::from_state(&state),
            Err(StateError::InvalidScalar),
            "cycle-1 accumulator {bad_accum} must be rejected"
        );
    }
    let mut inactive_buzz = buzz_encoded.clone();
    inactive_buzz[field_value_offset(14)..field_value_offset(14) + 2]
        .copy_from_slice(&0i16.to_be_bytes());
    inactive_buzz[field_value_offset(15)] = 0;
    let state = decode_state(&inactive_buzz).expect("sample_active=false stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));

    let mut impossible_offset = buzz_encoded;
    impossible_offset[field_value_offset(12)] = 220;
    let state = decode_state(&impossible_offset).expect("counter mutation stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));

    // A buzzer silenced after 5 cycles in sample 0 still cannot hold a positive accumulator.
    let (mut sample0_vmu, mut sample0_flash) = running_vmu();
    let _ = ask(
        &mut sample0_vmu,
        &mut sample0_flash,
        Command::SetCondition,
        &[ft3(), u32::from_le_bytes([10, 1, 0, 0])],
    );
    sample0_vmu.advance_to(VMU_PATH, 5 * CERAMIC_TICK, &mut ());
    let _ = ask(
        &mut sample0_vmu,
        &mut sample0_flash,
        Command::SetCondition,
        &[ft3(), 0],
    );
    let mut bad_sample0 = encode_state(sample0_vmu.state());
    bad_sample0[field_value_offset(14)..field_value_offset(14) + 2]
        .copy_from_slice(&1i16.to_be_bytes());
    let state = decode_state(&bad_sample0).expect("sample-0 positive accum stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));

    // A buzzer running across a sample boundary into its high phase (+1 at cycle 1 of sample 1)
    // validates cleanly, while flipping its accumulator to -1 is rejected.
    buzz_vmu.advance_to(VMU_PATH, 126 * CERAMIC_TICK, &mut ());
    let high_encoded = encode_state(buzz_vmu.state());
    let high_decoded = decode_state(&high_encoded).unwrap();
    assert_eq!(Vmu::from_state(&high_decoded).unwrap(), buzz_vmu);
    let mut flipped_high = high_encoded;
    flipped_high[field_value_offset(14)..field_value_offset(14) + 2]
        .copy_from_slice(&(-1i16).to_be_bytes());
    let state = decode_state(&flipped_high).expect("flipped high accum stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));
}

#[test]
fn state_validates_cached_ft3_calendar_bounds() {
    // Cached FT3 calendar reply cannot lie in the future or older than elapsed emulated time,
    // while a 1-tick rollover after power-cycle fractional preservation validates cleanly.
    let (mut cal_vmu, mut cal_flash) = running_vmu();
    let _ = ask(
        &mut cal_vmu,
        &mut cal_flash,
        Command::BlockRead,
        &[ft3(), 0],
    );
    let cal_encoded = encode_state(cal_vmu.state());
    let w0_off = field_value_offset(22);

    let mut future_cal = cal_encoded.clone();
    let w0_2100 = u32::from_le_bytes([0x34, 0x08, 1, 1]); // 2100-01-01
    future_cal[w0_off..w0_off + 4].copy_from_slice(&w0_2100.to_be_bytes());
    let state = decode_state(&future_cal).expect("future calendar stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));

    let mut stale_cal = cal_encoded;
    let next_sec = CivilTime::Y2000.seconds() + 1;
    stale_cal[field_value_offset(2)..field_value_offset(2) + 8]
        .copy_from_slice(&500u64.to_be_bytes());
    stale_cal[field_value_offset(4)..field_value_offset(4) + 8]
        .copy_from_slice(&next_sec.to_be_bytes());
    stale_cal[field_value_offset(5)..field_value_offset(5) + 8]
        .copy_from_slice(&600u64.to_be_bytes());
    let state = decode_state(&stale_cal).expect("stale calendar stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));

    let mut rollover_vmu = running_vmu().0;
    rollover_vmu.advance_to(VMU_PATH, DcTimebase::TICKS_PER_SECOND - 1, &mut ());
    let mut cycled = rollover_vmu.power_cycled();
    let _ = ask(&mut cycled, &mut cal_flash, Command::DeviceRequest, &[]);
    let _ = ask(&mut cycled, &mut cal_flash, Command::BlockRead, &[ft3(), 0]);
    cycled.advance_to(VMU_PATH, 1, &mut ());
    assert_eq!(cycled.calendar().seconds(), CivilTime::Y2000.seconds() + 1);
    let rollover_decoded = decode_state(&encode_state(cycled.state())).unwrap();
    assert_eq!(Vmu::from_state(&rollover_decoded).unwrap(), cycled);
}

#[test]
fn state_enforces_cached_calendar_and_pwm_consistency() {
    let mut flash = vec![0u8; FLASH_LEN];
    let power_cycled_at_rollover = |flash: &mut [u8]| {
        let mut base = running_vmu().0;
        base.advance_to(VMU_PATH, DcTimebase::TICKS_PER_SECOND - 1, &mut ());
        let mut cycled = base.power_cycled();
        let _ = ask(&mut cycled, flash, Command::DeviceRequest, &[]);
        cycled
    };

    // 1. Silent buzzer across 4 calendar-locked ceramic cycles cannot claim partial-sample activity.
    let mut silent = power_cycled_at_rollover(&mut flash);
    let _ = ask(&mut silent, &mut flash, Command::BlockRead, &[ft3(), 0]);
    silent.advance_to(VMU_PATH, 4 * CERAMIC_TICK, &mut ());
    let silent_encoded = encode_state(silent.state());
    let silent_decoded = decode_state(&silent_encoded).unwrap();
    assert_eq!(Vmu::from_state(&silent_decoded).unwrap(), silent);
    for bad_accum in [-4i16, -1i16] {
        let mut bytes = silent_encoded.clone();
        bytes[field_value_offset(14)..field_value_offset(14) + 2]
            .copy_from_slice(&bad_accum.to_be_bytes());
        bytes[field_value_offset(15)] = 1;
        let state = decode_state(&bytes).expect("silent-calendar mutation stays in wire range");
        assert_eq!(
            Vmu::from_state(&state),
            Err(StateError::InvalidScalar),
            "silent calendar-locked state must reject sample_active with accum={bad_accum}"
        );
    }

    // 2. Running non-wrapping buzzer across 4 calendar-locked cycles cannot hold offset < 4.
    let mut running = power_cycled_at_rollover(&mut flash);
    let _ = ask(
        &mut running,
        &mut flash,
        Command::SetCondition,
        &[ft3(), u32::from_le_bytes([40, 20, 0, 0])],
    );
    let _ = ask(&mut running, &mut flash, Command::BlockRead, &[ft3(), 0]);
    running.advance_to(VMU_PATH, 4 * CERAMIC_TICK, &mut ());
    let running_encoded = encode_state(running.state());
    let running_decoded = decode_state(&running_encoded).unwrap();
    assert_eq!(Vmu::from_state(&running_decoded).unwrap(), running);
    let mut short_offset = running_encoded;
    short_offset[field_value_offset(13)] = 1;
    let state = decode_state(&short_offset).expect("short-offset mutation stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));

    // 3. Running wrapping buzzer (period=1, compare=1 -> 12-cycle period) across 15 and 135
    // calendar-locked ceramic cycles must match its exact wrapped mandatory sum and phase.
    let mut wrap = power_cycled_at_rollover(&mut flash);
    let _ = ask(
        &mut wrap,
        &mut flash,
        Command::SetCondition,
        &[ft3(), u32::from_le_bytes([1, 1, 0, 0])],
    );
    let _ = ask(&mut wrap, &mut flash, Command::BlockRead, &[ft3(), 0]);
    wrap.advance_to(VMU_PATH, 15 * CERAMIC_TICK, &mut ());
    let wrap15_encoded = encode_state(wrap.state());
    let wrap15_decoded = decode_state(&wrap15_encoded).unwrap();
    assert_eq!(Vmu::from_state(&wrap15_decoded).unwrap(), wrap);

    let mut bad_wrap_accum = wrap15_encoded.clone();
    bad_wrap_accum[field_value_offset(14)..field_value_offset(14) + 2]
        .copy_from_slice(&(-5i16).to_be_bytes());
    let state = decode_state(&bad_wrap_accum).expect("wrapped accum mutation stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));

    let mut bad_wrap_phase = wrap15_encoded;
    bad_wrap_phase[field_value_offset(13)] = 2;
    let state = decode_state(&bad_wrap_phase).expect("wrapped phase mutation stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));

    wrap.advance_to(VMU_PATH, 135 * CERAMIC_TICK, &mut ());
    let cross_sample_encoded = encode_state(wrap.state());
    let cross_sample_decoded = decode_state(&cross_sample_encoded).unwrap();
    assert_eq!(Vmu::from_state(&cross_sample_decoded).unwrap(), wrap);
    let mut bad_cross_sample = cross_sample_encoded;
    bad_cross_sample[field_value_offset(14)..field_value_offset(14) + 2]
        .copy_from_slice(&0i16.to_be_bytes());
    let state =
        decode_state(&bad_cross_sample).expect("cross-sample accum mutation stays in wire range");
    assert_eq!(Vmu::from_state(&state), Err(StateError::InvalidScalar));
}
