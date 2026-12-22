// SPDX-License-Identifier: MPL-2.0
//! Hand-written C ABI bindings to vendored `RetroAchievements/rcheevos`
//! `v12.5.0` (`1433173220a7eaede6a9ed7a18e94117be1821e0`).
//!
//! This is the sole module in `top-rcheevos` permitted to use `unsafe`. All
//! raw pointers, `extern "C"` declarations, struct layouts, and panic-catching
//! trampolines are encapsulated here; sibling modules interact strictly through
//! safe `pub(crate)` helpers.
//!
//! Headers matched byte-for-byte:
//! - `vendor/rcheevos/src/rc_version.h`
//! - `vendor/rcheevos/include/rc_error.h`
//! - `vendor/rcheevos/include/rc_consoles.h`
//! - `vendor/rcheevos/include/rc_util.h`
//! - `vendor/rcheevos/include/rc_api_request.h`
//! - `vendor/rcheevos/include/rc_hash.h` (with `RC_HASH_NO_ENCRYPTED` defined)
//! - `vendor/rcheevos/include/rc_client.h` (without external/RAIntegration)
//! - `vendor/rcheevos/src/rc_libretro.h` + `include/libretro.h`

#![allow(unsafe_code, non_camel_case_types, dead_code)]

use core::cell::{Cell, RefCell};
use core::ffi::{CStr, c_char, c_float, c_int, c_uint, c_void};
use core::marker::{PhantomData, PhantomPinned};
use core::ptr;
use core::slice;
use std::collections::HashMap;
use std::ffi::CString;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use crate::client::{
    AchievementBucket, AchievementBucketType, AchievementInfo, AchievementState, AchievementType,
    ClientEvent, GameInfo, LeaderboardBucket, LeaderboardBucketType, LeaderboardFormat,
    LeaderboardInfo, LeaderboardScoreboardEntry, LeaderboardScoreboardInfo, LeaderboardState,
    LeaderboardTrackerInfo, ServerErrorInfo, ServerRequest, ServerResponse, SubsetInfo,
    UserGameSummary, UserInfo,
};
use crate::console::{MemoryRegion, MemoryType};
use crate::error::{RcError, codes};
use crate::hash::{CdReader, FileHandle, FileReader, HashError, TrackHandle};
use crate::libretro::{DisallowedSetting, MemoryDescriptor};

// Platform-matching C `time_t` without pulling in an external `libc` dep.
#[cfg(any(target_os = "windows", target_pointer_width = "64"))]
type c_time_t = i64;
#[cfg(all(not(target_os = "windows"), target_pointer_width = "32"))]
type c_time_t = i32;

#[allow(clippy::useless_conversion)] // `c_time_t` is `i32` on 32-bit targets and `i64` on 64-bit targets.
fn time_to_i64(t: c_time_t) -> i64 {
    i64::from(t)
}

// ---------------------------------------------------------------------------
// Opaque C handles
// ---------------------------------------------------------------------------

