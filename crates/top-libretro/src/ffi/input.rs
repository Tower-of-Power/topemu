// SPDX-License-Identifier: MPL-2.0

use std::{ffi::CStr, ptr};

use top_host_api::{CoreSession, HostEvent, HostEventKind, PortDevice};
use top_libretro_abi as abi;
use top_session::{SMS_PADDLE, SMS_PHASER, SMS_SPORTS_PAD};

use super::{Environment, Session};

pub const PORTS: [u32; 2] = [0, 1];
/// Device selection uses a separate slot so both pad ports stay available.
pub const SC_KEYBOARD_PORT: u32 = 2;
// Poll the frontend's primary keyboard on callback port 0. Device selection
// on port 2 only enables or disables this sampling.
const SC_KEYBOARD_INPUT_PORT: u32 = 0;

const SC_KEYBOARD: abi::ControllerDescription = abi::ControllerDescription {
    desc: c"SC-3000 Keyboard".as_ptr(),
    id: abi::RETRO_DEVICE_KEYBOARD,
};

const fn key(code: u8) -> u32 {
    code as u32
}

// Symbolic RETROK values in PPI bit order. Match printable key labels and use
// the same alternate keys as desktop for SC-only contacts.
// Zero marks an unwired position.
#[rustfmt::skip]
const SC_KEYS: [[u32; 12]; 7] = [
    [key(b'1'), key(b'q'), key(b'a'), key(b'z'), abi::RETROK_TAB, key(b','), key(b'k'), key(b'i'), key(b'8'), 0, 0, 0],
    [key(b'2'), key(b'w'), key(b's'), key(b'x'), key(b' '), key(b'.'), key(b'l'), key(b'o'), key(b'9'), 0, 0, 0],
    [key(b'3'), key(b'e'), key(b'd'), key(b'c'), abi::RETROK_HOME, key(b'/'), key(b';'), key(b'p'), key(b'0'), 0, 0, 0],
    [key(b'4'), key(b'r'), key(b'f'), key(b'v'), abi::RETROK_BACKSPACE, abi::RETROK_KP_MULTIPLY, key(b'\''), key(b'`'), key(b'-'), 0, 0, 0],
    [key(b'5'), key(b't'), key(b'g'), key(b'b'), 0, abi::RETROK_DOWN, key(b']'), key(b'['), key(b'='), 0, 0, 0],
    [key(b'6'), key(b'y'), key(b'h'), key(b'n'), 0, abi::RETROK_LEFT, abi::RETROK_RETURN, 0, key(b'\\'), 0, 0, abi::RETROK_END],
    [key(b'7'), key(b'u'), key(b'j'), key(b'm'), 0, abi::RETROK_RIGHT, abi::RETROK_UP, 0, abi::RETROK_PAGEUP, abi::RETROK_PAGEDOWN, abi::RETROK_INSERT, abi::RETROK_LSHIFT],
];

pub fn sample_sc_keyboard(session: &mut top_session::SmsSession, input: Option<abi::InputState>) {
    let held = |id| {
        // SAFETY: installed frontend callback, sampled after input_poll.
        id != 0
            && input.is_some_and(|input| unsafe {
                input(SC_KEYBOARD_INPUT_PORT, abi::RETRO_DEVICE_KEYBOARD, 0, id) != 0
            })
    };
    let mut rows = SC_KEYS.map(|keys| {
        keys.into_iter()
            .enumerate()
            .fold(0, |row, (bit, id)| row | (u16::from(held(id)) << bit))
    });
    rows[6] |= u16::from(held(abi::RETROK_RSHIFT)) << 11;
    let _ = session.push_event(HostEvent {
        at: None,
        kind: HostEventKind::ScKeyboard {
            rows,
            reset: held(abi::RETROK_DELETE),
        },
    });
}

const BUTTONS: [(u32, &CStr); 12] = [
    (abi::RETRO_DEVICE_ID_JOYPAD_Y, c"A"),
    (abi::RETRO_DEVICE_ID_JOYPAD_B, c"B"),
    (abi::RETRO_DEVICE_ID_JOYPAD_A, c"C"),
    (abi::RETRO_DEVICE_ID_JOYPAD_L, c"X"),
    (abi::RETRO_DEVICE_ID_JOYPAD_X, c"Y"),
    (abi::RETRO_DEVICE_ID_JOYPAD_R, c"Z"),
    (abi::RETRO_DEVICE_ID_JOYPAD_SELECT, c"Mode"),
    (abi::RETRO_DEVICE_ID_JOYPAD_START, c"Start"),
    (abi::RETRO_DEVICE_ID_JOYPAD_UP, c"Up"),
    (abi::RETRO_DEVICE_ID_JOYPAD_DOWN, c"Down"),
    (abi::RETRO_DEVICE_ID_JOYPAD_LEFT, c"Left"),
    (abi::RETRO_DEVICE_ID_JOYPAD_RIGHT, c"Right"),
];

pub fn register_devices(environment: Environment, devices: &[PortDevice]) {
    // Strings live for the library's lifetime, including across reload.
    let descriptions: Vec<_> = devices
        .iter()
        .zip([
            c"Unplugged",
            c"Gamepad (3-button)",
            c"Gamepad (6-button)",
            c"Sega Mouse (2 buttons)",
            c"Mega Mouse (4 buttons)",
            c"Saturn keyboard (via adapter)",
            c"Team Player (4 pads)",
            c"Mega Anser Ten Key Pad",
            c"PS/2 keyboard (D0/D1 adapter)",
            c"PS/2 keyboard (D2/D3 adapter)",
            c"Activator",
            c"Menacer",
            c"Justifier (1 gun)",
            c"Justifier (2 guns)",
            c"EA 4 Way Play (uses both ports)",
            c"XBAND keyboard",
        ])
        .map(|(device, label)| abi::ControllerDescription {
            desc: label.as_ptr(),
            id: device.id,
        })
        .collect();
    let info = abi::ControllerInfo {
        types: descriptions.as_ptr(),
        num_types: u32::try_from(descriptions.len()).unwrap_or_default(),
    };
    let mut ports = [
        abi::ControllerInfo {
            num_types: 11,
            ..info
        },
        info,
        abi::ControllerInfo::default(),
    ];
    environment.call(abi::RETRO_ENVIRONMENT_SET_CONTROLLER_INFO, &mut ports[0]);
}

