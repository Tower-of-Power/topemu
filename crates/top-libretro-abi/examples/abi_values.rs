// SPDX-License-Identifier: MPL-2.0
// Rust side of the standalone C comparison in tools/libretro-fixtures.py.

#[allow(clippy::wildcard_imports)]
use top_libretro_abi::*;

// Render the types the compiler actually sees. A missing implementation also
// fails the fixture, for example if a callback loses its extern "C".
trait Spelling {
    fn spelling() -> String;
}

macro_rules! names {
    ($($ty:ty => $name:literal),+ $(,)?) => {$(
        impl Spelling for $ty {
            fn spelling() -> String { $name.into() }
        }
    )+};
}

names!(
    () => "void",
    LogLevel => "enum retro_log_level",
    CoreOptionDisplay => "struct retro_core_option_display",
    Variable => "struct retro_variable",
    ControllerDescription => "struct retro_controller_description",
    KeyboardCallback => "struct retro_keyboard_callback",
    ControllerInfo => "struct retro_controller_info",
    SubsystemMemoryInfo => "struct retro_subsystem_memory_info",
    SubsystemRomInfo => "struct retro_subsystem_rom_info",
    SubsystemInfo => "struct retro_subsystem_info",
    InputDescriptor => "struct retro_input_descriptor",
    CoreOptionValue => "struct retro_core_option_value",
    CoreOptionV2Category => "struct retro_core_option_v2_category",
    CoreOptionV2Definition => "struct retro_core_option_v2_definition",
    CoreOptionsV2 => "struct retro_core_options_v2",
    LogCallback => "struct retro_log_callback",
    bool => "_Bool",
    std::ffi::c_char => "char", // i8 or u8, depending on the target.
    std::ffi::c_void => "void",
    u32 => "unsigned int",
    i16 => "int16_t",
    usize => "size_t",
    f32 => "float",
    f64 => "double",
    GameGeometry => "struct retro_game_geometry",
    SystemTiming => "struct retro_system_timing",
    ThrottleState => "struct retro_throttle_state",
    GameInfo => "struct retro_game_info",
    SystemInfo => "struct retro_system_info",
    SystemAvInfo => "struct retro_system_av_info",
    MemoryDescriptor => "struct retro_memory_descriptor",
    MemoryMap => "struct retro_memory_map",
    LegacyMessage => "struct retro_message",
    MessageExt => "struct retro_message_ext",
    MessageTarget => "enum retro_message_target",
    MessageType => "enum retro_message_type",
    LogLevelValue => "enum retro_log_level",
    GetProcAddressInterface => "struct retro_get_proc_address_interface",
    TopExtHeader => "struct top_ext_header",
    TopIntegrityV1 => "struct top_integrity_v1",
    TopHacksV1 => "struct top_hacks_v1",
    u64 => "uint64_t",
    u16 => "uint16_t",
    i32 => "int32_t", // Also C int on the fixture targets.
    i64 => "int64_t",
    CoreOptionDefinition => "struct retro_core_option_definition",
    RumbleEffect => "enum retro_rumble_effect",
    HwContextType => "enum retro_hw_context_type",
    PerfCounter => "struct retro_perf_counter",
    VfsFileHandle => "struct retro_vfs_file_handle",
    VfsDirHandle => "struct retro_vfs_dir_handle",
    VfsInterface => "struct retro_vfs_interface",
);

impl<T: Spelling, const N: usize> Spelling for [T; N] {
    fn spelling() -> String {
        format!("{}[{}]", T::spelling(), N)
    }
}

impl<R: Spelling, A: Spelling, B: Spelling> Spelling for unsafe extern "C" fn(A, B, ...) -> R {
    fn spelling() -> String {
        format!(
            "C:{}({}, {}, ...)",
            R::spelling(),
            A::spelling(),
            B::spelling()
        )
    }
}

impl<T: Spelling> Spelling for *const T {
    fn spelling() -> String {
        format!("const {} *", T::spelling())
    }
}

impl<T: Spelling> Spelling for *mut T {
    fn spelling() -> String {
        format!("{} *", T::spelling())
    }
}

impl<T: Spelling> Spelling for Option<T> {
    fn spelling() -> String {
        T::spelling()
    }
}