#[repr(C)]
pub(crate) struct rc_client_t {
    _data: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

#[repr(C)]
pub(crate) struct rc_client_async_handle_t {
    _data: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

// ---------------------------------------------------------------------------
// Function pointer typedefs
// ---------------------------------------------------------------------------

type rc_client_read_memory_func_t = Option<
    unsafe extern "C" fn(
        address: u32,
        buffer: *mut u8,
        num_bytes: u32,
        client: *mut rc_client_t,
    ) -> u32,
>;

type rc_client_server_callback_t = Option<
    unsafe extern "C" fn(
        server_response: *const rc_api_server_response_t,
        callback_data: *mut c_void,
    ),
>;

type rc_client_server_call_t = Option<
    unsafe extern "C" fn(
        request: *const rc_api_request_t,
        callback: rc_client_server_callback_t,
        callback_data: *mut c_void,
        client: *mut rc_client_t,
    ),
>;

type rc_client_callback_t = Option<
    unsafe extern "C" fn(
        result: c_int,
        error_message: *const c_char,
        client: *mut rc_client_t,
        userdata: *mut c_void,
    ),
>;

type rc_client_message_callback_t =
    Option<unsafe extern "C" fn(message: *const c_char, client: *const rc_client_t)>;

type rc_client_event_handler_t =
    Option<unsafe extern "C" fn(event: *const rc_client_event_t, client: *mut rc_client_t)>;

type rc_hash_message_callback_func =
    Option<unsafe extern "C" fn(message: *const c_char, iterator: *const rc_hash_iterator_t)>;

type rc_hash_filereader_open_file_handler =
    Option<unsafe extern "C" fn(path_utf8: *const c_char) -> *mut c_void>;
type rc_hash_filereader_seek_handler =
    Option<unsafe extern "C" fn(file_handle: *mut c_void, offset: i64, origin: c_int)>;
type rc_hash_filereader_tell_handler =
    Option<unsafe extern "C" fn(file_handle: *mut c_void) -> i64>;
type rc_hash_filereader_read_handler = Option<
    unsafe extern "C" fn(
        file_handle: *mut c_void,
        buffer: *mut c_void,
        requested_bytes: usize,
    ) -> usize,
>;
type rc_hash_filereader_close_file_handler = Option<unsafe extern "C" fn(file_handle: *mut c_void)>;

type rc_hash_cdreader_open_track_handler =
    Option<unsafe extern "C" fn(path: *const c_char, track: u32) -> *mut c_void>;
type rc_hash_cdreader_open_track_iterator_handler = Option<
    unsafe extern "C" fn(
        path: *const c_char,
        track: u32,
        iterator: *const rc_hash_iterator_t,
    ) -> *mut c_void,
>;
type rc_hash_cdreader_read_sector_handler = Option<
    unsafe extern "C" fn(
        track_handle: *mut c_void,
        sector: u32,
        buffer: *mut c_void,
        requested_bytes: usize,
    ) -> usize,
>;
type rc_hash_cdreader_close_track_handler = Option<unsafe extern "C" fn(track_handle: *mut c_void)>;
type rc_hash_cdreader_first_track_sector_handler =
    Option<unsafe extern "C" fn(track_handle: *mut c_void) -> u32>;

type rc_libretro_get_core_memory_info_func =
    Option<unsafe extern "C" fn(id: u32, info: *mut rc_libretro_core_memory_info_t)>;

// ---------------------------------------------------------------------------
// Struct definitions matching vendored v12.5.0 headers
// ---------------------------------------------------------------------------

// rc_consoles.h
#[repr(C)]
struct rc_memory_region_t {
    start_address: u32,
    end_address: u32,
    real_address: u32,
    region_type: u8,
    description: *const c_char,
}

#[repr(C)]
struct rc_memory_regions_t {
    region: *const rc_memory_region_t,
    num_regions: u32,
}

// rc_util.h
#[repr(C)]
struct rc_buffer_chunk_t {
    write: *mut u8,
    end: *mut u8,
    start: *mut u8,
    next: *mut rc_buffer_chunk_t,
}

#[repr(C)]
struct rc_buffer_t {
    chunk: rc_buffer_chunk_t,
    data: [u8; 256],
}

// rc_api_request.h
#[repr(C)]
struct rc_api_request_t {
    url: *const c_char,
    post_data: *const c_char,
    content_type: *const c_char,
    buffer: rc_buffer_t,
}

#[repr(C)]
struct rc_api_server_response_t {
    body: *const c_char,
    body_length: usize,
    http_status_code: c_int,
}

// rc_hash.h (compiled with RC_HASH_NO_ENCRYPTED and without RC_HASH_NO_DISC)
#[repr(C)]
#[derive(Clone, Copy)]
struct rc_hash_filereader_t {
    open: rc_hash_filereader_open_file_handler,
    seek: rc_hash_filereader_seek_handler,
    tell: rc_hash_filereader_tell_handler,
    read: rc_hash_filereader_read_handler,
    close: rc_hash_filereader_close_file_handler,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct rc_hash_cdreader_t {
    open_track: rc_hash_cdreader_open_track_handler,
    read_sector: rc_hash_cdreader_read_sector_handler,
    close_track: rc_hash_cdreader_close_track_handler,
    first_track_sector: rc_hash_cdreader_first_track_sector_handler,
    open_track_iterator: rc_hash_cdreader_open_track_iterator_handler,
}

#[repr(C)]
struct rc_hash_callbacks_t {
    verbose_message: rc_hash_message_callback_func,
    error_message: rc_hash_message_callback_func,
    filereader: rc_hash_filereader_t,
    cdreader: rc_hash_cdreader_t,
}

#[repr(C)]
struct rc_hash_iterator_t {
    buffer: *const u8,
    buffer_size: usize,
    consoles: [u8; 12],
    index: c_int,
    path: *const c_char,
    userdata: *mut c_void,
    callbacks: rc_hash_callbacks_t,
}

// rc_client.h
#[repr(C)]
struct rc_client_user_t {
    display_name: *const c_char,
    username: *const c_char,
    token: *const c_char,
    score: u32,
    score_softcore: u32,
    num_unread_messages: u32,
    avatar_url: *const c_char,
    avatar_last_updated: c_time_t,
}

#[repr(C)]
struct rc_client_user_game_summary_t {
    num_core_achievements: u32,
    num_unofficial_achievements: u32,
    num_unlocked_achievements: u32,
    num_unsupported_achievements: u32,
    points_core: u32,
    points_unlocked: u32,
    beaten_time: c_time_t,
    completed_time: c_time_t,
}

#[repr(C)]
struct rc_client_game_t {
    id: u32,
    console_id: u32,
    title: *const c_char,
    hash: *const c_char,
    badge_name: *const c_char,
    badge_url: *const c_char,
}

#[repr(C)]
struct rc_client_subset_t {
    id: u32,
    title: *const c_char,
    badge_name: [c_char; 16],
    num_achievements: u32,
    num_leaderboards: u32,
    badge_url: *const c_char,
}

#[repr(C)]
struct rc_client_subset_list_t {
    subsets: *const *const rc_client_subset_t,
    num_subsets: u32,
}

#[repr(C)]
struct rc_client_achievement_t {
    title: *const c_char,
    description: *const c_char,
    badge_name: [c_char; 8],
    measured_progress: [c_char; 24],
    measured_percent: c_float,
    id: u32,
    points: u32,
    unlock_time: c_time_t,
    state: u8,
    category: u8,
    bucket: u8,
    unlocked: u8,
    rarity: c_float,
    rarity_hardcore: c_float,
    achievement_type: u8,
    badge_url: *const c_char,
    badge_locked_url: *const c_char,
}

#[repr(C)]
struct rc_client_achievement_bucket_t {
    achievements: *const *const rc_client_achievement_t,
    num_achievements: u32,
    label: *const c_char,
    subset_id: u32,
    bucket_type: u8,
}

#[repr(C)]
struct rc_client_achievement_list_t {
    buckets: *const rc_client_achievement_bucket_t,
    num_buckets: u32,
}

const RC_CLIENT_LEADERBOARD_DISPLAY_SIZE: usize = 24;

#[repr(C)]
struct rc_client_leaderboard_t {
    title: *const c_char,
    description: *const c_char,
    tracker_value: *const c_char,
    id: u32,
    state: u8,
    format: u8,
    lower_is_better: u8,
}

#[repr(C)]
struct rc_client_leaderboard_tracker_t {
    display: [c_char; RC_CLIENT_LEADERBOARD_DISPLAY_SIZE],
    id: u32,
}

#[repr(C)]
struct rc_client_leaderboard_bucket_t {
    leaderboards: *const *const rc_client_leaderboard_t,
    num_leaderboards: u32,
    label: *const c_char,
    subset_id: u32,
    bucket_type: u8,
}

#[repr(C)]
struct rc_client_leaderboard_list_t {
    buckets: *const rc_client_leaderboard_bucket_t,
    num_buckets: u32,
}

#[repr(C)]
struct rc_client_leaderboard_scoreboard_entry_t {
    username: *const c_char,
    rank: u32,
    score: [c_char; RC_CLIENT_LEADERBOARD_DISPLAY_SIZE],
}

#[repr(C)]
struct rc_client_leaderboard_scoreboard_t {
    leaderboard_id: u32,
    submitted_score: [c_char; RC_CLIENT_LEADERBOARD_DISPLAY_SIZE],
    best_score: [c_char; RC_CLIENT_LEADERBOARD_DISPLAY_SIZE],
    new_rank: u32,
    num_entries: u32,
    top_entries: *mut rc_client_leaderboard_scoreboard_entry_t,
    num_top_entries: u32,
}

#[repr(C)]
struct rc_client_server_error_t {
    error_message: *const c_char,
    api: *const c_char,
    result: c_int,
    related_id: u32,
}

#[repr(C)]
struct rc_client_event_t {
    event_type: u32,
    achievement: *mut rc_client_achievement_t,
    leaderboard: *mut rc_client_leaderboard_t,
    leaderboard_tracker: *mut rc_client_leaderboard_tracker_t,
    leaderboard_scoreboard: *mut rc_client_leaderboard_scoreboard_t,
    server_error: *mut rc_client_server_error_t,
    subset: *mut rc_client_subset_t,
}

// include/libretro.h + src/rc_libretro.h
#[repr(C)]
struct retro_memory_descriptor {
    flags: u64,
    ptr: *mut c_void,
    offset: usize,
    start: usize,
    select: usize,
    disconnect: usize,
    len: usize,
    addrspace: *const c_char,
}

#[repr(C)]
struct retro_memory_map {
    descriptors: *const retro_memory_descriptor,
    num_descriptors: c_uint,
}

#[repr(C)]
struct rc_disallowed_setting_t {
    setting: *const c_char,
    value: *const c_char,
}

const RC_LIBRETRO_MAX_MEMORY_REGIONS: usize = 32;

#[repr(C)]
#[derive(Clone, Copy)]
struct rc_libretro_memory_regions_t {
    data: [*mut u8; RC_LIBRETRO_MAX_MEMORY_REGIONS],
    size: [usize; RC_LIBRETRO_MAX_MEMORY_REGIONS],
    total_size: usize,
    count: u32,
}

impl Default for rc_libretro_memory_regions_t {
    fn default() -> Self {
        Self {
            data: [ptr::null_mut(); RC_LIBRETRO_MAX_MEMORY_REGIONS],
            size: [0; RC_LIBRETRO_MAX_MEMORY_REGIONS],
            total_size: 0,
            count: 0,
        }
    }
}

#[repr(C)]
struct rc_libretro_core_memory_info_t {
    data: *mut u8,
    size: usize,
}

// ---------------------------------------------------------------------------
// Extern C function declarations
// ---------------------------------------------------------------------------

unsafe extern "C" {
    // rc_version.h
    fn rc_version() -> u32;
    fn rc_version_string() -> *const c_char;

    // rc_error.h
    fn rc_error_str(ret: c_int) -> *const c_char;

    // rc_consoles.h
    fn rc_console_name(console_id: u32) -> *const c_char;
    fn rc_console_memory_regions(console_id: u32) -> *const rc_memory_regions_t;

    // rc_hash.h
    fn rc_hash_initialize_iterator(
        iterator: *mut rc_hash_iterator_t,
        path: *const c_char,
        buffer: *const u8,
        buffer_size: usize,
    );
    fn rc_hash_destroy_iterator(iterator: *mut rc_hash_iterator_t);
    fn rc_hash_generate(
        hash: *mut c_char,
        console_id: u32,
        iterator: *const rc_hash_iterator_t,
    ) -> c_int;
    fn rc_hash_generate_from_buffer(
        hash: *mut c_char,
        console_id: u32,
        buffer: *const u8,
        buffer_size: usize,
    ) -> c_int;
    fn rc_hash_generate_from_file(hash: *mut c_char, console_id: u32, path: *const c_char)
    -> c_int;
    fn rc_hash_get_default_cdreader(cdreader: *mut rc_hash_cdreader_t);

    // rc_client.h
    fn rc_client_create(
        read_memory_function: rc_client_read_memory_func_t,
        server_call_function: rc_client_server_call_t,
    ) -> *mut rc_client_t;
    fn rc_client_destroy(client: *mut rc_client_t);
    fn rc_client_set_hardcore_enabled(client: *mut rc_client_t, enabled: c_int);
    fn rc_client_get_hardcore_enabled(client: *const rc_client_t) -> c_int;
    fn rc_client_set_encore_mode_enabled(client: *mut rc_client_t, enabled: c_int);
    fn rc_client_get_encore_mode_enabled(client: *const rc_client_t) -> c_int;
    fn rc_client_set_unofficial_enabled(client: *mut rc_client_t, enabled: c_int);
    fn rc_client_get_unofficial_enabled(client: *const rc_client_t) -> c_int;
    fn rc_client_set_spectator_mode_enabled(client: *mut rc_client_t, enabled: c_int);
    fn rc_client_get_spectator_mode_enabled(client: *const rc_client_t) -> c_int;
    fn rc_client_set_userdata(client: *mut rc_client_t, userdata: *mut c_void);
    fn rc_client_get_userdata(client: *const rc_client_t) -> *mut c_void;
    fn rc_client_set_host(client: *mut rc_client_t, hostname: *const c_char);
    fn rc_client_abort_async(client: *mut rc_client_t, async_handle: *mut rc_client_async_handle_t);
    fn rc_client_get_user_agent_clause(
        client: *mut rc_client_t,
        buffer: *mut c_char,
        buffer_size: usize,
    ) -> usize;
    fn rc_client_enable_logging(
        client: *mut rc_client_t,
        level: c_int,
        callback: rc_client_message_callback_t,
    );
    fn rc_client_begin_login_with_password(
        client: *mut rc_client_t,
        username: *const c_char,
        password: *const c_char,
        callback: rc_client_callback_t,
        callback_userdata: *mut c_void,
    ) -> *mut rc_client_async_handle_t;
    fn rc_client_begin_login_with_token(
        client: *mut rc_client_t,
        username: *const c_char,
        token: *const c_char,
        callback: rc_client_callback_t,
        callback_userdata: *mut c_void,
    ) -> *mut rc_client_async_handle_t;
    fn rc_client_logout(client: *mut rc_client_t);
    fn rc_client_get_user_info(client: *const rc_client_t) -> *const rc_client_user_t;
    fn rc_client_get_user_game_summary(
        client: *const rc_client_t,
        summary: *mut rc_client_user_game_summary_t,
    );
    fn rc_client_begin_identify_and_load_game(
        client: *mut rc_client_t,
        console_id: u32,
        file_path: *const c_char,
        data: *const u8,
        data_size: usize,
        callback: rc_client_callback_t,
        callback_userdata: *mut c_void,
    ) -> *mut rc_client_async_handle_t;
    fn rc_client_begin_load_game(
        client: *mut rc_client_t,
        hash: *const c_char,
        callback: rc_client_callback_t,
        callback_userdata: *mut c_void,
    ) -> *mut rc_client_async_handle_t;
    fn rc_client_get_load_game_state(client: *const rc_client_t) -> c_int;
    fn rc_client_is_game_loaded(client: *const rc_client_t) -> c_int;
    fn rc_client_unload_game(client: *mut rc_client_t);
    fn rc_client_get_game_info(client: *const rc_client_t) -> *const rc_client_game_t;
    fn rc_client_begin_identify_and_change_media(
        client: *mut rc_client_t,
        file_path: *const c_char,
        data: *const u8,
        data_size: usize,
        callback: rc_client_callback_t,
        callback_userdata: *mut c_void,
    ) -> *mut rc_client_async_handle_t;
    fn rc_client_begin_change_media(
        client: *mut rc_client_t,
        hash: *const c_char,
        callback: rc_client_callback_t,
        callback_userdata: *mut c_void,
    ) -> *mut rc_client_async_handle_t;
    fn rc_client_get_subset_info(
        client: *mut rc_client_t,
        subset_id: u32,
    ) -> *const rc_client_subset_t;
    fn rc_client_get_user_subset_summary(
        client: *const rc_client_t,
        subset_id: u32,
        summary: *mut rc_client_user_game_summary_t,
    );
    fn rc_client_create_subset_list(client: *mut rc_client_t) -> *mut rc_client_subset_list_t;
    fn rc_client_destroy_subset_list(list: *mut rc_client_subset_list_t);
    fn rc_client_get_achievement_info(
        client: *mut rc_client_t,
        id: u32,
    ) -> *const rc_client_achievement_t;
    fn rc_client_create_achievement_list(
        client: *mut rc_client_t,
        category: c_int,
        grouping: c_int,
    ) -> *mut rc_client_achievement_list_t;
    fn rc_client_destroy_achievement_list(list: *mut rc_client_achievement_list_t);
    fn rc_client_has_achievements(client: *mut rc_client_t) -> c_int;
    fn rc_client_get_leaderboard_info(
        client: *const rc_client_t,
        id: u32,
    ) -> *const rc_client_leaderboard_t;
    fn rc_client_create_leaderboard_list(
        client: *mut rc_client_t,
        grouping: c_int,
    ) -> *mut rc_client_leaderboard_list_t;
    fn rc_client_destroy_leaderboard_list(list: *mut rc_client_leaderboard_list_t);
    fn rc_client_has_leaderboards(client: *mut rc_client_t) -> c_int;
    fn rc_client_has_rich_presence(client: *mut rc_client_t) -> c_int;
    fn rc_client_get_rich_presence_message(
        client: *mut rc_client_t,
        buffer: *mut c_char,
        buffer_size: usize,
    ) -> usize;
    fn rc_client_set_event_handler(client: *mut rc_client_t, handler: rc_client_event_handler_t);
    fn rc_client_set_read_memory_function(
        client: *mut rc_client_t,
        handler: rc_client_read_memory_func_t,
    );
    fn rc_client_set_allow_background_memory_reads(client: *mut rc_client_t, allowed: c_int);
    fn rc_client_is_processing_required(client: *mut rc_client_t) -> c_int;
    fn rc_client_do_frame(client: *mut rc_client_t);
    fn rc_client_idle(client: *mut rc_client_t);
    fn rc_client_can_pause(client: *mut rc_client_t, frames_remaining: *mut u32) -> c_int;
    fn rc_client_reset(client: *mut rc_client_t);
    fn rc_client_progress_size(client: *mut rc_client_t) -> usize;
    fn rc_client_serialize_progress_sized(
        client: *mut rc_client_t,
        buffer: *mut u8,
        buffer_size: usize,
    ) -> c_int;
    fn rc_client_deserialize_progress_sized(
        client: *mut rc_client_t,
        serialized: *const u8,
        serialized_size: usize,
    ) -> c_int;

    // rc_libretro.h
    fn rc_libretro_get_disallowed_settings(
        library_name: *const c_char,
    ) -> *const rc_disallowed_setting_t;
    fn rc_libretro_get_disallowed_settings_for_system(
        library_name: *const c_char,
        system_id: u32,
    ) -> *const rc_disallowed_setting_t;
    fn rc_libretro_is_setting_allowed(
        disallowed_settings: *const rc_disallowed_setting_t,
        setting: *const c_char,
        value: *const c_char,
    ) -> c_int;
    fn rc_libretro_is_system_allowed(library_name: *const c_char, system_id: u32) -> c_int;
    fn rc_libretro_memory_init(
        regions: *mut rc_libretro_memory_regions_t,
        mmap: *const retro_memory_map,
        get_core_memory_info: rc_libretro_get_core_memory_info_func,
        console_id: u32,
    ) -> c_int;
    fn rc_libretro_memory_destroy(regions: *mut rc_libretro_memory_regions_t);
    fn rc_libretro_memory_find_avail(
        regions: *const rc_libretro_memory_regions_t,
        address: u32,
        avail: *mut u32,
    ) -> *mut u8;
    fn rc_libretro_memory_read(
        regions: *const rc_libretro_memory_regions_t,
        address: u32,
        buffer: *mut u8,
        num_bytes: u32,
    ) -> u32;
}

// ---------------------------------------------------------------------------
// String conversion helpers
// ---------------------------------------------------------------------------

unsafe fn c_ptr_to_static_str(ptr: *const c_char) -> &'static str {
    if ptr.is_null() {
        return "";
    }
    unsafe { CStr::from_ptr(ptr) }.to_str().unwrap_or("")
}

unsafe fn c_ptr_to_owned(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

unsafe fn c_ptr_to_opt_owned(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let text = unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned();
    if text.is_empty() { None } else { Some(text) }
}

fn c_array_to_owned<const N: usize>(arr: &[c_char; N]) -> String {
    let bytes = unsafe { slice::from_raw_parts(arr.as_ptr().cast::<u8>(), N) };
    match CStr::from_bytes_until_nul(bytes) {
        Ok(cstr) => cstr.to_string_lossy().into_owned(),
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn hash_buf_to_string(buf: &[u8; 33]) -> Result<String, HashError> {
    let cstr = CStr::from_bytes_until_nul(buf).map_err(|_| HashError::GenerationFailed)?;
    let s = cstr.to_str().map_err(|_| HashError::GenerationFailed)?;
    if s.is_empty() {
        return Err(HashError::GenerationFailed);
    }
    Ok(s.to_owned())
}

// ---------------------------------------------------------------------------
// Version / Error / Console wrappers
// ---------------------------------------------------------------------------

pub(crate) fn get_version() -> u32 {
    unsafe { rc_version() }
}

pub(crate) fn get_version_string() -> &'static str {
    unsafe { c_ptr_to_static_str(rc_version_string()) }
}

pub(crate) fn get_error_str(code: i32) -> &'static str {
    unsafe { c_ptr_to_static_str(rc_error_str(code)) }
}

pub(crate) fn get_console_name(console_id: u32) -> &'static str {
    unsafe { c_ptr_to_static_str(rc_console_name(console_id)) }
}

pub(crate) fn get_console_memory_regions(console_id: u32) -> Vec<MemoryRegion> {
    let regions_ptr = unsafe { rc_console_memory_regions(console_id) };
    if regions_ptr.is_null() {
        return Vec::new();
    }
    let regions = unsafe { &*regions_ptr };
    if regions.region.is_null() || regions.num_regions == 0 {
        return Vec::new();
    }
    let count = usize::try_from(regions.num_regions).unwrap_or(0);
    let slice = unsafe { slice::from_raw_parts(regions.region, count) };
    slice
        .iter()
        .map(|entry| MemoryRegion {
            start_address: entry.start_address,
            end_address: entry.end_address,
            real_address: entry.real_address,
            region_type: MemoryType::from(entry.region_type),
            description: unsafe { c_ptr_to_static_str(entry.description) },
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Hashing + scoped panic-safe custom reader bridges
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct RawFileReaderVtable {
    data: *mut c_void,
    open: fn(*mut c_void, &str) -> Option<FileHandle>,
    seek: fn(*mut c_void, FileHandle, i64, i32),
    tell: fn(*mut c_void, FileHandle) -> i64,
    read: fn(*mut c_void, FileHandle, &mut [u8]) -> usize,
    close: fn(*mut c_void, FileHandle),
}

#[derive(Clone, Copy)]
struct RawCdReaderVtable {
    data: *mut c_void,
    open_track: fn(*mut c_void, &str, u32) -> Option<TrackHandle>,
    read_sector: fn(*mut c_void, TrackHandle, u32, &mut [u8]) -> usize,
    close_track: fn(*mut c_void, TrackHandle),
    first_track_sector: fn(*mut c_void, TrackHandle) -> u32,
}

thread_local! {
    static ACTIVE_FILE_READER: Cell<Option<RawFileReaderVtable>> = const { Cell::new(None) };
    static ACTIVE_CD_READER: Cell<Option<RawCdReaderVtable>> = const { Cell::new(None) };
}

// RawFileReaderVtable / RawCdReaderVtable derive Copy for Cell::replace/get.

fn make_file_vtable() -> RawFileReaderVtable {
    fn open_impl(data: *mut c_void, path: &str) -> Option<FileHandle> {
        let reader_ptr = data.cast::<*mut dyn FileReader>();
        // Safety: installed synchronously only for the lifetime of hash_with_readers.
        unsafe { (&mut **reader_ptr).open(path) }
    }
    fn seek_impl(data: *mut c_void, handle: FileHandle, offset: i64, origin: i32) {
        let reader_ptr = data.cast::<*mut dyn FileReader>();
        unsafe { (&mut **reader_ptr).seek(handle, offset, origin) };
    }
    fn tell_impl(data: *mut c_void, handle: FileHandle) -> i64 {
        let reader_ptr = data.cast::<*mut dyn FileReader>();
        unsafe { (&mut **reader_ptr).tell(handle) }
    }
    fn read_impl(data: *mut c_void, handle: FileHandle, buf: &mut [u8]) -> usize {
        let reader_ptr = data.cast::<*mut dyn FileReader>();
        unsafe { (&mut **reader_ptr).read(handle, buf) }
    }
    fn close_impl(data: *mut c_void, handle: FileHandle) {
        let reader_ptr = data.cast::<*mut dyn FileReader>();
        unsafe { (&mut **reader_ptr).close(handle) };
    }

    // Pointer to the caller's stack-pinned fat pointer `*mut dyn FileReader` is
    // supplied by `hash_with_readers`.
    RawFileReaderVtable {
        data: ptr::null_mut(),
        open: open_impl,
        seek: seek_impl,
        tell: tell_impl,
        read: read_impl,
        close: close_impl,
    }
}

fn make_cd_vtable() -> RawCdReaderVtable {
    fn open_track_impl(data: *mut c_void, path: &str, track: u32) -> Option<TrackHandle> {
        let reader_ptr = data.cast::<*mut dyn CdReader>();
        unsafe { (&mut **reader_ptr).open_track(path, track) }
    }
    fn read_sector_impl(
        data: *mut c_void,
        handle: TrackHandle,
        sector: u32,
        buf: &mut [u8],
    ) -> usize {
        let reader_ptr = data.cast::<*mut dyn CdReader>();
        unsafe { (&mut **reader_ptr).read_sector(handle, sector, buf) }
    }
    fn close_track_impl(data: *mut c_void, handle: TrackHandle) {
        let reader_ptr = data.cast::<*mut dyn CdReader>();
        unsafe { (&mut **reader_ptr).close_track(handle) };
    }
    fn first_track_sector_impl(data: *mut c_void, handle: TrackHandle) -> u32 {
        let reader_ptr = data.cast::<*mut dyn CdReader>();
        unsafe { (&mut **reader_ptr).first_track_sector(handle) }
    }

    RawCdReaderVtable {
        data: ptr::null_mut(),
        open_track: open_track_impl,
        read_sector: read_sector_impl,
        close_track: close_track_impl,
        first_track_sector: first_track_sector_impl,
    }
}

struct ScopedReadersGuard {
    prev_file: Option<RawFileReaderVtable>,
    prev_cd: Option<RawCdReaderVtable>,
}

impl Drop for ScopedReadersGuard {
    fn drop(&mut self) {
        ACTIVE_FILE_READER.with(|slot| slot.set(self.prev_file));
        ACTIVE_CD_READER.with(|slot| slot.set(self.prev_cd));
    }
}

unsafe extern "C" fn file_open_trampoline(path_utf8: *const c_char) -> *mut c_void {
    if path_utf8.is_null() {
        return ptr::null_mut();
    }
    let Some(vtable) = ACTIVE_FILE_READER.with(Cell::get) else {
        return ptr::null_mut();
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let path = unsafe { CStr::from_ptr(path_utf8) }.to_str().ok()?;
        (vtable.open)(vtable.data, path)
    }));
    match result {
        Ok(Some(FileHandle(id))) => id.wrapping_add(1) as *mut c_void,
        Ok(None) | Err(_) => ptr::null_mut(),
    }
}

unsafe extern "C" fn file_seek_trampoline(file_handle: *mut c_void, offset: i64, origin: c_int) {
    if file_handle.is_null() {
        return;
    }
    let Some(vtable) = ACTIVE_FILE_READER.with(Cell::get) else {
        return;
    };
    let handle = FileHandle((file_handle as usize).wrapping_sub(1));
    let _ = catch_unwind(AssertUnwindSafe(|| {
        (vtable.seek)(vtable.data, handle, offset, origin);
    }));
}

unsafe extern "C" fn file_tell_trampoline(file_handle: *mut c_void) -> i64 {
    if file_handle.is_null() {
        return 0;
    }
    let Some(vtable) = ACTIVE_FILE_READER.with(Cell::get) else {
        return 0;
    };
    let handle = FileHandle((file_handle as usize).wrapping_sub(1));
    catch_unwind(AssertUnwindSafe(|| (vtable.tell)(vtable.data, handle))).unwrap_or(0)
}

unsafe extern "C" fn file_read_trampoline(
    file_handle: *mut c_void,
    buffer: *mut c_void,
    requested_bytes: usize,
) -> usize {
    if file_handle.is_null() || buffer.is_null() || requested_bytes == 0 {
        return 0;
    }
    let Some(vtable) = ACTIVE_FILE_READER.with(Cell::get) else {
        return 0;
    };
    let handle = FileHandle((file_handle as usize).wrapping_sub(1));
    catch_unwind(AssertUnwindSafe(|| {
        let out = unsafe { slice::from_raw_parts_mut(buffer.cast::<u8>(), requested_bytes) };
        (vtable.read)(vtable.data, handle, out)
    }))
    .unwrap_or(0)
}

unsafe extern "C" fn file_close_trampoline(file_handle: *mut c_void) {
    if file_handle.is_null() {
        return;
    }
    let Some(vtable) = ACTIVE_FILE_READER.with(Cell::get) else {
        return;
    };
    let handle = FileHandle((file_handle as usize).wrapping_sub(1));
    let _ = catch_unwind(AssertUnwindSafe(|| {
        (vtable.close)(vtable.data, handle);
    }));
}

unsafe extern "C" fn cd_open_track_trampoline(path: *const c_char, track: u32) -> *mut c_void {
    if path.is_null() {
        return ptr::null_mut();
    }
    let Some(vtable) = ACTIVE_CD_READER.with(Cell::get) else {
        return ptr::null_mut();
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let path_str = unsafe { CStr::from_ptr(path) }.to_str().ok()?;
        (vtable.open_track)(vtable.data, path_str, track)
    }));
    match result {
        Ok(Some(TrackHandle(id))) => id.wrapping_add(1) as *mut c_void,
        Ok(None) | Err(_) => ptr::null_mut(),
    }
}

unsafe extern "C" fn cd_open_track_iterator_trampoline(
    path: *const c_char,
    track: u32,
    _iterator: *const rc_hash_iterator_t,
) -> *mut c_void {
    unsafe { cd_open_track_trampoline(path, track) }
}

unsafe extern "C" fn cd_read_sector_trampoline(
    track_handle: *mut c_void,
    sector: u32,
    buffer: *mut c_void,
    requested_bytes: usize,
) -> usize {
    if track_handle.is_null() || buffer.is_null() || requested_bytes == 0 {
        return 0;
    }
    let Some(vtable) = ACTIVE_CD_READER.with(Cell::get) else {
        return 0;
    };
    let handle = TrackHandle((track_handle as usize).wrapping_sub(1));
    catch_unwind(AssertUnwindSafe(|| {
        let out = unsafe { slice::from_raw_parts_mut(buffer.cast::<u8>(), requested_bytes) };
        (vtable.read_sector)(vtable.data, handle, sector, out)
    }))
    .unwrap_or(0)
}

unsafe extern "C" fn cd_close_track_trampoline(track_handle: *mut c_void) {
    if track_handle.is_null() {
        return;
    }
    let Some(vtable) = ACTIVE_CD_READER.with(Cell::get) else {
        return;
    };
    let handle = TrackHandle((track_handle as usize).wrapping_sub(1));
    let _ = catch_unwind(AssertUnwindSafe(|| {
        (vtable.close_track)(vtable.data, handle);
    }));
}

unsafe extern "C" fn cd_first_track_sector_trampoline(track_handle: *mut c_void) -> u32 {
    if track_handle.is_null() {
        return 0;
    }
    let Some(vtable) = ACTIVE_CD_READER.with(Cell::get) else {
        return 0;
    };
    let handle = TrackHandle((track_handle as usize).wrapping_sub(1));
    catch_unwind(AssertUnwindSafe(|| {
        (vtable.first_track_sector)(vtable.data, handle)
    }))
    .unwrap_or(0)
}

struct HashIteratorGuard(rc_hash_iterator_t);

impl Drop for HashIteratorGuard {
    fn drop(&mut self) {
        unsafe { rc_hash_destroy_iterator(&raw mut self.0) };
    }
}

pub(crate) fn hash_from_buffer(console_id: u32, data: &[u8]) -> Result<String, HashError> {
    let mut hash = [0u8; 33];
    let ok = unsafe {
        rc_hash_generate_from_buffer(
            hash.as_mut_ptr().cast::<c_char>(),
            console_id,
            data.as_ptr(),
            data.len(),
        )
    };
    if ok == 0 {
        return Err(HashError::GenerationFailed);
    }
    hash_buf_to_string(&hash)
}

pub(crate) fn hash_from_file(console_id: u32, path: &CStr) -> Result<String, HashError> {
    let mut hash = [0u8; 33];
    let ok = unsafe {
        rc_hash_generate_from_file(
            hash.as_mut_ptr().cast::<c_char>(),
            console_id,
            path.as_ptr(),
        )
    };
    if ok == 0 {
        return Err(HashError::GenerationFailed);
    }
    hash_buf_to_string(&hash)
}

pub(crate) fn hash_with_readers(
    console_id: u32,
    path: &CStr,
    data: Option<&[u8]>,
    file_reader: Option<&mut dyn FileReader>,
    cd_reader: Option<&mut dyn CdReader>,
) -> Result<String, HashError> {
    let mut iter = HashIteratorGuard(rc_hash_iterator_t {
        buffer: ptr::null(),
        buffer_size: 0,
        consoles: [0; 12],
        index: 0,
        path: ptr::null(),
        userdata: ptr::null_mut(),
        callbacks: rc_hash_callbacks_t {
            verbose_message: None,
            error_message: None,
            filereader: rc_hash_filereader_t {
                open: None,
                seek: None,
                tell: None,
                read: None,
                close: None,
            },
            cdreader: rc_hash_cdreader_t {
                open_track: None,
                read_sector: None,
                close_track: None,
                first_track_sector: None,
                open_track_iterator: None,
            },
        },
    });

    let (buf_ptr, buf_len) = match data {
        Some(slice) => (slice.as_ptr(), slice.len()),
        None => (ptr::null(), 0),
    };

    unsafe {
        rc_hash_initialize_iterator(&raw mut iter.0, path.as_ptr(), buf_ptr, buf_len);
    }

    // Store fat pointers on this stack frame so the vtables stay valid for the
    // entire synchronous `rc_hash_generate` call without any lifetime transmute.
    let mut file_fat_storage: Option<*mut dyn FileReader> = file_reader.map(ptr::from_mut);
    let mut cd_fat_storage: Option<*mut dyn CdReader> = cd_reader.map(ptr::from_mut);

    let prev_file = ACTIVE_FILE_READER.with(|slot| slot.replace(None));
    let prev_cd = ACTIVE_CD_READER.with(|slot| slot.replace(None));
    let _guard = ScopedReadersGuard { prev_file, prev_cd };

    if let Some(ref mut fat_ptr) = file_fat_storage {
        let mut vt = make_file_vtable();
        vt.data = ptr::from_mut(fat_ptr).cast::<c_void>();
        ACTIVE_FILE_READER.with(|slot| slot.set(Some(vt)));
        iter.0.callbacks.filereader = rc_hash_filereader_t {
            open: Some(file_open_trampoline),
            seek: Some(file_seek_trampoline),
            tell: Some(file_tell_trampoline),
            read: Some(file_read_trampoline),
            close: Some(file_close_trampoline),
        };
    }

    if let Some(ref mut fat_ptr) = cd_fat_storage {
        let mut vt = make_cd_vtable();
        vt.data = ptr::from_mut(fat_ptr).cast::<c_void>();
        ACTIVE_CD_READER.with(|slot| slot.set(Some(vt)));
        iter.0.callbacks.cdreader = rc_hash_cdreader_t {
            open_track: Some(cd_open_track_trampoline),
            read_sector: Some(cd_read_sector_trampoline),
            close_track: Some(cd_close_track_trampoline),
            first_track_sector: Some(cd_first_track_sector_trampoline),
            open_track_iterator: Some(cd_open_track_iterator_trampoline),
        };
    } else {
        unsafe { rc_hash_get_default_cdreader(&raw mut iter.0.callbacks.cdreader) };
    }

    let mut hash = [0u8; 33];
    let ok = unsafe {
        rc_hash_generate(
            hash.as_mut_ptr().cast::<c_char>(),
            console_id,
            &raw const iter.0,
        )
    };
    // Keep fat-pointer storage slots live across the entire synchronous C call.
    let _ = (file_fat_storage, cd_fat_storage);
    if ok == 0 {
        return Err(HashError::GenerationFailed);
    }
    hash_buf_to_string(&hash)
}

// ---------------------------------------------------------------------------
// rc_client wrapper & callbacks
// ---------------------------------------------------------------------------

type ReadMemoryCallback = Box<dyn Fn(u32, &mut [u8]) -> u32 + 'static>;
type ServerCallCallback = Box<dyn Fn(ServerRequest, crate::client::ServerCallHandle) + 'static>;
type EventCallback = Box<dyn Fn(ClientEvent) + 'static>;
type LogCallback = Box<dyn Fn(&str) + 'static>;
type AsyncCallback = Box<dyn FnOnce(Result<(), RcError>) + 'static>;

struct RawClientState {
    read_memory: RefCell<ReadMemoryCallback>,
    server_call: RefCell<ServerCallCallback>,
    event_handler: RefCell<Option<EventCallback>>,
    log_handler: RefCell<Option<LogCallback>>,
    pending_async: RefCell<HashMap<usize, AsyncCallback>>,
    next_async_token: Cell<usize>,
    alive: Rc<Cell<bool>>,
}

impl RawClientState {
    fn register_async(&self, callback: AsyncCallback) -> usize {
        let mut token = self.next_async_token.get();
        if token == 0 {
            token = 1;
        }
        self.next_async_token.set(token.wrapping_add(1));
        self.pending_async.borrow_mut().insert(token, callback);
        token
    }

