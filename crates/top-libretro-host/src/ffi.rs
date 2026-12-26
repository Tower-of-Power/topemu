// SPDX-License-Identifier: MPL-2.0

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashSet},
    ffi::{CStr, CString, c_char, c_int, c_void},
    fmt,
    marker::PhantomData,
    num::NonZeroU64,
    path::Path,
    ptr,
    rc::Rc,
    sync::{LazyLock, Mutex},
};

use libloading::Library;
use top_host_api::{
    AddressSpace, AvInfo, ControlError, CoreInfo, CoreSession, EventError, ExecutionPhase,
    FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryDescriptor, MemoryMap, OptionCategory, OptionDef, OptionSet, PcmBatch,
    PixelFormat, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps,
    StateContext, StateError, StateSink, StateSource, StateToken, VideoOut,
};
use top_libretro_abi as abi;

use crate::SerializationQuirks;

mod frontend;
mod input;
mod registration;
mod vfs;
use frontend::ffi_boundary;
use input::{Pointer, PortInput};
use registration::Registration;
pub use registration::{
    InputDescription, SubsystemDescription, SubsystemMemoryDescription, SubsystemRomDescription,
};

const PORT_COUNT: u32 = 8;
const PORTS: usize = PORT_COUNT as usize;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AudioMode {
    #[default]
    Batch,
    SingleSample,
    ShortThenZero,
    OneAtATime,
    Zero,
}

#[derive(Default)]
pub struct HostConfig {
    pub decline_environment: bool,
    pub audio: AudioMode,
    pub system_directory: Option<CString>,
    pub save_directory: Option<CString>,
    pub assets_directory: Option<CString>,
    /// Refuse pixel formats above this one in XRGB8888, RGB565, 0RGB1555 order.
    pub pixel_format_limit: Option<PixelFormat>,
    pub disable_input_bitmask: bool,
    pub options_without_categories: bool,
    pub variables: BTreeMap<String, CString>,
    pub username: Option<CString>,
    pub target_refresh_rate: Option<f32>,
    pub target_sample_rate: Option<f32>,
    pub throttle_mode: u32,
    pub throttle_rate: f32,
    /// Optional synchronous log listener. It must accept the libretro C
    /// variadic signature and remain live until the session is dropped.
    pub log: Option<abi::Log>,
}

pub enum Content {
    NoGame,
    Path(CString),
    Data {
        path: Option<CString>,
        bytes: Vec<u8>,
    },
}

impl Content {
    fn info(&self) -> Option<abi::GameInfo> {
        let (path, data, size) = match self {
            Self::NoGame => return None,
            Self::Path(path) => (path.as_ptr(), ptr::null(), 0),
            Self::Data { path, bytes } => (
                path.as_ref().map_or(ptr::null(), |path| path.as_ptr()),
                bytes.as_ptr().cast(),
                bytes.len(),
            ),
        };
        Some(abi::GameInfo {
            path,
            data,
            size,
            meta: ptr::null(),
        })
    }
}