const GUN_BUTTONS: [(u32, &CStr); 8] = [
    (abi::RETRO_DEVICE_ID_LIGHTGUN_TRIGGER, c"Trigger"),
    (abi::RETRO_DEVICE_ID_LIGHTGUN_START, c"Start"),
    (abi::RETRO_DEVICE_ID_LIGHTGUN_AUX_A, c"Menacer C"),
    (abi::RETRO_DEVICE_ID_LIGHTGUN_AUX_B, c"Menacer B"),
    (abi::RETRO_DEVICE_ID_LIGHTGUN_SCREEN_X, c"Aim X"),
    (abi::RETRO_DEVICE_ID_LIGHTGUN_SCREEN_Y, c"Aim Y"),
    (abi::RETRO_DEVICE_ID_LIGHTGUN_RELOAD, c"Reload"),
    (abi::RETRO_DEVICE_ID_LIGHTGUN_IS_OFFSCREEN, c"Offscreen"),
];
const PAD_DESCRIPTORS: usize = PORTS.len() * BUTTONS.len();
const MOUSE_INPUTS: [(u32, &CStr); 6] = [
    (abi::RETRO_DEVICE_ID_MOUSE_X, c"Mouse X"),
    (abi::RETRO_DEVICE_ID_MOUSE_Y, c"Mouse Y"),
    (abi::RETRO_DEVICE_ID_MOUSE_LEFT, c"Mouse left"),
    (abi::RETRO_DEVICE_ID_MOUSE_RIGHT, c"Mouse right"),
    (abi::RETRO_DEVICE_ID_MOUSE_MIDDLE, c"Mega Mouse middle"),
    (abi::RETRO_DEVICE_ID_MOUSE_BUTTON_4, c"Mega Mouse Start"),
];
const DESCRIPTORS: usize = PAD_DESCRIPTORS + 2 * GUN_BUTTONS.len() + 2 * MOUSE_INPUTS.len() + 1;

/// The header does not say that a frontend copies the descriptor array, as
/// it does for controller info and core options, so the array is static.
struct Descriptors<const N: usize>([abi::InputDescriptor; N]);

// SAFETY: the table is never written and points only at static C strings.
unsafe impl<const N: usize> Sync for Descriptors<N> {}

static INPUTS: Descriptors<DESCRIPTORS> = Descriptors(descriptors());
const END: abi::InputDescriptor = abi::InputDescriptor {
    port: 0,
    device: 0,
    index: 0,
    id: 0,
    description: ptr::null(),
};

const SMS_BUTTONS: [(u32, &CStr); 6] = [
    (abi::RETRO_DEVICE_ID_JOYPAD_B, c"Button 1"),
    (abi::RETRO_DEVICE_ID_JOYPAD_A, c"Button 2"),
    BUTTONS[8],
    BUTTONS[9],
    BUTTONS[10],
    BUTTONS[11],
];
static PBC_MD_INPUTS: Descriptors<18> = Descriptors(pbc_descriptors(&[
    BUTTONS[0],
    BUTTONS[1],
    BUTTONS[2],
    BUTTONS[7],
    BUTTONS[8],
    BUTTONS[9],
    BUTTONS[10],
    BUTTONS[11],
]));
static PBC_SMS_INPUTS: Descriptors<14> = Descriptors(pbc_descriptors(&SMS_BUTTONS));
const NES_BUTTONS: [(u32, &CStr); 9] = [
    (abi::RETRO_DEVICE_ID_JOYPAD_B, c"B"),
    (abi::RETRO_DEVICE_ID_JOYPAD_A, c"A"),
    (abi::RETRO_DEVICE_ID_JOYPAD_SELECT, c"Select"),
    (abi::RETRO_DEVICE_ID_JOYPAD_START, c"Start"),
    BUTTONS[8],
    BUTTONS[9],
    BUTTONS[10],
    BUTTONS[11],
    (abi::RETRO_DEVICE_ID_JOYPAD_X, c"Famicom microphone"),
];

const fn nes_descriptors() -> [abi::InputDescriptor; 18] {
    let mut table = [END; 18];
    let mut button = 0;
    while button < NES_BUTTONS.len() {
        let (id, label) = NES_BUTTONS[button];
        // Port 1 carries the RF Famicom microphone as button 9; port 0 has 8 buttons only.
        if button < NES_BUTTONS.len() - 1 {
            table[button] = pad_descriptor(0, id, label);
        }
        table[8 + button] = pad_descriptor(1, id, label);
        button += 1;
    }
    table
}

static NES_INPUTS: Descriptors<18> = Descriptors(nes_descriptors());

const fn pbc_descriptors<const N: usize>(buttons: &[(u32, &CStr)]) -> [abi::InputDescriptor; N] {
    let mut table = [END; N];
    let mut row = 0;
    while row < 2 * buttons.len() {
        let (id, label) = buttons[row % buttons.len()];
        let port = if row < buttons.len() { 0 } else { 1 };
        table[row] = pad_descriptor(port, id, label);
        row += 1;
    }
    table[row] = pad_descriptor(0, abi::RETRO_DEVICE_ID_JOYPAD_SELECT, c"Converter Pause");
    table
}

// A frontend can bring the core's initial three-button joypad mapping
// into the next game. The cold-load PBC option chooses the guest wiring.
const MD3_JOYPAD: u32 = 0x100 | abi::RETRO_DEVICE_JOYPAD;

pub const fn pbc_device(device: u32) -> bool {
    matches!(
        device,
        abi::RETRO_DEVICE_JOYPAD | MD3_JOYPAD | abi::RETRO_DEVICE_NONE
    )
}

static SMS_INPUTS: Descriptors<38> = Descriptors(sms_descriptors(2, c"Pause", false, true));
static SMS1_INPUTS: Descriptors<39> = Descriptors(sms_descriptors(2, c"Pause", true, true));
static SMS_JP_INPUTS: Descriptors<30> = Descriptors(sms_descriptors(2, c"Pause", false, false));
static GG_INPUTS: Descriptors<8> = Descriptors(sms_descriptors(1, c"Start", false, false));
static SG_INPUTS: Descriptors<14> = Descriptors(discrete_descriptors(true));
static SC_INPUTS: Descriptors<13> = Descriptors(discrete_descriptors(false));
static NO_INPUTS: Descriptors<1> = Descriptors([END]);

const fn discrete_descriptors<const N: usize>(pause: bool) -> [abi::InputDescriptor; N] {
    let mut table = [END; N];
    let mut row = 0;
    while row < 2 * SMS_BUTTONS.len() {
        let (id, label) = SMS_BUTTONS[row % SMS_BUTTONS.len()];
        let port = if row < SMS_BUTTONS.len() { 0 } else { 1 };
        table[row] = pad_descriptor(port, id, label);
        row += 1;
    }
    if pause {
        table[row] = pad_descriptor(0, abi::RETRO_DEVICE_ID_JOYPAD_START, c"Pause");
    }
    table
}

const fn pad_descriptor(port: u32, id: u32, label: &CStr) -> abi::InputDescriptor {
    abi::InputDescriptor {
        port,
        device: abi::RETRO_DEVICE_JOYPAD,
        index: 0,
        id,
        description: label.as_ptr(),
    }
}

