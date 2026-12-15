// SPDX-License-Identifier: MPL-2.0
//! Adapter for the trusted, user-supplied m92host C ABI in docs/specs/m92-live.md.

use core::ffi::c_int;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use libloading::Library;
use top_core::{M92_PICTURE_PIXELS, M92Host};

static ACTIVE: AtomicBool = AtomicBool::new(false);

struct Lease;

impl Lease {
    fn acquire() -> Result<Self, String> {
        ACTIVE
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map(|_| Self)
            .map_err(|_| "An m92host session is already active in this process.".into())
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
    }
}

type Init = unsafe extern "C" fn(*const u8, u32, c_int) -> c_int;
type Action = unsafe extern "C" fn();
type Inputs = unsafe extern "C" fn(u16, u16, u32);
type Poke = unsafe extern "C" fn(u32, u8);
type Peek = unsafe extern "C" fn(u32) -> u8;
type Sound = unsafe extern "C" fn() -> c_int;
type Picture = unsafe extern "C" fn() -> *const u16;

struct Loaded {
    init: Init,
    reset: Action,
    inputs: Inputs,
    frame: Action,
    poke: Poke,
    peek: Peek,
    sound: Sound,
    picture: Picture,
    // Drop in this order. The library may retain the program pointer through
    // its lifetime, and the next session must wait for the unload to finish.
    _library: Library,
    program: Box<[u8]>,
    _lease: Lease,
}

impl Loaded {
    fn open(path: &Path) -> Result<Self, String> {
        let lease = Lease::acquire()?;
        let error = |e| format!("m92host {}: {e}", path.display());
        // SAFETY: This absolute library path was explicitly provided by the
        // user. The user trusts its initialisation, dependencies and ABI.
        let library = unsafe { Library::new(path) }.map_err(error)?;
        // SAFETY: Each name and function type is from the documented ABI.
        // Keep the Library alive for the lifetime of the copied pointers.
        unsafe {
            Ok(Self {
                init: *library.get::<Init>(b"m92h_init\0").map_err(error)?,
                reset: *library.get::<Action>(b"m92h_reset\0").map_err(error)?,
                inputs: *library.get::<Inputs>(b"m92h_inputs\0").map_err(error)?,
                frame: *library.get::<Action>(b"m92h_frame\0").map_err(error)?,
                poke: *library.get::<Poke>(b"m92h_poke\0").map_err(error)?,
                peek: *library.get::<Peek>(b"m92h_peek\0").map_err(error)?,
                sound: *library.get::<Sound>(b"m92h_sndcmd\0").map_err(error)?,
                picture: *library.get::<Picture>(b"m92h_picture\0").map_err(error)?,
                _library: library,
                program: Box::default(),
                _lease: lease,
            })
        }
    }
}

pub(super) struct NativeHost {
    path: PathBuf,
    loaded: Option<Loaded>,
}

impl NativeHost {
    pub(super) const fn new(path: PathBuf) -> Self {
        Self { path, loaded: None }
    }
}

impl M92Host for NativeHost {
    fn init(&mut self, psram: &[u8], board: u8) -> Result<(), String> {
        let length =
            u32::try_from(psram.len()).map_err(|_| "M92 program length exceeds the ABI")?;
        let program: Box<[u8]> = psram.into();
        let mut loaded = match self.loaded.take() {
            Some(loaded) => loaded,
            None => Loaded::open(&self.path)?,
        };
        // SAFETY: This session holds the only lease, both program buffers are
        // alive through the call, and the new buffer stays alive after success.
        let code = unsafe { (loaded.init)(program.as_ptr(), length, c_int::from(board)) };
        if code != 0 {
            // Unload while the attempted program pointer is still valid.
            drop(loaded);
            return Err(format!(
                "m92h_init rejected board {board} with code {code}."
            ));
        }
        loaded.program = program;
        self.loaded = Some(loaded);
        Ok(())
    }

    fn reset(&mut self) {
        let Some(host) = &self.loaded else {
            return;
        };
        // SAFETY: All operations require successful init and the exclusive lease.
        unsafe { (host.reset)() };
    }

    fn inputs(&mut self, p1: u16, p2: u16, dip: u32) {
        let Some(host) = &self.loaded else {
            return;
        };
        // SAFETY: The live ABI is exclusively owned by this session.
        unsafe { (host.inputs)(p1, p2, dip) };
    }

    fn frame(&mut self) {
        let Some(host) = &self.loaded else {
            return;
        };
        // SAFETY: The live ABI is exclusively owned by this session.
        unsafe { (host.frame)() };
    }

    fn poke(&mut self, address: u32, byte: u8) {
        let Some(host) = &self.loaded else {
            return;
        };
        // SAFETY: The live ABI is exclusively owned by this session.
        unsafe { (host.poke)(address, byte) };
    }

    fn peek(&mut self, address: u32) -> u8 {
        let Some(host) = &self.loaded else {
            return 0;
        };
        // SAFETY: The live ABI is exclusively owned by this session.
        unsafe { (host.peek)(address) }
    }

    fn sound_command(&mut self) -> Option<u8> {
        let host = self.loaded.as_ref()?;
        // SAFETY: The live ABI is exclusively owned by this session.
        let command = unsafe { (host.sound)() };
        (command >= 0).then(|| command.to_le_bytes()[0])
    }

    fn picture(&mut self, output: &mut [u16]) -> Result<(), String> {
        if output.len() != M92_PICTURE_PIXELS {
            return Err("The M92 picture destination is not 320×240.".into());
        }
        let host = self.loaded.as_ref().ok_or("m92host is not initialized.")?;
        // SAFETY: The live ABI is exclusively owned by this session.
        let pixels = unsafe { (host.picture)() };
        if pixels.is_null() || !pixels.is_aligned() {
            return Err("m92h_picture returned an invalid picture pointer.".into());
        }
        // SAFETY: The trusted ABI supplies a readable 320×240 array until the
        // next call. The output is owned by Rust and cannot overlap the array.
        unsafe { core::ptr::copy_nonoverlapping(pixels, output.as_mut_ptr(), output.len()) };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m92_host_guard_blocks_a_second_session_and_releases_after_failure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid-m92host");
        std::fs::write(&path, b"synthetic invalid library").unwrap();
        let mut host = NativeHost::new(path);
        let lease = Lease::acquire().unwrap();
        assert!(host.init(&[], 0).unwrap_err().contains("already active"));
        drop(lease);
        assert!(host.init(&[], 0).unwrap_err().contains("invalid-m92host"));
        assert!(Lease::acquire().is_ok());
        host.reset();
        host.inputs(0, 0, 0);
        host.frame();
        host.poke(0, 1);
        assert_eq!(host.peek(0), 0);
        assert_eq!(host.sound_command(), None);
        assert!(host.picture(&mut vec![0; M92_PICTURE_PIXELS]).is_err());
    }
}