    fn take_async(&self, token: usize) -> Option<AsyncCallback> {
        self.pending_async.borrow_mut().remove(&token)
    }
}

pub(crate) struct ServerCallHandle {
    callback: rc_client_server_callback_t,
    callback_data: *mut c_void,
    client_ptr: *mut rc_client_t,
    alive: Rc<Cell<bool>>,
}

impl ServerCallHandle {
    pub(crate) fn complete(self, response: &ServerResponse) -> bool {
        if !self.alive.get() {
            return false;
        }
        let Some(callback) = self.callback else {
            return false;
        };
        // Append a trailing NUL terminator while reporting the original
        // payload length: `rc_client_start_session_callback` re-parses `body`
        // as a C string in one branch (`rc_client.c:1994`).
        let mut nul_terminated = Vec::with_capacity(response.body.len().saturating_add(1));
        nul_terminated.extend_from_slice(&response.body);
        nul_terminated.push(0);
        let c_resp = rc_api_server_response_t {
            body: nul_terminated.as_ptr().cast::<c_char>(),
            body_length: response.body.len(),
            http_status_code: response.http_status_code,
        };
        unsafe { callback(&raw const c_resp, self.callback_data) };
        true
    }
}

pub(crate) struct AsyncHandle {
    raw: *mut rc_client_async_handle_t,
    token: usize,
}

unsafe fn client_state<'a>(client: *const rc_client_t) -> Option<&'a RawClientState> {
    if client.is_null() {
        return None;
    }
    let ptr = unsafe { rc_client_get_userdata(client) }.cast::<RawClientState>();
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { &*ptr })
    }
}