#[derive(Debug)]
pub enum LoadError {
    Path(std::io::Error),
    PathContainsNul,
    Library(libloading::Error),
    Symbol(&'static str, libloading::Error),
    Version(u32),
    ImageInUse,
    NoGameUnsupported,
    ContentNeedsPath,
    ContentNeedsData,
    ContentRefused,
    InvalidAvInfo,
    HardwareRenderUnsupported(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(error) => write!(f, "Could not resolve the libretro core path: {error}"),
            Self::PathContainsNul => f.write_str("The libretro core path contains a NUL byte"),
            Self::Library(error) => write!(f, "Could not open the libretro core library: {error}"),
            Self::Symbol(name, error) => write!(f, "Could not resolve {name}: {error}"),
            Self::Version(version) => write!(f, "Unsupported libretro API version {version}"),
            Self::ImageInUse => {
                f.write_str("This libretro core library is already hosting a session")
            }
            Self::NoGameUnsupported => f.write_str("This libretro core requires content"),
            Self::ContentNeedsPath => f.write_str("This libretro core requires a content path"),
            Self::ContentNeedsData => f.write_str("This libretro core requires content bytes"),
            Self::ContentRefused => f.write_str("The libretro core refused to load the content"),
            Self::InvalidAvInfo => {
                f.write_str("The libretro core supplied invalid video or audio parameters")
            }
            Self::HardwareRenderUnsupported(api) => write!(
                f,
                "The libretro core requires {api}. This host supports software rendering."
            ),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Path(error) => Some(error),
            Self::Library(error) | Self::Symbol(_, error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Diagnostic {
    Environment { command: u32, phase: abi::Phase },
    MissingVideo,
    MultipleVideo,
    UnexpectedDuplicate,
    UnsupportedHardwareFrame,
    InvalidFrame,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AudioStats {
    pub calls: usize,
    pub offered: usize,
    pub accepted: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InputStats {
    pub polls: usize,
    pub mask_reads: usize,
    pub button_reads: usize,
}

/// One message registration, with duration in milliseconds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Message {
    pub text: String,
    pub duration: u32,
    pub priority: u32,
    /// `enum retro_log_level`, `enum retro_message_target` and
    /// `enum retro_message_type`, as the integers the core passed.
    pub level: i32,
    pub target: i32,
    pub kind: i32,
    pub progress: i8,
}

/// One `SET_MEMORY_MAPS` descriptor, copied when it arrived, as the header
/// asks of a frontend. The pointer is the core's and stays valid until the
/// content is unloaded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemoryRegion {
    pub flags: u64,
    pub ptr: usize,
    pub offset: usize,
    pub start: usize,
    pub select: usize,
    pub disconnect: usize,
    pub len: usize,
    pub addrspace: String,
}

#[derive(Clone, Copy, Default)]
enum Picture {
    #[default]
    Absent,
    Duplicate,
    Software {
        width: u32,
        height: u32,
        pitch: u32,
        aspect: Ratio,
    },
}

#[allow(clippy::struct_excessive_bools)] // Independent callback state flags.
struct Callbacks {
    config: HostConfig,
    library_path: CString,
    phase: abi::Phase,
    av: Option<AvInfo>,
    format: PixelFormat,
    can_dupe: bool,
    no_game: bool,
    support_achievements: Option<bool>,
    shutdown: bool,
    control: Option<RunControl>,
    state: StateContext,
    video_calls: usize,
    require_video: bool,
    picture: Picture,
    pixels: Vec<u8>,
    pcm: Vec<[i16; 2]>,
    // Start of each contiguous sample-rate interval in this run.
    audio_spans: Vec<(usize, Ratio)>,
    audio_stats: AudioStats,
    pending_input: [PortInput; PORTS],
    latched_input: [PortInput; PORTS],
    menacer: [bool; PORTS],
    keyboard: Option<abi::KeyboardEvent>,
    devices: [u32; PORTS],
    input_stats: InputStats,
    registration: Registration,
    variables_changed: bool,
    option_defaults: BTreeMap<String, CString>,
    option_visibility: BTreeMap<String, bool>,
    option_display: abi::CoreOptionsUpdateDisplayCallback,
    updating_option_display: bool,
    option_schema_changed: bool,
    quirks: SerializationQuirks,
    rotation: u32,
    performance_level: Option<u32>,
    perf_samples: BTreeMap<String, (u64, u64)>,
    frame_time: abi::FrameTimeCallback,
    audio_buffer_status: abi::AudioBufferStatusCallback,
    min_audio_latency_ms: u32,
    fastforward_override: Option<abi::FastForwardingOverride>,
    levels: Vec<Level>,
    leds: BTreeMap<i32, i32>,
    hw_render_requested: Option<String>,
    diagnostics: Vec<Diagnostic>,
    messages: Vec<Message>,
    pending_messages: Vec<top_host_api::Message>,
    memory_map: Option<Vec<MemoryRegion>>,
    proc_address: Option<abi::GetProcAddress>,
    content_overrides: BTreeMap<String, bool>,
    extended_game: *const abi::GameInfoExt,
    disk: Option<abi::DiskControlExtCallback>,
}

impl Callbacks {
    fn new(config: HostConfig, library_path: CString) -> Self {
        Self {
            config,
            library_path,
            phase: abi::Phase::Register,
            av: None,
            format: PixelFormat::Rgb1555,
            can_dupe: false,
            no_game: false,
            support_achievements: None,
            shutdown: false,
            control: None,
            state: StateContext::File,
            video_calls: 0,
            require_video: false,
            picture: Picture::Absent,
            pixels: Vec::new(),
            pcm: Vec::new(),
            audio_spans: Vec::new(),
            audio_stats: AudioStats::default(),
            pending_input: [PortInput::default(); PORTS],
            latched_input: [PortInput::default(); PORTS],
            menacer: [false; PORTS],
            keyboard: None,
            devices: [abi::RETRO_DEVICE_JOYPAD; PORTS],
            input_stats: InputStats::default(),
            registration: Registration::default(),
            variables_changed: false,
            option_defaults: BTreeMap::new(),
            option_visibility: BTreeMap::new(),
            option_display: abi::CoreOptionsUpdateDisplayCallback { callback: None },
            updating_option_display: false,
            option_schema_changed: false,
            quirks: SerializationQuirks::default(),
            rotation: 0,
            performance_level: None,
            perf_samples: BTreeMap::new(),
            frame_time: abi::FrameTimeCallback::default(),
            audio_buffer_status: abi::AudioBufferStatusCallback::default(),
            min_audio_latency_ms: 0,
            fastforward_override: None,
            levels: Vec::new(),
            leds: BTreeMap::new(),
            hw_render_requested: None,
            diagnostics: Vec::new(),
            messages: Vec::new(),
            pending_messages: Vec::new(),
            memory_map: None,
            proc_address: None,
            content_overrides: BTreeMap::new(),
            extended_game: ptr::null(),
            disk: None,
        }
    }

    fn rebuild_option_defaults(&mut self) {
        self.option_schema_changed = true;
        self.option_defaults = self
            .registration
            .options
            .iter()
            .filter_map(|option| {
                CString::new(option.default.as_str())
                    .ok()
                    .map(|value| (option.key.clone(), value))
            })
            .collect();
    }

    fn set_variable(&mut self, key: String, value: CString) -> bool {
        let valid = self.registration.options.iter().any(|option| {
            option.key == key
                && option
                    .values
                    .iter()
                    .any(|row| row.key.as_bytes() == value.as_bytes())
        });
        if !valid {
            return false;
        }
        let current = self
            .config
            .variables
            .get(&key)
            .or_else(|| self.option_defaults.get(&key));
        self.variables_changed |= current != Some(&value);
        self.config.variables.insert(key, value);
        true
    }

    fn fastforwarding(&self) -> bool {
        self.fastforward_override.map_or(
            self.config.throttle_mode == abi::RETRO_THROTTLE_FAST_FORWARD,
            |state| state.fastforward,
        )
    }

    fn note(&mut self, diagnostic: Diagnostic) {
        if !self.diagnostics.contains(&diagnostic) {
            self.diagnostics.push(diagnostic);
        }
    }

    fn begin_audio(&mut self, offered: usize, accepted: usize) {
        self.audio_stats.calls = self.audio_stats.calls.saturating_add(1);
        self.audio_stats.offered = self.audio_stats.offered.saturating_add(offered);
        self.audio_stats.accepted = self.audio_stats.accepted.saturating_add(accepted);
        if accepted != 0 && self.control.is_some_and(|control| control.audio) {
            let rate = self.av.expect("AV info before run").sample_rate;
            if self.audio_spans.last().is_none_or(|&(_, old)| old != rate) {
                self.audio_spans.push((self.pcm.len(), rate));
            }
        }
    }

    fn frame(&self) -> VideoOut<'_> {
        if self.require_video && (self.video_calls != 1 || matches!(self.picture, Picture::Absent))
        {
            return VideoOut::None;
        }
        match self.picture {
            Picture::Absent | Picture::Duplicate => VideoOut::Duplicate,
            Picture::Software {
                width,
                height,
                pitch,
                aspect,
            } => VideoOut::Software(FrameRef {
                pixels: &self.pixels,
                width,
                height,
                pitch,
                format: self.format,
                aspect,
                field: None,
            }),
        }
    }
}

thread_local! {
    static ACTIVE: Cell<*const RefCell<Callbacks>> = const { Cell::new(ptr::null()) };
}

fn in_core<T>(callbacks: &RefCell<Callbacks>, phase: abi::Phase, call: impl FnOnce() -> T) -> T {
    struct Restore(*const RefCell<Callbacks>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.set(self.0);
        }
    }

    callbacks.borrow_mut().phase = phase;
    let _restore = Restore(ACTIVE.replace(ptr::from_ref(callbacks)));
    call()
}

fn callback<T>(default: T, f: impl FnOnce(&mut Callbacks) -> T) -> T {
    ffi_boundary(None, || {
        let current = ACTIVE.get();
        // SAFETY: in_core installs a live RefCell for this thread until its scope
        // ends. A callback outside that scope sees null; try_borrow_mut rejects reentry.
        let cell = unsafe { current.as_ref() }?;
        let mut ctx = cell.try_borrow_mut().ok()?;
        Some(f(&mut ctx))
    })
    .unwrap_or(default)
}

/// Reduce the positive double's exact binary value to an integer numerator
/// and a power-of-two denominator. Reject non-finite or non-positive values
/// and values whose reduced terms do not fit in `Ratio`; never round.
fn positive_ratio(value: f64) -> Option<Ratio> {
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    let bits = value.to_bits();
    let exponent = i32::try_from((bits >> 52) & 0x7ff).ok()?;
    if exponent == 0 {
        // Even the largest subnormal needs a denominator wider than u64.
        return None;
    }
    let mantissa = (1 << 52) | (bits & ((1 << 52) - 1));
    let zeros = mantissa.trailing_zeros();
    let mantissa = mantissa >> zeros;
    let shift = exponent - 1023 - 52 + i32::try_from(zeros).ok()?;
    if shift >= 0 {
        let scale = 1_u64.checked_shl(shift.unsigned_abs())?;
        Some(Ratio {
            numerator: mantissa.checked_mul(scale)?,
            denominator: NonZeroU64::MIN,
        })
    } else {
        Some(Ratio {
            numerator: mantissa,
            denominator: NonZeroU64::new(1_u64.checked_shl(shift.unsigned_abs())?)?,
        })
    }
}

fn geometry(geometry: abi::GameGeometry, av: &mut AvInfo) -> Option<()> {
    let width = geometry.base_width;
    let height = geometry.base_height;
    if width == 0 || height == 0 || width > av.max_width || height > av.max_height {
        return None;
    }
    av.aspect = if geometry.aspect_ratio <= 0.0 {
        Ratio {
            numerator: u64::from(width),
            denominator: NonZeroU64::new(u64::from(height))?,
        }
    } else {
        positive_ratio(f64::from(geometry.aspect_ratio))?
    };
    av.width = width;
    av.height = height;
    Some(())
}

fn av_info(raw: abi::SystemAvInfo) -> Option<AvInfo> {
    let mut av = AvInfo {
        width: 0,
        height: 0,
        max_width: raw.geometry.max_width,
        max_height: raw.geometry.max_height,
        aspect: Ratio {
            numerator: 1,
            denominator: NonZeroU64::MIN,
        },
        fps: positive_ratio(raw.timing.fps)?,
        sample_rate: positive_ratio(raw.timing.sample_rate)?,
    };
    geometry(raw.geometry, &mut av)?;
    Some(av)
}

fn state_context(state: StateContext) -> c_int {
    match state {
        StateContext::File | StateContext::SameInstanceManaged => {
            abi::RETRO_SAVESTATE_CONTEXT_NORMAL
        }
        StateContext::SameInstance => abi::RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_INSTANCE,
        StateContext::SameBinary => abi::RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_BINARY,
        StateContext::Netplay => abi::RETRO_SAVESTATE_CONTEXT_ROLLBACK_NETPLAY,
    }
}

fn av_flags(ctx: &Callbacks) -> c_int {
    let mut flags = 0;
    if let Some(control) = ctx.control {
        if control.video {
            flags |= abi::RETRO_AV_ENABLE_VIDEO;
        }
        if control.audio {
            flags |= abi::RETRO_AV_ENABLE_AUDIO;
        }
        if !control.audio && control.audio_never_needed {
            flags |= abi::RETRO_AV_ENABLE_HARD_DISABLE_AUDIO;
        }
    } else {
        flags |= abi::RETRO_AV_ENABLE_VIDEO | abi::RETRO_AV_ENABLE_AUDIO;
    }
    if ctx.state != StateContext::File {
        flags |= abi::RETRO_AV_ENABLE_FAST_SAVESTATES;
    }
    flags
}

unsafe extern "C" fn environment(command: u32, data: *mut c_void) -> bool {
    callback(false, |ctx| {
        if ctx.config.decline_environment {
            return false;
        }
        if command == abi::RETRO_ENVIRONMENT_SET_HW_RENDER {
            // SAFETY: a non-null payload is the published hardware render request.
            if let Some(request) = unsafe { data.cast::<abi::HwRenderCallback>().as_ref() } {
                ctx.hw_render_requested = Some(frontend::hardware_name(*request));
            }
            return false;
        }
        // The visibility callback runs outside retro_run. It may read options
        // and rebuild the menu from the core's current settings.
        let menu_call = ctx.updating_option_display
            && matches!(
                command,
                abi::RETRO_ENVIRONMENT_GET_VARIABLE
                    | abi::RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION
                    | abi::RETRO_ENVIRONMENT_SET_VARIABLES
                    | abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS
                    | abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_INTL
                    | abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2
                    | abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2_INTL
            );
        if !menu_call && !abi::classify(command).is_some_and(|row| row.accepts(ctx.phase)) {
            ctx.note(Diagnostic::Environment {
                command,
                phase: ctx.phase,
            });
            return false;
        }
        // SAFETY: the trusted core supplies the published payload type and
        // access for each command. dispatch handles nullable payloads.
        unsafe { dispatch(ctx, command, data) }
    })
}

#[allow(clippy::too_many_lines)] // One match over the supported ABI commands.
unsafe fn dispatch(ctx: &mut Callbacks, command: u32, data: *mut c_void) -> bool {
    #[allow(clippy::wildcard_imports)]
    use abi::*;
    fn write<T>(data: *mut c_void, value: T) -> bool {
        if data.is_null() {
            return false;
        }
        // SAFETY: dispatch only calls this with the ABI's output type and a
        // trusted core's writable payload for the current command.
        unsafe { data.cast::<T>().write(value) };
        true
    }

    match command {
        RETRO_ENVIRONMENT_GET_CAN_DUPE => {
            if write(data, true) {
                ctx.can_dupe = true;
                return true;
            }
            false
        }
        RETRO_ENVIRONMENT_GET_INPUT_BITMASKS => !ctx.config.disable_input_bitmask,
        RETRO_ENVIRONMENT_GET_INPUT_MAX_USERS => write(data, PORT_COUNT),
        RETRO_ENVIRONMENT_GET_JIT_CAPABLE => write(data, false),
        RETRO_ENVIRONMENT_GET_FASTFORWARDING => write(data, ctx.fastforwarding()),
        RETRO_ENVIRONMENT_GET_INPUT_DEVICE_CAPABILITIES => write(data, input::CAPABILITIES),
        RETRO_ENVIRONMENT_GET_LIBRETRO_PATH => write(data, ctx.library_path.as_ptr()),
        RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY
        | RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY
        | RETRO_ENVIRONMENT_GET_CORE_ASSETS_DIRECTORY => {
            let path = match command {
                RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY => &ctx.config.system_directory,
                RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY => &ctx.config.save_directory,
                _ => &ctx.config.assets_directory,
            };
            write(
                data,
                path.as_ref().map_or(ptr::null(), |path| path.as_ptr()),
            )
        }
        RETRO_ENVIRONMENT_GET_LANGUAGE => write(data, RETRO_LANGUAGE_ENGLISH),
        RETRO_ENVIRONMENT_GET_AUDIO_VIDEO_ENABLE => data.is_null() || write(data, av_flags(ctx)),
        RETRO_ENVIRONMENT_GET_SAVESTATE_CONTEXT => {
            data.is_null() || write(data, state_context(ctx.state))
        }
        RETRO_ENVIRONMENT_SHUTDOWN => {
            ctx.shutdown = true;
            true
        }
        RETRO_ENVIRONMENT_SET_VARIABLES
        | RETRO_ENVIRONMENT_SET_CORE_OPTIONS
        | RETRO_ENVIRONMENT_SET_CORE_OPTIONS_INTL
        | RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2
        | RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2_INTL => {
            // SAFETY: the core lends the selected version's registration, or null.
            unsafe { register_options(ctx, command, data) }
        }
        RETRO_ENVIRONMENT_SET_CORE_OPTIONS_UPDATE_DISPLAY_CALLBACK => {
            // SAFETY: the core lends a readable callback table, or null to unset it.
            ctx.option_display.callback =
                unsafe { data.cast::<CoreOptionsUpdateDisplayCallback>().as_ref() }
                    .and_then(|table| table.callback);
            true
        }
        RETRO_ENVIRONMENT_SET_VARIABLE if data.is_null() => true,
        RETRO_ENVIRONMENT_GET_VARIABLE => {
            // SAFETY: the nullable payload is a writable variable with an input key.
            if let Some(variable) = unsafe { data.cast::<Variable>().as_mut() } {
                let key = string(variable.key);
                variable.value = ctx
                    .config
                    .variables
                    .get(&key)
                    .or_else(|| ctx.option_defaults.get(&key))
                    .map_or(ptr::null(), |value| value.as_ptr());
            }
            true
        }
        _ if data.is_null() => false,
        RETRO_ENVIRONMENT_SET_SERIALIZATION_QUIRKS => {
            // SAFETY: the command lends a writable 64-bit flag word.
            let flags = unsafe { &mut *data.cast::<u64>() };
            ctx.quirks = SerializationQuirks::from_bits(*flags);
            *flags = ctx.quirks.to_bits();
            if ctx.quirks.core_variable_size {
                *flags |= RETRO_SERIALIZATION_QUIRK_FRONT_VARIABLE_SIZE;
            }
            true
        }
        RETRO_ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY => {
            // SAFETY: this command lends one option visibility record.
            let display = unsafe { &*data.cast::<CoreOptionDisplay>() };
            if display.key.is_null() {
                return false;
            }
            ctx.option_visibility
                .insert(string(display.key), display.visible);
            true
        }
        RETRO_ENVIRONMENT_SET_VARIABLE => {
            // SAFETY: the command lends one variable with two C strings.
            let variable = unsafe { &*data.cast::<Variable>() };
            if variable.key.is_null() || variable.value.is_null() {
                return false;
            }
            // SAFETY: both checked pointers name NUL-terminated strings for this call.
            let (key, value) =
                unsafe { (CStr::from_ptr(variable.key), CStr::from_ptr(variable.value)) };
            let Ok(key) = key.to_str() else { return false };
            !key.is_empty()
                && !value.is_empty()
                && ctx.set_variable(key.to_owned(), value.to_owned())
        }
        RETRO_ENVIRONMENT_SET_KEYBOARD_CALLBACK => {
            // SAFETY: the core lends a readable callback table.
            ctx.keyboard = unsafe { data.cast::<KeyboardCallback>().read() }.callback;
            true
        }
        RETRO_ENVIRONMENT_SET_ROTATION => {
            // SAFETY: the core lends a readable C unsigned integer.
            let rotation = unsafe { data.cast::<u32>().read() };
            if rotation > 3 {
                return false;
            }
            ctx.rotation = rotation;
            true
        }
        RETRO_ENVIRONMENT_SET_PERFORMANCE_LEVEL => {
            // SAFETY: the core lends a readable C unsigned integer.
            ctx.performance_level = Some(unsafe { data.cast::<u32>().read() });
            true
        }
        RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE => write(
            data,
            RumbleInterface {
                set_rumble_state: Some(frontend::set_rumble_state),
            },
        ),
        RETRO_ENVIRONMENT_GET_LED_INTERFACE => write(
            data,
            LedInterface {
                set_led_state: Some(frontend::set_led_state),
            },
        ),
        RETRO_ENVIRONMENT_GET_TARGET_REFRESH_RATE => {
            write(data, ctx.config.target_refresh_rate.unwrap_or(60.0))
        }
        RETRO_ENVIRONMENT_GET_TARGET_SAMPLE_RATE => {
            write(data, ctx.config.target_sample_rate.unwrap_or(48_000.0))
        }
        RETRO_ENVIRONMENT_GET_THROTTLE_STATE => write(
            data,
            ThrottleState {
                mode: ctx.config.throttle_mode,
                rate: ctx.config.throttle_rate,
            },
        ),
        RETRO_ENVIRONMENT_SET_FASTFORWARDING_OVERRIDE => {
            // SAFETY: the core lends a readable override record.
            ctx.fastforward_override =
                Some(unsafe { data.cast::<FastForwardingOverride>().read() });
            true
        }
        RETRO_ENVIRONMENT_SET_AUDIO_BUFFER_STATUS_CALLBACK => {
            // SAFETY: the core lends a readable callback table.
            ctx.audio_buffer_status = unsafe { data.cast::<AudioBufferStatusCallback>().read() };
            true
        }
        RETRO_ENVIRONMENT_SET_MINIMUM_AUDIO_LATENCY => {
            // SAFETY: the core lends a readable C unsigned integer.
            ctx.min_audio_latency_ms = unsafe { data.cast::<u32>().read() };
            true
        }
        RETRO_ENVIRONMENT_GET_USERNAME => write(
            data,
            ctx.config.username.as_deref().unwrap_or(c"Player").as_ptr(),
        ),
        RETRO_ENVIRONMENT_SET_FRAME_TIME_CALLBACK => {
            // SAFETY: the core lends a readable callback table.
            ctx.frame_time = unsafe { data.cast::<FrameTimeCallback>().read() };
            true
        }
        RETRO_ENVIRONMENT_GET_PERF_INTERFACE => write(data, frontend::PERF),
        RETRO_ENVIRONMENT_GET_VFS_INTERFACE => {
            // SAFETY: the command lends a writable negotiation structure.
            let info = unsafe { &mut *data.cast::<VfsInterfaceInfo>() };
            if info.required_interface_version > 3 {
                return false;
            }
            info.required_interface_version = 3;
            info.iface = ptr::from_ref(&vfs::INTERFACE).cast_mut();
            true
        }
        RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION => write(data, 2u32),
        RETRO_ENVIRONMENT_GET_LOG_INTERFACE => ctx
            .config
            .log
            .is_some_and(|log| write(data, LogCallback { log: Some(log) })),
        RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE => {
            write(data, std::mem::take(&mut ctx.variables_changed))
        }
        RETRO_ENVIRONMENT_SET_CONTROLLER_INFO => {
            // SAFETY: the trusted core supplies a terminated array.
            unsafe { ctx.registration.controllers(data.cast()) };
            true
        }
        RETRO_ENVIRONMENT_SET_SUBSYSTEM_INFO => {
            // SAFETY: the core supplies a terminated table with counted subtables.
            unsafe { ctx.registration.subsystems(data.cast()) }
        }
        RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS => {
            // SAFETY: the trusted core supplies a terminated array.
            unsafe { ctx.registration.inputs(data.cast()) };
            true
        }
        RETRO_ENVIRONMENT_SET_CONTENT_INFO_OVERRIDE => {
            let mut rows = data.cast::<ContentInfoOverride>();
            loop {
                // SAFETY: the trusted core supplies a terminated table.
                let row = unsafe { &*rows };
                if row.extensions.is_null() {
                    break;
                }
                for ext in string(row.extensions).split('|') {
                    ctx.content_overrides
                        .entry(ext.to_ascii_lowercase())
                        .or_insert(row.need_fullpath);
                }
                // SAFETY: a non-terminating row is followed by another row.
                rows = unsafe { rows.add(1) };
            }
            true
        }
        RETRO_ENVIRONMENT_GET_GAME_INFO_EXT => {
            !ctx.extended_game.is_null() && write(data, ctx.extended_game)
        }
        RETRO_ENVIRONMENT_GET_DISK_CONTROL_INTERFACE_VERSION
        | RETRO_ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION => write(data, 1u32),
        RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE => {
            // SAFETY: the core lends a readable v0 callback table.
            let disk = unsafe { data.cast::<DiskControlCallback>().read() };
            ctx.disk = Some(DiskControlExtCallback {
                set_eject_state: disk.set_eject_state,
                get_eject_state: disk.get_eject_state,
                get_image_index: disk.get_image_index,
                set_image_index: disk.set_image_index,
                get_num_images: disk.get_num_images,
                replace_image_index: disk.replace_image_index,
                add_image_index: disk.add_image_index,
                ..DiskControlExtCallback::default()
            });
            true
        }
        RETRO_ENVIRONMENT_SET_DISK_CONTROL_EXT_INTERFACE => {
            // SAFETY: the core lends a readable v1 callback table.
            ctx.disk = Some(unsafe { data.cast::<DiskControlExtCallback>().read() });
            true
        }
        RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME => {
            // SAFETY: the non-null payload is a readable C boolean. It is
            // read as a byte, so a value other than 0 or 1 is not UB here.
            ctx.no_game = unsafe { data.cast::<u8>().read() } != 0;
            true
        }
        RETRO_ENVIRONMENT_SET_SUPPORT_ACHIEVEMENTS => {
            // SAFETY: the non-null payload is a readable C boolean. Reading
            // as a byte avoids UB for out-of-range values from foreign cores.
            ctx.support_achievements = Some(unsafe { data.cast::<u8>().read() } != 0);
            true
        }
        RETRO_ENVIRONMENT_SET_PIXEL_FORMAT => {
            // SAFETY: the non-null payload is a readable C pixel format enum.
            let requested = match unsafe { data.cast::<c_int>().read() } {
                RETRO_PIXEL_FORMAT_0RGB1555 => PixelFormat::Rgb1555,
                RETRO_PIXEL_FORMAT_RGB565 => PixelFormat::Rgb565,
                RETRO_PIXEL_FORMAT_XRGB8888 => PixelFormat::Xrgb8888,
                _ => return false,
            };
            let limited = match ctx.config.pixel_format_limit {
                None | Some(PixelFormat::Xrgb8888) => false,
                Some(PixelFormat::Rgb565) => requested == PixelFormat::Xrgb8888,
                Some(PixelFormat::Rgb1555) => requested != PixelFormat::Rgb1555,
            };
            if !limited {
                ctx.format = requested;
            }
            !limited
        }
        RETRO_ENVIRONMENT_SET_GEOMETRY => {
            // SAFETY: the non-null payload points to a readable retro_game_geometry.
            let request = unsafe { data.cast::<GameGeometry>().read() };
            ctx.av
                .as_mut()
                .is_some_and(|av| geometry(request, av).is_some())
        }
        RETRO_ENVIRONMENT_SET_MESSAGE => {
            // SAFETY: the core lends a legacy message and its text.
            let raw = unsafe { data.cast::<LegacyMessage>().read() };
            frontend::queue_message(
                ctx,
                Message {
                    text: string(raw.msg),
                    duration: frontend::duration_ms(raw.frames, ctx.av),
                    priority: 0,
                    level: 1,
                    target: RETRO_MESSAGE_TARGET_OSD,
                    kind: RETRO_MESSAGE_TYPE_NOTIFICATION,
                    progress: -1,
                },
            );
            true
        }
        RETRO_ENVIRONMENT_SET_MESSAGE_EXT => {
            // SAFETY: the non-null payload is a readable retro_message_ext
            // whose string lives for the call. Its enum members are read as
            // the integers they are.
            let raw = unsafe { data.cast::<MessageExt>().read() };
            frontend::queue_message(
                ctx,
                Message {
                    text: string(raw.msg),
                    duration: raw.duration,
                    priority: raw.priority,
                    level: raw.level.0,
                    target: raw.target.0,
                    kind: raw.kind.0,
                    progress: raw.progress,
                },
            );
            true
        }
        RETRO_ENVIRONMENT_SET_MEMORY_MAPS => {
            // SAFETY: the non-null payload is a readable retro_memory_map
            // whose array and strings live for the call; they are copied.
            let map = unsafe { data.cast::<MemoryMap>().read() };
            let count = map.num_descriptors as usize;
            if count != 0 && map.descriptors.is_null() {
                return false;
            }
            let descriptors = if count == 0 {
                &[][..]
            } else {
                // SAFETY: checked non-null; the core lends `count` entries.
                unsafe { std::slice::from_raw_parts(map.descriptors, count) }
            };
            ctx.memory_map = Some(
                descriptors
                    .iter()
                    .map(|raw| MemoryRegion {
                        flags: raw.flags,
                        ptr: raw.ptr as usize,
                        offset: raw.offset,
                        start: raw.start,
                        select: raw.select,
                        disconnect: raw.disconnect,
                        len: raw.len,
                        addrspace: string(raw.addrspace),
                    })
                    .collect(),
            );
            true
        }
        RETRO_ENVIRONMENT_SET_PROC_ADDRESS_CALLBACK => {
            // SAFETY: the non-null payload is a readable interface. The
            // header asks the frontend to keep its own copy.
            let interface = unsafe { data.cast::<GetProcAddressInterface>().read() };
            ctx.proc_address = interface.get_proc_address;
            ctx.proc_address.is_some()
        }
        RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO => {
            // SAFETY: the non-null payload points to a readable retro_system_av_info.
            let request = unsafe { data.cast::<SystemAvInfo>().read() };
            let Some(av) = av_info(request) else {
                return false;
            };
            ctx.av = Some(av);
            true
        }
        _ => false,
    }
}

unsafe fn register_options(ctx: &mut Callbacks, command: u32, data: *mut c_void) -> bool {
    // SAFETY: each command borrows the corresponding ABI table from the core.
    unsafe {
        match command {
            abi::RETRO_ENVIRONMENT_SET_VARIABLES => ctx.registration.options_v0(data.cast()),
            abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS => ctx.registration.options_v1(data.cast()),
            abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_INTL => {
                let us = data
                    .cast::<abi::CoreOptionsIntl>()
                    .as_ref()
                    .map_or(ptr::null(), |row| row.us.cast_const());
                ctx.registration.options_v1(us);
            }
            abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2 => ctx.registration.options(data.cast()),
            abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2_INTL => {
                let us = data
                    .cast::<abi::CoreOptionsV2Intl>()
                    .as_ref()
                    .map_or(ptr::null(), |row| row.us.cast_const());
                ctx.registration.options(us);
            }
            _ => return false,
        }
    }
    ctx.rebuild_option_defaults();
    !matches!(
        command,
        abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2
            | abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2_INTL
    ) || !ctx.config.options_without_categories
}

unsafe extern "C" fn video(data: *const c_void, width: u32, height: u32, pitch: usize) {
    callback((), |ctx| {
        let Some(control) = ctx.control else { return };
        ctx.video_calls = ctx.video_calls.saturating_add(1);
        if !control.video {
            return;
        }
        ctx.picture = Picture::Absent;
        if data.is_null() {
            if ctx.can_dupe {
                ctx.picture = Picture::Duplicate;
            } else {
                ctx.note(Diagnostic::UnexpectedDuplicate);
            }
            return;
        }
        if data == abi::RETRO_HW_FRAME_BUFFER_VALID {
            ctx.note(Diagnostic::UnsupportedHardwareFrame);
            return;
        }
        let av = ctx.av.expect("AV info before run");
        let bpp = if ctx.format == PixelFormat::Xrgb8888 {
            4
        } else {
            2
        };
        let row_bytes = (width as usize).saturating_mul(bpp);
        let len = pitch.saturating_mul(height as usize);
        if width == 0
            || height == 0
            || width > av.max_width
            || height > av.max_height
            || pitch < row_bytes
            || u32::try_from(pitch).is_err()
            || len > isize::MAX as usize
        {
            ctx.note(Diagnostic::InvalidFrame);
            return;
        }
        ctx.pixels.clear();
        if ctx.pixels.try_reserve(len).is_err() {
            ctx.note(Diagnostic::InvalidFrame);
            return;
        }
        ctx.pixels.resize(len, 0);
        for (row, target) in ctx.pixels.chunks_exact_mut(pitch).enumerate() {
            // SAFETY: libretro lends the visible bytes of each row during
            // this callback. The row extent was checked above; padding is
            // left zero and need not be initialized by the core.
            unsafe {
                ptr::copy_nonoverlapping(
                    data.cast::<u8>().add(row * pitch),
                    target.as_mut_ptr(),
                    row_bytes,
                );
            }
        }
        ctx.picture = Picture::Software {
            width,
            height,
            pitch: u32::try_from(pitch).unwrap_or_default(),
            aspect: av.aspect,
        };
    });
}

unsafe extern "C" fn audio_sample(left: i16, right: i16) {
    callback((), |ctx| {
        if let Some(control) = ctx.control {
            ctx.begin_audio(1, 1);
            if control.audio {
                ctx.pcm.push([left, right]);
            }
        }
    });
}

unsafe extern "C" fn audio_batch(data: *const i16, frames: usize) -> usize {
    callback(0, |ctx| {
        let Some(control) = ctx.control else { return 0 };
        let accepted = match ctx.config.audio {
            AudioMode::Batch => frames,
            AudioMode::OneAtATime => frames.min(1),
            AudioMode::ShortThenZero if ctx.audio_stats.calls == 0 => frames / 2,
            _ => 0,
        };
        if accepted > isize::MAX as usize / size_of::<[i16; 2]>()
            || (accepted > 0 && data.is_null())
        {
            return 0;
        }
        ctx.begin_audio(frames, accepted);
        if control.audio && accepted != 0 {
            // SAFETY: the core lends frames initialized stereo pairs for this
            // callback. The accepted prefix is non-null and fits a Rust slice.
            let samples = unsafe { std::slice::from_raw_parts(data.cast::<[i16; 2]>(), accepted) };
            ctx.pcm.extend_from_slice(samples);
        }
        accepted
    })
}

unsafe extern "C" fn input_poll() {
    callback((), |ctx| {
        if ctx.control.is_some() {
            if ctx.input_stats.polls == 0 {
                ctx.latched_input = ctx.pending_input;
                ctx.pending_input
                    .iter_mut()
                    .for_each(PortInput::clear_motion);
            }
            ctx.input_stats.polls += 1;
        }
    });
}

unsafe extern "C" fn input_state(port: u32, device: u32, index: u32, id: u32) -> i16 {
    callback(0, |ctx| {
        let port = port as usize;
        if ctx.control.is_none() || ctx.input_stats.polls == 0 || port >= PORTS {
            return 0;
        }
        let device = device & 0xff;
        let input = ctx.latched_input[port];
        if device != abi::RETRO_DEVICE_JOYPAD {
            return ctx
                .av
                .map_or(0, |av| input.read(device, index, id, av, ctx.menacer[port]));
        }
        if index != 0
            || !matches!(
                ctx.devices[port] & 0xff,
                abi::RETRO_DEVICE_JOYPAD | abi::RETRO_DEVICE_ANALOG
            )
        {
            return 0;
        }
        if id == abi::RETRO_DEVICE_ID_JOYPAD_MASK {
            ctx.input_stats.mask_reads += 1;
            i16::from_ne_bytes(input.pad.to_ne_bytes())
        } else {
            ctx.input_stats.button_reads += 1;
            i16::from(input.pad.checked_shr(id).unwrap_or_default() & 1 != 0)
        }
    })
}

macro_rules! core_functions {
    ($($name:ident: $ty:ident),* $(,)?) => {
        struct Functions { $($name: abi::$ty,)* }
        impl Functions {
            fn load(library: &Library) -> Result<Self, LoadError> {
                Ok(Self {
                    $($name: {
                        const NAME: &str = concat!("retro_", stringify!($name));
                        // SAFETY: the trusted library exports this name with
                        // the published libretro function type. The session
                        // owns the library for the lifetime of the table.
                        *unsafe { library.get::<abi::$ty>(NAME.as_bytes()) }
                            .map_err(|error| LoadError::Symbol(NAME, error))?
                    },)*
                })
            }
        }
    };
}

core_functions! {
    api_version: ApiVersion,
    get_system_info: GetSystemInfo,
    set_environment: SetEnvironment,
    set_video_refresh: SetVideoRefresh,
    set_audio_sample: SetAudioSample,
    set_audio_sample_batch: SetAudioSampleBatch,
    set_input_poll: SetInputPoll,
    set_input_state: SetInputState,
    init: Init,
    load_game: LoadGame,
    get_system_av_info: GetSystemAvInfo,
    set_controller_port_device: SetControllerPortDevice,
    run: Run,
    get_memory_data: GetMemoryData,
    get_memory_size: GetMemorySize,
    serialize_size: SerializeSize,
    serialize: Serialize,
    unserialize: Unserialize,
    cheat_reset: CheatReset,
    cheat_set: CheatSet,
    reset: Reset,
    unload_game: UnloadGame,
    deinit: Deinit,
}

static IMAGES: LazyLock<Mutex<HashSet<usize>>> = LazyLock::new(Mutex::default);

struct ImageLease(usize);

impl ImageLease {
    fn acquire(functions: &Functions) -> Result<Self, LoadError> {
        let key = functions.run as usize;
        let mut images = IMAGES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !images.insert(key) {
            return Err(LoadError::ImageInUse);
        }
        Ok(Self(key))
    }
}

impl Drop for ImageLease {
    fn drop(&mut self) {
        IMAGES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.0);
    }
}

#[derive(Clone, Copy)]
enum Lifecycle {
    New,
    Initialized,
    Loaded,
}

/// One software core per loaded library image. All entry points and
/// callbacks run on the thread that opened the session.
///
/// PCM indices count delivered samples for this host session. Serialized
/// libretro state is opaque and carries no frontend delivery position.
pub struct LibretroSession {
    functions: Functions,
    lifecycle: Lifecycle,
    callbacks: RefCell<Callbacks>,
    info: CoreInfo,
    registration: Registration,
    selected: BTreeMap<String, String>,
    content: Content,
    pcm_index: u64,
    frame_index: u64,
    initial_state_size: Option<usize>,
    levels: Vec<Level>,
    memory: Vec<MemoryDescriptor>,
    _library: Library,
    _image: ImageLease,
    _thread: PhantomData<Rc<()>>,
}

fn string(ptr: *const std::ffi::c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: non-null system info strings are NUL-terminated and live
    // until the library is unloaded.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

fn read_system_info(
    api_version: abi::ApiVersion,
    get_system_info: abi::GetSystemInfo,
) -> Result<(CoreInfo, bool), LoadError> {
    // SAFETY: the live trusted library supplies the libretro entry point.
    let version = unsafe { api_version() };
    if version != abi::RETRO_API_VERSION {
        return Err(LoadError::Version(version));
    }
    let mut raw = abi::SystemInfo {
        library_name: ptr::null(),
        library_version: ptr::null(),
        valid_extensions: ptr::null(),
        need_fullpath: false,
        block_extract: false,
    };
    // SAFETY: raw is writable for the duration of this call.
    unsafe { get_system_info(&raw mut raw) };
    let info = CoreInfo {
        name: string(raw.library_name),
        version: string(raw.library_version),
        build_id: String::new(),
        systems: Vec::new(),
        content_types: string(raw.valid_extensions)
            .split('|')
            .filter(|extension| !extension.is_empty())
            .map(str::to_owned)
            .collect(),
    };
    Ok((info, raw.need_fullpath))
}

const API_VERSION_SYMBOL: &str = "retro_api_version";
const SYSTEM_INFO_SYMBOL: &str = "retro_get_system_info";

/// Reads core metadata without initializing a session or loading content.
///
/// # Safety
/// The caller must trust the library as native code. Its metadata functions
/// must follow the libretro signatures and supply valid strings.
///
/// # Errors
/// Returns path, library, symbol, or API version errors from the probe.
pub unsafe fn probe_info(path: &Path) -> Result<CoreInfo, LoadError> {
    let path = path.canonicalize().map_err(LoadError::Path)?;
    // SAFETY: the caller accepts loading the trusted native library.
    let library = unsafe { Library::new(path) }.map_err(LoadError::Library)?;
    // SAFETY: the trusted library exports this symbol at its ABI type.
    let api = unsafe { library.get::<abi::ApiVersion>(API_VERSION_SYMBOL.as_bytes()) }
        .map_err(|error| LoadError::Symbol(API_VERSION_SYMBOL, error))?;
    // SAFETY: the trusted library exports this symbol at its ABI type.
    let info = unsafe { library.get::<abi::GetSystemInfo>(SYSTEM_INFO_SYMBOL.as_bytes()) }
        .map_err(|error| LoadError::Symbol(SYSTEM_INFO_SYMBOL, error))?;
    read_system_info(*api, *info).map(|(info, _)| info)
}

impl LibretroSession {
    /// Opens a dynamic core, installs callbacks, and loads the content.
    ///
    /// # Safety
    /// The caller must trust the library as native code. It must honor the
    /// published libretro ABI, including callback argument and pointer
    /// validity, string lifetimes, and synchronous, same-thread callbacks.
    ///
    /// # Errors
    /// Returns the failed load step or unsupported content requirement.
    pub unsafe fn load(
        path: &Path,
        content: Content,
        config: HostConfig,
    ) -> Result<Self, LoadError> {
        let path = path.canonicalize().map_err(LoadError::Path)?;
        let c_path = CString::new(path.as_os_str().as_encoded_bytes())
            .map_err(|_| LoadError::PathContainsNul)?;
        // SAFETY: the caller accepts the library and its initialization code.
        let library = unsafe { Library::new(path) }.map_err(LoadError::Library)?;
        let functions = Functions::load(&library)?;
        let image = ImageLease::acquire(&functions)?;
        let (info, need_fullpath) =
            read_system_info(functions.api_version, functions.get_system_info)?;
        let mut session = Self {
            functions,
            lifecycle: Lifecycle::New,
            callbacks: RefCell::new(Callbacks::new(config, c_path)),
            info,
            registration: Registration::default(),
            selected: BTreeMap::new(),
            content,
            pcm_index: 0,
            frame_index: 0,
            initial_state_size: None,
            levels: Vec::new(),
            memory: Vec::new(),
            _library: library,
            _image: image,
            _thread: PhantomData,
        };
        // SAFETY: the table stays live and handlers use the ABI signatures.
        unsafe { session.boot(need_fullpath)? };
        let ctx = session.callbacks.get_mut();
        session.registration = ctx.registration.clone();
        ctx.option_schema_changed = false;
        let _ = session.refresh_option_display();
        // Remember the first nonzero size once the core is ready. Some cores
        // report zero until they have run, so a failed query stays retryable.
        let initial_context = if session.serialization_quirks().single_session {
            StateContext::SameInstance
        } else {
            StateContext::File
        };
        let _ = session.state_size(initial_context);
        session
            .levels
            .clone_from(&session.callbacks.get_mut().levels);
        session.memory = session.memory_descriptors();
        Ok(session)
    }

    unsafe fn boot(&mut self, need_fullpath: bool) -> Result<(), LoadError> {
        let mode = self.callbacks.get_mut().config.audio;
        let sample = matches!(mode, AudioMode::Batch | AudioMode::SingleSample);
        let batch = mode != AudioMode::SingleSample;
        let functions = &self.functions;
        in_core(&self.callbacks, abi::Phase::Register, || {
            // SAFETY: all handlers have the ABI signatures. A core chooses
            // one of the audio callbacks offered by this host mode.
            unsafe {
                (functions.set_environment)(Some(environment));
                (functions.set_video_refresh)(Some(video));
                (functions.set_audio_sample)(sample.then_some(audio_sample));
                (functions.set_audio_sample_batch)(batch.then_some(audio_batch));
                (functions.set_input_poll)(Some(input_poll));
                (functions.set_input_state)(Some(input_state));
            }
        });
        in_core(&self.callbacks, abi::Phase::Init, || {
            // SAFETY: all callbacks have been installed.
            unsafe { (functions.init)() };
        });
        self.lifecycle = Lifecycle::Initialized;
        let mut game = self.content.info();
        let path = game
            .as_ref()
            .and_then(|entry| (!entry.path.is_null()).then(|| string(entry.path)));
        let path = path.as_deref().map(Path::new);
        let extension = path
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase);
        let overrides = &self.callbacks.get_mut().content_overrides;
        let need_fullpath = extension
            .as_ref()
            .and_then(|ext| overrides.get(ext))
            .copied()
            .unwrap_or(need_fullpath);
        match &self.content {
            Content::NoGame if !self.callbacks.get_mut().no_game => {
                return Err(LoadError::NoGameUnsupported);
            }
            Content::Path(_) if !need_fullpath => return Err(LoadError::ContentNeedsData),
            Content::Data { path: None, .. } if need_fullpath => {
                return Err(LoadError::ContentNeedsPath);
            }
            _ => {}
        }
        if let Some(game) = game.as_mut().filter(|_| need_fullpath) {
            game.data = ptr::null();
            game.size = 0;
        }
        let ext = extension.and_then(|ext| CString::new(ext).ok());
        let stem = path
            .and_then(Path::file_stem)
            .and_then(|s| CString::new(s.as_encoded_bytes()).ok());
        let dir = path
            .and_then(Path::parent)
            .and_then(|s| CString::new(s.as_os_str().as_encoded_bytes()).ok());
        let extended = game.as_ref().map(|game| abi::GameInfoExt {
            full_path: game.path,
            ext: ext.as_ref().map_or(ptr::null(), |ext| ext.as_ptr()),
            name: stem.as_ref().map_or(ptr::null(), |stem| stem.as_ptr()),
            dir: dir.as_ref().map_or(ptr::null(), |dir| dir.as_ptr()),
            meta: game.meta,
            data: game.data,
            size: game.size,
            ..abi::GameInfoExt::default()
        });
        self.callbacks.get_mut().extended_game =
            extended.as_ref().map_or(ptr::null(), ptr::from_ref);
        let loaded = in_core(&self.callbacks, abi::Phase::Load, || {
            // SAFETY: init succeeded, and game and extended backing data live
            // through the call. Content storage stays owned through unload.
            unsafe { (functions.load_game)(game.as_ref().map_or(ptr::null(), ptr::from_ref)) }
        });
        self.callbacks.get_mut().extended_game = ptr::null();
        if !loaded {
            return Err(self.callbacks.get_mut().hw_render_requested.take().map_or(
                LoadError::ContentRefused,
                LoadError::HardwareRenderUnsupported,
            ));
        }
        self.lifecycle = Lifecycle::Loaded;
        let mut raw = abi::SystemAvInfo::default();
        in_core(&self.callbacks, abi::Phase::AvInfo, || {
            // SAFETY: the core has loaded content, and raw is writable.
            unsafe { (functions.get_system_av_info)(&raw mut raw) };
        });
        self.callbacks.get_mut().av = Some(av_info(raw).ok_or(LoadError::InvalidAvInfo)?);
        let registration = &self.callbacks.get_mut().registration;
        let initial_ports = if registration.controllers_registered {
            registration
                .controllers
                .iter()
                .rposition(|devices| !devices.is_empty())
                .map_or(1, |last| last + 1)
        } else {
            2
        };
        for port in 0..u32::try_from(initial_ports).unwrap_or(PORT_COUNT) {
            self.set_port(port, abi::RETRO_DEVICE_JOYPAD);
        }
        Ok(())
    }

    #[must_use]
    pub fn serialization_quirks(&self) -> SerializationQuirks {
        self.callbacks.borrow().quirks
    }

    #[must_use]
    pub fn can_save_to_file(&mut self) -> bool {
        !self.serialization_quirks().single_session && self.state_size(StateContext::File).is_ok()
    }

    #[must_use]
    pub fn can_rewind(&mut self) -> bool {
        self.state_size(StateContext::SameInstance).is_ok()
    }

    #[must_use]
    pub fn rewind_inexact(&self) -> bool {
        self.serialization_quirks().incomplete
    }

    #[must_use]
    pub fn can_run_ahead(&mut self) -> bool {
        !self.rewind_inexact() && self.can_rewind()
    }

    #[must_use]
    pub fn is_option_visible(&self, key: &str) -> bool {
        self.callbacks
            .borrow()
            .option_visibility
            .get(key)
            .copied()
            .unwrap_or(true)
    }

    /// Asks the core to recompute dynamic option visibility.
    pub fn refresh_option_display(&mut self) -> bool {
        let callback = self.callbacks.get_mut().option_display.callback;
        let changed = callback.is_some_and(|callback| {
            self.callbacks.get_mut().updating_option_display = true;
            // SAFETY: the callback belongs to the loaded image and runs between frames.
            let changed = in_core(&self.callbacks, abi::Phase::Ready, || unsafe { callback() });
            self.callbacks.get_mut().updating_option_display = false;
            changed
        });
        self.sync_options();
        changed
    }

    fn sync_options(&mut self) {
        let ctx = self.callbacks.get_mut();
        if std::mem::take(&mut ctx.option_schema_changed) {
            self.registration
                .categories
                .clone_from(&ctx.registration.categories);
            self.registration
                .options
                .clone_from(&ctx.registration.options);
        }
        self.selected = ctx
            .config
            .variables
            .iter()
            .filter_map(|(key, value)| Some((key.clone(), value.to_str().ok()?.to_owned())))
            .collect();
    }

    /// Sets the pending stick axes for the next input latch.
    ///
    /// # Errors
    /// Returns unsupported for an out-of-range port or stick index.
    pub fn set_analog(&mut self, port: u32, index: u32, x: i16, y: i16) -> Result<(), EventError> {
        let stick = self
            .pending_port(port)?
            .analog
            .get_mut(index as usize)
            .ok_or(EventError::Unsupported)?;
        *stick = [x, y];
        Ok(())
    }

    /// Delivers a keyboard transition to the callback registered by the core.
    pub fn send_key(&mut self, down: bool, keycode: u32, character: u32, modifiers: u16) -> bool {
        let Some(callback) = self.callbacks.get_mut().keyboard else {
            return false;
        };
        in_core(&self.callbacks, abi::Phase::Ready, || {
            // SAFETY: the callback belongs to the loaded image and runs between frames.
            unsafe { callback(down, keycode, character, modifiers) };
        });
        true
    }

    /// Sets one libretro pointer sample in normalized screen coordinates.
    ///
    /// # Errors
    /// Returns unsupported for an out-of-range port.
    pub fn set_pointer(
        &mut self,
        port: u32,
        x: i16,
        y: i16,
        pressed: bool,
    ) -> Result<(), EventError> {
        self.pending_port(port)?.pointer = Some(Pointer { x, y, pressed });
        Ok(())
    }

    fn pending_port(&mut self, port: u32) -> Result<&mut PortInput, EventError> {
        self.callbacks
            .get_mut()
            .pending_input
            .get_mut(port as usize)
            .ok_or(EventError::Unsupported)
    }

    #[must_use]
    pub fn rotation(&self) -> u32 {
        self.callbacks.borrow().rotation
    }

    #[must_use]
    pub fn led_state(&self, led: i32) -> i32 {
        self.callbacks
            .borrow()
            .leds
            .get(&led)
            .copied()
            .unwrap_or_default()
    }

    #[must_use]
    pub fn performance_level(&self) -> Option<u32> {
        self.callbacks.borrow().performance_level
    }

    #[must_use]
    pub fn subsystems(&self) -> &[SubsystemDescription] {
        &self.registration.subsystems
    }

    #[must_use]
    pub fn disc_label(&self, index: u32) -> Option<String> {
        let get = self.callbacks.borrow().disk?.get_image_label?;
        self.disc_text(index, get)
    }

    #[must_use]
    pub fn disc_path(&self, index: u32) -> Option<String> {
        let get = self.callbacks.borrow().disk?.get_image_path?;
        self.disc_text(index, get)
    }

    fn disc_text(
        &self,
        index: u32,
        get: unsafe extern "C" fn(u32, *mut c_char, usize) -> bool,
    ) -> Option<String> {
        let mut buffer = vec![0_u8; 4096];
        let success = in_core(&self.callbacks, abi::Phase::Ready, || {
            // SAFETY: the callback belongs to the loaded image and buffer is writable.
            unsafe { get(index, buffer.as_mut_ptr().cast(), buffer.len()) }
        });
        if !success {
            return None;
        }
        let text = CStr::from_bytes_until_nul(&buffer).ok()?;
        Some(text.to_string_lossy().into_owned())
    }

    #[must_use]
    pub fn diagnostics(&self) -> std::cell::Ref<'_, [Diagnostic]> {
        std::cell::Ref::map(self.callbacks.borrow(), |ctx| ctx.diagnostics.as_slice())
    }

