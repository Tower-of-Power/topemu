// SPDX-License-Identifier: MPL-2.0
//! Integration tests for Dreamcast Maple peripherals and hot-plug topology:
//! `MPL-11` Light Gun, `MPL-12` Arcade Stick & Twin Stick, `MPL-13` Fishing
//! Controller, `MPL-14` Maracas Controller, and `MPL-15` Hot-Plug / Port Scan.

use top_maple::controller::Controller;
use top_maple::device::{ControllerCondition, Device, Reply};
use top_maple::fishing::{
    self, BUTTONS as FISHING_BUTTONS, DEFINITION as FISHING_DEF, FishingController,
    NEUTRAL_AXIS as FISHING_NEUTRAL_AXIS, NEUTRAL_REEL,
};
use top_maple::frame::{Address, Command, Header, MAX_PAYLOAD_WORDS, TableEntry, TablePattern};
use top_maple::function::FunctionSet;
use top_maple::hotplug::{
    PortSlot, PortTopology, SlotLifecycle, scan_port_header, scan_sub_header,
};
use top_maple::lightgun::{
    self, BUTTON_B, BUTTON_START, BUTTONS as GUN_BUTTONS, BeamLatch,
    DEFINITION_CONTROLLER as GUN_FT0_DEF, DEFINITION_GUN as GUN_FT7_DEF, LightGun, MAX_COORD,
    PRIMARY_SOCKET, TRIGGER,
};
use top_maple::maracas::{
    self, BUTTONS as MARACAS_BUTTONS, Buttons as MaracasButtons, DEFINITION as MARACAS_DEF,
    MaracasController, NEUTRAL_POS,
};
use top_maple::sticks::{
    ARCADE_STICK_BUTTONS, ARCADE_STICK_DEFINITION, ArcadeStick, ArcadeStickState,
    TWIN_STICK_BUTTONS, TWIN_STICK_DEFINITION, TWIN_STICK_DEFINITION_EXTENDED, TwinStick,
    TwinStickButtons, TwinStickState,
};
use top_maple::vibration::VibrationPack;
use top_state::{Pod, StateError};

fn ft0() -> u32 {
    FunctionSet::CONTROLLER.to_wire()
}

fn ft7() -> u32 {
    FunctionSet::GUN.to_wire()
}

fn ask<D: Device>(dev: &mut D, command: Command, payload: &[u32]) -> (Command, Vec<u32>) {
    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    let reply = dev.request(command.to_byte(), payload, &mut out);
    (reply.command, out[..usize::from(reply.words)].to_vec())
}

fn words_to_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn encode_pod<T: Pod>(value: &T) -> Vec<u8> {
    struct Buf(Vec<u8>);
    impl top_state::Put for Buf {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }
    let mut buf = Buf(Vec::new());
    value.put_file(&mut buf);
    assert_eq!(buf.0.len(), T::FILE_LEN);
    buf.0
}

fn decode_pod<T: Pod + Default>(bytes: &[u8]) -> Result<T, StateError> {
    let mut value = T::default();
    let mut cursor = bytes;
    value.get_file(&mut cursor)?;
    assert!(cursor.is_empty());
    Ok(value)
}

fn field_value_offset<T: Pod>(id: u16) -> usize {
    let mut offset = 0;
    for field in T::FIELDS {
        if field.id == id {
            return offset + 7;
        }
        offset += 7 + field.len;
    }
    panic!("missing State field id {id}");
}