unsafe fn convert_achievement(ptr: *const rc_client_achievement_t) -> Option<AchievementInfo> {
    if ptr.is_null() {
        return None;
    }
    let ach = unsafe { &*ptr };
    Some(AchievementInfo {
        id: ach.id,
        title: unsafe { c_ptr_to_owned(ach.title) },
        description: unsafe { c_ptr_to_owned(ach.description) },
        badge_name: c_array_to_owned(&ach.badge_name),
        measured_progress: c_array_to_owned(&ach.measured_progress),
        measured_percent: ach.measured_percent,
        points: ach.points,
        unlock_time: time_to_i64(ach.unlock_time),
        state: AchievementState::from(ach.state),
        category: ach.category,
        bucket: AchievementBucketType::from(ach.bucket),
        unlocked: ach.unlocked,
        rarity: ach.rarity,
        rarity_hardcore: ach.rarity_hardcore,
        achievement_type: AchievementType::from(ach.achievement_type),
        badge_url: unsafe { c_ptr_to_opt_owned(ach.badge_url) },
        badge_locked_url: unsafe { c_ptr_to_opt_owned(ach.badge_locked_url) },
    })
}

unsafe fn convert_leaderboard(ptr: *const rc_client_leaderboard_t) -> Option<LeaderboardInfo> {
    if ptr.is_null() {
        return None;
    }
    let lb = unsafe { &*ptr };
    Some(LeaderboardInfo {
        id: lb.id,
        title: unsafe { c_ptr_to_owned(lb.title) },
        description: unsafe { c_ptr_to_owned(lb.description) },
        tracker_value: unsafe { c_ptr_to_opt_owned(lb.tracker_value) },
        state: LeaderboardState::from(lb.state),
        format: LeaderboardFormat::from(lb.format),
        lower_is_better: lb.lower_is_better != 0,
    })
}

