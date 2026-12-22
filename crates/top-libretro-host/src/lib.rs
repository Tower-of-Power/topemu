// SPDX-License-Identifier: MPL-2.0
//! Tier H0/H1 headless libretro hosting for trusted, in-process software cores.
#![deny(unsafe_code)]

mod catalog;
pub use catalog::*;
mod eligibility;
pub use eligibility::*;
mod info;
pub use info::*;
mod provider;
pub use provider::*;
mod recorder;
pub use recorder::*;
#[path = "ffi/quirks.rs"]
mod quirks;
pub use quirks::SerializationQuirks;

#[cfg(any(unix, windows))]
#[allow(unsafe_code)]
mod ffi;
#[cfg(any(unix, windows))]
pub use ffi::*;

use top_host_api::{CoreSession, EventError, HostEvent, HostEventKind};

/// Borrowed view of one `SET_MEMORY_MAPS` descriptor and its readable slice,
/// valid only between frames while the session is borrowed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryRegionView<'a> {
    pub flags: u64,
    pub offset: usize,
    pub start: usize,
    pub select: usize,
    pub disconnect: usize,
    pub len: usize,
    pub data: &'a [u8],
    pub addrspace: &'a str,
}

/// Borrowed snapshot of a hosted core's guest memory between runs:
/// `SET_MEMORY_MAPS` descriptors (when published) plus fallback raw
/// `SYSTEM_RAM` and `SAVE_RAM` buffers.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HostedMemoryView<'a> {
    pub regions: Vec<MemoryRegionView<'a>>,
    pub system_ram: &'a [u8],
    pub save_ram: &'a [u8],
}

/// Sparse pad changes indexed by the caller's run number. Each scripted
/// port is neutral before its first change. Applying a run after a restore
/// reconstructs that run's inputs even if the script has no change there.
#[derive(Clone, Debug, Default)]
pub struct InputScript {
    ports: std::collections::BTreeMap<u32, std::collections::BTreeMap<u64, u16>>,
}

impl InputScript {
    pub fn set_pad(&mut self, run: u64, port: u32, buttons: u16) {
        self.ports.entry(port).or_default().insert(run, buttons);
    }

    /// The pad state of `port` during `run`.
    #[must_use]
    pub fn buttons(&self, run: u64, port: u32) -> u16 {
        self.ports.get(&port).map_or(0, |changes| {
            changes
                .range(..=run)
                .next_back()
                .map_or(0, |(_, &buttons)| buttons)
        })
    }

    /// # Errors
    /// Returns the first event refusal from the target session.
    pub fn apply(&self, run: u64, session: &mut dyn CoreSession) -> Result<(), EventError> {
        for &port in self.ports.keys() {
            session.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Pad {
                    port,
                    buttons: self.buttons(run, port),
                },
            })?;
        }
        Ok(())
    }
}