const fn sms_descriptors<const N: usize>(
    ports: u32,
    console: &CStr,
    reset: bool,
    sports_pad: bool,
) -> [abi::InputDescriptor; N] {
    let mut table = [END; N];
    let mut row = 0;
    let mut port = 0;
    while port < ports {
        let mut button = 0;
        while button < SMS_BUTTONS.len() {
            let (id, label) = SMS_BUTTONS[button];
            table[row] = pad_descriptor(port, id, label);
            row += 1;
            button += 1;
        }
        port += 1;
    }
    table[row] = pad_descriptor(0, abi::RETRO_DEVICE_ID_JOYPAD_START, console);
    row += 1;
    if reset {
        table[row] = pad_descriptor(0, abi::RETRO_DEVICE_ID_JOYPAD_SELECT, c"Reset");
        row += 1;
    }
    if ports == 2 {
        port = 0;
        while port < ports {
            let gun = [0, 4, 5, 6, 7];
            let mut index = 0;
            while index < gun.len() {
                let (id, description) = GUN_BUTTONS[gun[index]];
                table[row] = abi::InputDescriptor {
                    port,
                    device: abi::RETRO_DEVICE_LIGHTGUN,
                    index: 0,
                    id,
                    description: description.as_ptr(),
                };
                row += 1;
                index += 1;
            }
            table[row] = abi::InputDescriptor {
                port,
                device: abi::RETRO_DEVICE_ANALOG,
                index: abi::RETRO_DEVICE_INDEX_ANALOG_LEFT,
                id: abi::RETRO_DEVICE_ID_ANALOG_X,
                description: c"Paddle position".as_ptr(),
            };
            row += 1;
            table[row] = abi::InputDescriptor {
                port,
                device: abi::RETRO_DEVICE_ANALOG,
                index: abi::RETRO_DEVICE_INDEX_ANALOG_BUTTON,
                id: abi::RETRO_DEVICE_ID_JOYPAD_B,
                description: c"Paddle fire".as_ptr(),
            };
            row += 1;
            if sports_pad {
                let mut index = 0;
                let mouse = [
                    (abi::RETRO_DEVICE_ID_MOUSE_X, c"Sports Pad X"),
                    (abi::RETRO_DEVICE_ID_MOUSE_Y, c"Sports Pad Y"),
                    (abi::RETRO_DEVICE_ID_MOUSE_LEFT, c"Sports Pad button 1"),
                    (abi::RETRO_DEVICE_ID_MOUSE_RIGHT, c"Sports Pad button 2"),
                ];
                while index < mouse.len() {
                    let (id, description) = mouse[index];
                    table[row] = abi::InputDescriptor {
                        port,
                        device: abi::RETRO_DEVICE_MOUSE,
                        index: 0,
                        id,
                        description: description.as_ptr(),
                    };
                    row += 1;
                    index += 1;
                }
            }
            port += 1;
        }
        table[row] = abi::InputDescriptor {
            port: 0,
            device: abi::RETRO_DEVICE_LIGHTGUN,
            index: 0,
            id: abi::RETRO_DEVICE_ID_LIGHTGUN_START,
            description: c"Pause".as_ptr(),
        };
        table[row + 1] = abi::InputDescriptor {
            port: 0,
            device: abi::RETRO_DEVICE_ANALOG,
            index: abi::RETRO_DEVICE_INDEX_ANALOG_BUTTON,
            id: abi::RETRO_DEVICE_ID_JOYPAD_START,
            description: c"Pause".as_ptr(),
        };
    }
    table
}

const fn descriptors() -> [abi::InputDescriptor; DESCRIPTORS] {
    let mut table = [END; DESCRIPTORS];
    let mut row = 0;
    while row < PAD_DESCRIPTORS {
        let (id, description) = BUTTONS[row % BUTTONS.len()];
        table[row] = pad_descriptor(PORTS[row / BUTTONS.len()], id, description);
        row += 1;
    }
    let mut gun = 0;
    while gun < 2 * GUN_BUTTONS.len() {
        let (id, description) = GUN_BUTTONS[gun % GUN_BUTTONS.len()];
        table[row] = abi::InputDescriptor {
            port: 1,
            device: abi::RETRO_DEVICE_LIGHTGUN,
            index: if gun < GUN_BUTTONS.len() { 0 } else { 1 },
            id,
            description: description.as_ptr(),
        };
        gun += 1;
        row += 1;
    }
    let mut mouse = 0;
    while mouse < 2 * MOUSE_INPUTS.len() {
        let (id, description) = MOUSE_INPUTS[mouse % MOUSE_INPUTS.len()];
        table[row] = abi::InputDescriptor {
            port: if mouse < MOUSE_INPUTS.len() { 0 } else { 1 },
            device: abi::RETRO_DEVICE_MOUSE,
            index: 0,
            id,
            description: description.as_ptr(),
        };
        mouse += 1;
        row += 1;
    }
    table
}

const NGCD_BUTTONS: [(u32, &CStr); 10] = [
    (abi::RETRO_DEVICE_ID_JOYPAD_UP, c"Up"),
    (abi::RETRO_DEVICE_ID_JOYPAD_DOWN, c"Down"),
    (abi::RETRO_DEVICE_ID_JOYPAD_LEFT, c"Left"),
    (abi::RETRO_DEVICE_ID_JOYPAD_RIGHT, c"Right"),
    (abi::RETRO_DEVICE_ID_JOYPAD_A, c"A"),
    (abi::RETRO_DEVICE_ID_JOYPAD_B, c"B"),
    (abi::RETRO_DEVICE_ID_JOYPAD_Y, c"C"),
    (abi::RETRO_DEVICE_ID_JOYPAD_X, c"D"),
    (abi::RETRO_DEVICE_ID_JOYPAD_START, c"Start"),
    (abi::RETRO_DEVICE_ID_JOYPAD_SELECT, c"Select"),
];
const fn ngcd_descriptors() -> [abi::InputDescriptor; 21] {
    let mut descriptors = [END; 21];
    let mut row = 0;
    while row < 20 {
        let (id, label) = NGCD_BUTTONS[row % NGCD_BUTTONS.len()];
        let port = if row < NGCD_BUTTONS.len() { 0 } else { 1 };
        descriptors[row] = pad_descriptor(port, id, label);
        row += 1;
    }
    descriptors
}
static NGCD_INPUTS: Descriptors<21> = Descriptors(ngcd_descriptors());
const fn neogeo_mvs_descriptors() -> [abi::InputDescriptor; 25] {
    let mut descriptors = [END; 25];
    let mut row = 0;
    while row < 20 {
        let (id, label) = NGCD_BUTTONS[row % NGCD_BUTTONS.len()];
        let port = if row < NGCD_BUTTONS.len() { 0 } else { 1 };
        descriptors[row] = pad_descriptor(port, id, label);
        row += 1;
    }
    descriptors[20] = pad_descriptor(0, abi::RETRO_DEVICE_ID_JOYPAD_L, c"Coin 1");
    descriptors[21] = pad_descriptor(1, abi::RETRO_DEVICE_ID_JOYPAD_L, c"Coin 2");
    descriptors[22] = pad_descriptor(0, abi::RETRO_DEVICE_ID_JOYPAD_R, c"Service");
    descriptors[23] = pad_descriptor(1, abi::RETRO_DEVICE_ID_JOYPAD_R, c"Test");
    descriptors
}
static NEOGEO_MVS_INPUTS: Descriptors<25> = Descriptors(neogeo_mvs_descriptors());