macro_rules! signature {
    ($($arg:ident),*) => {
        impl<R: Spelling $(, $arg: Spelling)*> Spelling for unsafe extern "C" fn($($arg),*) -> R {
            fn spelling() -> String {
                let args: &[String] = &[$($arg::spelling()),*];
                format!("C:{}({})", R::spelling(), args.join(", "))
            }
        }
    };
}

signature!();
signature!(A);
signature!(A, B);
signature!(A, B, C);
signature!(A, B, C, D);

fn field_type<S, T: Spelling>(_: fn(&S) -> &T) -> String {
    T::spelling()
}

#[allow(clippy::too_many_lines)] // An inventory of measured ABI rows.
fn main() {
    macro_rules! values {
        ($($value:ident),* $(,)?) => {
            $(println!("{} {}", stringify!($value), $value);)*
        };
    }
    macro_rules! types {
        ($($name:ident: $ty:ty),* $(,)?) => {
            $(println!("{} {} {}", stringify!($name), size_of::<$ty>(), align_of::<$ty>());)*
        };
    }
    macro_rules! signatures {
        ($($name:ident: $ty:ty),* $(,)?) => {
            types!($($name: $ty),*);
            $(println!("{}.signature {}", stringify!($name), <$ty as Spelling>::spelling());)*
        };
    }
    macro_rules! structure {
        ($name:ident: $ty:ty, $($member:ident),*) => {
            types!($name: $ty);
            $(println!(
                "{}.{} {} {}", stringify!($name), stringify!($member), std::mem::offset_of!($ty, $member),
                field_type(|record: &$ty| &record.$member),
            );)*
        };
    }
    values!(
        RETRO_API_VERSION,
        RETRO_REGION_NTSC,
        RETRO_REGION_PAL,
        RETRO_NUM_CORE_OPTION_VALUES_MAX,
        RETRO_DEVICE_ID_JOYPAD_B,
        RETRO_DEVICE_ID_JOYPAD_Y,
        RETRO_DEVICE_ID_JOYPAD_SELECT,
        RETRO_DEVICE_ID_JOYPAD_START,
        RETRO_DEVICE_ID_JOYPAD_UP,
        RETRO_DEVICE_ID_JOYPAD_DOWN,
        RETRO_DEVICE_ID_JOYPAD_LEFT,
        RETRO_DEVICE_ID_JOYPAD_RIGHT,
        RETRO_DEVICE_ID_JOYPAD_A,
        RETRO_DEVICE_ID_JOYPAD_X,
        RETRO_DEVICE_ID_JOYPAD_L,
        RETRO_DEVICE_ID_JOYPAD_R,
        RETRO_DEVICE_ID_JOYPAD_L2,
        RETRO_DEVICE_ID_JOYPAD_R2,
        RETRO_DEVICE_ID_JOYPAD_L3,
        RETRO_DEVICE_ID_JOYPAD_R3,
        RETRO_ENVIRONMENT_EXPERIMENTAL,
        RETRO_ENVIRONMENT_PRIVATE,
        RETRO_DEVICE_NONE,
        RETRO_DEVICE_JOYPAD,
        RETRO_DEVICE_LIGHTGUN,
        RETRO_DEVICE_ID_LIGHTGUN_TRIGGER,
        RETRO_DEVICE_ID_LIGHTGUN_AUX_A,
        RETRO_DEVICE_ID_LIGHTGUN_AUX_B,
        RETRO_DEVICE_ID_LIGHTGUN_START,
        RETRO_DEVICE_ID_LIGHTGUN_SCREEN_X,
        RETRO_DEVICE_ID_LIGHTGUN_SCREEN_Y,
        RETRO_DEVICE_ID_LIGHTGUN_IS_OFFSCREEN,
        RETRO_DEVICE_ID_LIGHTGUN_RELOAD,
        RETRO_DEVICE_ID_JOYPAD_MASK,
        RETRO_DEVICE_MOUSE,
        RETRO_DEVICE_KEYBOARD,
        RETRO_DEVICE_INDEX_ANALOG_RIGHT,
        RETRO_DEVICE_ID_ANALOG_Y,
        RETRO_DEVICE_POINTER,
        RETRO_DEVICE_ID_POINTER_X,
        RETRO_DEVICE_ID_POINTER_Y,
        RETRO_DEVICE_ID_POINTER_PRESSED,
        RETRO_DEVICE_ID_POINTER_COUNT,
        RETRO_DEVICE_ID_MOUSE_X,
        RETRO_DEVICE_ID_MOUSE_Y,
        RETRO_DEVICE_ID_MOUSE_LEFT,
        RETRO_DEVICE_ID_MOUSE_RIGHT,
        RETRO_DEVICE_ID_MOUSE_MIDDLE,
        RETRO_DEVICE_ID_MOUSE_BUTTON_4,
        RETRO_LANGUAGE_ENGLISH,
        RETRO_PIXEL_FORMAT_0RGB1555,
        RETRO_PIXEL_FORMAT_XRGB8888,
        RETRO_PIXEL_FORMAT_RGB565,
        RETRO_AV_ENABLE_VIDEO,
        RETRO_AV_ENABLE_AUDIO,
        RETRO_AV_ENABLE_FAST_SAVESTATES,
        RETRO_AV_ENABLE_HARD_DISABLE_AUDIO,
        RETRO_SERIALIZATION_QUIRK_INCOMPLETE,
        RETRO_SERIALIZATION_QUIRK_MUST_INITIALIZE,
        RETRO_SERIALIZATION_QUIRK_CORE_VARIABLE_SIZE,
        RETRO_SERIALIZATION_QUIRK_FRONT_VARIABLE_SIZE,
        RETRO_SERIALIZATION_QUIRK_SINGLE_SESSION,
        RETRO_SERIALIZATION_QUIRK_ENDIAN_DEPENDENT,
        RETRO_SERIALIZATION_QUIRK_PLATFORM_DEPENDENT,
        RETRO_THROTTLE_NONE,
        RETRO_THROTTLE_FRAME_STEPPING,
        RETRO_THROTTLE_FAST_FORWARD,
        RETRO_THROTTLE_SLOW_MOTION,
        RETRO_THROTTLE_REWINDING,
        RETRO_THROTTLE_VSYNC,
        RETRO_THROTTLE_UNBLOCKED,
        RETRO_SAVESTATE_CONTEXT_NORMAL,
        RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_INSTANCE,
        RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_BINARY,
        RETRO_SAVESTATE_CONTEXT_ROLLBACK_NETPLAY,
        RETRO_MEMORY_SAVE_RAM,
        RETRO_MEMORY_SYSTEM_RAM,
        RETRO_MEMDESC_CONST,
        RETRO_MEMDESC_BIGENDIAN,
        RETRO_MEMDESC_SYSTEM_RAM,
        RETRO_MEMDESC_SAVE_RAM,
        RETRO_MESSAGE_TARGET_ALL,
        RETRO_MESSAGE_TARGET_OSD,
        RETRO_MESSAGE_TARGET_LOG,
        RETRO_MESSAGE_TYPE_NOTIFICATION,
        RETRO_MESSAGE_TYPE_NOTIFICATION_ALT,
        RETRO_MESSAGE_TYPE_STATUS,
        RETRO_MESSAGE_TYPE_PROGRESS,
        RETRO_RUMBLE_STRONG,
        RETRO_RUMBLE_WEAK,
        RETRO_VFS_FILE_ACCESS_READ,
        RETRO_VFS_FILE_ACCESS_WRITE,
        RETRO_VFS_FILE_ACCESS_READ_WRITE,
        RETRO_VFS_FILE_ACCESS_UPDATE_EXISTING,
        RETRO_VFS_FILE_ACCESS_HINT_NONE,
        RETRO_VFS_FILE_ACCESS_HINT_FREQUENT_ACCESS,
        RETRO_VFS_SEEK_POSITION_START,
        RETRO_VFS_SEEK_POSITION_CURRENT,
        RETRO_VFS_SEEK_POSITION_END,
        RETRO_VFS_STAT_IS_VALID,
        RETRO_VFS_STAT_IS_DIRECTORY,
        RETRO_VFS_STAT_IS_CHARACTER_SPECIAL,
        RETRO_HW_CONTEXT_NONE,
        RETRO_HW_CONTEXT_OPENGL,
        RETRO_HW_CONTEXT_OPENGLES2,
        RETRO_HW_CONTEXT_OPENGL_CORE,
        RETRO_HW_CONTEXT_OPENGLES3,
        RETRO_HW_CONTEXT_OPENGLES_VERSION,
        RETRO_HW_CONTEXT_VULKAN,
        RETRO_HW_CONTEXT_D3D11,
        RETRO_HW_CONTEXT_D3D10,
        RETRO_HW_CONTEXT_D3D12,
        RETRO_HW_CONTEXT_D3D9,
        TOP_EXT_ABI_MAJOR,
        TOP_EXT_OK,
        TOP_EXT_ERR_NO_SESSION,
        TOP_EXT_ERR_BUSY,
        TOP_EXT_ERR_ARGUMENT,
    );
    println!(
        "RETRO_HW_FRAME_BUFFER_VALID {}",
        RETRO_HW_FRAME_BUFFER_VALID as usize
    );
    println!("RETRO_LOG_DEBUG {}", LogLevel::Debug as i32);
    println!("RETRO_LOG_INFO {}", LogLevel::Info as i32);
    println!("RETRO_LOG_WARN {}", LogLevel::Warn as i32);
    println!("RETRO_LOG_ERROR {}", LogLevel::Error as i32);
    types!(
        retro_log_level: LogLevel,
        c_bool: bool,
        retro_language: std::ffi::c_int,
        retro_pixel_format: std::ffi::c_int,
        retro_av_enable_flags: std::ffi::c_int,
        retro_savestate_context: std::ffi::c_int,
        retro_message_target: MessageTarget,
        retro_message_type: MessageType,
        retro_rumble_effect: RumbleEffect,
        retro_hw_context_type: HwContextType,
    );
    structure!(retro_system_info: SystemInfo, library_name, library_version, valid_extensions, need_fullpath, block_extract);
    structure!(retro_game_info: GameInfo, path, data, size, meta);
    structure!(retro_game_geometry: GameGeometry, base_width, base_height, max_width, max_height, aspect_ratio);
    structure!(retro_system_timing: SystemTiming, fps, sample_rate);
    structure!(retro_throttle_state: ThrottleState, mode, rate);
    structure!(retro_system_av_info: SystemAvInfo, geometry, timing);
    structure!(retro_core_options_update_display_callback: CoreOptionsUpdateDisplayCallback, callback);
    structure!(retro_core_option_display: CoreOptionDisplay, key, visible);
    structure!(retro_variable: Variable, key, value);
    structure!(retro_controller_description: ControllerDescription, desc, id);
    structure!(retro_keyboard_callback: KeyboardCallback, callback);
    structure!(retro_subsystem_memory_info: SubsystemMemoryInfo, extension);
    println!(
        "retro_subsystem_memory_info.type {} {}",
        std::mem::offset_of!(SubsystemMemoryInfo, r#type),
        field_type(|s: &SubsystemMemoryInfo| &s.r#type)
    );
    structure!(retro_subsystem_rom_info: SubsystemRomInfo,
        desc, valid_extensions, need_fullpath, block_extract, required, memory, num_memory);
    structure!(retro_subsystem_info: SubsystemInfo, desc, ident, roms, num_roms, id);
    structure!(retro_controller_info: ControllerInfo, types, num_types);
    structure!(retro_input_descriptor: InputDescriptor, port, device, index, id, description);
    structure!(retro_core_option_value: CoreOptionValue, value, label);
    structure!(retro_core_option_v2_category: CoreOptionV2Category, key, desc, info);
    structure!(retro_core_option_v2_definition: CoreOptionV2Definition, key, desc, desc_categorized, info, info_categorized, category_key, values, default_value);
    structure!(retro_core_options_v2: CoreOptionsV2, categories, definitions);
    structure!(retro_core_option_definition: CoreOptionDefinition, key, desc, info, values, default_value);
    structure!(retro_core_options_intl: CoreOptionsIntl, us, local);
    structure!(retro_core_options_v2_intl: CoreOptionsV2Intl, us, local);
    structure!(retro_disk_control_ext_callback: DiskControlExtCallback, set_eject_state, get_eject_state, get_image_index, set_image_index, get_num_images, replace_image_index, add_image_index, set_initial_image, get_image_path, get_image_label);
    structure!(retro_rumble_interface: RumbleInterface, set_rumble_state);
    structure!(retro_led_interface: LedInterface, set_led_state);
    structure!(retro_frame_time_callback: FrameTimeCallback, callback, reference);
    structure!(retro_perf_counter: PerfCounter, ident, start, total, call_cnt, registered);
    structure!(retro_perf_callback: PerfCallback, get_time_usec, get_cpu_features, get_perf_counter, perf_register, perf_start, perf_stop, perf_log);
    structure!(retro_audio_buffer_status_callback: AudioBufferStatusCallback, callback);
    structure!(retro_fastforwarding_override: FastForwardingOverride, ratio, fastforward, notification, inhibit_toggle);
    structure!(retro_vfs_interface: VfsInterface, get_path, open, close, size, tell, seek, read, write, flush, remove, rename, truncate, stat, mkdir, opendir, readdir, dirent_get_name, dirent_is_dir, closedir);
    structure!(retro_vfs_interface_info: VfsInterfaceInfo, required_interface_version, iface);
    structure!(retro_hw_render_callback: HwRenderCallback, context_type, context_reset, get_current_framebuffer, get_proc_address, depth, stencil, bottom_left_origin, version_major, version_minor, cache_context, context_destroy, debug_context);
    structure!(retro_log_callback: LogCallback, log);
    structure!(retro_memory_descriptor: MemoryDescriptor, flags, ptr, offset, start, select, disconnect, len, addrspace);
    structure!(retro_memory_map: MemoryMap, descriptors, num_descriptors);
    structure!(retro_message: LegacyMessage, msg, frames);
    structure!(retro_message_ext: MessageExt, msg, duration, priority, level, target);
    // The header's member is `type`, a Rust keyword.
    println!(
        "retro_message_ext.type {} {}",
        std::mem::offset_of!(MessageExt, kind),
        field_type(|record: &MessageExt| &record.kind),
    );
    // `c_char` is `i8` here, so `i8` already spells "char".
    let _: fn(&MessageExt) -> &i8 = |record| &record.progress;
    println!(
        "retro_message_ext.progress {} int8_t",
        std::mem::offset_of!(MessageExt, progress),
    );
    structure!(retro_get_proc_address_interface: GetProcAddressInterface, get_proc_address);
    structure!(top_ext_header: TopExtHeader, size, major, minor);
    structure!(top_integrity_v1: TopIntegrityV1, header, mode, report, audio_dropped, outside_writes);
    structure!(top_hacks_v1: TopHacksV1, header, list);
    signatures!(
        retro_log_printf_t: Option<Log>,
        retro_environment_t: Option<Environment>,
        retro_video_refresh_t: Option<VideoRefresh>,
        retro_audio_sample_t: Option<AudioSample>,
        retro_audio_sample_batch_t: Option<AudioSampleBatch>,
        retro_keyboard_event_t: Option<KeyboardEvent>,
        retro_input_poll_t: Option<InputPoll>,
        retro_input_state_t: Option<InputState>,
        retro_set_environment: SetEnvironment,
        retro_set_video_refresh: SetVideoRefresh,
        retro_set_audio_sample: SetAudioSample,
        retro_set_audio_sample_batch: SetAudioSampleBatch,
        retro_set_input_poll: SetInputPoll,
        retro_set_input_state: SetInputState,
        retro_init: Init,
        retro_deinit: Deinit,
        retro_api_version: ApiVersion,
        retro_get_system_info: GetSystemInfo,
        retro_get_system_av_info: GetSystemAvInfo,
        retro_set_controller_port_device: SetControllerPortDevice,
        retro_reset: Reset,
        retro_run: Run,
        retro_serialize_size: SerializeSize,
        retro_serialize: Serialize,
        retro_unserialize: Unserialize,
        retro_cheat_reset: CheatReset,
        retro_cheat_set: CheatSet,
        retro_load_game: LoadGame,
        retro_load_game_special: LoadGameSpecial,
        retro_unload_game: UnloadGame,
        retro_get_region: GetRegion,
        retro_get_memory_data: GetMemoryData,
        retro_get_memory_size: GetMemorySize,
        retro_proc_address_t: Option<ProcAddress>,
        retro_get_proc_address_t: Option<GetProcAddress>,
        top_ext_query_t: Option<TopExtQuery>,
        top_ext_text_t: Option<TopExtText>,
        top_ext_count_t: Option<TopExtCount>,
    );

    for row in COMMANDS {
        println!("{} {}", row.name, row.value);
    }
}
