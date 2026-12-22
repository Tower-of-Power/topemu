// SPDX-License-Identifier: MPL-2.0
//! `top_ext_query` and the major-1 tables of `include/top_libretro_ext.h`
//! (ADR-0006 §1.4). The query and the tables are static data in this image
//! and touch no session state. Only the table functions read the session,
//! and none of them writes it: removing every extension call leaves every
//! digest unchanged.

use std::{
    ffi::{CStr, CString, c_char},
    fmt::Write as _,
};

use top_host_api::OptionSet;
use top_libretro_abi as abi;

use super::{CORE, Core, Loaded, Session, message};

#[allow(clippy::cast_possible_truncation)] // A table is a few pointers.
const fn header<T>(minor: u16) -> abi::TopExtHeader {
    abi::TopExtHeader {
        size: size_of::<T>() as u32,
        major: 1,
        minor,
    }
}

static INTEGRITY: abi::TopIntegrityV1 = abi::TopIntegrityV1 {
    header: header::<abi::TopIntegrityV1>(1),
    mode: Some(integrity_mode),
    report: Some(integrity_report),
    audio_dropped: Some(audio_dropped),
    outside_writes: Some(outside_writes),
};

static HACKS: abi::TopHacksV1 = abi::TopHacksV1 {
    header: header::<abi::TopHacksV1>(0),
    list: Some(hack_list),
};

static SAVE_PROFILE: abi::TopSaveProfileV1 = abi::TopSaveProfileV1 {
    header: header::<abi::TopSaveProfileV1>(0),
    filename: Some(save_profile_filename),
};

/// The interface `SET_PROC_ADDRESS_CALLBACK` registers. The frontend keeps
/// its own copy; this one lives as long as the image.
pub static INTERFACE: abi::GetProcAddressInterface = abi::GetProcAddressInterface {
    get_proc_address: Some(get_proc_address),
};

/// The core's one extension symbol. It is reached only through
/// [`INTERFACE`], never exported.
unsafe extern "C" fn get_proc_address(symbol: *const c_char) -> Option<abi::ProcAddress> {
    if symbol.is_null() {
        return None;
    }
    // SAFETY: a non-null symbol is a NUL-terminated string for the call.
    if unsafe { CStr::from_ptr(symbol) } != c"top_ext_query" {
        return None;
    }
    let query: abi::TopExtQuery = top_ext_query;
    // SAFETY: a function pointer travels through the header's generic
    // `retro_proc_address_t`; the host casts it back to `top_ext_query_t`.
    Some(unsafe { std::mem::transmute::<abi::TopExtQuery, abi::ProcAddress>(query) })
}

unsafe extern "C" fn top_ext_query(table: *const c_char, major: u32) -> *const abi::TopExtHeader {
    if table.is_null() || major != abi::TOP_EXT_ABI_MAJOR {
        return std::ptr::null();
    }
    // SAFETY: a non-null table name is a NUL-terminated string for the call.
    let name = unsafe { CStr::from_ptr(table) };
    if name == c"top_integrity" {
        std::ptr::from_ref(&INTEGRITY.header)
    } else if name == c"top_save_profile" {
        std::ptr::from_ref(&SAVE_PROFILE.header)
    } else if name == c"top_hacks" {
        std::ptr::from_ref(&HACKS.header)
    } else {
        std::ptr::null()
    }
}

/// Run `f` on the loaded session. A table function never waits for the
/// core: reentry from inside another entry point is refused as busy.
fn with_loaded(f: impl FnOnce(&mut Loaded) -> i32) -> i32 {
    let Ok(mut core) = CORE.try_lock() else {
        return abi::TOP_EXT_ERR_BUSY;
    };
    let core: &mut Core = &mut core;
    core.loaded.as_mut().map_or(abi::TOP_EXT_ERR_NO_SESSION, f)
}

/// # Safety
/// `value` must be null or writable.
unsafe fn count(value: *mut u64, f: impl FnOnce(&Loaded) -> u64) -> i32 {
    if value.is_null() {
        return abi::TOP_EXT_ERR_ARGUMENT;
    }
    with_loaded(|loaded| {
        // SAFETY: checked non-null; the caller lends it writable.
        unsafe { value.write(f(loaded)) };
        abi::TOP_EXT_OK
    })
}

