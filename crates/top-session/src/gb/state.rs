// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use top_core::{
    Slot, System,
    gb::{Gb, GbFileTools, Machine},
};
use top_host_api::{StateContext, StateError, Time};
use top_state::{HashCache, Scratch, StateHash};

use super::{Capture, GB_FRAME_CONVENTION, GbSession, RtcInputs, video::FIELD_TICKS};
use crate::{
    RewindCapture, RewindResult,
    rewind::Ring,
    state::{file_error, positional_error},
};

const HEADER: [u8; 8] = [b'G', b'B', b'S', b'S', 1, GB_FRAME_CONVENTION, 0, 0];
const HEADER_LEN: usize = HEADER.len() + 1 + 3 * 8;

pub(super) type History = Ring;

pub(super) struct States {
    pub(super) recovery: Slot<Machine>,
    pub(super) equality: Slot<Machine>,
    pub(super) opening_x: usize,
    scratch: Scratch<Machine>,
    hash: Option<HashCache>,
    file: Option<GbFileTools>,
}

/// Private checkpoint from a GB session. The signal prefix includes all
/// retained video and PCM before a mid-frame cut.
pub struct GbCheckpoint {
    slot: Slot<Machine>,
    capture: Capture,
    rtc: RtcInputs,
    opening_x: usize,
}

impl States {
    pub(super) fn new(system: &System<Gb>) -> Self {
        Self {
            recovery: system.slot(),
            equality: system.slot(),
            opening_x: super::panel_x(system),
            scratch: system.state_scratch(),
            hash: None,
            file: None,
        }
    }

    fn file(&mut self, system: &System<Gb>) -> Result<&mut GbFileTools, StateError> {
        if self.file.is_none() {
            self.file = Some(system.gb_file_tools().map_err(file_error)?);
        }
        self.file.as_mut().ok_or(StateError::Invalid)
    }
}

pub(super) fn horizon(cut: Time) -> Time {
    Time::gb(cut.edge.saturating_add(FIELD_TICKS).min(u64::MAX - 1))
}

impl GbSession {
    /// Hash the canonical machine state at the current cut.
    ///
    /// # Errors
    /// Refuses unregistered or invalid machine state.
    pub fn state_hash(&mut self) -> Result<StateHash, StateError> {
        let hash = self
            .states
            .hash
            .get_or_insert_with(|| self.system.hash_tools().1);
        self.system
            .state_hash(&mut self.states.scratch, hash)
            .map_err(positional_error)
    }

    /// Take a private checkpoint including the retained A/V prefix.
    ///
    /// # Errors
    /// Refuses a provisional or incompatible cut.
    pub fn checkpoint(&mut self) -> Result<GbCheckpoint, StateError> {
        let mut slot = self.system.slot();
        self.system.save(&mut slot).map_err(positional_error)?;
        Ok(GbCheckpoint {
            slot,
            capture: self.capture.clone(),
            rtc: self.rtc,
            opening_x: self.states.opening_x,
        })
    }