    #[must_use]
    pub fn audio_stats(&self) -> AudioStats {
        self.callbacks.borrow().audio_stats
    }

    #[must_use]
    pub fn input_stats(&self) -> InputStats {
        self.callbacks.borrow().input_stats
    }

    #[must_use]
    pub fn video_calls(&self) -> usize {
        self.callbacks.borrow().video_calls
    }

    /// For comparisons, return [`VideoOut::None`] unless a run delivered
    /// exactly one valid software picture or a negotiated duplicate. Normal
    /// playback can keep showing the previous picture after a bad callback.
    pub fn require_video(&mut self) {
        self.callbacks.get_mut().require_video = true;
    }

    #[must_use]
    pub fn input_descriptions(&self) -> &[InputDescription] {
        &self.registration.inputs
    }

    #[must_use]
    pub fn shutdown_requested(&self) -> bool {
        self.callbacks.borrow().shutdown
    }

    /// Every legacy or extended message since the library was opened.
    #[must_use]
    pub fn messages(&self) -> Vec<Message> {
        self.callbacks.borrow().messages.clone()
    }

    /// The value passed to `RETRO_ENVIRONMENT_SET_SUPPORT_ACHIEVEMENTS`, if called.
    #[must_use]
    pub fn support_achievements(&self) -> Option<bool> {
        self.callbacks.borrow().support_achievements
    }