/// Lend `text` from the table's buffer, valid until the next call into
/// the same table or until unload (the header's "Text").
///
/// # Safety
/// Both pointers must be null or writable.
unsafe fn lend(
    text: *mut *const c_char,
    length: *mut usize,
    slot: fn(&mut Loaded) -> &mut CString,
    f: impl FnOnce(&Loaded) -> String,
) -> i32 {
    if text.is_null() || length.is_null() {
        return abi::TOP_EXT_ERR_ARGUMENT;
    }
    with_loaded(|loaded| {
        let value = CString::new(f(loaded)).unwrap_or_default();
        let buffer = slot(loaded);
        *buffer = value;
        // SAFETY: checked non-null; the caller lends both writable.
        unsafe {
            text.write(buffer.as_ptr());
            length.write(buffer.as_bytes().len());
        }
        abi::TOP_EXT_OK
    })
}

unsafe extern "C" fn integrity_mode(value: *mut u64) -> i32 {
    // SAFETY: forwarded from the host under the header's contract.
    unsafe {
        count(value, |loaded| {
            u64::from(match &loaded.session {
                Session::Md(session) => session.integrity_mode(),
                Session::Mars(session) => session.integrity_mode(),
                Session::Sms(session) => session.integrity_mode(),
                Session::Ngcd(_) => false,
                Session::NeoGeo(session) => session.integrity_mode(),
                Session::Nes(nes) => nes.session.integrity_mode(),
                Session::Pcfx(pcfx) => pcfx.session.integrity_mode(),
            })
        })
    }
}

unsafe extern "C" fn audio_dropped(value: *mut u64) -> i32 {
    // SAFETY: as above.
    unsafe { count(value, |loaded| loaded.dropped) }
}

unsafe extern "C" fn outside_writes(value: *mut u64) -> i32 {
    // SAFETY: as above.
    unsafe {
        count(value, |loaded| match &loaded.session {
            Session::Md(session) => session.outside_writes(),
            Session::Mars(session) => session.outside_writes(),
            Session::Sms(session) => session.outside_writes(),
            Session::Ngcd(_) | Session::NeoGeo(_) => 0,
            Session::Nes(nes) => nes.session.outside_writes(),
            Session::Pcfx(pcfx) => pcfx.session.outside_writes(),
        })
    }
}

unsafe extern "C" fn integrity_report(text: *mut *const c_char, length: *mut usize) -> i32 {
    // SAFETY: as above.
    unsafe {
        lend(
            text,
            length,
            |loaded| &mut loaded.ext_text[0],
            |loaded| {
                let report = loaded.session.as_core().integrity();
                let mut out = String::new();
                for (key, value) in &report.options {
                    let _ = writeln!(out, "option\t{key}\t{value}");
                }
                for hack in &report.hacks {
                    let _ = writeln!(out, "hack\t{hack}");
                }
                for enhancement in &report.enhancements {
                    let _ = writeln!(out, "enhancement\t{enhancement:?}");
                }
                out
            },
        )
    }
}

unsafe extern "C" fn hack_list(text: *mut *const c_char, length: *mut usize) -> i32 {
    // SAFETY: as above.
    unsafe {
        lend(
            text,
            length,
            |loaded| &mut loaded.ext_text[1],
            |loaded| {
                let Some(settings) = loaded.session.md_settings() else {
                    return String::new();
                };
                let enabled = loaded.session.as_core().integrity().hacks;
                let mut out = String::new();
                for option in settings.schema() {
                    if message::is_hack(option) && option.key.starts_with("HACK-") {
                        let state = if enabled.contains(&option.key) {
                            "on"
                        } else {
                            "off"
                        };
                        let _ = writeln!(out, "{}\t{state}\t{}", option.key, option.label);
                    }
                }
                out
            },
        )
    }
}

unsafe extern "C" fn save_profile_filename(text: *mut *const c_char, length: *mut usize) -> i32 {
    // SAFETY: the extension caller lends both output pointers.
    unsafe {
        lend(
            text,
            length,
            |loaded| &mut loaded.ext_text[2],
            |loaded| {
                if let Session::Ngcd(session) = &loaded.session {
                    top_session::ngcd_card_filename(session.profile())
                } else {
                    String::new()
                }
            },
        )
    }
}
