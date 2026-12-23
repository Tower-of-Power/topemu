// SPDX-License-Identifier: MPL-2.0
//! Rewind of the Mega CD and 32X CD sessions.
//!
//! Tray, disc selection, backup RAM and queued inputs are part of the machine
//! state, so a restored cut brings all of them back together. The ring keeps
//! one picture beside each cut: the native picture without the internal
//! resolution enhancement, and for the 32X CD the active composite whatever
//! view is selected. The rewind worker packs state and picture in one job.

use alloc::{boxed::Box, sync::Arc, vec::Vec};

use top_core::{MdCd, S32xCd};
use top_host_api::{FieldInfo, FrameRef, StateError};

use crate::{
    NativeSession, RewindCapture, RewindResult,
    hosted_rewind::{HostedRewindPicture, Picture},
    rewind::{RawPicture, RewindPicture, Ring, SmallPicture},
    state::positional_error,
};

pub(crate) type CdRing = Ring<FieldPicture>;

/// The picture of one field, raw until the worker has packed it. The 32X
/// cartridge history uses it too.
pub(crate) struct FieldPicture {
    info: FieldInfo,
    picture: Picture,
}

impl FieldPicture {
    /// Copy the visible part of an XRGB frame. `None` without field metadata.
    pub(crate) fn new(frame: &FrameRef<'_>) -> Option<Self> {
        let info = *frame.field?;
        let row = frame.width as usize * 4;
        let mut pixels = Vec::with_capacity(row * frame.height as usize);
        for line in frame
            .pixels
            .chunks(frame.pitch as usize)
            .take(frame.height as usize)
        {
            pixels.extend_from_slice(&line[..row]);
        }
        Some(Self {
            info,
            picture: Picture::Raw(Arc::new(HostedRewindPicture {
                width: frame.width,
                height: frame.height,
                pitch: frame.width * 4,
                format: frame.format,
                aspect: frame.aspect,
                pixels: pixels.into_boxed_slice(),
            })),
        })
    }

    /// A damaged picture loses only itself: its machine state is intact.
    pub(crate) fn restore(&self) -> Option<(FieldInfo, HostedRewindPicture)> {
        Some((self.info, self.picture.unpack().ok()?))
    }
}

impl RewindPicture for FieldPicture {
    fn retained_bytes(&self) -> usize {
        core::mem::size_of::<Self>() + self.picture.retained_bytes()
    }

    fn unpacked(&self) -> Option<RawPicture> {
        match &self.picture {
            Picture::Raw(picture) => Some(RawPicture::Drawn(Arc::clone(picture))),
            Picture::Packed(_) => None,
        }
    }

    fn with_packed(&self, packed: SmallPicture) -> Option<Self> {
        let SmallPicture::Drawn(packed) = packed else {
            return None;
        };
        matches!(self.picture, Picture::Raw(_)).then(|| Self {
            info: self.info,
            picture: Picture::Packed(Box::new(packed)),
        })
    }
}

fn configure(ring: &mut Option<CdRing>, bytes: usize, fields: usize) {
    let fields = fields.min(usize::MAX - 1);
    if let Some(ring) = ring {
        ring.resize_limits(bytes, fields);
    } else {
        *ring = Some(Ring::new(bytes, fields));
    }
}

impl NativeSession<MdCd> {
    /// Keep up to this many bytes and older fields of history. Returns false,
    /// without history, during integrity mode or if one state does not fit.
    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if fields == 0 || bytes <= self.positional_len() || self.check_load().is_err() {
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

    /// Capture the current field boundary once. A stop inside a field, or a
    /// field whose beginning was not seen, stores nothing.
    ///
    /// # Errors
    /// Returns an error if state capture is refused.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        if self.staging.partial.is_some()
            || self.staging.missing_prefix
            || self
                .staging
                .states
                .rewind
                .as_ref()
                .is_none_or(|ring| ring.ends_at(cut))
        {
            return Ok(None);
        }
        let picture = self
            .picture()
            .and_then(|frame| FieldPicture::new(&frame))
            .map(Arc::new);
        let len = self.positional_len();
        let states = &mut self.staging.states;
        let Some(ring) = &mut states.rewind else {
            return Ok(None);
        };
        ring.capture(
            &mut self.system,
            &mut states.scratch,
            (self.next_index, len),
            picture,
        )
    }

