// SPDX-License-Identifier: MPL-2.0
//! Published libretro v1 ABI for the H0 and H1 software paths.
//! See the C oracle and header pins in `tools/libretro-fixtures.py`.
#![no_std]

use core::ffi::{c_char, c_double, c_float, c_int, c_uint, c_void};
use core::marker::{PhantomData, PhantomPinned};
use core::ptr::{null, null_mut};

mod environment;
pub use environment::*;
mod ext;
pub use ext::*;

pub const RETRO_API_VERSION: c_uint = 1;
pub const RETRO_DEVICE_NONE: c_uint = 0;
pub const RETRO_LANGUAGE_ENGLISH: c_int = 0;
pub const RETRO_DEVICE_JOYPAD: c_uint = 1;
pub const RETRO_DEVICE_MOUSE: c_uint = 2;
pub const RETRO_DEVICE_ID_MOUSE_X: c_uint = 0;
pub const RETRO_DEVICE_ID_MOUSE_Y: c_uint = 1;
pub const RETRO_DEVICE_ID_MOUSE_LEFT: c_uint = 2;
pub const RETRO_DEVICE_ID_MOUSE_RIGHT: c_uint = 3;
pub const RETRO_DEVICE_ID_MOUSE_MIDDLE: c_uint = 6;
pub const RETRO_DEVICE_ID_MOUSE_BUTTON_4: c_uint = 9;
pub type KeyboardEvent = unsafe extern "C" fn(bool, c_uint, u32, u16);
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct KeyboardCallback {
    pub callback: Option<KeyboardEvent>,
}