    /// The `SET_MEMORY_MAPS` listing, if the core set one.
    #[must_use]
    pub fn memory_map(&self) -> Option<Vec<MemoryRegion>> {
        self.callbacks.borrow().memory_map.clone()
    }

    /// Read-only snapshot of the core's published `SET_MEMORY_MAPS` descriptors
    /// (empty if the core did not publish a map).
    #[must_use]
    pub fn memory_map_snapshot(&self) -> Vec<MemoryRegion> {
        self.callbacks
            .borrow()
            .memory_map
            .clone()
            .unwrap_or_default()
    }

    /// Borrowed zero-copy view of the core's published `SET_MEMORY_MAPS`
    /// descriptors plus raw `SYSTEM_RAM` and `SAVE_RAM` buffers between runs.
    #[must_use]
    pub fn hosted_memory_view(&mut self) -> crate::HostedMemoryView<'_> {
        unsafe fn memory_bytes<'a>(data: *mut std::ffi::c_void, size: usize) -> &'a [u8] {
            if data.is_null() || size == 0 || isize::try_from(size).is_err() {
                &[]
            } else {
                // SAFETY: caller guarantees `data` names `size` initialised
                // bytes valid for `'a`.
                unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) }
            }
        }
        let (sys_ptr, sys_len, save_ptr, save_len) =
            in_core(&self.callbacks, abi::Phase::Ready, || {
                // SAFETY: content is loaded; all calls run between frames.
                unsafe {
                    (
                        (self.functions.get_memory_data)(abi::RETRO_MEMORY_SYSTEM_RAM),
                        (self.functions.get_memory_size)(abi::RETRO_MEMORY_SYSTEM_RAM),
                        (self.functions.get_memory_data)(abi::RETRO_MEMORY_SAVE_RAM),
                        (self.functions.get_memory_size)(abi::RETRO_MEMORY_SAVE_RAM),
                    )
                }
            });
        // SAFETY: the trusted core lends initialised bytes valid until unload;
        // the exclusive `&mut self` borrow ends before the next call into it.
        let system_ram = unsafe { memory_bytes(sys_ptr, sys_len) };
        // SAFETY: same lifetime guarantee as `system_ram` above.
        let save_ram = unsafe { memory_bytes(save_ptr, save_len) };
        let regions = self
            .callbacks
            .get_mut()
            .memory_map
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|raw| {
                let data = if raw.ptr == 0 || raw.len == 0 || isize::try_from(raw.len).is_err() {
                    &[][..]
                } else if let Some(address) = raw.ptr.checked_add(raw.offset) {
                    // SAFETY: a trusted core's descriptor names `len`
                    // initialised bytes from `ptr + offset`, valid until unload.
                    unsafe { std::slice::from_raw_parts(address as *const u8, raw.len) }
                } else {
                    &[][..]
                };
                crate::MemoryRegionView {
                    flags: raw.flags,
                    offset: 0,
                    start: raw.start,
                    select: raw.select,
                    disconnect: raw.disconnect,
                    len: data.len(),
                    data,
                    addrspace: raw.addrspace.as_str(),
                }
            })
            .collect();
        crate::HostedMemoryView {
            regions,
            system_ram,
            save_ram,
        }
    }

    /// Read-only snapshot of all registered core options and their active
    /// values (sorted by key, including variable overrides) so frontends can
    /// cross-check hosted cores against `rc_libretro` disallowed-option tables.
    #[must_use]
    pub fn core_options_snapshot(&self) -> Vec<(String, String)> {
        let mut snapshot: BTreeMap<String, String> = self
            .registration
            .options
            .iter()
            .map(|option| (option.key.clone(), option.default.clone()))
            .collect();
        for (key, value) in &self.callbacks.borrow().config.variables {
            if let Ok(value) = value.to_str() {
                snapshot.insert(key.clone(), value.to_owned());
            }
        }
        snapshot.into_iter().collect()
    }

    /// Check Q19 Hardcore eligibility for this hosted core and `console_id`.
    /// Frontends must layer `rc_libretro` denylist checks in addition.
    #[must_use]
    pub fn is_hardcore_eligible(
        &self,
        eligibility: &crate::HostedCoreEligibility,
        console_id: u32,
    ) -> bool {
        eligibility.is_hardcore_eligible(&self.info.name, &self.info.version, console_id)
    }

    fn memory_descriptors(&self) -> Vec<MemoryDescriptor> {
        let Some(map) = &self.callbacks.borrow().memory_map else {
            return Vec::new();
        };
        let mut spaces: Vec<&str> = Vec::new();
        map.iter()
            .map(|region| {
                let space = spaces
                    .iter()
                    .position(|name| *name == region.addrspace)
                    .unwrap_or_else(|| {
                        spaces.push(&region.addrspace);
                        spaces.len() - 1
                    });
                MemoryDescriptor {
                    space: AddressSpace(u32::try_from(space).unwrap_or(u32::MAX)),
                    start: region.start as u64,
                    len: region.len as u64,
                    read_only: region.flags & abi::RETRO_MEMDESC_CONST != 0,
                    big_endian: region.flags & abi::RETRO_MEMDESC_BIGENDIAN != 0,
                }
            })
            .collect()
    }

    /// The buffer `retro_get_memory_data` names for `id`, as wide as
    /// `retro_get_memory_size` says. The host may write through it between
    /// runs, as a frontend loading a save file or a cheat does.
    pub fn memory_data(&mut self, id: u32) -> Option<&mut [u8]> {
        let (data, size) = in_core(&self.callbacks, abi::Phase::Ready, || {
            // SAFETY: content is loaded; both calls are between runs.
            unsafe {
                (
                    (self.functions.get_memory_data)(id),
                    (self.functions.get_memory_size)(id),
                )
            }
        });
        if data.is_null() || size == 0 || size > isize::MAX as usize {
            return None;
        }
        // SAFETY: the trusted core lends `size` initialised bytes that stay
        // valid until unload. The returned borrow ends before the next call
        // into the core, which the exclusive borrow of the session enforces.
        Some(unsafe { std::slice::from_raw_parts_mut(data.cast::<u8>(), size) })
    }

    pub fn save_ram(&mut self) -> Option<&[u8]> {
        self.memory_data(abi::RETRO_MEMORY_SAVE_RAM)
            .map(|bytes| &*bytes)
    }

    pub fn load_save_ram(&mut self, bytes: &[u8]) -> bool {
        let Some(dst) = self.memory_data(abi::RETRO_MEMORY_SAVE_RAM) else {
            return false;
        };
        let len = dst.len().min(bytes.len());
        dst[..len].copy_from_slice(&bytes[..len]);
        true
    }

    pub fn cheat_reset(&mut self) {
        in_core(&self.callbacks, abi::Phase::Ready, || {
            // SAFETY: content is loaded and the call runs between frames.
            unsafe { (self.functions.cheat_reset)() };
        });
    }

    pub fn cheat_set(&mut self, index: u32, enabled: bool, code: &str) -> bool {
        let Ok(code) = CString::new(code) else {
            return false;
        };
        in_core(&self.callbacks, abi::Phase::Ready, || {
            // SAFETY: content is loaded and code lives through the call.
            unsafe { (self.functions.cheat_set)(index, enabled, code.as_ptr()) };
        });
        true
    }

    /// `top_ext_query`, resolved through the interface the core registered
    /// with `SET_PROC_ADDRESS_CALLBACK` (ADR-0006 §1.4).
    #[must_use]
    pub fn top_ext_query(&self) -> Option<abi::TopExtQuery> {
        let get = self.callbacks.borrow().proc_address?;
        // SAFETY: the interface stays valid while the library is loaded and
        // may be called at any time.
        let symbol = unsafe { get(c"top_ext_query".as_ptr()) }?;
        // SAFETY: the extension header gives this symbol `top_ext_query_t`.
        Some(unsafe { std::mem::transmute::<abi::ProcAddress, abi::TopExtQuery>(symbol) })
    }

    /// Optional basename for the frontend's profile-scoped `SAVE_RAM` storage.
    #[must_use]
    #[allow(clippy::cast_ptr_alignment)] // The extension header is the first field of the aligned table.
    pub fn save_profile_filename(&self) -> Option<String> {
        let query = self.top_ext_query()?;
        // SAFETY: the trusted core implements the advertised extension ABI.
        let header =
            unsafe { query(c"top_save_profile".as_ptr(), abi::TOP_EXT_ABI_MAJOR).as_ref() }?;
        if usize::try_from(header.size).ok()? < size_of::<abi::TopSaveProfileV1>()
            || u32::from(header.major) != abi::TOP_EXT_ABI_MAJOR
        {
            return None;
        }
        // SAFETY: the header advertises this table and size.
        let table = unsafe { &*ptr::from_ref(header).cast::<abi::TopSaveProfileV1>() };
        let mut name = ptr::null();
        let mut len = 0;
        // SAFETY: both out pointers are writable and the table is from this image.
        let result = unsafe { (table.filename?)(&raw mut name, &raw mut len) };
        if result != abi::TOP_EXT_OK || name.is_null() || len == 0 || len > 255 {
            return None;
        }
        // SAFETY: the table lends this UTF-8 string for immediate copying.
        let name =
            std::str::from_utf8(unsafe { std::slice::from_raw_parts(name.cast::<u8>(), len) })
                .ok()?;
        let path = Path::new(name);
        (path.file_name().and_then(|part| part.to_str()) == Some(name)).then(|| name.to_owned())
    }

    fn set_port(&mut self, port: u32, device: u32) {
        let ctx = self.callbacks.get_mut();
        ctx.devices[port as usize] = device;
        ctx.menacer[port as usize] = ctx.registration.controllers[port as usize]
            .iter()
            .any(|entry| entry.id == device && entry.label.eq_ignore_ascii_case("Menacer"));
        in_core(&self.callbacks, abi::Phase::Ready, || {
            // SAFETY: boot completed and the port and device are supported.
            unsafe { (self.functions.set_controller_port_device)(port, device) };
        });
    }

    fn in_state<T>(&mut self, state: StateContext, call: impl FnOnce(&Functions) -> T) -> T {
        self.callbacks.get_mut().state = state;
        let result = in_core(&self.callbacks, abi::Phase::State, || call(&self.functions));
        self.callbacks.get_mut().state = StateContext::File;
        result
    }

    /// `retro_serialize_size` as the core answers it in `state`'s context.
    ///
    /// # Errors
    /// Returns unsupported for managed states, single-session state files,
    /// or a core that reports 0. Returns invalid if a fixed-size state grows.
    pub fn state_size(&mut self, state: StateContext) -> Result<usize, StateError> {
        if state == StateContext::SameInstanceManaged
            || (state == StateContext::File && self.serialization_quirks().single_session)
        {
            return Err(StateError::Unsupported);
        }
        let size = self.in_state(state, |f| {
            // SAFETY: the core has loaded content and this is between runs.
            unsafe { (f.serialize_size)() }
        });
        if size == 0 {
            return Err(StateError::Unsupported);
        }
        let initial = *self.initial_state_size.get_or_insert(size);
        if size > initial && !self.serialization_quirks().core_variable_size {
            return Err(StateError::Invalid);
        }
        Ok(size)
    }

    /// Serializes directly into caller-owned storage, preserving its initial
    /// contents until the foreign core writes. Useful for testing padding.
    ///
    /// # Errors
    /// Returns unsupported for managed/unavailable states, a size error, or
    /// invalid if the core refuses. On refusal the core may have written bytes.
    pub fn serialize_into(
        &mut self,
        state: StateContext,
        buffer: &mut [u8],
    ) -> Result<(), StateError> {
        if buffer.len() < self.state_size(state)? {
            return Err(StateError::BufferTooSmall);
        }
        self.serialize(state, buffer)
    }

    fn serialize(&mut self, state: StateContext, buffer: &mut [u8]) -> Result<(), StateError> {
        let done = self.in_state(state, |f| {
            // SAFETY: buffer is writable for the advertised size.
            unsafe { (f.serialize)(buffer.as_mut_ptr().cast(), buffer.len()) }
        });
        done.then_some(()).ok_or(StateError::Invalid)
    }
}

