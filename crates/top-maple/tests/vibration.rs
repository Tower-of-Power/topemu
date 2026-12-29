// SPDX-License-Identifier: MPL-2.0
//! Protocol-level Dreamcast Vibration (Puru Puru) Pack (`FT8`, `HKT-8600`):
//! device info, `GetMediaInfo`, `BlockRead` / `BlockWrite`, `GetCondition`,
//! `SetCondition` (valid/invalid, intensity, frequency, ramp, continuous,
//! stop), lifecycle (reset/kill/port reset), controller expansion socket
//! hosting (`MPL-05`), and `top-state` snapshot round-trip.

use top_maple::controller::Controller;
use top_maple::device::{Device, Reply};
use top_maple::frame::{Address, Command, Header, MAX_PAYLOAD_WORDS};
use top_maple::function::FunctionSet;
use top_maple::vibration::{
    DEFAULT_AUTO_STOP, DEFINITION, Direction, Effect, MAX_FREQ, MAX_POWER, MAXIMUM_CURRENT,
    MEDIA_INFO, MIN_FREQ, MOTOR_NUMBER, Ramp, STANDBY_CURRENT, State, VibrationPack,
};
use top_state::{Pod, StateError};

fn ft8() -> u32 {
    FunctionSet::VIBRATION.to_wire()
}

fn ask(pack: &mut VibrationPack, command: Command, payload: &[u32]) -> (Command, Vec<u32>) {
    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    let reply = pack.request(command.to_byte(), payload, &mut out);
    (reply.command, out[..usize::from(reply.words)].to_vec())
}