pub const RETRO_DEVICE_KEYBOARD: c_uint = 3;
// Printable RETROK codes use ASCII; the rest are the published retro_key IDs.
pub const RETROK_BACKSPACE: c_uint = 8;
pub const RETROK_TAB: c_uint = 9;
pub const RETROK_RETURN: c_uint = 13;
pub const RETROK_DELETE: c_uint = 127;
pub const RETROK_KP_MULTIPLY: c_uint = 268;
pub const RETROK_UP: c_uint = 273;
pub const RETROK_DOWN: c_uint = 274;
pub const RETROK_RIGHT: c_uint = 275;
pub const RETROK_LEFT: c_uint = 276;
pub const RETROK_INSERT: c_uint = 277;
pub const RETROK_HOME: c_uint = 278;
pub const RETROK_END: c_uint = 279;
pub const RETROK_PAGEUP: c_uint = 280;
pub const RETROK_PAGEDOWN: c_uint = 281;
pub const RETROK_RSHIFT: c_uint = 303;
pub const RETROK_LSHIFT: c_uint = 304;
pub const RETRO_DEVICE_LIGHTGUN: c_uint = 4;
pub const RETRO_DEVICE_ANALOG: c_uint = 5;
pub const RETRO_DEVICE_INDEX_ANALOG_LEFT: c_uint = 0;
pub const RETRO_DEVICE_INDEX_ANALOG_RIGHT: c_uint = 1;
pub const RETRO_DEVICE_INDEX_ANALOG_BUTTON: c_uint = 2;
pub const RETRO_DEVICE_ID_ANALOG_X: c_uint = 0;
pub const RETRO_DEVICE_ID_ANALOG_Y: c_uint = 1;
pub const RETRO_DEVICE_POINTER: c_uint = 6;
pub const RETRO_DEVICE_ID_POINTER_X: c_uint = 0;
pub const RETRO_DEVICE_ID_POINTER_Y: c_uint = 1;
pub const RETRO_DEVICE_ID_POINTER_PRESSED: c_uint = 2;
pub const RETRO_DEVICE_ID_POINTER_COUNT: c_uint = 3;
pub const RETRO_DEVICE_ID_LIGHTGUN_TRIGGER: c_uint = 2;
pub const RETRO_DEVICE_ID_LIGHTGUN_AUX_A: c_uint = 3;
pub const RETRO_DEVICE_ID_LIGHTGUN_AUX_B: c_uint = 4;
pub const RETRO_DEVICE_ID_LIGHTGUN_START: c_uint = 6;
pub const RETRO_DEVICE_ID_LIGHTGUN_SCREEN_X: c_uint = 13;
pub const RETRO_DEVICE_ID_LIGHTGUN_SCREEN_Y: c_uint = 14;
pub const RETRO_DEVICE_ID_LIGHTGUN_IS_OFFSCREEN: c_uint = 15;
pub const RETRO_DEVICE_ID_LIGHTGUN_RELOAD: c_uint = 16;
pub const RETRO_DEVICE_ID_JOYPAD_MASK: c_uint = 256;
pub const RETRO_PIXEL_FORMAT_0RGB1555: c_int = 0;
pub const RETRO_PIXEL_FORMAT_XRGB8888: c_int = 1;
pub const RETRO_PIXEL_FORMAT_RGB565: c_int = 2;
pub const RETRO_AV_ENABLE_VIDEO: c_int = 1;
pub const RETRO_AV_ENABLE_AUDIO: c_int = 2;
pub const RETRO_AV_ENABLE_FAST_SAVESTATES: c_int = 4;
pub const RETRO_AV_ENABLE_HARD_DISABLE_AUDIO: c_int = 8;
pub const RETRO_THROTTLE_NONE: c_uint = 0;
pub const RETRO_THROTTLE_FRAME_STEPPING: c_uint = 1;
pub const RETRO_THROTTLE_FAST_FORWARD: c_uint = 2;
pub const RETRO_THROTTLE_SLOW_MOTION: c_uint = 3;
pub const RETRO_THROTTLE_REWINDING: c_uint = 4;
pub const RETRO_THROTTLE_VSYNC: c_uint = 5;
pub const RETRO_THROTTLE_UNBLOCKED: c_uint = 6;
/// Unsynced operation is named `RETRO_THROTTLE_UNBLOCKED` in the pinned headers.
pub const RETRO_THROTTLE_UNSYNCED_VSYNC: c_uint = RETRO_THROTTLE_UNBLOCKED;
// The C macros use int expressions. The environment command takes uint64_t *.
pub const RETRO_SERIALIZATION_QUIRK_INCOMPLETE: u64 = 1 << 0;
pub const RETRO_SERIALIZATION_QUIRK_MUST_INITIALIZE: u64 = 1 << 1;
pub const RETRO_SERIALIZATION_QUIRK_CORE_VARIABLE_SIZE: u64 = 1 << 2;
pub const RETRO_SERIALIZATION_QUIRK_FRONT_VARIABLE_SIZE: u64 = 1 << 3;
pub const RETRO_SERIALIZATION_QUIRK_SINGLE_SESSION: u64 = 1 << 4;
pub const RETRO_SERIALIZATION_QUIRK_ENDIAN_DEPENDENT: u64 = 1 << 5;
pub const RETRO_SERIALIZATION_QUIRK_PLATFORM_DEPENDENT: u64 = 1 << 6;
pub const RETRO_SAVESTATE_CONTEXT_NORMAL: c_int = 0;
pub const RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_INSTANCE: c_int = 1;
pub const RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_BINARY: c_int = 2;
pub const RETRO_SAVESTATE_CONTEXT_ROLLBACK_NETPLAY: c_int = 3;
pub const RETRO_MEMORY_SAVE_RAM: c_uint = 0;
pub const RETRO_MEMORY_SYSTEM_RAM: c_uint = 2;
pub const RETRO_MEMDESC_CONST: u64 = 1 << 0;
pub const RETRO_MEMDESC_BIGENDIAN: u64 = 1 << 1;
pub const RETRO_MEMDESC_SYSTEM_RAM: u64 = 1 << 2;
pub const RETRO_MEMDESC_SAVE_RAM: u64 = 1 << 3;
pub const RETRO_MESSAGE_TARGET_ALL: c_int = 0;
pub const RETRO_MESSAGE_TARGET_OSD: c_int = 1;
pub const RETRO_MESSAGE_TARGET_LOG: c_int = 2;
pub const RETRO_MESSAGE_TYPE_NOTIFICATION: c_int = 0;
pub const RETRO_MESSAGE_TYPE_NOTIFICATION_ALT: c_int = 1;
pub const RETRO_MESSAGE_TYPE_STATUS: c_int = 2;
pub const RETRO_MESSAGE_TYPE_PROGRESS: c_int = 3;
pub const RETRO_HW_FRAME_BUFFER_VALID: *const c_void = usize::MAX as *const c_void;

#[repr(C)]
#[derive(Default)]
pub struct ThrottleState {
    pub mode: c_uint,
    pub rate: c_float,
}