impl Drop for LibretroSession {
    fn drop(&mut self) {
        if matches!(self.lifecycle, Lifecycle::Loaded) {
            in_core(&self.callbacks, abi::Phase::Unload, || {
                // SAFETY: a successful load has exactly one matching unload.
                unsafe { (self.functions.unload_game)() };
            });
        }
        if !matches!(self.lifecycle, Lifecycle::New) {
            in_core(&self.callbacks, abi::Phase::Deinit, || {
                // SAFETY: init completed and any loaded content was unloaded.
                unsafe { (self.functions.deinit)() };
            });
        }
    }
}

impl MediaControl for LibretroSession {
    fn ejected(&self) -> bool {
        let get = self
            .callbacks
            .borrow()
            .disk
            .and_then(|disk| disk.get_eject_state);
        // SAFETY: the callback is owned by the loaded library.
        get.is_some_and(|get| in_core(&self.callbacks, abi::Phase::Ready, || unsafe { get() }))
    }

    fn image_count(&self) -> u32 {
        let get = self
            .callbacks
            .borrow()
            .disk
            .and_then(|disk| disk.get_num_images);
        // SAFETY: the callback is owned by the loaded library.
        get.map_or(0, |get| {
            in_core(&self.callbacks, abi::Phase::Ready, || unsafe { get() })
        })
    }

