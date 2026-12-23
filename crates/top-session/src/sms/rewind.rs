// SPDX-License-Identifier: MPL-2.0
//! Rewind of the Master System, Game Gear, SG-1000 and SC-3000 session.
//!
//! Cartridge RAM, queued inputs and the field origin are part of the machine
//! state, so a restored cut brings all of them back together. The ring keeps
//! the presented picture beside each cut, and the rewind worker packs state
//! and picture in one job.

use alloc::sync::Arc;

use top_core::sms::{SmsExt, SmsStateExt};
use top_host_api::{FieldInfo, FrameRef, StateError};

use crate::{
    RewindCapture, RewindResult, SessionSystem, SmsSession,
    cd_rewind::{FieldPicture, configure},
    rewind::Ring,
    state::positional_error,
};

impl SmsSession {
    /// Keep up to this many bytes and older fields of history. Returns false,
    /// without history, during integrity mode or if one state does not fit.
    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if fields == 0 || bytes <= self.positional_len() || self.integrity_gate.check().is_err() {
            self.disable_rewind();
            return false;
        }
        configure(&mut self.staging.states.rewind, bytes, fields);
        true
    }

    pub fn disable_rewind(&mut self) {
        self.staging.states.rewind = None;
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(ring) = &mut self.staging.states.rewind {
            ring.clear();
        }
    }

    /// Retained cuts and their size, including pictures, plus whether the byte
    /// limit has shortened the requested history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        let ring = self.staging.states.rewind.as_ref();
        ring.map_or((0, 0, false), Ring::usage)
    }

    /// Retained boundaries strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let ring = self.staging.states.rewind.as_ref();
        ring.map_or(0, |ring| ring.available(self.cut()))
    }

    /// Capture the current field boundary once. A stop inside a field stores
    /// nothing.
    ///
    /// # Errors
    /// Returns an error if state capture is refused.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let boundary = SessionSystem::predict_field(&self.system)
            .is_some_and(|(_, interval)| interval.complete);
        let ring = self.staging.states.rewind.as_ref();
        if !boundary || ring.is_none_or(|ring| ring.ends_at(cut)) {
            return Ok(None);
        }
        let picture = self
            .retained_picture()
            .and_then(|frame| FieldPicture::new(&frame))
            .map(Arc::new);
        let len = self.positional_len();
        let states = &mut self.staging.states;
        let Some(ring) = &mut states.rewind else {
            return Ok(None);
        };
        // The field number follows from the cut, so the entry's index is unused.
        ring.capture(
            &mut self.system,
            &mut states.scratch,
            (cut.edge, len),
            picture,
        )
    }

    /// Accept a compressed capture only while its branch and entry are live.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        let ring = self.staging.states.rewind.as_mut();
        ring.is_some_and(|ring| ring.accept(result))
    }

    /// Move to the requested older cut and discard newer entries. The restored
    /// cartridge RAM becomes the source of the save file, as after a state
    /// load. Palette locks stay and are applied again at the next field.
    ///
    /// # Errors
    /// Refuses a gated load, an unavailable cut, or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.integrity_gate
            .check()
            .map_err(|_| StateError::Refused)?;
        let cut = self.cut();
        let system = &mut self.system;
        let states = &mut self.staging.states;
        let scratch = &mut states.scratch;
        let ring = states.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let (_, picture) = ring.restore_cut(cut, fields, |image| {
            system.sms_decode(image, scratch).map_err(positional_error)
        })?;
        self.integrity_gate.invalidate_cold_boot();
        self.port_movie = None;
        self.staging.eyes.clear();
        self.staging.saves.confirm(self.system.sms_save_bytes());
        self.sms_discard_output();
        self.staging.rewound = picture.and_then(|picture| picture.restore());
        Ok(())
    }

    /// Metadata of the last presented field, or of the one a rewind restored.
    pub(crate) fn presented_field(&self) -> Option<FieldInfo> {
        let rewound = self.staging.rewound.as_ref();
        rewound.map(|(info, _)| *info).or(self.field_info)
    }

    /// Last presented picture, including one recovered by rewind.
    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        if let Some((info, picture)) = &self.staging.rewound {
            return Some(FrameRef {
                field: Some(info),
                ..picture.as_frame()
            });
        }
        Some(self.surface.frame(self.field_info.as_ref()?))
    }
}
