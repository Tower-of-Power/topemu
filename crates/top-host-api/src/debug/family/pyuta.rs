// SPDX-License-Identifier: MPL-2.0
//! Read-only inspection of the Tomy Pyūta Jr. at an exclusive cut.

use crate::{DebugError, Probe};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PyutaView {
    pub wp: u16,
    pub pc: u16,
    pub st: u16,
    pub workspace: [u16; 16],
    pub prefetched: Option<u16>,
    pub flags: u16,
    pub mid: bool,
    pub decrementer: u16,
    /// Electrical levels in address order, before queued transitions.
    pub contacts: [u8; 4],
    /// Original file offset at 4000, 8000 and A000, or an undriven window.
    pub cartridge: [Option<u16>; 3],
    pub video_status: u8,
    pub video_int: bool,
    pub next_dot: (u64, u16, u16),
    pub sound_release: u64,
    pub tone_periods: [u16; 3],
    pub attenuation: [u8; 4],
    pub noise_control: u8,
}

pub trait PyutaProbeExt: Probe {
    fn pyuta_view(&self) -> PyutaView;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PyutaCommand {}

impl PyutaCommand {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// # Errors
    /// No mutating commands are defined.
    pub fn apply(self, _: &mut dyn PyutaProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