    fn image_index(&self) -> u32 {
        let get = self
            .callbacks
            .borrow()
            .disk
            .and_then(|disk| disk.get_image_index);
        // SAFETY: the callback is owned by the loaded library.
        get.map_or(0, |get| {
            in_core(&self.callbacks, abi::Phase::Ready, || unsafe { get() })
        })
    }

    fn set_ejected(&mut self, open: bool) -> Result<(), ControlError> {
        let set = self
            .callbacks
            .get_mut()
            .disk
            .and_then(|disk| disk.set_eject_state)
            .ok_or(ControlError::Unsupported)?;
        // SAFETY: the callback is owned by the loaded library.
        in_core(&self.callbacks, abi::Phase::Ready, || unsafe { set(open) })
            .then_some(())
            .ok_or(ControlError::Refused)
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        let set = self
            .callbacks
            .get_mut()
            .disk
            .and_then(|disk| disk.set_image_index)
            .ok_or(ControlError::Unsupported)?;
        // SAFETY: the callback is owned by the loaded library.
        in_core(&self.callbacks, abi::Phase::Ready, || unsafe { set(index) })
            .then_some(())
            .ok_or(ControlError::Refused)
    }
}

fn event_control_error(error: ControlError) -> EventError {
    match error {
        ControlError::Invalid | ControlError::Unsupported => EventError::Unsupported,
        ControlError::Refused => EventError::Refused,
    }
}