    /// Accept a compressed capture only while its branch and entry are live.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        let ring = self.staging.states.rewind.as_mut();
        ring.is_some_and(|ring| ring.accept(result))
    }

    /// Move to the requested older cut and discard newer entries. The restored
    /// save RAM becomes the source of the save files, as after a state load.
    ///
    /// # Errors
    /// Refuses a gated load, an unavailable cut, or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.check_load()?;
        let cut = self.cut();
        let system = &mut self.system;
        let states = &mut self.staging.states;
        let scratch = &mut states.scratch;
        let ring = states.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let (index, picture) = ring.restore_cut(cut, fields, |image| {
            system.decode_cd(image, scratch).map_err(positional_error)
        })?;
        states.undo = None;
        self.next_index = index;
        self.integrity_gate.invalidate_cold_boot();
        self.restored_timeline(false);
        if let Some((info, picture)) = picture.and_then(|picture| picture.restore()) {
            self.field_info = Some(info);
            self.staging.rewound = Some(picture);
        }
        Ok(())
    }

    /// Last completed native picture, including one recovered by rewind.
    #[must_use]
    pub fn picture(&self) -> Option<FrameRef<'_>> {
        let info = self.field_info.as_ref()?;
        Some(match &self.staging.rewound {
            Some(picture) => FrameRef {
                field: Some(info),
                ..picture.as_frame()
            },
            None => self.surface.frame(info),
        })
    }
}

impl NativeSession<S32xCd> {
    /// Keep up to this many bytes and older fields of history. Returns false,
    /// without history, during integrity mode, with a cartridge board that has
    /// no state support, or if one state does not fit.
    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        if fields == 0
            || bytes <= self.system.x32cd_positional_len()
            || self.check_x32cd_load().is_err()
        {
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

    /// Capture the current cut once. A debugger stop inside a field stores
    /// nothing.
    ///
    /// # Errors
    /// Returns an error if state capture is refused.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        if self.staging.prefix.is_some()
            || self
                .staging
                .states
                .rewind
                .as_ref()
                .is_none_or(|ring| ring.ends_at(cut))
        {
            return Ok(None);
        }
        let picture = self
            .native_composite()
            .and_then(|frame| FieldPicture::new(&frame))
            .map(Arc::new);
        let len = self.system.x32cd_positional_len();
        let staging = &mut *self.staging;
        let Some(ring) = &mut staging.states.rewind else {
            return Ok(None);
        };
        ring.capture(
            &mut self.system,
            &mut staging.hash.0,
            (self.next_index, len),
            picture,
        )
    }

    /// Accept a compressed capture only while its branch and entry are live.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        let ring = self.staging.states.rewind.as_mut();
        ring.is_some_and(|ring| ring.accept(result))
    }

    /// Move to the requested older cut and discard newer entries. The restored
    /// save RAM becomes the source of the save files, as after a state load.
    ///
    /// # Errors
    /// Refuses a gated load, an unavailable cut, or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.check_x32cd_load()?;
        self.stage_live_pcb_battery();
        let cut = self.cut();
        let system = &mut self.system;
        let staging = &mut *self.staging;
        let scratch = &mut staging.hash.0;
        let ring = staging
            .states
            .rewind
            .as_mut()
            .ok_or(StateError::Unsupported)?;
        let (index, picture) = ring.restore_cut(cut, fields, |image| {
            system
                .decode_x32cd(image, scratch)
                .map_err(positional_error)
        })?;
        staging.states.undo = None;
        self.next_index = index;
        self.integrity_gate.invalidate_cold_boot();
        self.restore_x32cd_timeline();
        if let Some((info, picture)) = picture.and_then(|picture| picture.restore()) {
            let frame = picture.as_frame();
            self.staging.native.restore_frame(&info, &frame);
            self.staging.picture.restore_frame(&info, &frame);
            self.field_info = Some(info);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests;
