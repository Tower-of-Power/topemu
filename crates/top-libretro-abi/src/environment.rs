// SPDX-License-Identifier: MPL-2.0
//! Full command inventory from the two pinned headers (ADR-0006 §2.1).
//!
//! A row's phases describe the H0 and H1 host contract.
//! Planned and declined calls have no accepted phase. Return semantics
//! describe the API contract, including for commands the host declines.

pub const RETRO_ENVIRONMENT_EXPERIMENTAL: u32 = 0x10000;
pub const RETRO_ENVIRONMENT_PRIVATE: u32 = 0x20000;

#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Register,
    Init,
    Load,
    AvInfo,
    Ready,
    Run,
    State,
    Unload,
    Deinit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Support {
    Supported,
    Planned,
    Declined,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Returns {
    /// The operation is available. The response or payload carries its result.
    Available,
    /// The requested operation or registration succeeded.
    Accepted,
    /// The specific capability is supported.
    Capability,
    /// A suitable interface or buffer could be supplied.
    Interface,
    /// A current value or sample could be written.
    ValueWritten,
    /// Registration takes effect independently of category support.
    Categories,
}

#[derive(Clone, Copy, Debug)]
pub struct Command {
    pub name: &'static str,
    pub value: u32,
    pub support: Support,
    pub returns: Returns,
    phases: u16,
}

impl Command {
    #[must_use]
    pub const fn accepts(self, phase: Phase) -> bool {
        self.phases & (1 << phase as u8) != 0
    }
}

#[must_use]
pub fn classify(value: u32) -> Option<&'static Command> {
    COMMANDS.iter().find(|row| row.value == value)
}

const fn mask(phase: Phase) -> u16 {
    1 << phase as u8
}

const NEVER: u16 = 0;
const REGISTER: u16 = mask(Phase::Register);
const INIT: u16 = mask(Phase::Init);
const LOAD: u16 = mask(Phase::Load);
const INIT_LOAD: u16 = INIT | LOAD;
const REGISTER_INIT_LOAD: u16 = REGISTER | INIT_LOAD;
const PIXEL_FORMAT: u16 = LOAD | mask(Phase::AvInfo);
const RUN: u16 = mask(Phase::Run);
const RUN_STATE: u16 = RUN | mask(Phase::State);
const LIVE: u16 = REGISTER
    | mask(Phase::Init)
    | PIXEL_FORMAT
    | RUN_STATE
    | mask(Phase::Ready)
    | mask(Phase::Unload)
    | mask(Phase::Deinit);
const fn experimental(id: u32) -> u32 {
    id | RETRO_ENVIRONMENT_EXPERIMENTAL
}

macro_rules! commands {
    ($($name:ident = $value:expr, $support:ident, $phases:expr, $returns:ident;)*) => {
        $(pub const $name: u32 = $value;)*
        pub const COMMANDS: &[Command] = &[
            $(Command {
                name: stringify!($name),
                value: $name,
                support: Support::$support,
                phases: $phases,
                returns: Returns::$returns,
            },)*
        ];
    };
}