impl CoreSession for LibretroSession {
    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &SessionCaps {
            probe: false,
            layers: false,
            timestamped_input: false,
            managed_states: false,
            determinism_claim: false,
            preserves_state_on_load_failure: false,
        }
    }
    fn av_info(&self) -> AvInfo {
        self.callbacks.borrow().av.expect("loaded AV info")
    }
    fn options(&mut self) -> &mut dyn OptionSet {
        self.sync_options();
        self
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        self.callbacks.get_mut().disk.is_some().then_some(self)
    }
    fn memory(&self) -> &dyn MemoryMap {
        self
    }
    fn levels(&self) -> Option<&[Level]> {
        Some(&self.levels)
    }
    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }

    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        if event.at.is_some() {
            return Err(EventError::Unsupported);
        }
        match event.kind {
            HostEventKind::Pad { port, buttons } => {
                self.pending_port(port)?.pad = buttons;
                Ok(())
            }
            HostEventKind::Mouse {
                port,
                dx,
                dy,
                buttons,
            } => {
                self.pending_port(port)?.mouse.add_motion(dx, dy, buttons);
                Ok(())
            }
            HostEventKind::Gun {
                port,
                secondary,
                input,
            } => {
                self.pending_port(port)?.guns[usize::from(secondary)] = input;
                Ok(())
            }
            HostEventKind::Reset(kind) => self.reset(kind),
            HostEventKind::DiscEjected(open) => self.set_ejected(open).map_err(event_control_error),
            HostEventKind::DiscIndex(index) => {
                self.set_image_index(index).map_err(event_control_error)
            }
            HostEventKind::Option { key, value } => {
                let c_value = CString::new(value).map_err(|_| EventError::Unsupported)?;
                if !self.callbacks.get_mut().set_variable(key, c_value) {
                    return Err(EventError::Unsupported);
                }
                let _ = self.refresh_option_display();
                Ok(())
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let ctx = self.callbacks.get_mut();
        ctx.control = Some(ctl);
        ctx.input_stats = InputStats::default();
        ctx.picture = Picture::Absent;
        ctx.video_calls = 0;
        ctx.audio_stats = AudioStats::default();
        ctx.audio_spans.clear();
        ctx.pcm.clear();
        let speculative = ctl.phase == ExecutionPhase::Speculative;
        let saved_outputs =
            speculative.then(|| (ctx.levels.clone(), ctx.leds.clone(), ctx.pending_input));
        let frame_time = ctx.frame_time;
        let audio_status = ctx.audio_buffer_status.callback;
        let usec = frontend::frame_time(ctx.av, frame_time.reference);
        in_core(&self.callbacks, abi::Phase::Run, || {
            // SAFETY: content is loaded, on its owning thread. The headless
            // host forwards PCM synchronously, with no asynchronous audio queue.
            unsafe {
                if let Some(status) = audio_status {
                    status(false, 0, false);
                }
                if let Some(time) = frame_time.callback {
                    time(usec);
                }
                (self.functions.run)();
            }
        });
        let ctx = self.callbacks.get_mut();
        ctx.control = None;
        if let Some((levels, leds, inputs)) = saved_outputs {
            ctx.levels = levels;
            ctx.leds = leds;
            ctx.pending_input = inputs;
        } else {
            ctx.pending_input
                .iter_mut()
                .for_each(PortInput::clear_motion);
            self.levels.clone_from(&ctx.levels);
        }
        frontend::stage_messages(
            &mut ctx.pending_messages,
            ctl.phase,
            self.frame_index,
            out.effects,
        );
        if !speculative {
            self.frame_index = self.frame_index.saturating_add(1);
        }
        if ctl.video && ctx.video_calls == 0 {
            ctx.note(Diagnostic::MissingVideo);
        } else if ctx.video_calls > 1 {
            ctx.note(Diagnostic::MultipleVideo);
        }
        out.video = if ctl.video {
            ctx.frame()
        } else {
            VideoOut::None
        };
        for (index, &(start, rate)) in ctx.audio_spans.iter().enumerate() {
            let end = ctx
                .audio_spans
                .get(index + 1)
                .map_or(ctx.pcm.len(), |&(next, _)| next);
            let frames = &ctx.pcm[start..end];
            out.audio.push(PcmBatch {
                first: self.pcm_index,
                rate,
                frames,
            });
            self.pcm_index = self.pcm_index.saturating_add(frames.len() as u64);
        }
        RunOutcome::FrameDone
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        let size = self.state_size(ctx)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| StateError::BufferTooSmall)?;
        bytes.resize(size, 0);
        self.serialize(ctx, &mut bytes)?;
        sink.write(&bytes)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        if ctx == StateContext::SameInstanceManaged
            || (ctx == StateContext::File && self.serialization_quirks().single_session)
        {
            return Err(StateError::Unsupported);
        }
        let done = self.in_state(ctx, |f| {
            // SAFETY: bytes remain readable for the advertised length.
            unsafe { (f.unserialize)(bytes.as_ptr().cast(), bytes.len()) }
        });
        done.then_some(()).ok_or(StateError::Invalid)
    }

    fn release_state(&mut self, _token: StateToken) {}

    /// libretro has one reset entry, served as the soft reset. A power-on
    /// reset is refused (frontend plan §8.1, Q20).
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        if kind != ResetKind::Soft {
            return Err(EventError::Unsupported);
        }
        in_core(&self.callbacks, abi::Phase::Ready, || {
            // SAFETY: content is loaded and reset is called between runs.
            unsafe { (self.functions.reset)() };
        });
        Ok(())
    }
}