const PCFX_BUTTONS: [(u32, &CStr); 14] = [
    (abi::RETRO_DEVICE_ID_JOYPAD_A, c"I"),
    (abi::RETRO_DEVICE_ID_JOYPAD_B, c"II"),
    (abi::RETRO_DEVICE_ID_JOYPAD_Y, c"III"),
    (abi::RETRO_DEVICE_ID_JOYPAD_X, c"IV"),
    (abi::RETRO_DEVICE_ID_JOYPAD_L, c"V"),
    (abi::RETRO_DEVICE_ID_JOYPAD_R, c"VI"),
    (abi::RETRO_DEVICE_ID_JOYPAD_SELECT, c"Select"),
    (abi::RETRO_DEVICE_ID_JOYPAD_START, c"Run"),
    (abi::RETRO_DEVICE_ID_JOYPAD_UP, c"Up"),
    (abi::RETRO_DEVICE_ID_JOYPAD_DOWN, c"Down"),
    (abi::RETRO_DEVICE_ID_JOYPAD_LEFT, c"Left"),
    (abi::RETRO_DEVICE_ID_JOYPAD_RIGHT, c"Right"),
    (abi::RETRO_DEVICE_ID_JOYPAD_L2, c"Mode 1 (hold for B)"),
    (abi::RETRO_DEVICE_ID_JOYPAD_R2, c"Mode 2 (hold for B)"),
];
const PCFX_DESCRIPTORS: usize = PORTS.len() * (PCFX_BUTTONS.len() + 4) + 1;

const fn pcfx_descriptors() -> [abi::InputDescriptor; PCFX_DESCRIPTORS] {
    let mut table = [END; PCFX_DESCRIPTORS];
    let mut row = 0;
    while row < PORTS.len() * PCFX_BUTTONS.len() {
        let (id, label) = PCFX_BUTTONS[row % PCFX_BUTTONS.len()];
        table[row] = pad_descriptor(PORTS[row / PCFX_BUTTONS.len()], id, label);
        row += 1;
    }
    let mut mouse = 0;
    // X, Y, left and right: the first four mouse inputs.
    while mouse < PORTS.len() * 4 {
        let (id, description) = MOUSE_INPUTS[mouse % 4];
        table[row] = abi::InputDescriptor {
            port: PORTS[mouse / 4],
            device: abi::RETRO_DEVICE_MOUSE,
            index: 0,
            id,
            description: description.as_ptr(),
        };
        row += 1;
        mouse += 1;
    }
    table
}
static PCFX_INPUTS: Descriptors<PCFX_DESCRIPTORS> = Descriptors(pcfx_descriptors());

#[allow(clippy::too_many_lines)] // Register port descriptors for each supported session.
pub fn register_loaded(environment: Environment, session: &mut Session) {
    let first = match session {
        Session::Md(session) if session.is_pbc() => {
            let devices = [
                abi::ControllerDescription {
                    desc: c"Unplugged".as_ptr(),
                    id: abi::RETRO_DEVICE_NONE,
                },
                abi::ControllerDescription {
                    desc: c"Gamepad".as_ptr(),
                    id: abi::RETRO_DEVICE_JOYPAD,
                },
            ];
            let pad = abi::ControllerInfo {
                types: devices.as_ptr(),
                num_types: 2,
            };
            let mut ports = [pad, pad, abi::ControllerInfo::default()];
            environment.call(abi::RETRO_ENVIRONMENT_SET_CONTROLLER_INFO, &mut ports[0]);
            if session.pbc_uses_md_pad() {
                &PBC_MD_INPUTS.0[0]
            } else {
                &PBC_SMS_INPUTS.0[0]
            }
        }
        Session::Ngcd(_) | Session::Nes(_) => {
            let nes = matches!(session, Session::Nes(_));
            let devices = [
                abi::ControllerDescription {
                    desc: c"Unplugged".as_ptr(),
                    id: abi::RETRO_DEVICE_NONE,
                },
                abi::ControllerDescription {
                    desc: if nes {
                        c"NES / Famicom Pad"
                    } else {
                        c"Neo Geo Pad"
                    }
                    .as_ptr(),
                    id: abi::RETRO_DEVICE_JOYPAD,
                },
            ];
            let pad = abi::ControllerInfo {
                types: devices.as_ptr(),
                num_types: 2,
            };
            let mut ports = [pad, pad, abi::ControllerInfo::default()];
            environment.call(abi::RETRO_ENVIRONMENT_SET_CONTROLLER_INFO, &mut ports[0]);
            if nes {
                &NES_INPUTS.0[0]
            } else {
                &NGCD_INPUTS.0[0]
            }
        }
        Session::NeoGeo(session) => {
            let devices = [
                abi::ControllerDescription {
                    desc: c"Unplugged".as_ptr(),
                    id: abi::RETRO_DEVICE_NONE,
                },
                abi::ControllerDescription {
                    desc: c"Neo Geo Pad".as_ptr(),
                    id: abi::RETRO_DEVICE_JOYPAD,
                },
            ];
            let pad = abi::ControllerInfo {
                types: devices.as_ptr(),
                num_types: 2,
            };
            let mut ports = [pad, pad, abi::ControllerInfo::default()];
            environment.call(abi::RETRO_ENVIRONMENT_SET_CONTROLLER_INFO, &mut ports[0]);
            if session.board() == top_core::neogeo::Board::Mvs {
                &NEOGEO_MVS_INPUTS.0[0]
            } else {
                &NGCD_INPUTS.0[0]
            }
        }
        Session::Pcfx(_) => {
            let devices = [
                abi::ControllerDescription {
                    desc: c"Unplugged".as_ptr(),
                    id: abi::RETRO_DEVICE_NONE,
                },
                abi::ControllerDescription {
                    desc: c"PC-FX Pad".as_ptr(),
                    id: abi::RETRO_DEVICE_JOYPAD,
                },
                abi::ControllerDescription {
                    desc: c"PC-FX Mouse".as_ptr(),
                    id: abi::RETRO_DEVICE_MOUSE,
                },
            ];
            let pad = abi::ControllerInfo {
                types: devices.as_ptr(),
                num_types: 3,
            };
            let mut ports = [pad, pad, abi::ControllerInfo::default()];
            environment.call(abi::RETRO_ENVIRONMENT_SET_CONTROLLER_INFO, &mut ports[0]);
            &PCFX_INPUTS.0[0]
        }
        Session::Mars(session) => {
            register_devices(environment, session.settings().port_devices());
            &INPUTS.0[0]
        }
        Session::Md(session) => {
            register_devices(environment, session.settings().port_devices());
            &INPUTS.0[0]
        }
        Session::Sms(session) => {
            let board = session.board();
            let gg = board.is_gg();
            let mut devices = vec![abi::ControllerDescription {
                desc: c"Unplugged".as_ptr(),
                id: abi::RETRO_DEVICE_NONE,
            }];
            devices.extend(session.ports().devices(0).iter().map(|device| {
                abi::ControllerDescription {
                    id: device.id,
                    desc: match device.id {
                        SMS_PHASER => c"Light Phaser",
                        SMS_PADDLE => c"Paddle controller",
                        SMS_SPORTS_PAD => c"Sports Pad",
                        _ if gg => c"Game Gear pad",
                        _ if board.is_discrete_ti() => c"SG/SC pad",
                        _ => c"Master System pad",
                    }
                    .as_ptr(),
                }
            }));
            let pad = abi::ControllerInfo {
                types: devices.as_ptr(),
                num_types: u32::try_from(devices.len()).unwrap_or_default(),
            };
            let end = abi::ControllerInfo::default();
            let sc_devices = [
                SC_KEYBOARD,
                abi::ControllerDescription {
                    desc: c"Unplugged".as_ptr(),
                    id: abi::RETRO_DEVICE_NONE,
                },
            ];
            let keyboard = if board.is_sc() {
                abi::ControllerInfo {
                    types: sc_devices.as_ptr(),
                    num_types: 2,
                }
            } else {
                end
            };
            let mut ports = [pad, if gg { end } else { pad }, keyboard, end];
            environment.call(abi::RETRO_ENVIRONMENT_SET_CONTROLLER_INFO, &mut ports[0]);
            &sms_inputs(session.board())[0]
        }
    };
    environment.publish(abi::RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS, first);
}