unsafe fn convert_leaderboard_tracker(
    ptr: *const rc_client_leaderboard_tracker_t,
) -> Option<LeaderboardTrackerInfo> {
    if ptr.is_null() {
        return None;
    }
    let tracker = unsafe { &*ptr };
    Some(LeaderboardTrackerInfo {
        id: tracker.id,
        display: c_array_to_owned(&tracker.display),
    })
}

unsafe fn convert_scoreboard(
    ptr: *const rc_client_leaderboard_scoreboard_t,
) -> Option<LeaderboardScoreboardInfo> {
    if ptr.is_null() {
        return None;
    }
    let sb = unsafe { &*ptr };
    let top_entries = if sb.top_entries.is_null() || sb.num_top_entries == 0 {
        Vec::new()
    } else {
        let entries = unsafe { slice::from_raw_parts(sb.top_entries, sb.num_top_entries as usize) };
        entries
            .iter()
            .map(|entry| LeaderboardScoreboardEntry {
                username: unsafe { c_ptr_to_owned(entry.username) },
                rank: entry.rank,
                score: c_array_to_owned(&entry.score),
            })
            .collect()
    };
    Some(LeaderboardScoreboardInfo {
        leaderboard_id: sb.leaderboard_id,
        submitted_score: c_array_to_owned(&sb.submitted_score),
        best_score: c_array_to_owned(&sb.best_score),
        new_rank: sb.new_rank,
        num_entries: sb.num_entries,
        top_entries,
    })
}

unsafe fn convert_server_error(ptr: *const rc_client_server_error_t) -> Option<ServerErrorInfo> {
    if ptr.is_null() {
        return None;
    }
    let err = unsafe { &*ptr };
    Some(ServerErrorInfo {
        error_message: unsafe { c_ptr_to_owned(err.error_message) },
        api: unsafe { c_ptr_to_owned(err.api) },
        result: err.result,
        related_id: err.related_id,
    })
}

unsafe fn convert_subset(ptr: *const rc_client_subset_t) -> Option<SubsetInfo> {
    if ptr.is_null() {
        return None;
    }
    let subset = unsafe { &*ptr };
    Some(SubsetInfo {
        id: subset.id,
        title: unsafe { c_ptr_to_owned(subset.title) },
        badge_name: c_array_to_owned(&subset.badge_name),
        num_achievements: subset.num_achievements,
        num_leaderboards: subset.num_leaderboards,
        badge_url: unsafe { c_ptr_to_opt_owned(subset.badge_url) },
    })
}

unsafe fn convert_event(ev: &rc_client_event_t) -> ClientEvent {
    match ev.event_type {
        0 => ClientEvent::None,
        1 => ClientEvent::AchievementTriggered(
            unsafe { convert_achievement(ev.achievement) }.map(Box::new),
        ),
        2 => ClientEvent::LeaderboardStarted(unsafe { convert_leaderboard(ev.leaderboard) }),
        3 => ClientEvent::LeaderboardFailed(unsafe { convert_leaderboard(ev.leaderboard) }),
        4 => ClientEvent::LeaderboardSubmitted(unsafe { convert_leaderboard(ev.leaderboard) }),
        5 => ClientEvent::AchievementChallengeIndicatorShow(
            unsafe { convert_achievement(ev.achievement) }.map(Box::new),
        ),
        6 => ClientEvent::AchievementChallengeIndicatorHide(
            unsafe { convert_achievement(ev.achievement) }.map(Box::new),
        ),
        7 => ClientEvent::AchievementProgressIndicatorShow(
            unsafe { convert_achievement(ev.achievement) }.map(Box::new),
        ),
        8 => ClientEvent::AchievementProgressIndicatorHide,
        9 => ClientEvent::AchievementProgressIndicatorUpdate(
            unsafe { convert_achievement(ev.achievement) }.map(Box::new),
        ),
        10 => ClientEvent::LeaderboardTrackerShow(unsafe {
            convert_leaderboard_tracker(ev.leaderboard_tracker)
        }),
        11 => ClientEvent::LeaderboardTrackerHide(unsafe {
            convert_leaderboard_tracker(ev.leaderboard_tracker)
        }),
        12 => ClientEvent::LeaderboardTrackerUpdate(unsafe {
            convert_leaderboard_tracker(ev.leaderboard_tracker)
        }),
        13 => ClientEvent::LeaderboardScoreboard(unsafe {
            convert_scoreboard(ev.leaderboard_scoreboard)
        }),
        14 => ClientEvent::Reset,
        15 => ClientEvent::GameCompleted,
        16 => ClientEvent::ServerError(unsafe { convert_server_error(ev.server_error) }),
        17 => ClientEvent::Disconnected,
        18 => ClientEvent::Reconnected,
        19 => ClientEvent::SubsetCompleted(unsafe { convert_subset(ev.subset) }),
        other => ClientEvent::Unknown(other),
    }
}

unsafe extern "C" fn read_memory_trampoline(
    address: u32,
    buffer: *mut u8,
    num_bytes: u32,
    client: *mut rc_client_t,
) -> u32 {
    if buffer.is_null() || num_bytes == 0 {
        return 0;
    }
    let Some(state) = (unsafe { client_state(client) }) else {
        return 0;
    };
    catch_unwind(AssertUnwindSafe(|| {
        let out = unsafe { slice::from_raw_parts_mut(buffer, num_bytes as usize) };
        let cb = state.read_memory.borrow();
        cb(address, out)
    }))
    .unwrap_or(0)
}

