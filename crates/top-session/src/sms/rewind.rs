// SPDX-License-Identifier: MPL-2.0
//! Rewind history of a single Master System, Game Gear, SG-1000 or SC-3000.

use alloc::sync::Arc;
use top_core::sms::{SmsExt, SmsStateExt};
use top_host_api::{FieldInfo, FrameRef, StateError};

use crate::{
    HostedRewindPicture, RewindCapture, RewindResult, SmsSession, hosted_rewind::StoredPicture,
    rewind::Ring, state::positional_error,
};

pub(crate) type SmsRing = Ring<StoredPicture<FieldInfo>>;

impl SmsSession {
    /// Set the byte and older-cut limits. Refuses limits that cannot hold one
    /// state, and a closed integrity gate.
    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if self.integrity_gate.check().is_err()
            || fields == 0
            || bytes < self.positional_len() + 16 * core::mem::size_of::<usize>()
        {
            self.disable_rewind();
            return false;
        }
        let fields = fields.min(usize::MAX - 1);
        let rewind = &mut self.staging.states.rewind;
        if let Some(ring) = rewind {
            ring.resize_limits(bytes, fields);
        } else {
            *rewind = Some(Ring::new(bytes, fields));
        }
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

    /// Retained field cuts strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.staging
            .states
            .rewind
            .as_ref()
            .map_or(0, |ring| ring.available(self.cut()))
    }

    /// Retained cuts, their bytes, and whether the byte limit has shortened
    /// the requested history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.staging
            .states
            .rewind
            .as_ref()
            .map_or((0, 0, false), Ring::usage)
    }

    /// Capture the current field cut once, with the picture shown at it.
    ///
    /// # Errors
    /// Refuses a provisional or invalid checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let field_ticks = self.board().field_ticks();
        let into_field = (cut.edge - self.system.sms_field_origin()) % field_ticks;
        if into_field != 0
            || self.staging.partial.is_some()
            || self
                .staging
                .states
                .rewind
                .as_ref()
                .is_none_or(|ring| ring.ends_at(cut))
        {
            return Ok(None);
        }
        let picture = self.slot_field().map(|info| {
            let frame = self.shown_frame(&info);
            let pixels = HostedRewindPicture {
                width: frame.width,
                height: frame.height,
                pitch: frame.pitch,
                format: frame.format,
                aspect: frame.aspect,
                pixels: frame.pixels.into(),
            };
            Arc::new(StoredPicture::new(Arc::new(pixels), info))
        });
        let len = self.positional_len();
        let states = &mut self.staging.states;
        let Some(ring) = &mut states.rewind else {
            return Ok(None);
        };
        ring.capture(
            &mut self.system,
            &mut states.scratch,
            (cut.edge / field_ticks, len),
            picture,
        )
    }

    /// Accept a compressed capture while its branch and entry are live.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.staging
            .states
            .rewind
            .as_mut()
            .is_some_and(|ring| ring.accept(result))
    }

    /// Move to an older cut and drop the newer ones. Palette locks stay, and
    /// the battery image of that cut becomes the one to save.
    ///
    /// # Errors
    /// Refuses a closed integrity gate, an unavailable cut or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.integrity_gate
            .check()
            .map_err(|_| StateError::Refused)?;
        let cut = self.cut();
        let states = &mut self.staging.states;
        let ring = states.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let (_, picture) = ring.restore_cut(cut, fields, |bytes| {
            self.system
                .sms_decode(bytes, &mut states.scratch)
                .map_err(positional_error)
        })?;
        self.integrity_gate.invalidate_cold_boot();
        self.port_movie = None;
        self.staging.eyes.clear();
        self.sms_restored();
        self.staging.saves.confirm(self.system.sms_save_bytes());
        // A damaged picture loses only itself: the machine state is intact.
        if let Some(stored) = picture
            && let Ok(pixels) = stored.pixels()
        {
            self.staging.rewound = Some(pixels);
            self.field_info = Some(stored.about);
        }
        Ok(())
    }

    /// The picture of the cut that a rewind went back to, until a field runs.
    #[must_use]
    pub fn restored_picture(&self) -> Option<FrameRef<'_>> {
        self.staging.rewound.as_ref()?;
        self.field_info.as_ref().map(|info| self.shown_frame(info))
    }

    pub(crate) fn shown_frame<'a>(&'a self, info: &'a FieldInfo) -> FrameRef<'a> {
        self.staging.rewound.as_ref().map_or_else(
            || self.surface.frame(info),
            |picture| FrameRef {
                field: Some(info),
                ..picture.as_frame()
            },
        )
    }
}