/// Publish the button names of the pad a converter session reads now. The
/// pad can change while the game runs, and the names follow it.
pub fn register_converter_pad(environment: Environment, md_pad: bool) {
    let first = if md_pad {
        &PBC_MD_INPUTS.0[0]
    } else {
        &PBC_SMS_INPUTS.0[0]
    };
    environment.publish(abi::RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS, first);
}

fn sms_inputs(board: top_session::SmsBoard) -> &'static [abi::InputDescriptor] {
    if board.is_gg() {
        &GG_INPUTS.0
    } else if board.is_sc() {
        &SC_INPUTS.0
    } else if board.is_discrete_ti() {
        &SG_INPUTS.0
    } else if board.has_reset_button() {
        &SMS1_INPUTS.0
    } else if !board.export_sms() {
        &SMS_JP_INPUTS.0
    } else {
        &SMS_INPUTS.0
    }
}

pub fn clear(environment: Environment) {
    environment.call(
        abi::RETRO_ENVIRONMENT_SET_CONTROLLER_INFO,
        &mut abi::ControllerInfo::default(),
    );
    environment.publish(
        abi::RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS,
        &NO_INPUTS.0[0],
    );
}

pub fn reconcile(session: &mut Session, devices: [u32; PORTS.len()]) {
    for (port, device) in PORTS.into_iter().zip(devices) {
        // A full restored queue defers attachment; advance the machine and retry.
        match session {
            Session::Md(session) if session.is_pbc() => {}
            Session::Ngcd(_) | Session::NeoGeo(_) | Session::Nes(_) => {}
            // Each PC-FX attachment is a timed input, so submit changes only.
            Session::Pcfx(loaded) => {
                let ports = loaded.session.ports();
                if ports.device(port) != Some(device) {
                    let _ = ports.set_device(port, device);
                }
            }
            Session::Md(_) | Session::Mars(_) => {
                let _ = session.as_core_mut().ports().set_device(port, device);
            }
            Session::Sms(session) => {
                let device = if device == abi::RETRO_DEVICE_NONE {
                    abi::RETRO_DEVICE_JOYPAD
                } else {
                    device
                };
                let _ = session.ports().set_device(port, device);
            }
        }
    }
}

pub fn sample_frame(
    session: &mut Session,
    input: Option<abi::InputState>,
    devices: [u32; 2],
    bitmask: bool,
    sc_keyboard: bool,
) {
    if let Session::Sms(session) = session
        && session.board().is_sc()
    {
        sample_sc_keyboard(session, input.filter(|_| sc_keyboard));
    }
    sample_keyboard(session, devices);
    if let Some(input) = input {
        sample(session, input, devices, bitmask);
    }
}

