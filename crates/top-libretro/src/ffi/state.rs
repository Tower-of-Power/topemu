// SPDX-License-Identifier: MPL-2.0
//! Savestates: ADR-0003 §5.4 as frontend plan 3.2 maps it.
//!
//! | context reported | bytes written |
//! |---|---|
//! | `NORMAL`, an unknown value, or the query declined | File, no session chunks |
//! | `RUNAHEAD_SAME_INSTANCE`, `RUNAHEAD_SAME_BINARY`, `ROLLBACK_NETPLAY` | Positional |
//!
//! The host's buffer is `retro_serialize_size` bytes, fixed at load. The
//! image goes at its start and every byte after it is set to zero, so equal
//! states give equal buffers. A load chooses its decoder from the buffer's
//! magic, never from the context, and passes the decoder exactly the image:
//! the File walker's length, or the one Positional length. The reported
//! run-ahead context on load preserves SMS eye history for positional
//! snapshots, except during rewind. The session validates the whole image
//! before it commits, so a refused load leaves the live state as it was
//! (frontend plan 8.1, Q19).

use std::ffi::{c_int, c_void};

use top_host_api::{CoreSession as _, StateContext, StateError, StateSink, StateSource};
use top_libretro_abi as abi;
use top_state::{POSITIONAL_MAGIC, file};

use super::{Environment, Session};

pub fn context(environment: Environment) -> StateContext {
    let mut raw: c_int = abi::RETRO_SAVESTATE_CONTEXT_NORMAL;
    if !environment.call(abi::RETRO_ENVIRONMENT_GET_SAVESTATE_CONTEXT, &mut raw) {
        return StateContext::File;
    }
    match raw {
        abi::RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_INSTANCE => StateContext::SameInstance,
        abi::RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_BINARY => StateContext::SameBinary,
        abi::RETRO_SAVESTATE_CONTEXT_ROLLBACK_NETPLAY => StateContext::Netplay,
        // NORMAL, and anything this build does not know. A managed context
        // is never reported to a core that registered no lifetime.
        _ => StateContext::File,
    }
}

/// Writes into the host's buffer through its raw pointer, without making a
/// Rust slice of memory the host may not have initialised.
struct HostBuffer {
    data: *mut u8,
    size: usize,
    used: usize,
}

impl StateSink for HostBuffer {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let end = self
            .used
            .checked_add(bytes.len())
            .filter(|&end| end <= self.size)
            .ok_or(StateError::BufferTooSmall)?;
        // SAFETY: `data` is writable for `size` bytes during the call that
        // made this sink, and [used, end) lies inside it.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.data.add(self.used), bytes.len());
        }
        self.used = end;
        Ok(())
    }
}

/// Serialise into `size` bytes at `data`, then zero the rest of them.
///
/// # Safety
/// `data` must be writable for `size` bytes for the duration of the call.
pub unsafe fn serialize(
    session: &mut Session,
    context: StateContext,
    data: *mut c_void,
    size: usize,
) -> bool {
    let mut buffer = HostBuffer {
        data: data.cast(),
        size,
        used: 0,
    };
    // PC-FX has no netplay form; its File image is the portable one.
    let context = match (&session, context) {
        (Session::Pcfx(_), StateContext::Netplay) => StateContext::File,
        _ => context,
    };
    let saved = session
        .as_core_mut()
        .save_state(context, &mut buffer)
        .is_ok();
    let used = if saved { buffer.used } else { 0 };
    // SAFETY: the caller lends `size` writable bytes; [used, size) is inside.
    unsafe { buffer.data.add(used).write_bytes(0, size - used) };
    saved
}

/// The image inside a host buffer and the decoder its magic names. Bytes
/// after a File image's `END ` are the buffer's padding and are not read;
/// zeros inside the image are never trimmed, because the length comes from
/// the chunk frames alone.
fn image(bytes: &[u8], positional_len: usize) -> Option<(StateContext, &[u8])> {
    match bytes.first_chunk::<4>()? {
        magic if *magic == file::MAGIC => {
            let len = file::image_len(bytes).ok()?;
            Some((StateContext::File, bytes.get(..len)?))
        }
        // Any Positional context decodes the same bytes.
        magic if *magic == POSITIONAL_MAGIC => {
            Some((StateContext::SameBinary, bytes.get(..positional_len)?))
        }
        _ => None,
    }
}

fn rewinding(environment: Environment) -> bool {
    // Libretro permits rewind to use the same-instance run-ahead context.
    let mut throttle = abi::ThrottleState::default();
    environment.call(abi::RETRO_ENVIRONMENT_GET_THROTTLE_STATE, &mut throttle)
        && throttle.mode == abi::RETRO_THROTTLE_REWINDING
}

/// Load a host buffer. A refused load leaves the machine untouched.
pub fn unserialize(
    session: &mut Session,
    environment: Environment,
    bytes: &[u8],
    mirrors: &super::memory::Mirrors,
) -> Result<(), StateError> {
    // PC-FX wraps the board image in its own envelope, with its own magic.
    if let Session::Pcfx(pcfx) = session {
        let (decoder, image) = pcfx.session.host_image(bytes).ok_or(StateError::Invalid)?;
        return pcfx.session.load_state(decoder, StateSource::Bytes(image));
    }
    let positional_len = match session {
        // A shorter envelope can still identify a foreign profile.
        Session::Md(session) if session.is_pbc() => session.positional_len().min(bytes.len()),
        Session::Md(session) => session.positional_len(),
        Session::Mars(session) => session.positional_len(),
        Session::Ngcd(session) => session.positional_len(),
        Session::NeoGeo(session) => session.positional_len(),
        Session::Nes(nes) => nes.session.positional_len(),
        Session::Pcfx(pcfx) => pcfx.session.positional_len(),
        // The other Enhanced PSG configuration has a different length.
        // Pass a short envelope to the SMS decoder for its option diagnostic.
        Session::Sms(session) => session.positional_len().min(bytes.len()),
    };
    let Some((decoder, image)) = image(bytes, positional_len) else {
        return Err(StateError::Invalid);
    };
    if let Session::Ngcd(session) = session {
        return session.load_libretro_state(decoder, image, mirrors.ngcd_card());
    }
    if decoder == StateContext::SameBinary
        && let Session::Sms(session) = session
        && matches!(
            context(environment),
            StateContext::SameInstance | StateContext::SameBinary
        )
        && !rewinding(environment)
    {
        return session.load_runahead_state(image);
    }
    session
        .as_core_mut()
        .load_state(decoder, StateSource::Bytes(image))
}