#[test]
fn lightgun_status_condition_and_errors() {
    let mut gun = LightGun::power_on();
    for cmd in [
        Command::AllStatusRequest,
        Command::DeviceReset,
        Command::DeviceKill,
        Command::GetCondition,
    ] {
        assert_eq!(ask(&mut gun, cmd, &[ft0()]).0, Command::NoResponse);
    }

    assert_eq!(
        ask(&mut gun, Command::DeviceRequest, &[0]).0,
        Command::RequestResend
    );
    assert!(!gun.is_running());

    let (cmd, words) = ask(&mut gun, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    assert_eq!(words.len(), 28);
    assert!(gun.is_running());
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[..4], [0x00, 0x00, 0x00, 0x81]);
    assert_eq!(bytes[4..8], GUN_FT7_DEF.to_be_bytes());
    assert_eq!(bytes[8..12], GUN_FT0_DEF.to_be_bytes());
    assert_eq!(bytes[12..16], [0, 0, 0, 0]);
    assert_eq!(bytes[16..18], [0xFF, 0x00]);
    assert_eq!(&bytes[18..48], b"Dreamcast Gun                 ");
    assert_eq!(bytes[108..110], lightgun::STANDBY_CURRENT.to_le_bytes());
    assert_eq!(bytes[110..112], lightgun::MAXIMUM_CURRENT.to_le_bytes());

    let (all_cmd, all_words) = ask(&mut gun, Command::AllStatusRequest, &[]);
    assert_eq!(all_cmd, Command::DeviceAllStatus);
    assert_eq!(all_words.len(), 48);
    let all_bytes = words_to_bytes(&all_words);
    assert_eq!(all_bytes[..112], bytes[..]);
    assert!(all_bytes[112..192].iter().all(|&b| b == b' '));

    // Idle FT0 condition: buttons 0xFFFF, triggers 0x00, four axes 0x80.
    let (cmd, words) = ask(&mut gun, Command::GetCondition, &[ft0()]);
    assert_eq!(cmd, Command::DataTransfer);
    assert_eq!(
        words_to_bytes(&words),
        [0, 0, 0, 1, 0xFF, 0xFF, 0x00, 0x00, 0x80, 0x80, 0x80, 0x80]
    );

    // Absent bits stay high even if cleared via set_buttons.
    gun.set_buttons(0x0000);
    let (_, words) = ask(&mut gun, Command::GetCondition, &[ft0()]);
    let cond = words_to_bytes(&words);
    assert_eq!(u16::from_le_bytes([cond[4], cond[5]]), !GUN_BUTTONS);

    gun.set_buttons(!(TRIGGER | BUTTON_B | BUTTON_START | ControllerCondition::UP));
    assert!(gun.trigger_pressed());
    let (_, words) = ask(&mut gun, Command::GetCondition, &[ft0()]);
    let cond = words_to_bytes(&words);
    assert_eq!(
        u16::from_le_bytes([cond[4], cond[5]]),
        !(TRIGGER | BUTTON_B | BUTTON_START | ControllerCondition::UP)
    );
    assert_eq!(cond[6..12], [0x00, 0x00, 0x80, 0x80, 0x80, 0x80]);

    // Polling FT7 directly is unsupported (FE); bad lengths resend (FC).
    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    assert_eq!(
        gun.request(Command::GetCondition.to_byte(), &[ft7()], &mut out),
        Reply::UNSUPPORTED
    );
    assert_eq!(
        gun.request(Command::GetCondition.to_byte(), &[], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        gun.request(Command::GetCondition.to_byte(), &[ft0(), 0], &mut out),
        Reply::RESEND
    );
    assert_eq!(gun.request(0x55, &[ft0()], &mut out), Reply::UNKNOWN);
}

#[test]
fn lightgun_beam_latch_and_sockets() {
    let mut gun = LightGun::power_on();
    gun.set_aim(320, 240, false);
    gun.set_trigger(true);
    // Cannot enter gun mode or latch while Waiting.
    gun.set_gun_mode(true);
    assert!(!gun.in_gun_mode());
    assert_eq!(gun.request_latch(), None);

    assert_eq!(
        ask(&mut gun, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
    // Still no latch until the transport grants gun mode.
    assert_eq!(gun.request_latch(), None);
    assert_eq!(gun.trigger_latch(), None);

    gun.set_gun_mode(true);
    let latch = gun
        .trigger_latch()
        .expect("on-screen gun mode trigger latches");
    assert_eq!(latch, BeamLatch { h: 320, v: 240 });
    assert_eq!(latch.to_spg_trigger_pos(), (0x00F0_u32 << 16) | 0x0140_u32);

    // Off-screen trigger pull supplies no latch coordinate.
    gun.set_aim(500, 100, true);
    assert_eq!(gun.request_latch(), None);
    assert_eq!(gun.trigger_latch(), None);

    // Coordinates clamp to 10-bit SPG_TRIGGER_POS range.
    gun.set_aim(2000, 1500, false);
    assert_eq!(gun.aim(), (MAX_COORD, MAX_COORD));
    assert_eq!(
        gun.request_latch().map(BeamLatch::to_spg_trigger_pos),
        Some((u32::from(MAX_COORD) << 16) | u32::from(MAX_COORD))
    );

    // Sub-device slot tracking rejects out-of-range sockets.
    assert!(!gun.attach_sub_device(5));
    assert!(!gun.detach_sub_device(5));
    assert!(gun.attach_sub_device(PRIMARY_SOCKET));
    assert_eq!(gun.attached_sockets(), 0x01);
    assert_eq!(gun.reply_sender(2), Address(0xA1));
    assert!(gun.detach_sub_device(PRIMARY_SOCKET));
    assert_eq!(gun.attached_sockets(), 0x00);
}

#[test]
fn lightgun_lifecycle_and_pod() {
    let mut gun = LightGun::power_on();
    assert_eq!(
        ask(&mut gun, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
    gun.set_aim(320, 240, false);
    gun.set_trigger(true);
    gun.set_gun_mode(true);
    assert!(gun.attach_sub_device(PRIMARY_SOCKET));

    // Pod round-trip.
    let encoded = encode_pod(&gun.state());
    let decoded: lightgun::State = decode_pod(&encoded).expect("valid gun state");
    assert_eq!(decoded, gun.state());
    assert_eq!(LightGun::from_state(decoded), Ok(gun));

    // Corruption rejection.
    let mut bad_buttons = encoded.clone();
    bad_buttons[field_value_offset::<lightgun::State>(2)] = 0x00;
    let state: lightgun::State = decode_pod(&bad_buttons).expect("u16 decodes");
    assert_eq!(LightGun::from_state(state), Err(StateError::InvalidScalar));

    let mut bad_aim = encoded.clone();
    bad_aim[field_value_offset::<lightgun::State>(3) + 1] = 0x04;
    let state: lightgun::State = decode_pod(&bad_aim).expect("u16 decodes");
    assert_eq!(LightGun::from_state(state), Err(StateError::InvalidScalar));

    let mut bad_sockets = encoded.clone();
    bad_sockets[field_value_offset::<lightgun::State>(7)] = 0x20;
    let state: lightgun::State = decode_pod(&bad_sockets).expect("u8 decodes");
    assert_eq!(LightGun::from_state(state), Err(StateError::InvalidScalar));

    let mut bad_gun_mode = encoded;
    bad_gun_mode[field_value_offset::<lightgun::State>(1)] = 0; // Waiting while gun_mode = true.
    let state: lightgun::State = decode_pod(&bad_gun_mode).expect("enum decodes");
    assert_eq!(LightGun::from_state(state), Err(StateError::InvalidScalar));

    // DeviceReset preserves sockets and clears volatile state.
    assert_eq!(
        ask(&mut gun, Command::DeviceReset, &[]).0,
        Command::DeviceReply
    );
    assert!(!gun.is_running());
    assert!(!gun.in_gun_mode());
    assert!(gun.is_off_screen());
    assert_eq!(gun.attached_sockets(), 0x01);

    // DeviceKill silences until port_reset.
    assert_eq!(
        ask(&mut gun, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
    assert_eq!(
        ask(&mut gun, Command::DeviceKill, &[]).0,
        Command::DeviceReply
    );
    assert_eq!(
        ask(&mut gun, Command::DeviceRequest, &[]).0,
        Command::NoResponse
    );
    gun.port_reset();
    assert_eq!(gun.attached_sockets(), 0x01);
    assert_eq!(
        ask(&mut gun, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
}

#[test]
fn arcade_stick_descriptor_condition_and_pod() {
    // Arcade Stick (0x0000_07FF).
    let mut arcade = ArcadeStick::power_on();
    assert_eq!(
        ask(&mut arcade, Command::GetCondition, &[ft0()]).0,
        Command::NoResponse
    );
    let (cmd, words) = ask(&mut arcade, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[..4], [0, 0, 0, 1]);
    assert_eq!(bytes[4..8], ARCADE_STICK_DEFINITION.to_be_bytes());
    assert_eq!(&bytes[18..48], b"Dreamcast Arcade Stick        ");

    arcade.set_buttons(0x0000);
    let (cmd, words) = ask(&mut arcade, Command::GetCondition, &[ft0()]);
    assert_eq!(cmd, Command::DataTransfer);
    let bytes = words_to_bytes(&words);
    assert_eq!(
        u16::from_le_bytes([bytes[4], bytes[5]]),
        !ARCADE_STICK_BUTTONS
    );
    assert_eq!(bytes[6..12], [0x80; 6]);

    arcade.set_buttons(0xFFFF);
    arcade.set_button(ControllerCondition::C, true);
    arcade.set_button(ControllerCondition::Z, true);
    arcade.set_button(ControllerCondition::D, true); // Absent, ignored.
    assert_eq!(
        arcade.buttons(),
        !(ControllerCondition::C | ControllerCondition::Z)
    );

    let encoded = encode_pod(&arcade.state());
    let decoded: ArcadeStickState = decode_pod(&encoded).expect("valid arcade state");
    assert_eq!(ArcadeStick::from_state(decoded), Ok(arcade));

    let mut bad_arcade = encoded;
    bad_arcade[field_value_offset::<ArcadeStickState>(2) + 1] = 0x00;
    let state: ArcadeStickState = decode_pod(&bad_arcade).expect("u16 decodes");
    assert_eq!(
        ArcadeStick::from_state(state),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn twin_stick_descriptors_conditions_lifecycle_and_pod() {
    // Twin Stick default (0x0000_FEFE, C/Z absent).
    let mut twin = TwinStick::power_on();
    let (_, words) = ask(&mut twin, Command::DeviceRequest, &[]);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[4..8], TWIN_STICK_DEFINITION.to_be_bytes());
    assert_eq!(&bytes[18..48], b"Twin Stick                    ");

    twin.set_buttons(0x0000);
    let (_, words) = ask(&mut twin, Command::GetCondition, &[ft0()]);
    let bytes = words_to_bytes(&words);
    assert_eq!(
        u16::from_le_bytes([bytes[4], bytes[5]]),
        !TWIN_STICK_BUTTONS
    );
    assert_eq!(bytes[6..12], [0x80; 6]);

    twin.set_buttons(0xFFFF);
    twin.set_button(TwinStickButtons::LEFT_UP, true);
    twin.set_button(TwinStickButtons::RIGHT_DOWN, true);
    twin.set_button(TwinStickButtons::LEFT_TRIGGER, true);
    twin.set_button(TwinStickButtons::RIGHT_TURBO, true);
    twin.set_button(TwinStickButtons::SPECIAL, true);
    twin.set_button(TwinStickButtons::C, true); // Absent on 0xFEFE.
    assert_eq!(
        twin.buttons(),
        !(TwinStickButtons::LEFT_UP
            | TwinStickButtons::RIGHT_DOWN
            | TwinStickButtons::LEFT_TRIGGER
            | TwinStickButtons::RIGHT_TURBO
            | TwinStickButtons::SPECIAL)
    );

    let encoded = encode_pod(&twin.state());
    let decoded: TwinStickState = decode_pod(&encoded).expect("valid twin state");
    assert_eq!(TwinStick::from_state(decoded), Ok(twin));

    let mut bad_twin = encoded;
    bad_twin[field_value_offset::<TwinStickState>(2)] &= !TwinStickButtons::C.to_le_bytes()[0];
    let state: TwinStickState = decode_pod(&bad_twin).expect("u16 decodes");
    assert_eq!(TwinStick::from_state(state), Err(StateError::InvalidScalar));

    // Twin Stick extended (0x0000_FFFF, C/Z present).
    let mut twin_ext = TwinStick::with_cz_mask(true);
    let (_, words) = ask(&mut twin_ext, Command::DeviceRequest, &[]);
    assert_eq!(
        words_to_bytes(&words)[4..8],
        TWIN_STICK_DEFINITION_EXTENDED.to_be_bytes()
    );
    twin_ext.set_button(TwinStickButtons::C, true);
    twin_ext.set_button(TwinStickButtons::Z, true);
    assert_eq!(
        twin_ext.buttons(),
        !(TwinStickButtons::C | TwinStickButtons::Z)
    );
    let decoded: TwinStickState = decode_pod(&encode_pod(&twin_ext.state())).expect("valid");
    assert_eq!(TwinStick::from_state(decoded), Ok(twin_ext));

    // Error & lifecycle check shared across sticks.
    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    assert_eq!(
        twin_ext.request(Command::GetCondition.to_byte(), &[ft7()], &mut out),
        Reply::UNSUPPORTED
    );
    assert_eq!(
        twin_ext.request(Command::GetCondition.to_byte(), &[ft0(), 1], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        ask(&mut twin_ext, Command::DeviceKill, &[]).0,
        Command::DeviceReply
    );
    assert_eq!(
        ask(&mut twin_ext, Command::DeviceRequest, &[]).0,
        Command::NoResponse
    );
    twin_ext.port_reset();
    assert!(twin_ext.includes_cz());
    assert_eq!(
        ask(&mut twin_ext, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
}

#[test]
fn fishing_controller_axes_dpad_coupling_lifecycle_and_pod() {
    let mut rod = FishingController::power_on();
    assert_eq!(
        ask(&mut rod, Command::GetCondition, &[ft0()]).0,
        Command::NoResponse
    );
    let (cmd, words) = ask(&mut rod, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[..4], [0, 0, 0, 1]);
    assert_eq!(bytes[4..8], FISHING_DEF.to_be_bytes());
    assert_eq!(&bytes[18..48], b"Dreamcast Fishing Controller  ");

    let (_, words) = ask(&mut rod, Command::GetCondition, &[ft0()]);
    assert_eq!(
        words_to_bytes(&words),
        [
            0,
            0,
            0,
            1,
            0xFF,
            0xFF,
            NEUTRAL_REEL,
            FISHING_NEUTRAL_AXIS,
            FISHING_NEUTRAL_AXIS,
            FISHING_NEUTRAL_AXIS,
            FISHING_NEUTRAL_AXIS,
            FISHING_NEUTRAL_AXIS,
        ]
    );

    // Signed axis biasing: -128 -> 0, 0 -> 128, 127 -> 255.
    rod.set_axes_signed(0x55, -128, 127, -1, 0, 1);
    let (_, words) = ask(&mut rod, Command::GetCondition, &[ft0()]);
    let cond = words_to_bytes(&words);
    // Slot order: reel, accel_z, stick_x, stick_y, accel_x, accel_y.
    assert_eq!(cond[6..12], [0x55, 129, 0, 255, 127, 128]);

    // Stick-to-D-pad coupling preserves non-D-pad buttons.
    rod.set_buttons(!ControllerCondition::A);
    rod.set_stick_with_dpad(0x20, 0xE0, 0x20);
    assert_eq!(
        rod.buttons(),
        !(ControllerCondition::A | ControllerCondition::LEFT | ControllerCondition::DOWN)
    );
    rod.set_stick_with_dpad(0x80, 0x80, 0x20);
    assert_eq!(rod.buttons(), !ControllerCondition::A);

    // Absent button bits forced high.
    rod.set_buttons(0x0000);
    assert_eq!(rod.buttons(), !FISHING_BUTTONS);

    // Pod round-trip and corruption rejection.
    let encoded = encode_pod(&rod.state());
    let decoded: fishing::State = decode_pod(&encoded).expect("valid fishing state");
    assert_eq!(FishingController::from_state(decoded), Ok(rod));

    let mut bad = encoded;
    bad[field_value_offset::<fishing::State>(2)] = 0x00;
    let state: fishing::State = decode_pod(&bad).expect("u16 decodes");
    assert_eq!(
        FishingController::from_state(state),
        Err(StateError::InvalidScalar)
    );

    // Errors & kill/reset lifecycle.
    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    assert_eq!(
        rod.request(Command::GetCondition.to_byte(), &[ft7()], &mut out),
        Reply::UNSUPPORTED
    );
    assert_eq!(
        rod.request(Command::GetCondition.to_byte(), &[], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        ask(&mut rod, Command::DeviceReset, &[]).0,
        Command::DeviceReply
    );
    assert_eq!(rod.condition().reel, NEUTRAL_REEL);
    assert_eq!(rod.condition().accel_z, FISHING_NEUTRAL_AXIS);
}

#[test]
fn maracas_controller_independent_positions_lifecycle_and_pod() {
    let mut maracas = MaracasController::power_on();
    assert_eq!(
        ask(&mut maracas, Command::GetCondition, &[ft0()]).0,
        Command::NoResponse
    );
    let (cmd, words) = ask(&mut maracas, Command::DeviceRequest, &[]);
    assert_eq!(cmd, Command::DeviceStatus);
    let bytes = words_to_bytes(&words);
    assert_eq!(bytes[..4], [0, 0, 0, 1]);
    assert_eq!(bytes[4..8], MARACAS_DEF.to_be_bytes());
    assert_eq!(&bytes[18..48], b"Maracas Controller            ");

    // Idle condition: slots 1 & 2 are 0x00, pair0 & pair1 are 0x80.
    let (_, words) = ask(&mut maracas, Command::GetCondition, &[ft0()]);
    assert_eq!(
        words_to_bytes(&words),
        [
            0,
            0,
            0,
            1,
            0xFF,
            0xFF,
            0x00,
            0x00,
            NEUTRAL_POS,
            NEUTRAL_POS,
            NEUTRAL_POS,
            NEUTRAL_POS,
        ]
    );

    // Shake bits and position pairs are completely independent.
    maracas.set_button(MaracasButtons::LEFT_SHAKE, true);
    maracas.set_button(MaracasButtons::RIGHT_TRACKING_LOST, true);
    maracas.set_pair0(0x11, 0x22);
    maracas.set_pair1(0x33, 0x44);
    let (_, words) = ask(&mut maracas, Command::GetCondition, &[ft0()]);
    let cond = words_to_bytes(&words);
    assert_eq!(
        u16::from_le_bytes([cond[4], cond[5]]),
        !(MaracasButtons::LEFT_SHAKE | MaracasButtons::RIGHT_TRACKING_LOST)
    );
    assert_eq!(cond[6..12], [0x00, 0x00, 0x11, 0x22, 0x33, 0x44]);

    // Clearing shake bits leaves position pairs untouched.
    maracas.set_button(MaracasButtons::LEFT_SHAKE, false);
    assert_eq!(maracas.condition().pair0, [0x11, 0x22]);
    assert_eq!(maracas.condition().pair1, [0x33, 0x44]);

    // Absent button bits forced high.
    maracas.set_buttons(0x0000);
    assert_eq!(maracas.buttons(), !MARACAS_BUTTONS);

    // Pod round-trip and corruption rejection.
    let encoded = encode_pod(&maracas.state());
    let decoded: maracas::State = decode_pod(&encoded).expect("valid maracas state");
    assert_eq!(MaracasController::from_state(decoded), Ok(maracas));

    let mut bad = encoded;
    bad[field_value_offset::<maracas::State>(2)] = 0x00;
    let state: maracas::State = decode_pod(&bad).expect("u16 decodes");
    assert_eq!(
        MaracasController::from_state(state),
        Err(StateError::InvalidScalar)
    );

    // Errors & kill/port_reset lifecycle.
    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    assert_eq!(
        maracas.request(Command::GetCondition.to_byte(), &[ft7()], &mut out),
        Reply::UNSUPPORTED
    );
    assert_eq!(
        maracas.request(Command::GetCondition.to_byte(), &[ft0(), 0], &mut out),
        Reply::RESEND
    );
    assert_eq!(
        ask(&mut maracas, Command::DeviceKill, &[]).0,
        Command::DeviceReply
    );
    assert_eq!(
        ask(&mut maracas, Command::DeviceRequest, &[]).0,
        Command::NoResponse
    );
    maracas.port_reset();
    assert_eq!(
        ask(&mut maracas, Command::DeviceRequest, &[]).0,
        Command::DeviceStatus
    );
}

#[test]
fn hotplug_topology_presence_mask_and_sub_devices() {
    let mut topo = PortTopology::new();
    let mut pad = Controller::default();
    let mut vib = VibrationPack::power_on();
    let mut out = [0u32; MAX_PAYLOAD_WORDS];

    // Out-of-bounds guards.
    assert!(!topo.attach_main(4));
    assert!(!topo.attach_sub(0, 0)); // No main device yet.
    assert!(topo.port(4).is_none());
    assert_eq!(topo.sub_mask(4), 0);

    // Unplugged port answers NoResponse.
    let (hdr, reply) = topo.route_main(scan_port_header(0), &[], &mut out, Some(&mut pad));
    assert_eq!(reply, Reply::NONE);
    assert_eq!(hdr.command, Command::NoResponse.to_byte());

    // Attach main device -> Waiting; poll before DeviceRequest yields NoResponse.
    assert!(topo.attach_main(0));
    assert_eq!(topo.occupied_ports(), 0x01);
    let poll_main = Header {
        command: Command::GetCondition.to_byte(),
        recipient: Address::main(0),
        sender: Address::host(0),
        words: 1,
    };
    let (_, reply) = topo.route_main(poll_main, &[ft0()], &mut out, Some(&mut pad));
    assert_eq!(reply, Reply::NONE);

    // Enumerate main device -> Ready; sender has no sub-devices yet.
    let (hdr, reply) = topo.route_main(scan_port_header(0), &[], &mut out, Some(&mut pad));
    assert_eq!(reply.command, Command::DeviceStatus);
    assert_eq!(hdr.sender, Address::main(0));
    assert_eq!(hdr.recipient, Address::host(0));
    assert_eq!(
        topo.port(0).copied().map(PortSlot::main_state),
        Some(SlotLifecycle::Ready)
    );

    // Attach SUB_0 and SUB_2; next main reply advertises bitmask 0b00101.
    assert!(topo.attach_sub(0, 0));
    assert!(topo.attach_sub(0, 2));
    assert_eq!(topo.sub_mask(0), 0b0_0101);
    let (hdr, reply) = topo.route_main(poll_main, &[ft0()], &mut out, Some(&mut pad));
    assert_eq!(reply.command, Command::DataTransfer);
    assert_eq!(hdr.sender, Address(Address::MAIN | 0b0_0101));

    // Sub-device starts in Waiting; DeviceRequest transitions it to Ready.
    let get_vib = Header {
        command: Command::GetCondition.to_byte(),
        recipient: Address::socket(0, 0),
        sender: Address::host(0),
        words: 1,
    };
    let (_, reply) = topo.route_sub(
        get_vib,
        &[FunctionSet::VIBRATION.to_wire()],
        &mut out,
        Some(&mut vib),
    );
    assert_eq!(reply, Reply::NONE);

    let (hdr, reply) = topo.route_sub(scan_sub_header(0, 0), &[], &mut out, Some(&mut vib));
    assert_eq!(reply.command, Command::DeviceStatus);
    assert_eq!(hdr.sender, Address::socket(0, 0));
    assert_eq!(
        topo.port(0).and_then(|p| p.sub_state(0)),
        Some(SlotLifecycle::Ready)
    );

    // Detach SUB_0; sub-device returns NoResponse and main sender updates to 0b00100.
    assert!(topo.detach_sub(0, 0));
    assert_eq!(topo.sub_mask(0), 0b0_0100);
    let (_, reply) = topo.route_sub(scan_sub_header(0, 0), &[], &mut out, Some(&mut vib));
    assert_eq!(reply, Reply::NONE);
    let (hdr, _) = topo.route_main(poll_main, &[ft0()], &mut out, Some(&mut pad));
    assert_eq!(hdr.sender, Address(Address::MAIN | 0b0_0100));
}

#[test]
fn hotplug_replug_gun_mode_kill_reset_and_pod() {
    let mut topo = PortTopology::new();
    let mut pad = Controller::default();
    let mut out = [0u32; MAX_PAYLOAD_WORDS];
    assert!(topo.attach_main(0));
    assert_eq!(
        topo.route_main(scan_port_header(0), &[], &mut out, Some(&mut pad))
            .1
            .command,
        Command::DeviceStatus
    );
    assert!(topo.attach_sub(0, 2));

    let poll_main = Header {
        command: Command::GetCondition.to_byte(),
        recipient: Address::main(0),
        sender: Address::host(0),
        words: 1,
    };

    // Light-gun table pattern suppresses ordinary traffic until released.
    let gun_on = TableEntry(0x8000_0200); // Port 0, pattern 2 (LightGun), last.
    assert_eq!(topo.apply_table_pattern(gun_on), TablePattern::LightGun);
    let (_, reply) = topo.route_main(poll_main, &[ft0()], &mut out, Some(&mut pad));
    assert_eq!(reply, Reply::NONE);
    let gun_off = TableEntry(0x8000_0400); // Port 0, pattern 4 (LightGunReturn), last.
    assert_eq!(
        topo.apply_table_pattern(gun_off),
        TablePattern::LightGunReturn
    );
    let (_, reply) = topo.route_main(poll_main, &[ft0()], &mut out, Some(&mut pad));
    assert_eq!(reply.command, Command::DataTransfer);

    // DeviceKill silences port until TablePattern::Reset.
    let kill_hdr = Header {
        command: Command::DeviceKill.to_byte(),
        recipient: Address::main(0),
        sender: Address::host(0),
        words: 0,
    };
    let (hdr, reply) = topo.route_main(kill_hdr, &[], &mut out, Some(&mut pad));
    assert_eq!(reply.command, Command::DeviceReply);
    assert_eq!(hdr.sender, Address(Address::MAIN | 0b0_0100));
    let (_, reply) = topo.route_main(scan_port_header(0), &[], &mut out, Some(&mut pad));
    assert_eq!(reply, Reply::NONE);

    let reset_entry = TableEntry(0x8000_0300); // Port 0, pattern 3 (Reset), last.
    assert_eq!(topo.apply_table_pattern(reset_entry), TablePattern::Reset);
    pad.port_reset();
    let (_, reply) = topo.route_main(scan_port_header(0), &[], &mut out, Some(&mut pad));
    assert_eq!(reply.command, Command::DeviceStatus);

    // Reset-on-replug clears child sockets and bumps generation.
    let gen_before = topo.port(0).copied().map_or(0, PortSlot::generation);
    assert!(topo.attach_main(0));
    assert_eq!(topo.sub_mask(0), 0);
    assert_eq!(
        topo.port(0).copied().map(PortSlot::main_state),
        Some(SlotLifecycle::Waiting)
    );
    assert!(topo.port(0).copied().map_or(0, PortSlot::generation) > gen_before);
    let (_, reply) = topo.route_main(poll_main, &[ft0()], &mut out, Some(&mut pad));
    assert_eq!(reply, Reply::NONE);

    // Pod round-trip and corruption rejection.
    let encoded = encode_pod(&topo);
    let decoded: PortTopology = decode_pod(&encoded).expect("valid topology decodes");
    assert_eq!(PortTopology::from_state(&decoded), Ok(topo));

    // Corrupting port 1 (empty) to have a sub-device attached fails validation.
    let mut bad_topo = encoded.clone();
    let port1_offset = field_value_offset::<PortTopology>(1) + PortSlot::FILE_LEN;
    let sub0_offset = port1_offset + field_value_offset::<PortSlot>(2);
    bad_topo[sub0_offset] = SlotLifecycle::Waiting as u8;
    let decoded: PortTopology = decode_pod(&bad_topo).expect("enum byte valid");
    assert_eq!(
        PortTopology::from_state(&decoded),
        Err(StateError::InvalidScalar)
    );

    // Corrupting port 1 (empty) to have gun_mode = true fails validation.
    let mut bad_gun = encoded;
    let gun_offset = port1_offset + field_value_offset::<PortSlot>(4);
    bad_gun[gun_offset] = 1;
    let decoded: PortTopology = decode_pod(&bad_gun).expect("bool byte valid");
    assert_eq!(
        PortTopology::from_state(&decoded),
        Err(StateError::InvalidScalar)
    );

    assert!(topo.port(3).is_some());
    assert!(topo.port(0).and_then(|p| p.sub_state(4)).is_some());
}