    /// Restore a private checkpoint of this session without resampling RTC.
    ///
    /// # Errors
    /// Refuses a locked session or an incompatible slot.
    pub fn restore_checkpoint(&mut self, checkpoint: &mut GbCheckpoint) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        self.system
            .load(&mut checkpoint.slot)
            .map_err(positional_error)?;
        self.after_external_load(checkpoint.rtc);
        self.states.opening_x = checkpoint.opening_x;
        self.capture.clone_from(&checkpoint.capture);
        Ok(())
    }

    /// Encode state with the accepted RTC input metadata and frame convention.
    ///
    /// # Errors
    /// Refuses a managed context or invalid machine state.
    pub fn save_bytes(&mut self, context: StateContext) -> Result<Vec<u8>, StateError> {
        let bound = match context {
            StateContext::File => self.states.file(&self.system)?.size_bound(),
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system.gb_positional_len()
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        };
        let mut bytes = vec![0; HEADER_LEN + bound];
        write_header(&mut bytes, self.rtc);
        let body = &mut bytes[HEADER_LEN..];
        let used = if context == StateContext::File {
            let tools = self.states.file(&self.system)?;
            self.system.gb_save_file(body, tools).map_err(file_error)?
        } else {
            self.system
                .gb_encode(body, &mut self.states.scratch)
                .map_err(positional_error)?;
            body.len()
        };
        bytes.truncate(HEADER_LEN + used);
        Ok(bytes)
    }

    /// Load external state atomically. A mid-interval image cannot supply its
    /// already emitted signal prefix, so its first resumed frame is incomplete.
    ///
    /// # Errors
    /// Refuses the wrong convention, corrupt or incompatible state and loads
    /// under the integrity gate.
    pub fn load_bytes(&mut self, context: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        let rtc = read_header(bytes).ok_or(StateError::Incompatible)?;
        let body = &bytes[HEADER_LEN..];
        match context {
            StateContext::File => {
                let tools = self.states.file(&self.system)?;
                let report = self.system.gb_load_file(body, tools).map_err(file_error)?;
                self.gate.record_load_report(report);
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .gb_decode(body, &mut self.states.scratch)
                    .map_err(positional_error)?;
            }
            StateContext::SameInstanceManaged => return Err(StateError::Unsupported),
        }
        self.after_external_load(rtc);
        Ok(())
    }

    fn after_external_load(&mut self, rtc: RtcInputs) {
        self.rtc = rtc;
        self.saves.detach();
        self.rewind = None;
        self.movie = None;
        self.gate.invalidate_cold_boot();
        self.restored();
    }

    pub fn configure_rewind(&mut self, byte_limit: usize, fields: usize) -> bool {
        if self.gate.forced || fields == 0 || byte_limit < self.system.gb_positional_len() {
            return false;
        }
        self.rewind = Some(History::new(byte_limit, fields));
        true
    }

    pub fn disable_rewind(&mut self) {
        self.rewind = None;
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.rewind
            .as_ref()
            .map_or(0, |history| history.available(self.cut()))
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.rewind.as_ref().map_or((0, 0, false), History::usage)
    }

    /// Offer the newest captured entry for host-side compression.
    ///
    /// # Errors
    /// Refuses invalid machine state during snapshot capture.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if self.gate.forced || self.unconfirmed || !self.system.gb_video_start().is_complete() {
            return Ok(None);
        }
        let cut = self.cut();
        let Some(history) = &mut self.rewind else {
            return Ok(None);
        };
        if history.ends_at(cut) {
            return Ok(history.latest_capture());
        }
        let len = self.system.gb_positional_len();
        let index = self.system.gb_video_start().sequence();
        history.capture(
            &mut self.system,
            &mut self.states.scratch,
            (index, len),
            None,
        )
    }

    /// Accept a compressor result only if it still belongs to this branch.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.rewind
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// Resume at an earlier retained frame cut.
    ///
    /// # Errors
    /// Refuses unavailable targets and rewinding under the integrity gate.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        let cut = self.cut();
        let history = self.rewind.as_mut().ok_or(StateError::Invalid)?;
        history.restore_cut(cut, fields, |bytes| {
            self.system
                .gb_decode(bytes, &mut self.states.scratch)
                .map_err(positional_error)
        })?;
        self.saves.detach();
        self.movie = None;
        self.gate.invalidate_cold_boot();
        self.restored();
        Ok(())
    }
}

fn write_header(bytes: &mut [u8], rtc: RtcInputs) {
    bytes[..HEADER.len()].copy_from_slice(&HEADER);
    bytes[8] = u8::from(rtc.start.is_some()) | (u8::from(rtc.reopen.is_some()) << 1);
    let (elapsed, anchor) = rtc.reopen.unwrap_or_default();
    for (field, value) in
        bytes[9..HEADER_LEN]
            .chunks_exact_mut(8)
            .zip([rtc.start.unwrap_or(0), elapsed, anchor])
    {
        field.copy_from_slice(&value.to_le_bytes());
    }
}

fn read_header(bytes: &[u8]) -> Option<RtcInputs> {
    let header = bytes.get(..HEADER_LEN)?;
    if !header.starts_with(&HEADER) || !matches!(header[8], 0 | 1 | 3) {
        return None;
    }
    let field = |start: usize| {
        Some(u64::from_le_bytes(
            header.get(start..start + 8)?.try_into().ok()?,
        ))
    };
    let start = field(9)?;
    let delta = field(17)?;
    let anchor = field(25)?;
    match header[8] {
        0 if start == 0 && delta == 0 && anchor == 0 => Some(RtcInputs::default()),
        1 if delta == 0 && anchor == 0 => Some(RtcInputs {
            start: Some(start),
            reopen: None,
        }),
        3 => Some(RtcInputs {
            start: Some(start),
            reopen: Some((delta, anchor)),
        }),
        _ => None,
    }
}