#[allow(clippy::too_many_lines)] // Keep input sampling and translation together for each session.
pub fn sample(
    session: &mut Session,
    input: abi::InputState,
    devices: [u32; PORTS.len()],
    bitmask: bool,
) {
    let mut mvs_coins = 0u8;
    let mut mvs_service = false;
    let mut mvs_test = false;
    let mut mvs_active = false;
    for (port, device) in PORTS.into_iter().zip(devices) {
        match session {
            Session::Md(session) if session.is_pbc() => {
                let buttons = if matches!(device, abi::RETRO_DEVICE_JOYPAD | MD3_JOYPAD) {
                    read(input, port, bitmask, &BUTTONS)
                } else {
                    0
                };
                let _ = session.sample_pad(port, buttons);
            }
            Session::Md(_) | Session::Mars(_) => {
                if device & 255 == abi::RETRO_DEVICE_LIGHTGUN {
                    let geometry = match session {
                        Session::Md(s) => s.gun_geometry(),
                        Session::Mars(s) => s.gun_geometry(),
                        Session::Sms(_)
                        | Session::Ngcd(_)
                        | Session::NeoGeo(_)
                        | Session::Nes(_)
                        | Session::Pcfx(_) => unreachable!(),
                    };
                    for index in 0..if device == 772 { 2 } else { 1 } {
                        let aim = read_gun(
                            input,
                            port,
                            index,
                            device == 260 || device == abi::RETRO_DEVICE_LIGHTGUN,
                            geometry,
                        );
                        let _ = session.as_core_mut().push_event(HostEvent {
                            at: None,
                            kind: HostEventKind::Gun {
                                port,
                                secondary: index != 0,
                                input: aim,
                            },
                        });
                    }
                } else if device == top_session::MD_TEN_KEY {
                    let mut rows = [0; 10];
                    for &(bit, _, _, key) in top_host_api::keyboard::TEN_KEYS {
                        // SAFETY: frontend input callback, sampled during retro_run.
                        if unsafe { input(port, abi::RETRO_DEVICE_KEYBOARD, 0, key) } != 0 {
                            rows[usize::from(bit / 8)] |= 1 << (bit % 8);
                        }
                    }
                    let _ = session.as_core_mut().push_event(HostEvent {
                        at: None,
                        kind: HostEventKind::TenKey { port, rows },
                    });
                } else if device == top_session::MD_ACTIVATOR {
                    let held = read_pad(input, port, bitmask, 0..16);
                    let sensors = top_host_api::keyboard::ACTIVATOR
                        .iter()
                        .filter(|&&(_, _, _, id)| (held >> id) & 1 != 0)
                        .fold(0, |mask, &(bit, ..)| mask | (1 << bit));
                    let _ = session.as_core_mut().push_event(HostEvent {
                        at: None,
                        kind: HostEventKind::Activator { port, sensors },
                    });
                } else if device & 255 == abi::RETRO_DEVICE_MOUSE {
                    let _ = session.as_core_mut().push_event(HostEvent {
                        at: None,
                        kind: read_mouse(input, port),
                    });
                } else if matches!(device, top_session::MD_TEAM_PLAYER | top_session::MD_EA_TAP) {
                    for socket in 0..4 {
                        let logical = u32::from(top_host_api::multitap_pad(
                            u8::try_from(port).expect("two ports"),
                            socket,
                            device == top_session::MD_EA_TAP,
                        ));
                        let _ = session.as_core_mut().push_event(HostEvent {
                            at: None,
                            kind: HostEventKind::TapPad {
                                ea: device == top_session::MD_EA_TAP,
                                port,
                                socket,
                                buttons: read(input, logical, bitmask, &BUTTONS),
                            },
                        });
                    }
                } else if device & 255 == abi::RETRO_DEVICE_JOYPAD {
                    let _ = session.as_core_mut().push_event(HostEvent {
                        at: None,
                        kind: HostEventKind::Pad {
                            port,
                            buttons: read(input, port, bitmask, &BUTTONS),
                        },
                    });
                }
            }
            Session::Pcfx(loaded) => {
                let kind = match device {
                    abi::RETRO_DEVICE_JOYPAD => Some(HostEventKind::Pad {
                        port,
                        buttons: read(input, port, bitmask, &PCFX_BUTTONS),
                    }),
                    abi::RETRO_DEVICE_MOUSE => Some(read_mouse(input, port)),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let _ = loaded.session.push_event(HostEvent { at: None, kind });
                }
            }
            Session::Ngcd(session) => {
                let buttons = if device & 255 == abi::RETRO_DEVICE_JOYPAD {
                    read(input, port, bitmask, &NGCD_BUTTONS)
                } else {
                    0
                };
                let _ = session.push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Pad { port, buttons },
                });
            }
            Session::Nes(nes) => {
                let buttons = if device == abi::RETRO_DEVICE_JOYPAD {
                    read(input, port, bitmask, &NES_BUTTONS)
                } else {
                    0
                };
                let _ = CoreSession::push_event(
                    &mut nes.session,
                    HostEvent {
                        at: None,
                        kind: HostEventKind::Pad { port, buttons },
                    },
                );
            }
            Session::NeoGeo(session) => {
                let is_pad = device & 255 == abi::RETRO_DEVICE_JOYPAD;
                let buttons = if is_pad {
                    read(input, port, bitmask, &NGCD_BUTTONS)
                } else {
                    0
                };
                let _ = session.push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Pad { port, buttons },
                });
                if session.board() == top_core::neogeo::Board::Mvs && is_pad {
                    mvs_active = true;
                    // SAFETY: installed frontend callback, sampled after input_poll.
                    let l_down = unsafe {
                        input(
                            port,
                            abi::RETRO_DEVICE_JOYPAD,
                            0,
                            abi::RETRO_DEVICE_ID_JOYPAD_L,
                        ) != 0
                    };
                    // SAFETY: installed frontend callback, sampled after input_poll.
                    let r_down = unsafe {
                        input(
                            port,
                            abi::RETRO_DEVICE_JOYPAD,
                            0,
                            abi::RETRO_DEVICE_ID_JOYPAD_R,
                        ) != 0
                    };
                    if port == 0 {
                        mvs_coins |= u8::from(l_down);
                        mvs_service = r_down;
                    } else if port == 1 {
                        mvs_coins |= u8::from(l_down) << 1;
                        mvs_test = r_down;
                    }
                }
            }
            Session::Sms(session) => sample_sms(session, input, port, device, bitmask),
        }
    }
    if mvs_active && let Session::NeoGeo(session) = session {
        let at = session.cut();
        let _ = session.submit_input(at, top_core::neogeo::Input::Coins(mvs_coins));
        let _ = session.submit_input(at, top_core::neogeo::Input::Service(mvs_service));
        let _ = session.submit_input(at, top_core::neogeo::Input::Test(mvs_test));
    }
}

