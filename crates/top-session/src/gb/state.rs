// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use top_core::{
    Slot, System,
    gb::{
        BARCODE_STATE_LEN, BarcodeBoy, BarcodeBoyState, Gb, GbExt, GbFileTools, GbStateExt, Machine,
    },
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
    barcode: BarcodeBoyState,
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
            barcode: self.system.gb_barcode_boy_state(),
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
        self.system
            .gb_restore_barcode_boy(&checkpoint.barcode)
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
        let has_barcode = self.system.gb_barcode_boy_attached();
        let extra = if has_barcode { BARCODE_STATE_LEN } else { 0 };
        let mut bytes = vec![0; HEADER_LEN + bound + extra];
        write_header(&mut bytes, self.rtc, has_barcode);
        let body = &mut bytes[HEADER_LEN..HEADER_LEN + bound];
        let used = if context == StateContext::File {
            let tools = self.states.file(&self.system)?;
            self.system.gb_save_file(body, tools).map_err(file_error)?
        } else {
            self.system
                .gb_encode(body, &mut self.states.scratch)
                .map_err(positional_error)?;
            body.len()
        };
        if has_barcode {
            let start = HEADER_LEN + used;
            self.system
                .gb_encode_barcode_boy(&mut bytes[start..start + BARCODE_STATE_LEN])
                .map_err(positional_error)?;
        }
        bytes.truncate(HEADER_LEN + used + extra);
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
        let (rtc, has_barcode) = read_header(bytes).ok_or(StateError::Incompatible)?;
        let tail = &bytes[HEADER_LEN..];
        let (body, barcode_state) = if has_barcode {
            let split = tail
                .len()
                .checked_sub(BARCODE_STATE_LEN)
                .ok_or(StateError::Invalid)?;
            let (body, gbbc) = tail.split_at(split);
            let decoded = BarcodeBoy::decode_bytes(gbbc).map_err(positional_error)?;
            (body, Some(decoded))
        } else {
            (tail, None)
        };
        let prev_barcode = self.system.gb_barcode_boy_state();
        if has_barcode {
            self.system
                .save(&mut self.states.recovery)
                .map_err(positional_error)?;
        }
        match context {
            StateContext::File => {
                let tools = self.states.file(&self.system)?;
                let report = self.system.gb_load_file(body, tools).map_err(file_error)?;
                if let Some(ref state) = barcode_state
                    && let Err(error) = self.system.gb_restore_barcode_boy(state)
                {
                    let _ = self.system.load(&mut self.states.recovery);
                    let _ = self.system.gb_restore_barcode_boy(&prev_barcode);
                    return Err(positional_error(error));
                }
                if barcode_state.is_none() {
                    let _ = self.system.gb_detach_barcode_boy();
                }
                self.gate.record_load_report(report);
            }
            StateContext::SameInstance | StateContext::SameBinary | StateContext::Netplay => {
                self.system
                    .gb_decode(body, &mut self.states.scratch)
                    .map_err(positional_error)?;
                if let Some(ref state) = barcode_state
                    && let Err(error) = self.system.gb_restore_barcode_boy(state)
                {
                    let _ = self.system.load(&mut self.states.recovery);
                    let _ = self.system.gb_restore_barcode_boy(&prev_barcode);
                    return Err(positional_error(error));
                }
                if barcode_state.is_none() {
                    let _ = self.system.gb_detach_barcode_boy();
                }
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
        self.barcode_rewind.clear();
        self.movie = None;
        self.gate.invalidate_cold_boot();
        self.restored();
    }

    pub fn configure_rewind(&mut self, byte_limit: usize, fields: usize) -> bool {
        if self.gate.forced || fields == 0 || byte_limit < self.system.gb_positional_len() {
            return false;
        }
        self.rewind = Some(History::new(byte_limit, fields));
        self.barcode_rewind.clear();
        true
    }

    pub fn disable_rewind(&mut self) {
        self.rewind = None;
        self.barcode_rewind.clear();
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
        let captured = history.capture(
            &mut self.system,
            &mut self.states.scratch,
            (index, len),
            None,
        )?;
        self.barcode_rewind.retain(|(at, _)| at.edge < cut.edge);
        self.barcode_rewind
            .push((cut, self.system.gb_barcode_boy_state()));
        Ok(captured)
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
        let restored_cut = self.cut();
        self.barcode_rewind
            .retain(|(at, _)| at.edge <= restored_cut.edge);
        if let Some((_, state)) = self
            .barcode_rewind
            .iter()
            .rev()
            .find(|(at, _)| *at == restored_cut)
            .copied()
        {
            self.system
                .gb_restore_barcode_boy(&state)
                .map_err(positional_error)?;
        }
        self.saves.detach();
        self.movie = None;
        self.gate.invalidate_cold_boot();
        self.restored();
        Ok(())
    }
}

fn write_header(bytes: &mut [u8], rtc: RtcInputs, has_barcode: bool) {
    bytes[..HEADER.len()].copy_from_slice(&HEADER);
    bytes[8] = u8::from(rtc.start.is_some())
        | (u8::from(rtc.reopen.is_some()) << 1)
        | (u8::from(has_barcode) << 2);
    let (elapsed, anchor) = rtc.reopen.unwrap_or_default();
    for (field, value) in
        bytes[9..HEADER_LEN]
            .chunks_exact_mut(8)
            .zip([rtc.start.unwrap_or(0), elapsed, anchor])
    {
        field.copy_from_slice(&value.to_le_bytes());
    }
}

fn read_header(bytes: &[u8]) -> Option<(RtcInputs, bool)> {
    let header = bytes.get(..HEADER_LEN)?;
    let flags = header[8];
    let rtc_flags = flags & 0x03;
    let has_barcode = (flags & 0x04) != 0;
    if !header.starts_with(&HEADER) || (flags & !0x07) != 0 || !matches!(rtc_flags, 0 | 1 | 3) {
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
    let rtc = match rtc_flags {
        0 if start == 0 && delta == 0 && anchor == 0 => RtcInputs::default(),
        1 if delta == 0 && anchor == 0 => RtcInputs {
            start: Some(start),
            reopen: None,
        },
        3 => RtcInputs {
            start: Some(start),
            reopen: Some((delta, anchor)),
        },
        _ => return None,
    };
    Some((rtc, has_barcode))
}