#[repr(C)]
pub struct SystemInfo {
    pub library_name: *const c_char,
    pub library_version: *const c_char,
    pub valid_extensions: *const c_char,
    pub need_fullpath: bool,
    pub block_extract: bool,
}

#[repr(C)]
pub struct GameInfo {
    pub path: *const c_char,
    pub data: *const c_void,
    pub size: usize,
    pub meta: *const c_char,
}

/// Per-extension content delivery contract, terminated by a null extensions pointer.
#[repr(C)]
pub struct ContentInfoOverride {
    pub extensions: *const c_char,
    pub need_fullpath: bool,
    pub persistent_data: bool,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct GameInfoExt {
    pub full_path: *const c_char,
    pub archive_path: *const c_char,
    pub archive_file: *const c_char,
    pub dir: *const c_char,
    pub name: *const c_char,
    pub ext: *const c_char,
    pub meta: *const c_char,
    pub data: *const c_void,
    pub size: usize,
    pub file_in_archive: bool,
    pub persistent_data: bool,
}

impl Default for GameInfoExt {
    fn default() -> Self {
        // Raw pointers gained a Default impl in Rust 1.88.
        Self {
            full_path: null(),
            archive_path: null(),
            archive_file: null(),
            dir: null(),
            name: null(),
            ext: null(),
            meta: null(),
            data: null(),
            size: 0,
            file_in_archive: false,
            persistent_data: false,
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct DiskControlCallback {
    pub set_eject_state: Option<unsafe extern "C" fn(bool) -> bool>,
    pub get_eject_state: Option<unsafe extern "C" fn() -> bool>,
    pub get_image_index: Option<unsafe extern "C" fn() -> c_uint>,
    pub set_image_index: Option<unsafe extern "C" fn(c_uint) -> bool>,
    pub get_num_images: Option<unsafe extern "C" fn() -> c_uint>,
    pub replace_image_index: Option<unsafe extern "C" fn(c_uint, *const GameInfo) -> bool>,
    pub add_image_index: Option<unsafe extern "C" fn() -> bool>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DiskControlExtCallback {
    pub set_eject_state: Option<unsafe extern "C" fn(bool) -> bool>,
    pub get_eject_state: Option<unsafe extern "C" fn() -> bool>,
    pub get_image_index: Option<unsafe extern "C" fn() -> c_uint>,
    pub set_image_index: Option<unsafe extern "C" fn(c_uint) -> bool>,
    pub get_num_images: Option<unsafe extern "C" fn() -> c_uint>,
    pub replace_image_index: Option<unsafe extern "C" fn(c_uint, *const GameInfo) -> bool>,
    pub add_image_index: Option<unsafe extern "C" fn() -> bool>,
    pub set_initial_image: Option<unsafe extern "C" fn(c_uint, *const c_char) -> bool>,
    pub get_image_path: Option<unsafe extern "C" fn(c_uint, *mut c_char, usize) -> bool>,
    pub get_image_label: Option<unsafe extern "C" fn(c_uint, *mut c_char, usize) -> bool>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GameGeometry {
    pub base_width: c_uint,
    pub base_height: c_uint,
    pub max_width: c_uint,
    pub max_height: c_uint,
    pub aspect_ratio: c_float,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemTiming {
    pub fps: c_double,
    pub sample_rate: c_double,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemAvInfo {
    pub geometry: GameGeometry,
    pub timing: SystemTiming,
}

pub type Environment = unsafe extern "C" fn(c_uint, *mut c_void) -> bool;
pub type VideoRefresh = unsafe extern "C" fn(*const c_void, c_uint, c_uint, usize);
pub type AudioSample = unsafe extern "C" fn(i16, i16);
pub type AudioSampleBatch = unsafe extern "C" fn(*const i16, usize) -> usize;
pub type InputPoll = unsafe extern "C" fn();
pub type InputState = unsafe extern "C" fn(c_uint, c_uint, c_uint, c_uint) -> i16;

pub type SetEnvironment = unsafe extern "C" fn(Option<Environment>);
pub type SetVideoRefresh = unsafe extern "C" fn(Option<VideoRefresh>);
pub type SetAudioSample = unsafe extern "C" fn(Option<AudioSample>);
pub type SetAudioSampleBatch = unsafe extern "C" fn(Option<AudioSampleBatch>);
pub type SetInputPoll = unsafe extern "C" fn(Option<InputPoll>);
pub type SetInputState = unsafe extern "C" fn(Option<InputState>);
pub type Init = unsafe extern "C" fn();
pub type Deinit = unsafe extern "C" fn();
pub type ApiVersion = unsafe extern "C" fn() -> c_uint;
pub type GetSystemInfo = unsafe extern "C" fn(*mut SystemInfo);
pub type GetSystemAvInfo = unsafe extern "C" fn(*mut SystemAvInfo);
pub type SetControllerPortDevice = unsafe extern "C" fn(c_uint, c_uint);
pub type Reset = unsafe extern "C" fn();
pub type Run = unsafe extern "C" fn();
pub type SerializeSize = unsafe extern "C" fn() -> usize;
pub type Serialize = unsafe extern "C" fn(*mut c_void, usize) -> bool;
pub type Unserialize = unsafe extern "C" fn(*const c_void, usize) -> bool;
pub type CheatReset = unsafe extern "C" fn();
pub type CheatSet = unsafe extern "C" fn(c_uint, bool, *const c_char);
pub type LoadGame = unsafe extern "C" fn(*const GameInfo) -> bool;
pub type LoadGameSpecial = unsafe extern "C" fn(c_uint, *const GameInfo, usize) -> bool;
pub type UnloadGame = unsafe extern "C" fn();
pub type GetRegion = unsafe extern "C" fn() -> c_uint;
pub type GetMemoryData = unsafe extern "C" fn(c_uint) -> *mut c_void;
pub type GetMemorySize = unsafe extern "C" fn(c_uint) -> usize;

pub const RETRO_REGION_NTSC: c_uint = 0;
pub const RETRO_REGION_PAL: c_uint = 1;
pub const RETRO_NUM_CORE_OPTION_VALUES_MAX: usize = 128;
pub const RETRO_DEVICE_ID_JOYPAD_B: c_uint = 0;
pub const RETRO_DEVICE_ID_JOYPAD_Y: c_uint = 1;
pub const RETRO_DEVICE_ID_JOYPAD_SELECT: c_uint = 2;
pub const RETRO_DEVICE_ID_JOYPAD_START: c_uint = 3;
pub const RETRO_DEVICE_ID_JOYPAD_UP: c_uint = 4;
pub const RETRO_DEVICE_ID_JOYPAD_DOWN: c_uint = 5;
pub const RETRO_DEVICE_ID_JOYPAD_LEFT: c_uint = 6;
pub const RETRO_DEVICE_ID_JOYPAD_RIGHT: c_uint = 7;
pub const RETRO_DEVICE_ID_JOYPAD_A: c_uint = 8;
pub const RETRO_DEVICE_ID_JOYPAD_X: c_uint = 9;
pub const RETRO_DEVICE_ID_JOYPAD_L: c_uint = 10;
pub const RETRO_DEVICE_ID_JOYPAD_R: c_uint = 11;
pub const RETRO_DEVICE_ID_JOYPAD_L2: c_uint = 12;
pub const RETRO_DEVICE_ID_JOYPAD_R2: c_uint = 13;
pub const RETRO_DEVICE_ID_JOYPAD_L3: c_uint = 14;
pub const RETRO_DEVICE_ID_JOYPAD_R3: c_uint = 15;

#[repr(i32)]
#[derive(Clone, Copy)]
pub enum LogLevel {
    Debug = 0,
    Info = 1,
    Warn = 2,
    Error = 3,
}

pub type Log = unsafe extern "C" fn(LogLevel, *const c_char, ...);

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CoreOptionsUpdateDisplayCallback {
    pub callback: Option<unsafe extern "C" fn() -> bool>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CoreOptionDisplay {
    pub key: *const c_char,
    pub visible: bool,
}

impl Default for CoreOptionDisplay {
    fn default() -> Self {
        Self {
            key: null(),
            visible: false,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Variable {
    pub key: *const c_char,
    pub value: *const c_char,
}

impl Default for Variable {
    fn default() -> Self {
        Self {
            key: null(),
            value: null(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ControllerDescription {
    pub desc: *const c_char,
    pub id: c_uint,
}

impl Default for ControllerDescription {
    fn default() -> Self {
        Self {
            desc: null(),
            id: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ControllerInfo {
    pub types: *const ControllerDescription,
    pub num_types: c_uint,
}

impl Default for ControllerInfo {
    fn default() -> Self {
        Self {
            types: null(),
            num_types: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SubsystemMemoryInfo {
    pub extension: *const c_char,
    pub r#type: c_uint,
}

impl Default for SubsystemMemoryInfo {
    fn default() -> Self {
        Self {
            extension: null(),
            r#type: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SubsystemRomInfo {
    pub desc: *const c_char,
    pub valid_extensions: *const c_char,
    pub need_fullpath: bool,
    pub block_extract: bool,
    pub required: bool,
    pub memory: *const SubsystemMemoryInfo,
    pub num_memory: c_uint,
}

impl Default for SubsystemRomInfo {
    fn default() -> Self {
        Self {
            desc: null(),
            valid_extensions: null(),
            need_fullpath: false,
            block_extract: false,
            required: false,
            memory: null(),
            num_memory: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SubsystemInfo {
    pub desc: *const c_char,
    pub ident: *const c_char,
    pub roms: *const SubsystemRomInfo,
    pub num_roms: c_uint,
    pub id: c_uint,
}

impl Default for SubsystemInfo {
    fn default() -> Self {
        Self {
            desc: null(),
            ident: null(),
            roms: null(),
            num_roms: 0,
            id: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct InputDescriptor {
    pub port: c_uint,
    pub device: c_uint,
    pub index: c_uint,
    pub id: c_uint,
    pub description: *const c_char,
}

impl Default for InputDescriptor {
    fn default() -> Self {
        Self {
            port: 0,
            device: 0,
            index: 0,
            id: 0,
            description: null(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CoreOptionValue {
    pub value: *const c_char,
    pub label: *const c_char,
}

impl Default for CoreOptionValue {
    fn default() -> Self {
        Self {
            value: null(),
            label: null(),
        }
    }
}

#[repr(C)]
pub struct CoreOptionDefinition {
    pub key: *const c_char,
    pub desc: *const c_char,
    pub info: *const c_char,
    pub values: [CoreOptionValue; RETRO_NUM_CORE_OPTION_VALUES_MAX],
    pub default_value: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CoreOptionsIntl {
    pub us: *mut CoreOptionDefinition,
    pub local: *mut CoreOptionDefinition,
}

impl Default for CoreOptionsIntl {
    fn default() -> Self {
        Self {
            us: null_mut(),
            local: null_mut(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CoreOptionV2Category {
    pub key: *const c_char,
    pub desc: *const c_char,
    pub info: *const c_char,
}

impl Default for CoreOptionV2Category {
    fn default() -> Self {
        Self {
            key: null(),
            desc: null(),
            info: null(),
        }
    }
}

#[repr(C)]
pub struct CoreOptionV2Definition {
    pub key: *const c_char,
    pub desc: *const c_char,
    pub desc_categorized: *const c_char,
    pub info: *const c_char,
    pub info_categorized: *const c_char,
    pub category_key: *const c_char,
    pub values: [CoreOptionValue; RETRO_NUM_CORE_OPTION_VALUES_MAX],
    pub default_value: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CoreOptionsV2 {
    pub categories: *mut CoreOptionV2Category,
    pub definitions: *mut CoreOptionV2Definition,
}

impl Default for CoreOptionsV2 {
    fn default() -> Self {
        Self {
            categories: null_mut(),
            definitions: null_mut(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CoreOptionsV2Intl {
    pub us: *mut CoreOptionsV2,
    pub local: *mut CoreOptionsV2,
}

impl Default for CoreOptionsV2Intl {
    fn default() -> Self {
        Self {
            us: null_mut(),
            local: null_mut(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LogCallback {
    pub log: Option<Log>,
}

/// One region of the emulated address space, as `SET_MEMORY_MAPS` lists it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryDescriptor {
    pub flags: u64,
    pub ptr: *mut c_void,
    pub offset: usize,
    pub start: usize,
    pub select: usize,
    pub disconnect: usize,
    pub len: usize,
    pub addrspace: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryMap {
    pub descriptors: *const MemoryDescriptor,
    pub num_descriptors: c_uint,
}

/// `enum retro_message_target`, kept as its integer so that any value a
/// foreign library passes can be read.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MessageTarget(pub c_int);

/// `enum retro_message_type`, kept as its integer.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MessageType(pub c_int);

/// `enum retro_log_level` inside a structure a foreign library fills in.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LogLevelValue(pub c_int);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LegacyMessage {
    pub msg: *const c_char,
    pub frames: c_uint,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MessageExt {
    pub msg: *const c_char,
    pub duration: c_uint,
    pub priority: c_uint,
    pub level: LogLevelValue,
    pub target: MessageTarget,
    /// The header's `type`.
    pub kind: MessageType,
    pub progress: i8,
}

pub type ProcAddress = unsafe extern "C" fn();
pub type GetProcAddress = unsafe extern "C" fn(*const c_char) -> Option<ProcAddress>;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GetProcAddressInterface {
    pub get_proc_address: Option<GetProcAddress>,
}

pub const RETRO_RUMBLE_STRONG: c_int = 0;
pub const RETRO_RUMBLE_WEAK: c_int = 1;

/// Integer representation of `enum retro_rumble_effect` at the FFI boundary.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RumbleEffect(pub c_int);

pub type SetRumbleState = unsafe extern "C" fn(c_uint, RumbleEffect, u16) -> bool;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RumbleInterface {
    pub set_rumble_state: Option<SetRumbleState>,
}

pub type SetLedState = unsafe extern "C" fn(c_int, c_int);

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LedInterface {
    pub set_led_state: Option<SetLedState>,
}

/// Receives the signed microsecond count (`retro_usec_t`) since the last frame.
pub type FrameTimeCallbackFn = unsafe extern "C" fn(i64);

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FrameTimeCallback {
    pub callback: Option<FrameTimeCallbackFn>,
    pub reference: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PerfCounter {
    pub ident: *const c_char,
    pub start: u64,
    pub total: u64,
    pub call_cnt: u64,
    pub registered: bool,
}

impl Default for PerfCounter {
    fn default() -> Self {
        Self {
            ident: null(),
            start: 0,
            total: 0,
            call_cnt: 0,
            registered: false,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PerfCallback {
    /// Signed microseconds (`retro_time_t`).
    pub get_time_usec: Option<unsafe extern "C" fn() -> i64>,
    pub get_cpu_features: Option<unsafe extern "C" fn() -> u64>,
    /// Unsigned ticks (`retro_perf_tick_t`).
    pub get_perf_counter: Option<unsafe extern "C" fn() -> u64>,
    pub perf_register: Option<unsafe extern "C" fn(*mut PerfCounter)>,
    pub perf_start: Option<unsafe extern "C" fn(*mut PerfCounter)>,
    pub perf_stop: Option<unsafe extern "C" fn(*mut PerfCounter)>,
    pub perf_log: Option<unsafe extern "C" fn()>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AudioBufferStatusCallback {
    pub callback: Option<unsafe extern "C" fn(bool, c_uint, bool)>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FastForwardingOverride {
    pub ratio: c_float,
    pub fastforward: bool,
    pub notification: bool,
    pub inhibit_toggle: bool,
}

pub const RETRO_VFS_FILE_ACCESS_READ: c_uint = 1 << 0;
pub const RETRO_VFS_FILE_ACCESS_WRITE: c_uint = 1 << 1;
pub const RETRO_VFS_FILE_ACCESS_READ_WRITE: c_uint =
    RETRO_VFS_FILE_ACCESS_READ | RETRO_VFS_FILE_ACCESS_WRITE;
pub const RETRO_VFS_FILE_ACCESS_UPDATE_EXISTING: c_uint = 1 << 2;
pub const RETRO_VFS_FILE_ACCESS_HINT_NONE: c_uint = 0;
pub const RETRO_VFS_FILE_ACCESS_HINT_FREQUENT_ACCESS: c_uint = 1 << 0;
pub const RETRO_VFS_SEEK_POSITION_START: c_int = 0;
pub const RETRO_VFS_SEEK_POSITION_CURRENT: c_int = 1;
pub const RETRO_VFS_SEEK_POSITION_END: c_int = 2;
pub const RETRO_VFS_STAT_IS_VALID: c_int = 1 << 0;
pub const RETRO_VFS_STAT_IS_DIRECTORY: c_int = 1 << 1;
pub const RETRO_VFS_STAT_IS_CHARACTER_SPECIAL: c_int = 1 << 2;

/// Opaque file token passed through VFS callbacks.
#[repr(C)]
pub struct VfsFileHandle {
    _opaque: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

/// Opaque directory token passed through VFS callbacks.
#[repr(C)]
pub struct VfsDirHandle {
    _opaque: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

/// The libretro VFS table through version 3, ending at `closedir`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VfsInterface {
    // Version 1.
    pub get_path: Option<unsafe extern "C" fn(*mut VfsFileHandle) -> *const c_char>,
    pub open: Option<unsafe extern "C" fn(*const c_char, c_uint, c_uint) -> *mut VfsFileHandle>,
    pub close: Option<unsafe extern "C" fn(*mut VfsFileHandle) -> c_int>,
    pub size: Option<unsafe extern "C" fn(*mut VfsFileHandle) -> i64>,
    pub tell: Option<unsafe extern "C" fn(*mut VfsFileHandle) -> i64>,
    pub seek: Option<unsafe extern "C" fn(*mut VfsFileHandle, i64, c_int) -> i64>,
    pub read: Option<unsafe extern "C" fn(*mut VfsFileHandle, *mut c_void, u64) -> i64>,
    pub write: Option<unsafe extern "C" fn(*mut VfsFileHandle, *const c_void, u64) -> i64>,
    pub flush: Option<unsafe extern "C" fn(*mut VfsFileHandle) -> c_int>,
    pub remove: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    pub rename: Option<unsafe extern "C" fn(*const c_char, *const c_char) -> c_int>,
    // Version 2.
    pub truncate: Option<unsafe extern "C" fn(*mut VfsFileHandle, i64) -> i64>,
    // Version 3.
    pub stat: Option<unsafe extern "C" fn(*const c_char, *mut i32) -> c_int>,
    pub mkdir: Option<unsafe extern "C" fn(*const c_char) -> c_int>,
    pub opendir: Option<unsafe extern "C" fn(*const c_char, bool) -> *mut VfsDirHandle>,
    pub readdir: Option<unsafe extern "C" fn(*mut VfsDirHandle) -> bool>,
    pub dirent_get_name: Option<unsafe extern "C" fn(*mut VfsDirHandle) -> *const c_char>,
    pub dirent_is_dir: Option<unsafe extern "C" fn(*mut VfsDirHandle) -> bool>,
    pub closedir: Option<unsafe extern "C" fn(*mut VfsDirHandle) -> c_int>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VfsInterfaceInfo {
    pub required_interface_version: u32,
    pub iface: *mut VfsInterface,
}

impl Default for VfsInterfaceInfo {
    fn default() -> Self {
        Self {
            required_interface_version: 0,
            iface: null_mut(),
        }
    }
}

pub const RETRO_HW_CONTEXT_NONE: c_int = 0;
pub const RETRO_HW_CONTEXT_OPENGL: c_int = 1;
pub const RETRO_HW_CONTEXT_OPENGLES2: c_int = 2;
pub const RETRO_HW_CONTEXT_OPENGL_CORE: c_int = 3;
pub const RETRO_HW_CONTEXT_OPENGLES3: c_int = 4;
pub const RETRO_HW_CONTEXT_OPENGLES_VERSION: c_int = 5;
pub const RETRO_HW_CONTEXT_VULKAN: c_int = 6;
pub const RETRO_HW_CONTEXT_D3D11: c_int = 7;
pub const RETRO_HW_CONTEXT_D3D10: c_int = 8;
pub const RETRO_HW_CONTEXT_D3D12: c_int = 9;
pub const RETRO_HW_CONTEXT_D3D9: c_int = 10;

/// Integer representation of `enum retro_hw_context_type`, including values
/// from newer cores that the host can report when refusing a request.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HwContextType(pub c_int);

#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(clippy::struct_excessive_bools)] // Published C ABI fields.
pub struct HwRenderCallback {
    pub context_type: HwContextType,
    pub context_reset: Option<unsafe extern "C" fn()>,
    /// Returns a framebuffer handle as `uintptr_t`.
    pub get_current_framebuffer: Option<unsafe extern "C" fn() -> usize>,
    pub get_proc_address: Option<GetProcAddress>,
    pub depth: bool,
    pub stencil: bool,
    pub bottom_left_origin: bool,
    pub version_major: c_uint,
    pub version_minor: c_uint,
    pub cache_context: bool,
    pub context_destroy: Option<unsafe extern "C" fn()>,
    pub debug_context: bool,
}