unsafe extern "C" fn server_call_trampoline(
    request: *const rc_api_request_t,
    callback: rc_client_server_callback_t,
    callback_data: *mut c_void,
    client: *mut rc_client_t,
) {
    if request.is_null() {
        return;
    }
    let Some(state) = (unsafe { client_state(client) }) else {
        return;
    };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let req = unsafe { &*request };
        let owned_req = ServerRequest {
            url: unsafe { c_ptr_to_owned(req.url) },
            post_data: unsafe { c_ptr_to_opt_owned(req.post_data) },
            content_type: unsafe { c_ptr_to_opt_owned(req.content_type) },
        };
        let handle = crate::client::ServerCallHandle(ServerCallHandle {
            callback,
            callback_data,
            client_ptr: client,
            alive: Rc::clone(&state.alive),
        });
        let cb = state.server_call.borrow();
        cb(owned_req, handle);
    }));
}

unsafe extern "C" fn event_trampoline(event: *const rc_client_event_t, client: *mut rc_client_t) {
    if event.is_null() {
        return;
    }
    let Some(state) = (unsafe { client_state(client) }) else {
        return;
    };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let owned_event = unsafe { convert_event(&*event) };
        let cb_ref = state.event_handler.borrow();
        if let Some(ref handler) = *cb_ref {
            handler(owned_event);
        }
    }));
}

unsafe extern "C" fn log_trampoline(message: *const c_char, client: *const rc_client_t) {
    if message.is_null() {
        return;
    }
    let Some(state) = (unsafe { client_state(client) }) else {
        return;
    };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
        let cb_ref = state.log_handler.borrow();
        if let Some(ref handler) = *cb_ref {
            handler(&text);
        }
    }));
}

unsafe extern "C" fn async_callback_trampoline(
    result: c_int,
    error_message: *const c_char,
    client: *mut rc_client_t,
    userdata: *mut c_void,
) {
    let Some(state) = (unsafe { client_state(client) }) else {
        return;
    };
    let token = userdata as usize;
    let Some(callback) = state.take_async(token) else {
        return;
    };
    let outcome = if result == codes::RC_OK {
        Ok(())
    } else {
        let msg = if error_message.is_null() {
            None
        } else {
            Some(unsafe { c_ptr_to_owned(error_message) })
        };
        Err(RcError::from_code(result, msg.as_deref()))
    };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        callback(outcome);
    }));
}

pub(crate) struct RcClientHandle {
    client: *mut rc_client_t,
    state: *mut RawClientState,
    _not_send_sync: PhantomData<Rc<()>>,
}

impl RcClientHandle {
    pub(crate) fn new(
        read_memory: ReadMemoryCallback,
        server_call: ServerCallCallback,
    ) -> Result<Self, RcError> {
        let client =
            unsafe { rc_client_create(Some(read_memory_trampoline), Some(server_call_trampoline)) };
        if client.is_null() {
            return Err(RcError::from_code(
                codes::RC_OUT_OF_MEMORY,
                Some("rc_client_create returned null"),
            ));
        }
        let state = Box::into_raw(Box::new(RawClientState {
            read_memory: RefCell::new(read_memory),
            server_call: RefCell::new(server_call),
            event_handler: RefCell::new(None),
            log_handler: RefCell::new(None),
            pending_async: RefCell::new(HashMap::new()),
            next_async_token: Cell::new(1),
            alive: Rc::new(Cell::new(true)),
        }));
        unsafe { rc_client_set_userdata(client, state.cast::<c_void>()) };
        Ok(Self {
            client,
            state,
            _not_send_sync: PhantomData,
        })
    }

    fn state(&self) -> &RawClientState {
        unsafe { &*self.state }
    }

    pub(crate) fn owns_server_call(&self, handle: &ServerCallHandle) -> bool {
        self.client == handle.client_ptr && handle.alive.get()
    }

    pub(crate) fn set_event_handler(&mut self, handler: Option<EventCallback>) {
        let has_handler = handler.is_some();
        *self.state().event_handler.borrow_mut() = handler;
        unsafe {
            rc_client_set_event_handler(
                self.client,
                if has_handler {
                    Some(event_trampoline)
                } else {
                    None
                },
            );
        }
    }

    pub(crate) fn set_read_memory_function(&mut self, read_memory: ReadMemoryCallback) {
        *self.state().read_memory.borrow_mut() = read_memory;
        unsafe { rc_client_set_read_memory_function(self.client, Some(read_memory_trampoline)) };
    }

    pub(crate) fn set_allow_background_memory_reads(&mut self, allowed: bool) {
        unsafe { rc_client_set_allow_background_memory_reads(self.client, i32::from(allowed)) };
    }

    pub(crate) fn abort_async(&mut self, handle: &AsyncHandle) {
        // Only call rc_client_abort_async while the request has not completed;
        // once the completion callback fires, the C handle may be freed.
        if self.state().take_async(handle.token).is_some() {
            unsafe { rc_client_abort_async(self.client, handle.raw) };
        }
    }

    pub(crate) fn set_hardcore_enabled(&mut self, enabled: bool) {
        unsafe { rc_client_set_hardcore_enabled(self.client, i32::from(enabled)) };
    }

    pub(crate) fn get_hardcore_enabled(&self) -> bool {
        unsafe { rc_client_get_hardcore_enabled(self.client) != 0 }
    }

    pub(crate) fn set_unofficial_enabled(&mut self, enabled: bool) {
        unsafe { rc_client_set_unofficial_enabled(self.client, i32::from(enabled)) };
    }

    pub(crate) fn get_unofficial_enabled(&self) -> bool {
        unsafe { rc_client_get_unofficial_enabled(self.client) != 0 }
    }

    pub(crate) fn set_encore_mode_enabled(&mut self, enabled: bool) {
        unsafe { rc_client_set_encore_mode_enabled(self.client, i32::from(enabled)) };
    }

    pub(crate) fn get_encore_mode_enabled(&self) -> bool {
        unsafe { rc_client_get_encore_mode_enabled(self.client) != 0 }
    }

    pub(crate) fn set_spectator_mode_enabled(&mut self, enabled: bool) {
        unsafe { rc_client_set_spectator_mode_enabled(self.client, i32::from(enabled)) };
    }

    pub(crate) fn get_spectator_mode_enabled(&self) -> bool {
        unsafe { rc_client_get_spectator_mode_enabled(self.client) != 0 }
    }

    pub(crate) fn set_host(&mut self, hostname: &CStr) {
        unsafe { rc_client_set_host(self.client, hostname.as_ptr()) };
    }