fn sample_sms(
    session: &mut top_session::SmsSession,
    input: abi::InputState,
    port: u32,
    device: u32,
    bitmask: bool,
) {
    let Some(attached) = session.port_device(port) else {
        return;
    };
    let mut buttons = if device == abi::RETRO_DEVICE_NONE {
        0
    } else {
        read_pad(
            input,
            port,
            bitmask,
            sms_inputs(session.board())
                .iter()
                .filter(|desc| {
                    desc.port == port
                        && desc.device == abi::RETRO_DEVICE_JOYPAD
                        && !desc.description.is_null()
                })
                .map(|desc| desc.id),
        )
    };
    let analog = |index, id| {
        // SAFETY: installed frontend callback, sampled after input_poll.
        unsafe { input(port, abi::RETRO_DEVICE_ANALOG, index, id) }
    };
    if port == 0 && !session.board().is_sc() {
        let pause = match attached {
            SMS_PHASER => {
                // SAFETY: installed frontend callback, sampled after input_poll.
                unsafe {
                    input(
                        port,
                        abi::RETRO_DEVICE_LIGHTGUN,
                        0,
                        abi::RETRO_DEVICE_ID_LIGHTGUN_START,
                    ) != 0
                }
            }
            SMS_PADDLE => {
                analog(
                    abi::RETRO_DEVICE_INDEX_ANALOG_BUTTON,
                    abi::RETRO_DEVICE_ID_JOYPAD_START,
                ) != 0
            }
            _ => false,
        };
        buttons |= u16::from(pause) << abi::RETRO_DEVICE_ID_JOYPAD_START;
    }
    let _ = session.push_event(HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    });
    let kind = match attached {
        SMS_PHASER => HostEventKind::Gun {
            port,
            secondary: false,
            input: session
                .gun_geometry()
                .map_or_else(Default::default, |geometry| {
                    read_gun(input, port, 0, false, geometry)
                }),
        },
        SMS_PADDLE => {
            let axis = analog(
                abi::RETRO_DEVICE_INDEX_ANALOG_LEFT,
                abi::RETRO_DEVICE_ID_ANALOG_X,
            );
            let position = (i32::from(axis) + 32_768) / 256;
            HostEventKind::Paddle {
                port,
                position: u8::try_from(position).unwrap_or_default(),
                fire: analog(
                    abi::RETRO_DEVICE_INDEX_ANALOG_BUTTON,
                    abi::RETRO_DEVICE_ID_JOYPAD_B,
                ) != 0
                    || buttons & (1 << abi::RETRO_DEVICE_ID_JOYPAD_B) != 0,
            }
        }
        SMS_SPORTS_PAD => {
            let mouse = |id| {
                // SAFETY: installed frontend callback, sampled after input_poll.
                unsafe { input(port, abi::RETRO_DEVICE_MOUSE, 0, id) }
            };
            HostEventKind::Trackball {
                port,
                input: top_host_api::TrackballInput {
                    delta: [
                        mouse(abi::RETRO_DEVICE_ID_MOUSE_X),
                        mouse(abi::RETRO_DEVICE_ID_MOUSE_Y),
                    ],
                    buttons: u8::from(mouse(abi::RETRO_DEVICE_ID_MOUSE_LEFT) != 0)
                        | u8::from(mouse(abi::RETRO_DEVICE_ID_MOUSE_RIGHT) != 0) << 1,
                },
            }
        }
        _ => return,
    };
    let _ = session.push_event(HostEvent { at: None, kind });
}

fn read(input: abi::InputState, port: u32, bitmask: bool, buttons: &[(u32, &CStr)]) -> u16 {
    read_pad(input, port, bitmask, buttons.iter().map(|&(id, _)| id))
}

fn read_pad(
    input: abi::InputState,
    port: u32,
    bitmask: bool,
    ids: impl Iterator<Item = u32>,
) -> u16 {
    // SAFETY: input is installed by the frontend and called during retro_run
    // after input_poll. The device and index are those of a digital pad.
    let read = |id| unsafe { input(port, abi::RETRO_DEVICE_JOYPAD, 0, id) };
    if bitmask {
        u16::from_ne_bytes(read(abi::RETRO_DEVICE_ID_JOYPAD_MASK).to_ne_bytes())
    } else {
        ids.fold(0, |mask, id| mask | (u16::from(read(id) != 0) << id))
    }
}

/// Libretro absolute coordinates cover the complete presented source image.
pub fn read_gun(
    input: abi::InputState,
    port: u32,
    index: u32,
    menacer: bool,
    geometry: top_host_api::GunGeometry,
) -> top_host_api::GunInput {
    // SAFETY: installed frontend callback, sampled after input_poll in retro_run.
    let read = |id| unsafe { input(port, abi::RETRO_DEVICE_LIGHTGUN, index, id) };
    let coord = |id, size: u32| {
        u32::try_from(i32::from(read(id)) + 32767)
            .unwrap_or(0)
            .saturating_mul(size.saturating_sub(1))
            / 65534
    };
    let sx = coord(abi::RETRO_DEVICE_ID_LIGHTGUN_SCREEN_X, geometry.source[0]);
    let sy = coord(abi::RETRO_DEVICE_ID_LIGHTGUN_SCREEN_Y, geometry.source[1]);
    let [x, y, w, h] = geometry.active;
    let reload = read(abi::RETRO_DEVICE_ID_LIGHTGUN_RELOAD) != 0;
    let trigger = read(abi::RETRO_DEVICE_ID_LIGHTGUN_TRIGGER) != 0 || reload;
    let start = read(abi::RETRO_DEVICE_ID_LIGHTGUN_START) != 0;
    let mut aim = top_host_api::GunInput {
        buttons: if menacer {
            u8::from(trigger) << 1
                | u8::from(start) << 3
                | u8::from(read(abi::RETRO_DEVICE_ID_LIGHTGUN_AUX_A) != 0) << 2
                | u8::from(read(abi::RETRO_DEVICE_ID_LIGHTGUN_AUX_B) != 0)
        } else {
            u8::from(trigger) | u8::from(start) << 1
        },
        ..Default::default()
    };
    if read(abi::RETRO_DEVICE_ID_LIGHTGUN_SCREEN_X) != i16::MIN
        && read(abi::RETRO_DEVICE_ID_LIGHTGUN_SCREEN_Y) != i16::MIN
        && read(abi::RETRO_DEVICE_ID_LIGHTGUN_IS_OFFSCREEN) == 0
        && !reload
        && sx >= x
        && sy >= y
        && sx - x < w
        && sy - y < h
        && w > 0
        && h > 0
    {
        aim.x = u16::try_from(
            ((sx - x) * u32::from(geometry.beam[0]) / w)
                .min(u32::from(geometry.beam[0].saturating_sub(1))),
        )
        .unwrap_or(u16::MAX);
        aim.y = u16::try_from(
            ((sy - y) * u32::from(geometry.beam[1]) / h)
                .min(u32::from(geometry.beam[1].saturating_sub(1))),
        )
        .unwrap_or(u16::MAX);
        aim.offscreen = false;
    }
    aim
}

#[cfg(test)]
mod gun_tests {
    use super::*;
    unsafe extern "C" fn corner(_: u32, _: u32, _: u32, id: u32) -> i16 {
        match id {
            abi::RETRO_DEVICE_ID_LIGHTGUN_SCREEN_X | abi::RETRO_DEVICE_ID_LIGHTGUN_SCREEN_Y => {
                32767
            }
            abi::RETRO_DEVICE_ID_LIGHTGUN_TRIGGER => 1,
            _ => 0,
        }
    }
    unsafe extern "C" fn reload(_: u32, _: u32, _: u32, id: u32) -> i16 {
        i16::from(id == abi::RETRO_DEVICE_ID_LIGHTGUN_RELOAD)
    }
    #[test]
    fn absolute_corners_border_and_reload() {
        let geometry = top_host_api::GunGeometry {
            source: [320, 224],
            active: [0, 0, 320, 224],
            beam: [320, 224],
        };
        assert_eq!(
            read_gun(corner, 1, 0, true, geometry),
            top_host_api::GunInput {
                x: 319,
                y: 223,
                offscreen: false,
                buttons: 2
            }
        );
        assert_eq!(read_gun(corner, 1, 1, false, geometry).buttons, 1);
        assert!(
            read_gun(
                corner,
                1,
                0,
                false,
                top_host_api::GunGeometry {
                    source: [420, 262],
                    active: [46, 27, 320, 224],
                    ..geometry
                }
            )
            .offscreen
        );
        let aim = read_gun(reload, 1, 0, false, geometry);
        assert!(aim.offscreen);
        assert_eq!(aim.buttons, 1);
    }
}