// GET_CONTENT_DIRECTORY is the published alias for GET_CORE_ASSETS_DIRECTORY.
commands! {
    RETRO_ENVIRONMENT_SET_ROTATION = 1, Supported, PIXEL_FORMAT | RUN, Accepted;
    RETRO_ENVIRONMENT_GET_OVERSCAN = 2, Declined, NEVER, Available;
    RETRO_ENVIRONMENT_GET_CAN_DUPE = 3, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_SET_MESSAGE = 6, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_SHUTDOWN = 7, Supported, RUN, Available;
    RETRO_ENVIRONMENT_SET_PERFORMANCE_LEVEL = 8, Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY = 9, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_SET_PIXEL_FORMAT = 10, Supported, PIXEL_FORMAT, Accepted;
    RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS = 11, Supported, REGISTER | INIT_LOAD | mask(Phase::Unload), Available;
    RETRO_ENVIRONMENT_SET_KEYBOARD_CALLBACK = 12, Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE = 13, Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_SET_HW_RENDER = 14, Planned, NEVER, Accepted;
    // A core can read a previously registered key before content is loaded.
    RETRO_ENVIRONMENT_GET_VARIABLE = 15, Supported, REGISTER_INIT_LOAD | RUN, Available;
    RETRO_ENVIRONMENT_SET_VARIABLES = 16, Supported, REGISTER_INIT_LOAD, Available;
    RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE = 17, Supported, RUN, Available;
    RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME = 18, Supported, REGISTER, Available;
    RETRO_ENVIRONMENT_GET_LIBRETRO_PATH = 19, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_SET_FRAME_TIME_CALLBACK = 21, Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_SET_AUDIO_CALLBACK = 22, Planned, NEVER, Available;
    RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE = 23, Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_GET_INPUT_DEVICE_CAPABILITIES = 24, Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_GET_SENSOR_INTERFACE = experimental(25), Planned, NEVER, Available;
    RETRO_ENVIRONMENT_GET_CAMERA_INTERFACE = experimental(26), Declined, NEVER, Available;
    RETRO_ENVIRONMENT_GET_LOG_INTERFACE = 27, Supported, mask(Phase::Init), Available;
    RETRO_ENVIRONMENT_GET_PERF_INTERFACE = 28, Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_GET_LOCATION_INTERFACE = 29, Declined, NEVER, Available;
    RETRO_ENVIRONMENT_GET_CORE_ASSETS_DIRECTORY = 30, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_GET_CONTENT_DIRECTORY = 30, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY = 31, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO = 32, Supported, RUN, Accepted;
    RETRO_ENVIRONMENT_SET_PROC_ADDRESS_CALLBACK = 33, Supported, REGISTER, Accepted;
    RETRO_ENVIRONMENT_SET_SUBSYSTEM_INFO = 34, Supported, REGISTER | INIT, Available;
    RETRO_ENVIRONMENT_SET_CONTROLLER_INFO = 35, Supported, REGISTER | INIT_LOAD | mask(Phase::Unload), Available;
    RETRO_ENVIRONMENT_SET_MEMORY_MAPS = experimental(36), Supported, mask(Phase::Load) | mask(Phase::Unload), Available;
    RETRO_ENVIRONMENT_SET_GEOMETRY = 37, Supported, RUN, Available;
    RETRO_ENVIRONMENT_GET_USERNAME = 38, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_GET_LANGUAGE = 39, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_GET_CURRENT_SOFTWARE_FRAMEBUFFER = experimental(40), Planned, NEVER, Interface;
    RETRO_ENVIRONMENT_GET_HW_RENDER_INTERFACE = experimental(41), Planned, NEVER, Interface;
    RETRO_ENVIRONMENT_SET_SUPPORT_ACHIEVEMENTS = experimental(42), Supported, REGISTER | mask(Phase::Init) | mask(Phase::Load), Available;
    RETRO_ENVIRONMENT_SET_HW_RENDER_CONTEXT_NEGOTIATION_INTERFACE = experimental(43), Planned, NEVER, Available;
    RETRO_ENVIRONMENT_SET_SERIALIZATION_QUIRKS = 44, Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_SET_HW_SHARED_CONTEXT = experimental(44), Planned, NEVER, Capability;
    RETRO_ENVIRONMENT_GET_VFS_INTERFACE = experimental(45), Supported, REGISTER_INIT_LOAD, Interface;
    RETRO_ENVIRONMENT_GET_LED_INTERFACE = experimental(46), Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_GET_AUDIO_VIDEO_ENABLE = experimental(47), Supported, RUN_STATE, Available;
    RETRO_ENVIRONMENT_GET_MIDI_INTERFACE = experimental(48), Planned, NEVER, Available;
    RETRO_ENVIRONMENT_GET_FASTFORWARDING = experimental(49), Supported, LIVE, Available;
    RETRO_ENVIRONMENT_GET_TARGET_REFRESH_RATE = experimental(50), Supported, LIVE, Available;
    RETRO_ENVIRONMENT_GET_INPUT_BITMASKS = experimental(51), Supported, LIVE, Capability;
    RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION = 52, Supported, REGISTER, Available;
    RETRO_ENVIRONMENT_SET_CORE_OPTIONS = 53, Supported, REGISTER_INIT_LOAD, Available;
    RETRO_ENVIRONMENT_SET_CORE_OPTIONS_INTL = 54, Supported, REGISTER_INIT_LOAD, Available;
    RETRO_ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY = 55, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_GET_PREFERRED_HW_RENDER = 56, Planned, NEVER, Capability;
    RETRO_ENVIRONMENT_GET_DISK_CONTROL_INTERFACE_VERSION = 57, Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_SET_DISK_CONTROL_EXT_INTERFACE = 58, Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION = 59, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_SET_MESSAGE_EXT = 60, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_GET_INPUT_MAX_USERS = 61, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_SET_AUDIO_BUFFER_STATUS_CALLBACK = 62, Supported, INIT_LOAD, Available;
    RETRO_ENVIRONMENT_SET_MINIMUM_AUDIO_LATENCY = 63, Supported, INIT_LOAD | RUN, Available;
    RETRO_ENVIRONMENT_SET_FASTFORWARDING_OVERRIDE = 64, Supported, INIT_LOAD | RUN, Available;
    RETRO_ENVIRONMENT_SET_CONTENT_INFO_OVERRIDE = 65, Supported, REGISTER, Accepted;
    RETRO_ENVIRONMENT_GET_GAME_INFO_EXT = 66, Supported, mask(Phase::Load), Available;
    RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2 = 67, Supported, REGISTER_INIT_LOAD, Categories;
    RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2_INTL = 68, Supported, REGISTER_INIT_LOAD, Categories;
    RETRO_ENVIRONMENT_SET_CORE_OPTIONS_UPDATE_DISPLAY_CALLBACK = 69, Supported, REGISTER_INIT_LOAD, Available;
    RETRO_ENVIRONMENT_SET_VARIABLE = 70, Supported, LIVE, Accepted;
    RETRO_ENVIRONMENT_GET_THROTTLE_STATE = experimental(71), Supported, RUN_STATE, Available;
    RETRO_ENVIRONMENT_GET_SAVESTATE_CONTEXT = experimental(72), Supported, RUN_STATE, Available;
    RETRO_ENVIRONMENT_GET_HW_RENDER_CONTEXT_NEGOTIATION_INTERFACE_SUPPORT = experimental(73), Planned, NEVER, Available;
    RETRO_ENVIRONMENT_GET_JIT_CAPABLE = 74, Supported, LIVE, Available;
    RETRO_ENVIRONMENT_GET_MICROPHONE_INTERFACE = experimental(75), Planned, NEVER, Interface;
    RETRO_ENVIRONMENT_GET_DEVICE_POWER = experimental(77), Planned, NEVER, Available;
    RETRO_ENVIRONMENT_SET_NETPACKET_INTERFACE = 78, Planned, NEVER, Accepted;
    RETRO_ENVIRONMENT_GET_PLAYLIST_DIRECTORY = 79, Declined, NEVER, Available;
    RETRO_ENVIRONMENT_GET_FILE_BROWSER_START_DIRECTORY = 80, Declined, NEVER, Available;
    RETRO_ENVIRONMENT_GET_TARGET_SAMPLE_RATE = experimental(81), Supported, LIVE, Available;
    RETRO_ENVIRONMENT_GET_NETPLAY_CLIENT_INDEX = experimental(82), Planned, NEVER, ValueWritten;
    RETRO_ENVIRONMENT_EXEC_MEM_ALLOC = 83, Planned, NEVER, Accepted;
    RETRO_ENVIRONMENT_EXEC_MEM_FREE = 84, Planned, NEVER, Accepted;
    RETRO_ENVIRONMENT_GET_AUDIO_SAMPLE_BATCH_FLOAT = experimental(85), Planned, NEVER, Capability;
    RETRO_ENVIRONMENT_GET_MEMORY_STATUS = experimental(86), Planned, NEVER, ValueWritten;
    RETRO_ENVIRONMENT_SET_SERIALIZATION_QUIRKS_2 = 87, Planned, NEVER, Accepted;
    RETRO_ENVIRONMENT_GET_VFS_AUTHORIZED_LOCATIONS = experimental(93), Planned, NEVER, Available;
    RETRO_ENVIRONMENT_GET_AUDIO_SAMPLE_BATCH_MULTI = experimental(94), Planned, NEVER, Capability;
    RETRO_ENVIRONMENT_SET_VIDEO_VIEWS = experimental(95), Declined, NEVER, Accepted;
    RETRO_ENVIRONMENT_GET_VIDEO_VIEWS_STATUS = experimental(96), Declined, NEVER, Available;
    RETRO_ENVIRONMENT_GET_VR_FRAME_STATE = experimental(97), Declined, NEVER, ValueWritten;
    RETRO_ENVIRONMENT_GET_VR_HEAD_POSE = experimental(98), Declined, NEVER, ValueWritten;
    RETRO_ENVIRONMENT_GET_VIDEO_DECODE_INTERFACE = experimental(99), Planned, NEVER, Interface;
    RETRO_ENVIRONMENT_GET_VR_CONTROLLER_POSES = experimental(100), Declined, NEVER, ValueWritten;
    RETRO_ENVIRONMENT_GET_HDR_METADATA = experimental(101), Planned, NEVER, ValueWritten;
    RETRO_ENVIRONMENT_GET_DISPLAY_METADATA = experimental(102), Planned, NEVER, ValueWritten;
    RETRO_ENVIRONMENT_GET_HW_RENDER_UPSCALER_INTERFACE = experimental(103), Declined, NEVER, Interface;
    RETRO_ENVIRONMENT_GET_HW_SHARED_CONTEXT_INTERFACE = experimental(104), Planned, NEVER, Interface;
    RETRO_ENVIRONMENT_SET_SAVESTATE_LIFETIME = experimental(105), Planned, NEVER, Accepted;
    RETRO_ENVIRONMENT_GET_EXECUTION_PHASE = experimental(106), Planned, NEVER, Available;
    RETRO_ENVIRONMENT_GET_CALENDAR_TIME_INTERFACE = experimental(107), Planned, NEVER, Interface;
}