const DEVICES: &[PortDevice] = &[];

impl PortSet for LibretroSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        static JOYPADS: LazyLock<[PortDevice; 2]> = LazyLock::new(|| {
            [
                PortDevice {
                    id: abi::RETRO_DEVICE_NONE,
                    label: "None".into(),
                },
                PortDevice {
                    id: abi::RETRO_DEVICE_JOYPAD,
                    label: "RetroPad".into(),
                },
            ]
        });
        match self.registration.controllers.get(port as usize) {
            Some(devices) if !devices.is_empty() => devices,
            Some(_) => &*JOYPADS,
            None => DEVICES,
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        self.callbacks.borrow().devices.get(port as usize).copied()
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if port >= PORT_COUNT {
            return Err(ControlError::Invalid);
        }
        if !matches!(device, abi::RETRO_DEVICE_NONE | abi::RETRO_DEVICE_JOYPAD)
            && !self.devices(port).iter().any(|entry| entry.id == device)
        {
            return Err(ControlError::Unsupported);
        }
        self.set_port(port, device);
        Ok(())
    }
}

impl MemoryMap for LibretroSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &self.memory
    }
    fn view(&self, region: usize) -> Option<&[u8]> {
        let callbacks = self.callbacks.borrow();
        let raw = callbacks.memory_map.as_ref()?.get(region)?;
        if raw.ptr == 0 || raw.len == 0 || raw.len > isize::MAX as usize {
            return None;
        }
        let address = raw.ptr.checked_add(raw.offset)?;
        // SAFETY: a trusted core's descriptor names `len` initialised bytes
        // from `ptr + offset`, valid until unload. Reads happen between runs.
        Some(unsafe { std::slice::from_raw_parts(address as *const u8, raw.len) })
    }
}

impl OptionSet for LibretroSession {
    fn categories(&self) -> &[OptionCategory] {
        &self.registration.categories
    }
    fn schema(&self) -> &[OptionDef] {
        &self.registration.options
    }
    fn value(&self, key: &str) -> Option<&str> {
        self.registration
            .options
            .iter()
            .find(|option| option.key == key)
            .map(|option| {
                self.selected
                    .get(key)
                    .map_or(option.default.as_str(), String::as_str)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ratio(numerator: u64, denominator: u64) -> Option<Ratio> {
        Some(Ratio {
            numerator,
            denominator: NonZeroU64::new(denominator)?,
        })
    }

    #[test]
    fn positive_ratio_is_exact_and_reduced() {
        assert_eq!(positive_ratio(48_000.0), ratio(48_000, 1));
        assert_eq!(positive_ratio(48_000.5), ratio(96_001, 2));
        assert_eq!(positive_ratio(44_100.25), ratio(176_401, 4));
        // 0.1 is not a decimal tenth: the double's own binary value.
        assert_eq!(positive_ratio(0.1), ratio(0x000c_cccc_cccc_cccd, 1 << 55));
        // The widest terms that still fit.
        assert_eq!(
            positive_ratio(9_223_372_036_854_775_808.0),
            ratio(1 << 63, 1)
        );
        assert_eq!(
            positive_ratio(1.0 / 9_223_372_036_854_775_808.0),
            ratio(1, 1 << 63)
        );
        assert_eq!(
            positive_ratio(f64::from_bits(0x43ef_ffff_ffff_ffff)),
            ratio(0xffff_ffff_ffff_f800, 1)
        );
    }

    #[test]
    fn positive_ratio_refuses_what_it_cannot_carry() {
        for value in [
            0.0,
            -0.0,
            -48_000.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            // Numerator past u64: by the shift alone, and by the product
            // of an odd mantissa with a shift that fits (3 << 63).
            18_446_744_073_709_551_616.0,
            27_670_116_110_564_327_424.0,
            f64::MAX,
            // Denominator past u64.
            1.0 / 18_446_744_073_709_551_616.0,
            1.5 / 9_223_372_036_854_775_808.0,
            f64::MIN_POSITIVE,
            f64::from_bits(1),
        ] {
            assert_eq!(positive_ratio(value), None, "{value:e}");
        }
    }
}