// Separate from CORE: a frontend may invoke the keyboard callback inside input_poll.
// Never reenter the session mutex from a frontend callback.
#[derive(Default)]
struct KeyboardQueue {
    events: std::collections::VecDeque<(u8, bool)>,
    held: std::collections::BTreeSet<u8>,
}
static KEYBOARD: std::sync::Mutex<KeyboardQueue> = std::sync::Mutex::new(KeyboardQueue {
    events: std::collections::VecDeque::new(),
    held: std::collections::BTreeSet::new(),
});

unsafe extern "C" fn keyboard_event(down: bool, key: u32, _character: u32, _modifiers: u16) {
    KEYBOARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .event(down, key);
}

impl KeyboardQueue {
    fn event(&mut self, down: bool, key: u32) {
        let Some(code) = top_host_api::keyboard::saturn_retro_code(key) else {
            return;
        };
        let changed = if down {
            self.held.insert(code)
        } else {
            self.held.remove(&code)
        };
        if changed {
            self.events.push_back((code, down));
            if self.events.len() > 256 {
                if let Some((make, release)) =
                    self.events
                        .iter()
                        .enumerate()
                        .find_map(|(i, &(code, down))| {
                            if !down {
                                return None;
                            }
                            self.events
                                .iter()
                                .enumerate()
                                .skip(i + 1)
                                .find(|&(_, &(next, down))| next == code && !down)
                                .map(|(j, _)| (i, j))
                        })
                {
                    self.events.remove(release);
                    self.events.remove(make);
                }
            }
        }
    }
}

fn read_mouse(input: abi::InputState, port: u32) -> HostEventKind {
    let read = |id| {
        // SAFETY: installed frontend callback, sampled after input_poll.
        unsafe { input(port, abi::RETRO_DEVICE_MOUSE, 0, id) }
    };
    let buttons = [
        abi::RETRO_DEVICE_ID_MOUSE_LEFT,
        abi::RETRO_DEVICE_ID_MOUSE_RIGHT,
        abi::RETRO_DEVICE_ID_MOUSE_MIDDLE,
        abi::RETRO_DEVICE_ID_MOUSE_BUTTON_4,
    ]
    .into_iter()
    .enumerate()
    .fold(0, |mask, (bit, id)| mask | (u8::from(read(id) != 0) << bit));
    HostEventKind::Mouse {
        port,
        dx: i32::from(read(abi::RETRO_DEVICE_ID_MOUSE_X)),
        dy: -i32::from(read(abi::RETRO_DEVICE_ID_MOUSE_Y)),
        buttons,
    }
}

pub fn register_keyboard(environment: Environment) {
    clear_keyboard();
    environment.call(
        abi::RETRO_ENVIRONMENT_SET_KEYBOARD_CALLBACK,
        &mut abi::KeyboardCallback {
            callback: Some(keyboard_event),
        },
    );
}

pub fn clear_keyboard() {
    *KEYBOARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = KeyboardQueue::default();
}

pub fn sample_keyboard(session: &mut Session, devices: [u32; 2]) {
    let mut queue = KEYBOARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !devices.into_iter().any(top_session::md_keyboard_device) {
        queue.events.clear();
        return;
    }
    // Use the tighter device FIFO and admit at most one transition per field.
    // Keep the remaining callback events in host order.
    let capacity = PORTS
        .into_iter()
        .zip(devices)
        .filter(|(_, device)| top_session::md_keyboard_device(*device))
        .map(|(port, _)| session.as_core_mut().ports().keyboard_capacity(port))
        .min()
        .unwrap_or(0)
        .min(1);
    for _ in 0..capacity {
        let Some((code, down)) = queue.events.pop_front() else {
            break;
        };
        for (port, device) in PORTS.into_iter().zip(devices) {
            if top_session::md_keyboard_device(device) {
                let session = session.as_core_mut();
                let send = |kind| session.push_event(HostEvent { at: None, kind });
                if device == top_session::MD_XBAND_KEYBOARD {
                    let _ = top_host_api::keyboard::send_xband_key(port, code, down, send);
                } else {
                    let _ = top_host_api::keyboard::send_key(
                        port,
                        device != abi::RETRO_DEVICE_KEYBOARD,
                        code,
                        down,
                        send,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod md_tests {
    use super::*;
    #[test]
    fn callback_burst_of_forty_taps_keeps_make_break_order() {
        let mut queue = KeyboardQueue::default();
        for _ in 0..40 {
            queue.event(true, 97);
            queue.event(false, 97);
        }
        assert!(queue.held.is_empty());
        let mut held = std::collections::BTreeSet::new();
        for i in 0..80 {
            let (code, down) = queue.events.pop_front().unwrap();
            assert_eq!(down, i % 2 == 0);
            if down {
                held.insert(code);
            } else {
                held.remove(&code);
            }
        }
        assert!(held.is_empty());
        assert!(queue.events.is_empty());
    }

    #[test]
    fn callback_key_symbols_keep_make_break_order_and_ignore_text_and_repeats() {
        let mut queue = KeyboardQueue::default();
        for (down, key) in [
            (true, 97),
            (true, 97),
            (false, 97),
            (true, 301),
            (false, 301),
            (true, 0),
        ] {
            queue.event(down, key);
        }
        assert_eq!(
            queue.events.into_iter().collect::<Vec<_>>(),
            [(0x1c, true), (0x1c, false), (0x58, true), (0x58, false)]
        );
    }
    #[test]
    fn mouse_uses_relative_frontend_values_and_four_buttons_on_each_port() {
        unsafe extern "C" fn input(port: u32, device: u32, index: u32, id: u32) -> i16 {
            assert!(port < 2);
            assert_eq!(device, abi::RETRO_DEVICE_MOUSE);
            assert_eq!(index, 0);
            match id {
                abi::RETRO_DEVICE_ID_MOUSE_X => -12,
                abi::RETRO_DEVICE_ID_MOUSE_Y => i16::MIN,
                _ => 1,
            }
        }
        for port in PORTS {
            assert_eq!(
                read_mouse(input, port),
                HostEventKind::Mouse {
                    port,
                    dx: -12,
                    dy: 32768,
                    buttons: 15
                }
            );
        }
    }
}