fn words_to_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn running_pack() -> VibrationPack {
    let mut pack = VibrationPack::power_on();
    let (cmd, _) = ask(&mut pack, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    pack
}

fn steady(motor: u8, continuous: bool, minus_power: u8, plus_power: u8, freq: u8) -> u32 {
    Effect {
        motor,
        reserved: 0,
        continuous,
        minus_power,
        plus_power,
        divergent: false,
        convergent: false,
        freq,
        inc: 0,
    }
    .to_word()
}

fn ramp_effect(
    minus_power: u8,
    plus_power: u8,
    divergent: bool,
    convergent: bool,
    freq: u8,
    inc: u8,
) -> u32 {
    Effect {
        motor: MOTOR_NUMBER,
        reserved: 0,
        continuous: false,
        minus_power,
        plus_power,
        divergent,
        convergent,
        freq,
        inc,
    }
    .to_word()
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

#[test]
fn device_status_and_all_status() {
    let mut pack = VibrationPack::power_on();
    let (cmd, words) = ask(&mut pack, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    assert_eq!(words.len(), 28);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[..4], [0x00, 0x00, 0x01, 0x00]);
    assert_eq!(bytes[4..8], DEFINITION.to_be_bytes());
    assert!(bytes[8..16].iter().all(|&b| b == 0));
    assert_eq!(bytes[16..18], [0xFF, 0x00]);
    assert_eq!(&bytes[18..48], b"Puru Puru Pack                ");
    assert!(
        bytes[48..108].starts_with(b"Produced By or Under License From SEGA ENTERPRISES,LTD. ")
    );
    assert_eq!(bytes[108..110], STANDBY_CURRENT.to_le_bytes());
    assert_eq!(bytes[110..112], MAXIMUM_CURRENT.to_le_bytes());

    let (all_cmd, all_words) = ask(&mut pack, Command::AllStatusRequest, &[]);
    assert_eq!(all_cmd, Command::DeviceAllStatus);
    assert_eq!(all_words.len(), 48);
    let all_bytes = words_to_bytes(&all_words);
    assert_eq!(all_bytes[..112], bytes[..]);
    assert!(all_bytes[112..152].starts_with(b"Version 1.000,1998/11/10,315-6211-AH "));
    assert!(all_bytes[152..192].starts_with(b"Vibration Motor:1 , Fm:4 - 30Hz ,Pow:7 "));
}

#[test]
fn get_media_info_and_auto_stop_block_io() {
    let mut pack = running_pack();
    let (cmd, words) = ask(&mut pack, Command::GetMediaInfo, &[ft8(), 0]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(words, vec![ft8(), u32::from_le_bytes(MEDIA_INFO)]);
    assert_eq!(MEDIA_INFO, [0x10, 0xE0, 0x07, 0x3B]);

    // Default auto-stop is 19 -> (19 + 1) * 250 = 5000 ms.
    assert_eq!(pack.auto_stop(), DEFAULT_AUTO_STOP);
    assert_eq!(pack.auto_stop_ms(), 5_000);
    let (cmd, words) = ask(&mut pack, Command::BlockRead, &[ft8(), 0]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(
        words,
        vec![
            ft8(),
            0,
            u32::from_le_bytes([0x02, 0x00, DEFAULT_AUTO_STOP, 0x00])
        ]
    );

    // Update auto-stop to 3 -> 1000 ms.
    let cfg = u32::from_le_bytes([0x02, 0x00, 3, 0x00]);
    let (cmd, words) = ask(&mut pack, Command::BlockWrite, &[ft8(), 0, cfg]);
    assert_eq!(cmd, Command::DeviceReply);
    assert!(words.is_empty());
    assert_eq!(pack.auto_stop(), 3);
    assert_eq!(pack.auto_stop_ms(), 1_000);

    let (cmd, words) = ask(&mut pack, Command::BlockRead, &[ft8(), 0]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(words, vec![ft8(), 0, cfg]);

    // Lowering auto-stop while a continuous effect is active clamps remaining time.
    let cont = steady(MOTOR_NUMBER, true, 0, 5, 20);
    assert_eq!(
        ask(&mut pack, Command::SetCondition, &[ft8(), cont]).0,
        Command::DeviceReply
    );
    assert_eq!(pack.remaining_ms(), 1_000);
    let shorter = u32::from_le_bytes([0x02, 0x00, 1, 0x00]);
    assert_eq!(
        ask(&mut pack, Command::BlockWrite, &[ft8(), 0, shorter]).0,
        Command::DeviceReply
    );
    assert_eq!(pack.auto_stop_ms(), 500);
    assert_eq!(pack.remaining_ms(), 500);
    assert!(pack.state().is_valid());
}

#[test]
fn effect_codec_round_trip() {
    let effect = Effect {
        motor: MOTOR_NUMBER,
        reserved: 0,
        continuous: true,
        minus_power: 0,
        plus_power: 6,
        divergent: true,
        convergent: false,
        freq: 38,
        inc: 4,
    };
    let word = effect.to_word();
    assert_eq!(Effect::from_word(word), effect);
    assert_eq!(word.to_le_bytes(), [0x11, 0x68, 38, 4]);
    assert!(effect.is_valid());
    assert!(!effect.is_stop());
    assert_eq!(effect.power(), 6);
    assert_eq!(effect.direction(), Direction::Plus);
    assert_eq!(effect.ramp(), Ramp::Divergent);

    let stop = Effect::from_word(u32::from_le_bytes([0x10, 0x00, 0x00, 0x00]));
    assert!(stop.is_valid());
    assert!(stop.is_stop());
    assert_eq!(stop.power(), 0);
    assert_eq!(stop.direction(), Direction::None);
    assert_eq!(stop.ramp(), Ramp::None);
}

#[test]
fn set_condition_steady_continuous_and_stop() {
    let mut pack = running_pack();
    // Initial GetCondition returns 0 effect word.
    let (cmd, words) = ask(&mut pack, Command::GetCondition, &[ft8()]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(words, vec![ft8(), 0]);
    assert!(!pack.is_active());
    assert_eq!(pack.motor_intensity(), 0);

    // Single non-continuous pulse: minus power 7, freq 18 (10 Hz -> 100 ms cycle).
    let pulse = steady(MOTOR_NUMBER, false, MAX_POWER, 0, 18);
    assert_eq!(
        ask(&mut pack, Command::SetCondition, &[ft8(), pulse]).0,
        Command::DeviceReply
    );
    assert!(pack.is_active());
    assert_eq!(pack.direction(), Direction::Minus);
    assert_eq!(pack.ramp(), Ramp::None);
    assert_eq!(pack.current_power(), MAX_POWER);
    assert_eq!(pack.motor_intensity(), u16::MAX);
    assert_eq!(Effect::estimated_freq_hz(18), 10);
    assert_eq!(Effect::cycle_period_ms(18), 100);
    assert_eq!(pack.remaining_ms(), 100);
    assert_eq!(
        ask(&mut pack, Command::GetCondition, &[ft8()]).1,
        vec![ft8(), pulse]
    );

    // Step partway, then expire cleanly.
    pack.step_ms(40);
    assert!(pack.is_active());
    assert_eq!(pack.elapsed_ms(), 40);
    assert_eq!(pack.remaining_ms(), 60);
    pack.step_ms(60);
    assert!(!pack.is_active());
    assert_eq!(pack.current_power(), 0);
    assert_eq!(pack.motor_intensity(), 0);
    assert_eq!(pack.direction(), Direction::None);

    // Continuous effect runs up to auto-stop (5000 ms) unless explicitly stopped.
    let cont = steady(MOTOR_NUMBER, true, 0, 4, 30);
    assert_eq!(
        ask(&mut pack, Command::SetCondition, &[ft8(), cont]).0,
        Command::DeviceReply
    );
    assert_eq!(pack.remaining_ms(), 5_000);
    assert_eq!(pack.motor_intensity(), 37_448);
    pack.step_ms(2_500);
    assert!(pack.is_active());
    assert_eq!(pack.current_power(), 4);
    assert_eq!(pack.remaining_ms(), 2_500);

    // Explicit stop command clears motor even with freq == 0.
    let stop = steady(MOTOR_NUMBER, false, 0, 0, 0);
    assert_eq!(
        ask(&mut pack, Command::SetCondition, &[ft8(), stop]).0,
        Command::DeviceReply
    );
    assert!(!pack.is_active());
    assert_eq!(pack.current_power(), 0);
    assert_eq!(pack.last_effect(), stop);

    // Continuous effect stops automatically when auto-stop elapses.
    assert_eq!(
        ask(&mut pack, Command::SetCondition, &[ft8(), cont]).0,
        Command::DeviceReply
    );
    pack.step_ms(5_000);
    assert!(!pack.is_active());
    assert_eq!(pack.remaining_ms(), 0);
}

#[test]
fn convergent_and_divergent_ramps_are_split_invariant() {
    // Freq 18 -> 100 ms/cycle, inc 2 -> 200 ms/step.
    let conv = ramp_effect(0, 4, false, true, 18, 2);
    let mut single = running_pack();
    let mut split = running_pack();
    ask(&mut single, Command::SetCondition, &[ft8(), conv]);
    ask(&mut split, Command::SetCondition, &[ft8(), conv]);
    assert_eq!(single.ramp(), Ramp::Convergent);
    assert_eq!(single.remaining_ms(), 800);

    single.step_ms(450);
    for _ in 0..9 {
        split.step_ms(50);
    }
    assert_eq!(single, split);
    assert_eq!(single.current_power(), 2);
    assert_eq!(single.elapsed_ms(), 450);
    assert_eq!(single.remaining_ms(), 350);

    single.step_ms(350);
    assert!(!single.is_active());

    // Divergent ramp from power 3 to 7, non-continuous: (7 - 3 + 1) * 200 = 1000 ms.
    let div = ramp_effect(3, 0, true, false, 18, 2);
    let mut pack = running_pack();
    ask(&mut pack, Command::SetCondition, &[ft8(), div]);
    assert_eq!(pack.ramp(), Ramp::Divergent);
    assert_eq!(pack.current_power(), 3);
    assert_eq!(pack.remaining_ms(), 1_000);

    pack.step_ms(200);
    assert_eq!(pack.current_power(), 4);
    pack.step_ms(600);
    assert_eq!(pack.current_power(), 7);
    assert_eq!(pack.motor_intensity(), u16::MAX);
    pack.step_ms(200);
    assert!(!pack.is_active());

    // Ramp with inc == 0 falls back cleanly to steady pulse (no divide-by-zero).
    let zero_inc = ramp_effect(0, 5, false, true, 18, 0);
    let mut fallback = running_pack();
    ask(&mut fallback, Command::SetCondition, &[ft8(), zero_inc]);
    assert!(fallback.is_active());
    assert_eq!(fallback.ramp(), Ramp::None);
    assert_eq!(fallback.remaining_ms(), 100);
}

#[test]
fn invalid_set_condition_parameters_are_ignored() {
    let mut pack = running_pack();
    let invalid_words = [
        // Wrong motor number (0 and 2).
        steady(0, false, 0, 5, 20),
        steady(2, false, 0, 5, 20),
        // Non-zero reserved bits in byte 0.
        u32::from_le_bytes([0x12, 0x50, 20, 0]),
        // Both directions non-zero.
        steady(MOTOR_NUMBER, false, 3, 4, 20),
        // Both divergent and convergent flags set.
        ramp_effect(0, 4, true, true, 20, 1),
        // Out-of-range frequency while power > 0.
        steady(MOTOR_NUMBER, false, 0, 4, 0),
        steady(MOTOR_NUMBER, false, 0, 4, MIN_FREQ - 1),
        steady(MOTOR_NUMBER, false, 0, 4, MAX_FREQ + 1),
    ];

    for word in invalid_words {
        assert!(!Effect::from_word(word).is_valid());
        assert_eq!(
            ask(&mut pack, Command::SetCondition, &[ft8(), word]).0,
            Command::DeviceReply
        );
        assert!(!pack.is_active());
        assert_eq!(pack.last_effect(), 0);
    }

    // Active motor is not corrupted by a subsequent invalid command.
    let valid = steady(MOTOR_NUMBER, true, 0, 5, 20);
    assert_eq!(
        ask(&mut pack, Command::SetCondition, &[ft8(), valid]).0,
        Command::DeviceReply
    );
    let bad_motor = steady(2, false, 0, 1, 20);
    assert_eq!(
        ask(&mut pack, Command::SetCondition, &[ft8(), bad_motor]).0,
        Command::DeviceReply
    );
    assert!(pack.is_active());
    assert_eq!(pack.current_power(), 5);
    assert_eq!(pack.last_effect(), valid);
}

#[test]
fn errors_for_unsupported_functions_commands_and_lengths() {
    let mut pack = running_pack();
    let mut out = [0u32; MAX_PAYLOAD_WORDS];

    // Wrong function word -> FunctionNotSupported (FE).
    let controller = FunctionSet::CONTROLLER.to_wire();
    for cmd in [
        Command::GetCondition,
        Command::GetMediaInfo,
        Command::BlockRead,
        Command::BlockWrite,
        Command::SetCondition,
    ] {
        let reply = pack.request(cmd.to_byte(), &[controller, 0], &mut out);
        assert_eq!(reply, Reply::UNSUPPORTED);
        assert_eq!(reply.command.to_byte(), 0xFE);
    }

    // Unknown command codes -> UnknownCommand (FD).
    for cmd in [0u8, 13, 15, 0x55] {
        let reply = pack.request(cmd, &[ft8()], &mut out);
        assert_eq!(reply, Reply::UNKNOWN);
        assert_eq!(reply.command.to_byte(), 0xFD);
    }

    // Missing function word or wrong payload lengths -> RequestResend (FC).
    assert_eq!(
        pack.request(Command::GetCondition.to_byte(), &[], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        pack.request(Command::GetCondition.to_byte(), &[ft8(), 0], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        pack.request(Command::GetMediaInfo.to_byte(), &[ft8()], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        pack.request(Command::BlockRead.to_byte(), &[ft8(), 1], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        pack.request(Command::BlockWrite.to_byte(), &[ft8(), 0], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        pack.request(Command::SetCondition.to_byte(), &[ft8()], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        pack.request(Command::DeviceRequest.to_byte(), &[0], &mut out),
        Reply::RESEND
    );
}

#[test]
fn lifecycle_waiting_reset_kill_and_port_reset() {
    let mut pack = VibrationPack::power_on();
    for cmd in [
        Command::AllStatusRequest,
        Command::DeviceReset,
        Command::DeviceKill,
        Command::GetCondition,
        Command::GetMediaInfo,
        Command::BlockRead,
        Command::BlockWrite,
        Command::SetCondition,
    ] {
        assert_eq!(ask(&mut pack, cmd, &[ft8()]).0, Command::NoResponse);
    }

    // Malformed DeviceRequest stays waiting and returns RequestResend.
    assert_eq!(
        ask(&mut pack, Command::DeviceRequest, &[0]).0,
        Command::RequestResend
    );
    assert!(!pack.is_running());

    // Valid DeviceRequest enters Running.
    assert_eq!(
        ask(&mut pack, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
    assert!(pack.is_running());

    // Start vibration, then DeviceReset stops it and returns to Waiting.
    let active = steady(MOTOR_NUMBER, true, 0, 6, 20);
    ask(&mut pack, Command::SetCondition, &[ft8(), active]);
    assert!(pack.is_active());
    assert_eq!(
        ask(&mut pack, Command::DeviceReset, &[]).0,
        Command::DeviceReply
    );
    assert!(!pack.is_running());
    assert!(!pack.is_active());
    assert_eq!(pack.last_effect(), 0);
    assert_eq!(
        ask(&mut pack, Command::GetCondition, &[ft8()]).0,
        Command::NoResponse
    );

    // Re-initialise, vibrate, then DeviceKill silences even DeviceRequest until port_reset.
    assert_eq!(
        ask(&mut pack, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
    ask(&mut pack, Command::SetCondition, &[ft8(), active]);
    assert_eq!(
        ask(&mut pack, Command::DeviceKill, &[]).0,
        Command::DeviceReply
    );
    assert!(!pack.is_running());
    assert!(!pack.is_active());
    for cmd in [
        Command::DeviceRequest,
        Command::DeviceReset,
        Command::GetCondition,
    ] {
        assert_eq!(ask(&mut pack, cmd, &[ft8()]).0, Command::NoResponse);
    }

    // Port reset restores Waiting mode and allows DeviceRequest again.
    pack.port_reset();
    assert_eq!(
        ask(&mut pack, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
    assert!(pack.is_running());
}

#[test]
fn hosted_in_controller_expansion_socket() {
    let mut controller = Controller::default();
    let mut pack = VibrationPack::power_on();
    let socket = 1u8; // Expansion socket 2 (bit 1 = 0x02).
    let mut out = [0u32; MAX_PAYLOAD_WORDS];

    // Main controller poll advertises the occupied socket bit in its reply sender.
    let req_main = Header {
        command: Command::DeviceRequest.to_byte(),
        recipient: Address::main(0),
        sender: Address::host(0),
        words: 0,
    };
    let main_reply = controller.request(req_main.command, &[], &mut out);
    assert_eq!(main_reply.command, Command::DeviceStatus);
    let mut reply_hdr = req_main.reply(main_reply.command, main_reply.words);
    reply_hdr.sender = Address(reply_hdr.sender.0 | (1 << socket));
    assert_eq!(reply_hdr.sender, Address(0x22));
    assert_eq!(reply_hdr.sender.sockets(), 1 << socket);

    // Direct request addressed to socket 1 reaches the vibration pack.
    let req_sub = Header {
        command: Command::DeviceRequest.to_byte(),
        recipient: Address::socket(0, socket),
        sender: Address::host(0),
        words: 0,
    };
    assert_eq!(req_sub.recipient.socket_index(), Some(socket));
    let sub_reply = pack.request(req_sub.command, &[], &mut out);
    assert_eq!(sub_reply.command, Command::DeviceStatus);
    let sub_hdr = req_sub.reply(sub_reply.command, sub_reply.words);
    assert_eq!(sub_hdr.sender, Address::socket(0, socket));

    // SetCondition over the expansion socket activates rumble.
    let rumble = steady(MOTOR_NUMBER, true, 0, 7, 24);
    let r = pack.request(Command::SetCondition.to_byte(), &[ft8(), rumble], &mut out);
    assert_eq!(r, Reply::ACK);
    assert!(pack.is_active());
    assert_eq!(pack.motor_intensity(), u16::MAX);

    // Port reset resets both controller and hosted expansion pack.
    controller.port_reset();
    pack.port_reset();
    assert!(!pack.is_running());
    assert!(!pack.is_active());
    assert_eq!(
        controller.request(
            Command::GetCondition.to_byte(),
            &[FunctionSet::CONTROLLER.to_wire()],
            &mut out
        ),
        Reply::NONE
    );
}

#[test]
fn state_snapshot_round_trip_and_invalid_state_rejection() {
    let mut pack = running_pack();
    let div = ramp_effect(2, 0, true, false, 18, 2);
    ask(&mut pack, Command::SetCondition, &[ft8(), div]);
    pack.step_ms(250);
    assert!(pack.is_active());
    assert_eq!(pack.current_power(), 3);

    let encoded = encode_state(pack.state());
    let decoded = decode_state(&encoded).expect("valid encoded state must decode");
    assert_eq!(decoded, *pack.state());
    let restored = VibrationPack::from_state(&decoded).expect("valid state must restore");
    assert_eq!(restored, pack);

    // Corrupting `active` to false while leaving power/timers populated must fail validation.
    let mut bad_active = encoded.clone();
    bad_active[field_value_offset(4)] = 0;
    let state = decode_state(&bad_active).expect("bool mutation stays in wire range");
    assert_eq!(
        VibrationPack::from_state(&state),
        Err(StateError::InvalidScalar)
    );

    // Corrupting `current_power` to mismatch the divergent ramp step must fail validation.
    let mut bad_power = encoded.clone();
    bad_power[field_value_offset(8)] = 6;
    let state = decode_state(&bad_power).expect("power mutation stays in wire range");
    assert_eq!(
        VibrationPack::from_state(&state),
        Err(StateError::InvalidScalar)
    );

    // Corrupting `mode` to Waiting while active must fail validation.
    let mut bad_mode = encoded;
    bad_mode[field_value_offset(1)] = 0;
    let state = decode_state(&bad_mode).expect("enum mutation stays in wire range");
    assert_eq!(
        VibrationPack::from_state(&state),
        Err(StateError::InvalidScalar)
    );
}