    pub(crate) fn user_agent_clause(&self) -> String {
        let mut buf = [0u8; 128];
        let _len = unsafe {
            rc_client_get_user_agent_clause(
                self.client,
                buf.as_mut_ptr().cast::<c_char>(),
                buf.len(),
            )
        };
        CStr::from_bytes_until_nul(&buf)
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub(crate) fn enable_logging(&mut self, level: i32, handler: Option<LogCallback>) {
        let has_handler = handler.is_some();
        *self.state().log_handler.borrow_mut() = handler;
        unsafe {
            rc_client_enable_logging(
                self.client,
                level,
                if has_handler {
                    Some(log_trampoline)
                } else {
                    None
                },
            );
        }
    }

    pub(crate) fn begin_login_with_password(
        &mut self,
        username: &CStr,
        password: &CStr,
        callback: AsyncCallback,
    ) -> Option<AsyncHandle> {
        let token = self.state().register_async(callback);
        let raw = unsafe {
            rc_client_begin_login_with_password(
                self.client,
                username.as_ptr(),
                password.as_ptr(),
                Some(async_callback_trampoline),
                token as *mut c_void,
            )
        };
        if raw.is_null() {
            let _ = self.state().take_async(token);
            None
        } else {
            Some(AsyncHandle { raw, token })
        }
    }

    pub(crate) fn begin_login_with_token(
        &mut self,
        username: &CStr,
        token_str: &CStr,
        callback: AsyncCallback,
    ) -> Option<AsyncHandle> {
        let token = self.state().register_async(callback);
        let raw = unsafe {
            rc_client_begin_login_with_token(
                self.client,
                username.as_ptr(),
                token_str.as_ptr(),
                Some(async_callback_trampoline),
                token as *mut c_void,
            )
        };
        if raw.is_null() {
            let _ = self.state().take_async(token);
            None
        } else {
            Some(AsyncHandle { raw, token })
        }
    }

    pub(crate) fn logout(&mut self) {
        unsafe { rc_client_logout(self.client) };
    }

    pub(crate) fn get_user_info(&self) -> Option<UserInfo> {
        let ptr = unsafe { rc_client_get_user_info(self.client) };
        if ptr.is_null() {
            return None;
        }
        let user = unsafe { &*ptr };
        Some(UserInfo {
            display_name: unsafe { c_ptr_to_owned(user.display_name) },
            username: unsafe { c_ptr_to_owned(user.username) },
            token: unsafe { c_ptr_to_owned(user.token) },
            score: user.score,
            score_softcore: user.score_softcore,
            num_unread_messages: user.num_unread_messages,
            avatar_url: unsafe { c_ptr_to_opt_owned(user.avatar_url) },
            avatar_last_updated: time_to_i64(user.avatar_last_updated),
        })
    }

    pub(crate) fn get_user_game_summary(&self) -> UserGameSummary {
        let mut raw = rc_client_user_game_summary_t {
            num_core_achievements: 0,
            num_unofficial_achievements: 0,
            num_unlocked_achievements: 0,
            num_unsupported_achievements: 0,
            points_core: 0,
            points_unlocked: 0,
            beaten_time: 0,
            completed_time: 0,
        };
        unsafe { rc_client_get_user_game_summary(self.client, &raw mut raw) };
        UserGameSummary {
            num_core_achievements: raw.num_core_achievements,
            num_unofficial_achievements: raw.num_unofficial_achievements,
            num_unlocked_achievements: raw.num_unlocked_achievements,
            num_unsupported_achievements: raw.num_unsupported_achievements,
            points_core: raw.points_core,
            points_unlocked: raw.points_unlocked,
            beaten_time: time_to_i64(raw.beaten_time),
            completed_time: time_to_i64(raw.completed_time),
        }
    }

    pub(crate) fn begin_identify_and_load_game(
        &mut self,
        console_id: u32,
        file_path: Option<&CStr>,
        data: Option<&[u8]>,
        callback: AsyncCallback,
    ) -> Option<AsyncHandle> {
        let token = self.state().register_async(callback);
        let path_ptr = file_path.map_or(ptr::null(), CStr::as_ptr);
        let (data_ptr, data_len) = data.map_or((ptr::null(), 0), |d| (d.as_ptr(), d.len()));
        let raw = unsafe {
            rc_client_begin_identify_and_load_game(
                self.client,
                console_id,
                path_ptr,
                data_ptr,
                data_len,
                Some(async_callback_trampoline),
                token as *mut c_void,
            )
        };
        if raw.is_null() {
            let _ = self.state().take_async(token);
            None
        } else {
            Some(AsyncHandle { raw, token })
        }
    }

    pub(crate) fn begin_load_game(
        &mut self,
        hash: &CStr,
        callback: AsyncCallback,
    ) -> Option<AsyncHandle> {
        let token = self.state().register_async(callback);
        let raw = unsafe {
            rc_client_begin_load_game(
                self.client,
                hash.as_ptr(),
                Some(async_callback_trampoline),
                token as *mut c_void,
            )
        };
        if raw.is_null() {
            let _ = self.state().take_async(token);
            None
        } else {
            Some(AsyncHandle { raw, token })
        }
    }

    pub(crate) fn get_load_game_state(&self) -> i32 {
        unsafe { rc_client_get_load_game_state(self.client) }
    }

    pub(crate) fn is_game_loaded(&self) -> bool {
        unsafe { rc_client_is_game_loaded(self.client) != 0 }
    }

    pub(crate) fn unload_game(&mut self) {
        unsafe { rc_client_unload_game(self.client) };
    }

    pub(crate) fn get_game_info(&self) -> Option<GameInfo> {
        let ptr = unsafe { rc_client_get_game_info(self.client) };
        if ptr.is_null() {
            return None;
        }
        let game = unsafe { &*ptr };
        Some(GameInfo {
            id: game.id,
            console_id: game.console_id,
            title: unsafe { c_ptr_to_owned(game.title) },
            hash: unsafe { c_ptr_to_owned(game.hash) },
            badge_name: unsafe { c_ptr_to_owned(game.badge_name) },
            badge_url: unsafe { c_ptr_to_opt_owned(game.badge_url) },
        })
    }

    pub(crate) fn begin_identify_and_change_media(
        &mut self,
        file_path: Option<&CStr>,
        data: Option<&[u8]>,
        callback: AsyncCallback,
    ) -> Option<AsyncHandle> {
        let token = self.state().register_async(callback);
        let path_ptr = file_path.map_or(ptr::null(), CStr::as_ptr);
        let (data_ptr, data_len) = data.map_or((ptr::null(), 0), |d| (d.as_ptr(), d.len()));
        let raw = unsafe {
            rc_client_begin_identify_and_change_media(
                self.client,
                path_ptr,
                data_ptr,
                data_len,
                Some(async_callback_trampoline),
                token as *mut c_void,
            )
        };
        if raw.is_null() {
            let _ = self.state().take_async(token);
            None
        } else {
            Some(AsyncHandle { raw, token })
        }
    }

    pub(crate) fn begin_change_media(
        &mut self,
        hash: &CStr,
        callback: AsyncCallback,
    ) -> Option<AsyncHandle> {
        let token = self.state().register_async(callback);
        let raw = unsafe {
            rc_client_begin_change_media(
                self.client,
                hash.as_ptr(),
                Some(async_callback_trampoline),
                token as *mut c_void,
            )
        };
        if raw.is_null() {
            let _ = self.state().take_async(token);
            None
        } else {
            Some(AsyncHandle { raw, token })
        }
    }

    pub(crate) fn is_processing_required(&self) -> bool {
        unsafe { rc_client_is_processing_required(self.client) != 0 }
    }

    pub(crate) fn do_frame(&mut self) {
        unsafe { rc_client_do_frame(self.client) };
    }

    pub(crate) fn idle(&mut self) {
        unsafe { rc_client_idle(self.client) };
    }

    pub(crate) fn reset(&mut self) {
        unsafe { rc_client_reset(self.client) };
    }

    pub(crate) fn can_pause(&mut self) -> Result<(), u32> {
        let mut frames_remaining: u32 = 0;
        let allowed = unsafe { rc_client_can_pause(self.client, &raw mut frames_remaining) };
        if allowed != 0 {
            Ok(())
        } else {
            Err(frames_remaining)
        }
    }

    pub(crate) fn progress_size(&self) -> usize {
        unsafe { rc_client_progress_size(self.client) }
    }

    pub(crate) fn serialize_progress(&mut self) -> Result<Vec<u8>, RcError> {
        let size = unsafe { rc_client_progress_size(self.client) };
        if size == 0 {
            return Err(RcError::from_code(codes::RC_NO_GAME_LOADED, None));
        }
        let mut buf = vec![0u8; size];
        let rc =
            unsafe { rc_client_serialize_progress_sized(self.client, buf.as_mut_ptr(), buf.len()) };
        if rc != codes::RC_OK {
            return Err(RcError::from_code(rc, None));
        }
        Ok(buf)
    }

    pub(crate) fn deserialize_progress(&mut self, serialized: &[u8]) -> Result<(), RcError> {
        let rc = unsafe {
            rc_client_deserialize_progress_sized(self.client, serialized.as_ptr(), serialized.len())
        };
        if rc != codes::RC_OK {
            return Err(RcError::from_code(rc, None));
        }
        Ok(())
    }

    pub(crate) fn has_achievements(&self) -> bool {
        unsafe { rc_client_has_achievements(self.client) != 0 }
    }

    pub(crate) fn get_achievement_info(&mut self, id: u32) -> Option<AchievementInfo> {
        let ptr = unsafe { rc_client_get_achievement_info(self.client, id) };
        unsafe { convert_achievement(ptr) }
    }

    pub(crate) fn create_achievement_list(
        &mut self,
        category: i32,
        grouping: i32,
    ) -> Vec<AchievementBucket> {
        let list_ptr =
            unsafe { rc_client_create_achievement_list(self.client, category, grouping) };
        if list_ptr.is_null() {
            return Vec::new();
        }
        let list = unsafe { &*list_ptr };
        let mut out = Vec::new();
        if !list.buckets.is_null() && list.num_buckets > 0 {
            let buckets = unsafe { slice::from_raw_parts(list.buckets, list.num_buckets as usize) };
            out.reserve(buckets.len());
            for bucket in buckets {
                let mut achievements = Vec::new();
                if !bucket.achievements.is_null() && bucket.num_achievements > 0 {
                    let ach_ptrs = unsafe {
                        slice::from_raw_parts(bucket.achievements, bucket.num_achievements as usize)
                    };
                    achievements.reserve(ach_ptrs.len());
                    for &ach_ptr in ach_ptrs {
                        if let Some(ach) = unsafe { convert_achievement(ach_ptr) } {
                            achievements.push(ach);
                        }
                    }
                }
                out.push(AchievementBucket {
                    label: unsafe { c_ptr_to_owned(bucket.label) },
                    subset_id: bucket.subset_id,
                    bucket_type: AchievementBucketType::from(bucket.bucket_type),
                    achievements,
                });
            }
        }
        unsafe { rc_client_destroy_achievement_list(list_ptr) };
        out
    }

    pub(crate) fn has_leaderboards(&self) -> bool {
        unsafe { rc_client_has_leaderboards(self.client) != 0 }
    }

    pub(crate) fn get_leaderboard_info(&self, id: u32) -> Option<LeaderboardInfo> {
        let ptr = unsafe { rc_client_get_leaderboard_info(self.client, id) };
        unsafe { convert_leaderboard(ptr) }
    }

    pub(crate) fn create_leaderboard_list(&mut self, grouping: i32) -> Vec<LeaderboardBucket> {
        let list_ptr = unsafe { rc_client_create_leaderboard_list(self.client, grouping) };
        if list_ptr.is_null() {
            return Vec::new();
        }
        let list = unsafe { &*list_ptr };
        let mut out = Vec::new();
        if !list.buckets.is_null() && list.num_buckets > 0 {
            let buckets = unsafe { slice::from_raw_parts(list.buckets, list.num_buckets as usize) };
            out.reserve(buckets.len());
            for bucket in buckets {
                let mut leaderboards = Vec::new();
                if !bucket.leaderboards.is_null() && bucket.num_leaderboards > 0 {
                    let lb_ptrs = unsafe {
                        slice::from_raw_parts(bucket.leaderboards, bucket.num_leaderboards as usize)
                    };
                    leaderboards.reserve(lb_ptrs.len());
                    for &lb_ptr in lb_ptrs {
                        if let Some(lb) = unsafe { convert_leaderboard(lb_ptr) } {
                            leaderboards.push(lb);
                        }
                    }
                }
                out.push(LeaderboardBucket {
                    label: unsafe { c_ptr_to_owned(bucket.label) },
                    subset_id: bucket.subset_id,
                    bucket_type: LeaderboardBucketType::from(bucket.bucket_type),
                    leaderboards,
                });
            }
        }
        unsafe { rc_client_destroy_leaderboard_list(list_ptr) };
        out
    }

    pub(crate) fn get_subset_info(&mut self, subset_id: u32) -> Option<SubsetInfo> {
        let ptr = unsafe { rc_client_get_subset_info(self.client, subset_id) };
        unsafe { convert_subset(ptr) }
    }

    pub(crate) fn get_user_subset_summary(&self, subset_id: u32) -> UserGameSummary {
        let mut raw = rc_client_user_game_summary_t {
            num_core_achievements: 0,
            num_unofficial_achievements: 0,
            num_unlocked_achievements: 0,
            num_unsupported_achievements: 0,
            points_core: 0,
            points_unlocked: 0,
            beaten_time: 0,
            completed_time: 0,
        };
        unsafe { rc_client_get_user_subset_summary(self.client, subset_id, &raw mut raw) };
        UserGameSummary {
            num_core_achievements: raw.num_core_achievements,
            num_unofficial_achievements: raw.num_unofficial_achievements,
            num_unlocked_achievements: raw.num_unlocked_achievements,
            num_unsupported_achievements: raw.num_unsupported_achievements,
            points_core: raw.points_core,
            points_unlocked: raw.points_unlocked,
            beaten_time: time_to_i64(raw.beaten_time),
            completed_time: time_to_i64(raw.completed_time),
        }
    }

    pub(crate) fn create_subset_list(&mut self) -> Vec<SubsetInfo> {
        let list_ptr = unsafe { rc_client_create_subset_list(self.client) };
        if list_ptr.is_null() {
            return Vec::new();
        }
        let list = unsafe { &*list_ptr };
        let mut out = Vec::new();
        if !list.subsets.is_null() && list.num_subsets > 0 {
            let subset_ptrs =
                unsafe { slice::from_raw_parts(list.subsets, list.num_subsets as usize) };
            out.reserve(subset_ptrs.len());
            for &subset_ptr in subset_ptrs {
                if let Some(subset) = unsafe { convert_subset(subset_ptr) } {
                    out.push(subset);
                }
            }
        }
        unsafe { rc_client_destroy_subset_list(list_ptr) };
        out
    }

    pub(crate) fn has_rich_presence(&self) -> bool {
        unsafe { rc_client_has_rich_presence(self.client) != 0 }
    }

    pub(crate) fn rich_presence_message(&mut self) -> String {
        let mut buf = vec![0u8; 512];
        let needed = unsafe {
            rc_client_get_rich_presence_message(
                self.client,
                buf.as_mut_ptr().cast::<c_char>(),
                buf.len(),
            )
        };
        if needed >= buf.len() {
            // Retry once with the reported required size; a concurrent
            // message growth beyond that still truncates cleanly at NUL.
            buf.resize(needed.saturating_add(1), 0);
            let _ = unsafe {
                rc_client_get_rich_presence_message(
                    self.client,
                    buf.as_mut_ptr().cast::<c_char>(),
                    buf.len(),
                )
            };
        }
        CStr::from_bytes_until_nul(&buf)
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

impl Drop for RcClientHandle {
    fn drop(&mut self) {
        // Invalidate outstanding ServerCallHandles before destroying the client.
        self.state().alive.set(false);
        // Destroy the C client before reclaiming userdata so any teardown
        // callbacks still see a valid RawClientState.
        unsafe { rc_client_destroy(self.client) };
        unsafe { drop(Box::from_raw(self.state)) };
    }
}

// ---------------------------------------------------------------------------
// rc_libretro wrappers
// ---------------------------------------------------------------------------

pub(crate) struct LibretroMemoryRegions {
    raw: rc_libretro_memory_regions_t,
}

impl LibretroMemoryRegions {
    pub(crate) fn count(&self) -> u32 {
        self.raw.count
    }

    pub(crate) fn total_size(&self) -> usize {
        self.raw.total_size
    }

    pub(crate) fn block_count(&self) -> usize {
        usize::try_from(self.raw.count)
            .unwrap_or(0)
            .min(self.raw.data.len())
            .min(self.raw.size.len())
    }

    pub(crate) fn block(&self, index: usize) -> Option<(usize, Option<&[u8]>)> {
        if index >= self.block_count() {
            return None;
        }
        let size = self.raw.size[index];
        let ptr = self.raw.data[index];
        if ptr.is_null() || size == 0 {
            return Some((size, None));
        }
        // SAFETY: `rc_libretro_memory_init` stores pointers borrowed from the
        // caller's backing slices, which the outer `LibretroMemoryRegions<'a>`
        // keeps alive for at least `&self`.
        Some((size, Some(unsafe { slice::from_raw_parts(ptr, size) })))
    }

    pub(crate) fn find(&self, address: u32) -> Option<&[u8]> {
        let mut avail: u32 = 0;
        let ptr =
            unsafe { rc_libretro_memory_find_avail(&raw const self.raw, address, &raw mut avail) };
        if ptr.is_null() {
            return None;
        }
        Some(unsafe { slice::from_raw_parts(ptr, avail as usize) })
    }

    pub(crate) fn read(&self, address: u32, out: &mut [u8]) -> u32 {
        let Ok(len) = u32::try_from(out.len()) else {
            return unsafe {
                rc_libretro_memory_read(&raw const self.raw, address, out.as_mut_ptr(), u32::MAX)
            };
        };
        unsafe { rc_libretro_memory_read(&raw const self.raw, address, out.as_mut_ptr(), len) }
    }
}

impl Drop for LibretroMemoryRegions {
    fn drop(&mut self) {
        unsafe { rc_libretro_memory_destroy(&raw mut self.raw) };
    }
}

unsafe extern "C" fn null_core_memory_info(_id: c_uint, info: *mut rc_libretro_core_memory_info_t) {
    if !info.is_null() {
        unsafe {
            (*info).data = ptr::null_mut();
            (*info).size = 0;
        }
    }
}

pub(crate) fn libretro_memory_init_from_map(
    console_id: u32,
    descriptors: &[MemoryDescriptor<'_>],
) -> Option<LibretroMemoryRegions> {
    let mut addrspaces: Vec<Option<CString>> = Vec::with_capacity(descriptors.len());
    for desc in descriptors {
        let c_space = desc.addrspace.and_then(|s| CString::new(s).ok());
        addrspaces.push(c_space);
    }

    let c_descs: Vec<retro_memory_descriptor> = descriptors
        .iter()
        .zip(addrspaces.iter())
        .map(|(desc, c_space)| retro_memory_descriptor {
            flags: desc.flags,
            ptr: if desc.data.is_empty() {
                ptr::null_mut()
            } else {
                desc.data.as_ptr().cast_mut().cast::<c_void>()
            },
            offset: desc.offset,
            start: desc.start,
            select: desc.select,
            disconnect: desc.disconnect,
            len: desc.len,
            addrspace: c_space.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
        })
        .collect();

    let num_descriptors = c_uint::try_from(c_descs.len()).ok()?;
    let mmap = retro_memory_map {
        descriptors: c_descs.as_ptr(),
        num_descriptors,
    };

    let mut raw = rc_libretro_memory_regions_t::default();
    let ok = unsafe {
        rc_libretro_memory_init(
            &raw mut raw,
            &raw const mmap,
            Some(null_core_memory_info),
            console_id,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(LibretroMemoryRegions { raw })
}

#[derive(Clone, Copy)]
struct RawCoreMemoryCtx {
    data: *mut c_void,
    query: fn(*mut c_void, u32) -> (*mut u8, usize),
}

thread_local! {
    static ACTIVE_CORE_MEMORY: Cell<Option<RawCoreMemoryCtx>> = const { Cell::new(None) };
}

struct ScopedCoreMemoryGuard(Option<RawCoreMemoryCtx>);

impl Drop for ScopedCoreMemoryGuard {
    fn drop(&mut self) {
        ACTIVE_CORE_MEMORY.with(|slot| slot.set(self.0));
    }
}

unsafe extern "C" fn core_memory_info_trampoline(
    id: u32,
    info: *mut rc_libretro_core_memory_info_t,
) {
    if info.is_null() {
        return;
    }
    unsafe {
        (*info).data = ptr::null_mut();
        (*info).size = 0;
    }
    let Some(ctx) = ACTIVE_CORE_MEMORY.with(Cell::get) else {
        return;
    };
    if let Ok((data, size)) = catch_unwind(AssertUnwindSafe(|| (ctx.query)(ctx.data, id))) {
        unsafe {
            (*info).data = data;
            (*info).size = size;
        }
    }
}

pub(crate) fn libretro_memory_init_from_callback<'a, F>(
    console_id: u32,
    callback: &mut F,
) -> Option<LibretroMemoryRegions>
where
    F: FnMut(u32) -> Option<&'a [u8]>,
{
    fn query_impl<'a, F>(data: *mut c_void, id: u32) -> (*mut u8, usize)
    where
        F: FnMut(u32) -> Option<&'a [u8]>,
    {
        let cb = unsafe { &mut *data.cast::<F>() };
        match cb(id) {
            Some(slice) if !slice.is_empty() => (slice.as_ptr().cast_mut(), slice.len()),
            _ => (ptr::null_mut(), 0),
        }
    }

    let prev = ACTIVE_CORE_MEMORY.with(|slot| {
        slot.replace(Some(RawCoreMemoryCtx {
            data: ptr::from_mut(callback).cast::<c_void>(),
            query: query_impl::<F>,
        }))
    });
    let _guard = ScopedCoreMemoryGuard(prev);

    let mut raw = rc_libretro_memory_regions_t::default();
    let ok = unsafe {
        rc_libretro_memory_init(
            &raw mut raw,
            ptr::null(),
            Some(core_memory_info_trampoline),
            console_id,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(LibretroMemoryRegions { raw })
}

unsafe fn collect_disallowed_settings(
    ptr: *const rc_disallowed_setting_t,
) -> Vec<DisallowedSetting> {
    let mut out = Vec::new();
    if ptr.is_null() {
        return out;
    }
    let mut cur = ptr;
    loop {
        let entry = unsafe { &*cur };
        if entry.setting.is_null() {
            break;
        }
        out.push(DisallowedSetting {
            setting: unsafe { c_ptr_to_owned(entry.setting) },
            // A NULL pattern in rc_libretro means the setting is disallowed for any value.
            value: if entry.value.is_null() {
                None
            } else {
                Some(unsafe { c_ptr_to_owned(entry.value) })
            },
        });
        cur = unsafe { cur.add(1) };
    }
    out
}

pub(crate) fn libretro_get_disallowed_settings(library_name: &CStr) -> Vec<DisallowedSetting> {
    let ptr = unsafe { rc_libretro_get_disallowed_settings(library_name.as_ptr()) };
    unsafe { collect_disallowed_settings(ptr) }
}

pub(crate) fn libretro_get_disallowed_settings_for_system(
    library_name: &CStr,
    system_id: u32,
) -> Vec<DisallowedSetting> {
    let ptr =
        unsafe { rc_libretro_get_disallowed_settings_for_system(library_name.as_ptr(), system_id) };
    unsafe { collect_disallowed_settings(ptr) }
}

pub(crate) fn libretro_is_system_allowed(library_name: &CStr, system_id: u32) -> bool {
    unsafe { rc_libretro_is_system_allowed(library_name.as_ptr(), system_id) != 0 }
}

pub(crate) fn libretro_is_setting_allowed(
    library_name: &CStr,
    system_id: u32,
    setting: &CStr,
    value: &CStr,
) -> bool {
    let core_wide = unsafe { rc_libretro_get_disallowed_settings(library_name.as_ptr()) };
    if !core_wide.is_null()
        && unsafe {
            rc_libretro_is_setting_allowed(core_wide, setting.as_ptr(), value.as_ptr()) == 0
        }
    {
        return false;
    }
    if system_id != 0 {
        let per_system = unsafe {
            rc_libretro_get_disallowed_settings_for_system(library_name.as_ptr(), system_id)
        };
        if !per_system.is_null()
            && unsafe {
                rc_libretro_is_setting_allowed(per_system, setting.as_ptr(), value.as_ptr()) == 0
            }
        {
            return false;
        }
    }
    true
}
